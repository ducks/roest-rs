//! Offline replay, idempotent cache and portable directory output.
use crate::{
    Error,
    adapter::{Log, Point, samples},
    api::{Api, Response},
    model::{Roast, Sample},
};
use anyhow::{Result, ensure};
#[cfg(feature = "sqlite")]
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::os::unix::fs::DirBuilderExt;
#[cfg(feature = "sqlite")]
use std::os::unix::fs::OpenOptionsExt;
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
pub struct Store(Connection);
#[cfg(feature = "sqlite")]
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if path != Path::new(":memory:") {
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(path)?;
        }
        let db = Connection::open(path)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS roasts(id TEXT PRIMARY KEY, summary BLOB NOT NULL, log BLOB NOT NULL, points BLOB NOT NULL, normalized TEXT NOT NULL, samples TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS roast_history(
            id TEXT NOT NULL, revision INTEGER NOT NULL, log BLOB NOT NULL, points BLOB NOT NULL,
            archived_at INTEGER NOT NULL, PRIMARY KEY(id,revision));
        CREATE TABLE IF NOT EXISTS roast_checks(id TEXT PRIMARY KEY, checked_at INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS refresh_progress(selection BLOB NOT NULL, id TEXT NOT NULL, PRIMARY KEY(selection,id));
        CREATE TRIGGER IF NOT EXISTS archive_roast BEFORE UPDATE ON roasts
          WHEN OLD.log != NEW.log OR OLD.points != NEW.points
          BEGIN
            INSERT INTO roast_history SELECT OLD.id, COALESCE(MAX(revision),0)+1, OLD.log, OLD.points, unixepoch()
              FROM roast_history WHERE id=OLD.id;
            DELETE FROM refresh_progress WHERE id=OLD.id;
          END;")?;
        Ok(Self(db))
    }
    pub fn load(&self, id: u64, summary: &Roast) -> Result<Option<Capture>> {
        let row = self
            .0
            .query_row(
                "SELECT log,points FROM roasts WHERE id=? AND summary=?",
                params![id.to_string(), serde_json::to_vec(summary)?],
                |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?)),
            )
            .optional()?;
        row.map(|(l, p)| Capture::from_raw(id, l, p))
            .transpose()
            .map_err(Into::into)
    }
    pub fn save(&self, summary: &Roast, c: &Capture) -> Result<()> {
        self.save_checked(summary, c, None)
    }
    fn save_checked(&self, summary: &Roast, c: &Capture, selection: Option<&[u8]>) -> Result<()> {
        c.check_summary(summary)?;
        let tx = self.0.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO roasts(id,summary,log,points,normalized,samples) VALUES(?,?,?,?,?,?)
            ON CONFLICT(id) DO UPDATE SET summary=excluded.summary,log=excluded.log,points=excluded.points,
                normalized=excluded.normalized,samples=excluded.samples",
            params![
                c.roast.id,
                serde_json::to_vec(summary)?,
                c.log,
                c.points,
                serde_json::to_string(&c.roast)?,
                serde_json::to_string(&c.samples)?
            ],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO roast_checks VALUES(?,unixepoch())",
            [&c.roast.id],
        )?;
        if let Some(key) = selection {
            tx.execute(
                "INSERT OR REPLACE INTO refresh_progress VALUES(?,?)",
                params![key, c.roast.id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    /// Cache state for a single selected roast. Opening a legacy database in
    /// writable mode first initializes the history tables without a backfill.
    pub fn status(&self, id: u64) -> Result<Option<SyncStatus>> {
        Ok(self
            .0
            .query_row(
                "SELECT r.id,json_array_length(r.samples),c.checked_at,
            1+(SELECT count(*) FROM roast_history WHERE id=r.id),
            EXISTS(SELECT 1 FROM refresh_progress WHERE id=r.id)
            FROM roasts r LEFT JOIN roast_checks c ON c.id=r.id WHERE r.id=?",
                [id.to_string()],
                |r| {
                    Ok(SyncStatus {
                        id: r.get(0)?,
                        samples: r.get(1)?,
                        checked_at: r.get(2)?,
                        revision: r.get(3)?,
                        pending_refresh: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }
    /// One-based revision, including the current capture.
    pub fn revision(&self, id: u64, revision: u64) -> Result<Option<Capture>> {
        let result=self.0.query_row("SELECT log,points FROM roast_history WHERE id=?1 AND revision=?2
          UNION ALL SELECT log,points FROM roasts WHERE id=?1 AND ?2=1+(SELECT count(*) FROM roast_history WHERE id=?1)",
          params![id.to_string(),revision],|r|Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,Vec<u8>>(1)?))).optional()?;
        Ok(result
            .map(|(log, points)| Capture::from_raw(id, log, points))
            .transpose()?)
    }
}
#[cfg(feature = "sqlite")]
#[derive(Debug, serde::Serialize)]
pub struct SyncStatus {
    pub id: String,
    pub samples: usize,
    pub checked_at: Option<i64>,
    pub revision: u64,
    pub pending_refresh: bool,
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
        Ok(Self(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?))
    }
    /// Rebuild one record from the two original response bodies.
    pub fn capture(&self, id: u64) -> Result<Option<Capture>> {
        let row = self
            .0
            .query_row(
                "SELECT log,points FROM roasts WHERE id=?",
                [id.to_string()],
                |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?)),
            )
            .optional()?;
        row.map(|(l, p)| Capture::from_raw(id, l, p))
            .transpose()
            .map_err(Into::into)
    }
    /// Select normalized metadata only. Remote page limits do not truncate the cache.
    pub fn query(&self, q: &crate::RoastQuery) -> Result<Vec<Roast>> {
        q.validate()?;
        let mut stmt = self.0.prepare(
            "SELECT normalized FROM roasts
          WHERE json_extract(normalized,'$.machine_id')=?1
            AND (?2 IS NULL OR substr(json_extract(normalized,'$.start'),1,10)>=?2)
            AND (?3 IS NULL OR substr(json_extract(normalized,'$.start'),1,10)<=?3)
            AND (?4 IS NULL OR json_extract(normalized,'$.batch') BETWEEN ?4 AND ?5)",
        )?;
        let mut rows = vec![];
        let mut batches = BTreeSet::new();
        let mut result = stmt.query(params![
            q.machine.to_string(),
            q.since.map(|x| x.to_string()),
            q.until.map(|x| x.to_string()),
            q.batches.as_ref().map(|r| *r.start()),
            q.batches.as_ref().map(|r| *r.end())
        ])?;
        while let Some(row) = result.next()? {
            let roast: Roast = serde_json::from_str(&row.get::<_, String>(0)?)?;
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
                    .query_row(
                        "SELECT json_array_length(samples) FROM roasts WHERE id=?1 AND summary=?2
                          AND (?3 IS NULL OR EXISTS(SELECT 1 FROM refresh_progress WHERE selection=?3 AND id=?1))
                          AND (?4 IS NULL OR EXISTS(SELECT 1 FROM roast_checks WHERE id=?1 AND unixepoch()-checked_at BETWEEN 0 AND ?4-1))",
                        params![row.id, serde_json::to_vec(row)?,selection,max_age],
                        |r| r.get::<_, usize>(0),
                    )
                    .optional()?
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
            self.0
                .execute("DELETE FROM refresh_progress WHERE selection=?", [key])?;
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
