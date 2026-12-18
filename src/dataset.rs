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
        db.execute_batch("CREATE TABLE IF NOT EXISTS roasts(id TEXT PRIMARY KEY, summary BLOB NOT NULL, log BLOB NOT NULL, points BLOB NOT NULL, normalized TEXT NOT NULL, samples TEXT NOT NULL);")?;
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
        self.0.execute(
            "INSERT OR REPLACE INTO roasts VALUES(?,?,?,?,?,?)",
            params![
                c.roast.id,
                serde_json::to_vec(summary)?,
                c.log,
                c.points,
                serde_json::to_string(&c.roast)?,
                serde_json::to_string(&c.samples)?
            ],
        )?;
        Ok(())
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
