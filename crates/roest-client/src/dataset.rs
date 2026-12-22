//! Offline replay, idempotent cache and portable directory output.
use crate::{
    Error,
    adapter::{Log, Point, samples},
    api::{Api, Response},
    model::{Roast, Sample},
};
use anyhow::{Result, ensure};
#[cfg(feature = "sqlite")]
pub use roast_store::SyncStatus;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::os::unix::fs::DirBuilderExt;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub struct Capture {
    pub roast: Roast,
    pub samples: Vec<Sample>,
    pub log: Vec<u8>,
    pub points: Vec<u8>,
}
impl Capture {
    /// Borrow the normalized data for use with source-independent libraries.
    pub fn record(&self) -> roast_core::Record<'_> {
        roast_core::Record::new(&self.roast, &self.samples)
    }

    /// Fetch only the given IDs, yielding captures in input order. The limit
    /// bounds concurrent captures (one HTTP request per capture at a time).
    /// Dropping the stream cancels outstanding work without spawning tasks.
    pub fn stream<'a>(
        api: &'a Api,
        ids: &'a [u64],
        limit: usize,
    ) -> Result<futures_util::stream::BoxStream<'a, Result<Self, Error>>, Error> {
        use futures_util::{StreamExt, stream};
        if !(1..=16).contains(&limit) {
            return Err(Error::InvalidSelection("concurrency must be 1 through 16"));
        }
        Ok(stream::iter(ids.iter().copied())
            .map(move |id| Self::fetch(api, id))
            .buffered(limit)
            .boxed())
    }
    /// Fetch the detail and telemetry for exactly one log.
    pub async fn fetch(api: &Api, id: u64) -> Result<Self, Error> {
        let log = api.roast(id).await?;
        let points = api.datapoints(id).await?;
        Self::decode(id, log, points)
    }
    /// Decode original log and datapoint bodies without disk or network access.
    pub fn from_raw(id: u64, log: Vec<u8>, points: Vec<u8>) -> Result<Self, Error> {
        Self::decode(id, Response::parse(log)?, Response::parse(points)?)
    }
    /// Read numeric ID.json and ID-points.json files from a raw directory.
    pub fn replay(dir: &Path, id: u64) -> Result<Self, Error> {
        Self::decode(
            id,
            Response::parse(fs::read(dir.join(format!("{id}.json")))?)?,
            Response::parse(fs::read(dir.join(format!("{id}-points.json")))?)?,
        )
    }
    fn decode(id: u64, log: Response<Log>, points: Response<Vec<Point>>) -> Result<Self, Error> {
        if log.value.id != id {
            return Err(Error::Mismatch);
        }
        let roast = log.value.normalize();
        let samples = samples(id, roast.start, points.value)?;
        Ok(Self {
            roast,
            samples,
            log: log.raw,
            points: points.raw,
        })
    }
}
#[cfg(feature = "sqlite")]
pub struct Store(roast_store::Store);
#[cfg(feature = "sqlite")]
impl Store {
    /// Access other source namespaces alongside the legacy numeric ROEST cache.
    pub fn journal_mut(&mut self) -> &mut roast_store::Store {
        &mut self.0
    }
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self(roast_store::Store::open(path)?))
    }
    pub fn load(&self, id: u64, summary: &Roast) -> Result<Option<Capture>> {
        if self
            .0
            .cached("", &id.to_string(), summary, None, None)?
            .is_none()
        {
            return Ok(None);
        }
        self.capture(id)
    }
    pub fn save(&self, summary: &Roast, c: &Capture) -> Result<()> {
        self.save_checked(summary, c, None)
    }
    fn save_checked(&self, summary: &Roast, c: &Capture, selection: Option<&[u8]>) -> Result<()> {
        c.check_summary(summary)?;
        self.0
            .save_checked("", summary, c.record(), &c.log, &c.points, selection)?;
        Ok(())
    }
    pub fn status(&self, id: u64) -> Result<Option<SyncStatus>> {
        self.0.status("", &id.to_string())
    }
    pub fn revision(&self, id: u64, revision: u64) -> Result<Option<Capture>> {
        self.0
            .originals("", &id.to_string(), Some(revision))?
            .map(|(l, p)| Capture::from_raw(id, l, p))
            .transpose()
            .map_err(Into::into)
    }
}
pub fn csv(rows: &[Value]) -> Result<Vec<u8>> {
    let headers: BTreeSet<_> = rows
        .iter()
        .filter_map(Value::as_object)
        .flat_map(|obj| obj.keys())
        .collect();
    let mut w = csv::Writer::from_writer(Vec::new());
    if !headers.is_empty() {
        w.write_record(&headers)?;
    }
    for row in rows {
        w.write_record(headers.iter().map(|k| match &row[*k] {
            Value::Null => String::new(),
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }))?;
    }
    Ok(w.into_inner()?)
}
pub fn sample_rows(c: &Capture) -> Vec<Value> {
    c.samples
        .iter()
        .map(|s| {
            let mut v = json!(s);
            v["roast_id"] = json!(c.roast.id);
            v
        })
        .collect()
}
pub fn export(out: &Path, records: &[Capture]) -> Result<()> {
    ensure!(!records.is_empty(), "no records selected");
    fs::DirBuilder::new().mode(0o700).create(out)?;
    fs::create_dir(out.join("raw"))?;
    let mut hashes = BTreeMap::new();
    let mut write = |name: String, data: &[u8]| -> Result<()> {
        fs::write(out.join(&name), data)?;
        hashes.insert(name, format!("{:x}", Sha256::digest(data)));
        Ok(())
    };
    let mut roasts = vec![];
    let mut samples = vec![];
    for c in records {
        let id = c.roast.id.parse::<u64>()?;
        write(format!("raw/{id}.json"), &c.log)?;
        write(format!("raw/{id}-points.json"), &c.points)?;
        roasts.push(json!(c.roast));
        samples.extend(sample_rows(c));
    }
    for (file, rows) in [("roasts", &roasts), ("samples", &samples)] {
        write(format!("{file}.json"), &serde_json::to_vec(rows)?)?;
        write(format!("{file}.csv"), &csv(rows)?)?;
    }
    let manifest = json!({"schema":1,"source":"roest","exporter":env!("CARGO_PKG_VERSION"),"roasts":roasts.len(),"samples":samples.len(),
 "units":{"timestamps":"UTC","durations":"ms","ratios":"fraction","drum_rpm":"rpm","bean_rise_per_minute":"source temperature units/min","other_measurements":"source units, unverified"},
 "field_notes":{"target_temperature":"Source target may represent temperature or power, depending on profile","drum_rpm":"Agitator speed","fan":"Fan setting, not measured airflow","bean_rise_per_minute":"Adjacent bean temperature difference scaled to one minute"},
 "sha256":hashes});
    fs::write(
        out.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(())
}

impl Capture {
    /// Validate that a selected summary identifies this capture.
    pub fn check_summary(&self, summary: &Roast) -> Result<()> {
        ensure!(
            self.roast.id == summary.id
                && self.roast.machine_id == summary.machine_id
                && self.roast.batch == summary.batch
                && self.roast.start == summary.start,
            "detail differs from listing"
        );
        ensure!(
            !self.samples.is_empty(),
            "empty telemetry for {}",
            self.roast.id
        );
        Ok(())
    }
}

#[cfg(feature = "sqlite")]
#[derive(Debug, Default, serde::Serialize)]
pub struct SyncReport {
    pub roasts: usize,
    pub samples: usize,
    pub reused: usize,
}
#[cfg(feature = "sqlite")]
impl Store {
    /// Open an existing cache without creating a database or changing its schema.
    pub fn read_only(path: &Path) -> Result<Self> {
        Ok(Self(roast_store::Store::read_only(path)?))
    }
    pub fn capture(&self, id: u64) -> Result<Option<Capture>> {
        self.0
            .originals("", &id.to_string(), None)?
            .map(|(l, p)| Capture::from_raw(id, l, p))
            .transpose()
            .map_err(Into::into)
    }
    pub fn query(&self, q: &crate::RoastQuery) -> Result<Vec<Roast>> {
        q.validate()?;
        let mut rows = vec![];
        let mut batches = BTreeSet::new();
        for roast in self.0.list("", Some(&q.machine.to_string()))? {
            if q.since
                .is_some_and(|date| roast.start.is_none_or(|s| s.date_naive() < date))
                || q.until
                    .is_some_and(|date| roast.start.is_none_or(|s| s.date_naive() > date))
                || q.batches
                    .as_ref()
                    .is_some_and(|range| roast.batch.is_none_or(|b| !range.contains(&b)))
            {
                continue;
            }
            if q.batches.is_some()
                && let Some(b) = roast.batch
                && !batches.insert(b)
            {
                return Err(Error::AmbiguousBatch(b).into());
            }
            rows.push(roast);
        }
        if q.batches
            .as_ref()
            .is_some_and(|r| r.clone().count() != batches.len())
        {
            return Err(Error::IncompleteRange.into());
        }
        rows.sort_by_key(|r| (r.batch, r.start));
        Ok(rows)
    }

    /// Import explicit selections, committing each complete record independently.
    /// Retry with the same selection to resume. Finished unchanged rows skip fetch.
    pub async fn sync_with(
        &self,
        rows: &[Roast],
        refresh: bool,
        fetch: impl AsyncFnMut(u64) -> Result<Capture>,
    ) -> Result<SyncReport> {
        self.sync_with_age(rows, refresh, None, fetch).await
    }
    /// Recheck unchanged summaries after the requested number of seconds.
    pub async fn sync_with_age(
        &self,
        rows: &[Roast],
        refresh: bool,
        max_age: Option<u32>,
        mut fetch: impl AsyncFnMut(u64) -> Result<Capture>,
    ) -> Result<SyncReport> {
        let selection = if refresh {
            Some(Sha256::digest(serde_json::to_vec(rows)?).to_vec())
        } else {
            None
        };
        let mut report = SyncReport::default();
        let mut seen = BTreeSet::new();
        for row in rows {
            let id = row.id.parse::<u64>()?;
            if !seen.insert(id) {
                continue;
            }
            let cached = if row.end.is_none() {
                None
            } else {
                self.0
                    .cached("", &row.id, row, selection.as_deref(), max_age)?
            };
            if let Some(count) = cached.filter(|n| *n > 0) {
                report.reused += 1;
                report.samples += count;
            } else {
                let record = fetch(id).await?;
                self.save_checked(row, &record, selection.as_deref())?;
                report.samples += record.samples.len();
            }
            report.roasts += 1;
        }
        if let Some(key) = selection {
            self.0.finish_refresh(&key)?;
        }
        Ok(report)
    }
}

#[cfg(all(test, feature = "sqlite"))]
mod history_tests {
    use super::*;
    fn fixture(id: u64, v: u64) -> Capture {
        let mut log: Value =
            serde_json::from_slice(include_bytes!("../tests/fixtures/log.json")).unwrap();
        log["id"] = id.into();
        Capture::from_raw(
            id,
            serde_json::to_vec(&log).unwrap(),
            serde_json::to_vec(&json!([{"msec":0,"bt":v}])).unwrap(),
        )
        .unwrap()
    }
    #[tokio::test]
    async fn revisions_are_atomic_and_refresh_resumes() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("journal.sqlite");
        let db = Store::open(&path).unwrap();
        let rows = [fixture(1, 1).roast, fixture(2, 1).roast];
        for row in &rows {
            db.save(row, &fixture(row.id.parse().unwrap(), 1)).unwrap();
        }
        let first = db
            .sync_with(&rows, true, async |id| {
                ensure!(id == 1, "interrupted");
                Ok(fixture(id, 2))
            })
            .await;
        assert!(first.is_err());
        assert!(db.status(1).unwrap().unwrap().pending_refresh);
        drop(db);
        let db = Store::open(&path).unwrap();
        let r = db
            .sync_with(&rows, true, async |id| {
                assert_eq!(id, 2);
                Ok(fixture(id, 1))
            })
            .await
            .unwrap();
        assert_eq!(r.reused, 1);
        assert!(!db.status(1).unwrap().unwrap().pending_refresh);
        assert_eq!(db.status(2).unwrap().unwrap().revision, 1);
        assert_eq!(
            db.revision(1, 1).unwrap().unwrap().points,
            fixture(1, 1).points
        );
        assert_eq!(
            db.revision(1, 2).unwrap().unwrap().points,
            fixture(1, 2).points
        );
        assert!(db.revision(1, 3).unwrap().is_none());
        assert_eq!(
            db.sync_with_age(&rows, false, Some(0), async |id| Ok(fixture(id, 3)))
                .await
                .unwrap()
                .reused,
            0
        );
        assert_eq!(db.status(1).unwrap().unwrap().revision, 3);
        assert_eq!(
            db.sync_with_age(&rows, false, Some(3600), async |_| anyhow::bail!(
                "unexpected fetch"
            ))
            .await
            .unwrap()
            .reused,
            2
        );
    }
}
