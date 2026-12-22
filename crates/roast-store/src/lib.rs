//! SQLite persistence independent of device APIs. Existing numeric keys are
//! reserved for the legacy adapter. New sources use a nonempty namespace.
use anyhow::{Result, ensure};
use roast_core::{Record, Roast, Sample};
use rusqlite::{Connection, OptionalExtension, params};
use std::{fs, os::unix::fs::OpenOptionsExt, path::Path};

pub struct Store(Connection);
#[derive(Debug, serde::Serialize)]
pub struct SyncStatus {
    pub id: String,
    pub samples: usize,
    pub checked_at: Option<i64>,
    pub revision: u64,
    pub pending_refresh: bool,
}
pub use roast_core::source::Change;
use roast_core::source::{Destination, ImportedRecord};
use std::collections::BTreeMap;
pub struct Entry {
    pub roast: Roast,
    pub samples: Vec<Sample>,
    pub metadata: Vec<u8>,
    pub telemetry: Vec<u8>,
}
impl Entry {
    pub fn record(&self) -> Record<'_> {
        Record::new(&self.roast, &self.samples)
    }
}

fn key(source: &str, id: &str) -> Result<String> {
    ensure!(
        !source.contains([':', '\0']) && !id.trim().is_empty() && !id.contains('\0'),
        "invalid source or ID"
    );
    if source.is_empty() {
        ensure!(
            id.bytes().all(|b| b.is_ascii_digit()),
            "legacy IDs must be numeric"
        );
        return Ok(id.into());
    }
    Ok(format!("{source}:{id}"))
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if path != Path::new(":memory:") {
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(path)?;
        }
        let mut db = Connection::open(path)?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS roast_schema(version INTEGER NOT NULL);")?;
        let version = tx
            .query_row("SELECT version FROM roast_schema", [], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?
            .unwrap_or(0);
        ensure!((0..=1).contains(&version), "unsupported journal version");
        if version == 0 {
            tx.execute_batch(include_str!("001.sql"))?;
        }
        tx.commit()?;
        Ok(Self(db))
    }
    pub fn read_only(path: &Path) -> Result<Self> {
        Ok(Self(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?))
    }
    pub fn save(
        &self,
        source: &str,
        record: Record<'_>,
        metadata: &[u8],
        telemetry: &[u8],
    ) -> Result<Change> {
        self.save_checked(source, record.roast, record, metadata, telemetry, None)
    }
    pub fn save_checked(
        &self,
        source: &str,
        summary: &Roast,
        record: Record<'_>,
        metadata: &[u8],
        telemetry: &[u8],
        selection: Option<&[u8]>,
    ) -> Result<Change> {
        ensure!(summary.id == record.roast.id, "summary ID mismatch");
        let id = key(source, &summary.id)?;
        let normalized = serde_json::to_string(record.roast)?;
        let samples = serde_json::to_string(record.samples)?;
        let tx = self.0.unchecked_transaction()?;
        // Acquire the writer lock before comparing with the current snapshot.
        let inserted=tx.execute("INSERT INTO roasts(id,summary,log,points,normalized,samples) VALUES(?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING",params![id,serde_json::to_vec(summary)?,metadata,telemetry,normalized,samples])?;
        let change = if inserted == 1 {
            Change::Inserted
        } else {
            let changed=tx.execute("UPDATE roasts SET log=?1,points=?2,normalized=?3,samples=?4 WHERE id=?5 AND (log!=?1 OR points!=?2 OR normalized!=?3 OR samples!=?4)",params![metadata,telemetry,normalized,samples,id])?;
            tx.execute(
                "UPDATE roasts SET summary=? WHERE id=?",
                params![serde_json::to_vec(summary)?, id],
            )?;
            if changed == 1 {
                Change::Updated
            } else {
                Change::Unchanged
            }
        };
        tx.execute(
            "INSERT OR REPLACE INTO roast_checks VALUES(?,unixepoch())",
            [&id],
        )?;
        if let Some(key) = selection {
            tx.execute(
                "INSERT OR REPLACE INTO refresh_progress VALUES(?,?)",
                params![key, id],
            )?;
        }
        tx.commit()?;
        Ok(change)
    }
    pub fn cached(
        &self,
        source: &str,
        id: &str,
        summary: &Roast,
        selection: Option<&[u8]>,
        max_age: Option<u32>,
    ) -> Result<Option<usize>> {
        Ok(self.0.query_row("SELECT json_array_length(samples) FROM roasts WHERE id=?1 AND summary=?2
          AND (?3 IS NULL OR EXISTS(SELECT 1 FROM refresh_progress WHERE selection=?3 AND id=?1))
          AND (?4 IS NULL OR EXISTS(SELECT 1 FROM roast_checks WHERE id=?1 AND unixepoch()-checked_at BETWEEN 0 AND ?4-1))",
          params![key(source,id)?,serde_json::to_vec(summary)?,selection,max_age],|r|r.get(0)).optional()?)
    }
    pub fn finish_refresh(&self, selection: &[u8]) -> Result<()> {
        self.0.execute(
            "DELETE FROM refresh_progress WHERE selection=?",
            [selection],
        )?;
        Ok(())
    }
    pub fn status(&self, source: &str, id: &str) -> Result<Option<SyncStatus>> {
        Ok(self
            .0
            .query_row(
                "SELECT json_array_length(r.samples),c.checked_at,
            1+(SELECT count(*) FROM roast_history WHERE id=r.id),
            EXISTS(SELECT 1 FROM refresh_progress WHERE id=r.id)
            FROM roasts r LEFT JOIN roast_checks c ON c.id=r.id WHERE r.id=?",
                [key(source, id)?],
                |r| {
                    Ok(SyncStatus {
                        id: id.into(),
                        samples: r.get(0)?,
                        checked_at: r.get(1)?,
                        revision: r.get(2)?,
                        pending_refresh: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }
    /// Read originals even for older history entries that predate normalized archives.
    pub fn originals(
        &self,
        source: &str,
        id: &str,
        revision: Option<u64>,
    ) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
        let k = key(source, id)?;
        let read = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
        Ok(if let Some(n) = revision {
            self.0.query_row("SELECT log,points FROM roast_history WHERE id=?1 AND revision=?2
            UNION ALL SELECT log,points FROM roasts WHERE id=?1 AND ?2=1+(SELECT count(*) FROM roast_history WHERE id=?1)",params![k,n],read).optional()?
        } else {
            self.0
                .query_row("SELECT log,points FROM roasts WHERE id=?", [k], read)
                .optional()?
        })
    }
    pub fn get(&self, source: &str, id: &str, revision: Option<u64>) -> Result<Option<Entry>> {
        let k = key(source, id)?;
        let read = |r: &rusqlite::Row<'_>| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get(2)?,
                r.get(3)?,
            ))
        };
        let row = if let Some(n) = revision {
            self.0.query_row("SELECT a.normalized,a.samples,h.log,h.points FROM roast_snapshots a JOIN roast_history h USING(id,revision) WHERE a.id=?1 AND a.revision=?2
            UNION ALL SELECT normalized,samples,log,points FROM roasts WHERE id=?1 AND ?2=1+(SELECT count(*) FROM roast_history WHERE id=?1)",params![k,n],read).optional()?
        } else {
            self.0
                .query_row(
                    "SELECT normalized,samples,log,points FROM roasts WHERE id=?",
                    [k],
                    read,
                )
                .optional()?
        };
        row.map(|(r, s, metadata, telemetry)| {
            Ok(Entry {
                roast: serde_json::from_str(&r)?,
                samples: serde_json::from_str(&s)?,
                metadata,
                telemetry,
            })
        })
        .transpose()
    }
    pub fn list(&self, source: &str, machine: Option<&str>) -> Result<Vec<Roast>> {
        ensure!(!source.contains([':', '\0']), "invalid source");
        let mut stmt = self.0.prepare(
            "SELECT normalized FROM roasts
        WHERE ((?1='' AND instr(id,':')=0) OR substr(id,1,length(?1)+1)=?1||':')
        AND (?2 IS NULL OR json_extract(normalized,'$.machine_id')=?2) ORDER BY id",
        )?;
        let mut cursor = stmt.query(params![source, machine])?;
        let mut out = Vec::new();
        while let Some(row) = cursor.next()? {
            out.push(serde_json::from_str(&row.get::<_, String>(0)?)?);
        }
        Ok(out)
    }
}

/// Preserve every document name and exact payload. A sorted length index
/// makes adapter iteration order irrelevant to revision comparison.
impl Destination for Store {
    type Error = anyhow::Error;
    fn save(&mut self, source: &str, item: &impl ImportedRecord) -> Result<Change> {
        ensure!(!source.trim().is_empty(), "a journal source is required");
        let mut docs = BTreeMap::new();
        for (name, bytes) in item.originals() {
            ensure!(
                !name.is_empty() && docs.insert(name, bytes).is_none(),
                "invalid or repeated document name"
            );
        }
        let mut lengths = BTreeMap::new();
        let mut data = Vec::new();
        for (name, bytes) in docs {
            lengths.insert(name, bytes.len());
            data.extend_from_slice(bytes);
        }
        Store::save(
            self,
            source,
            item.record(),
            &serde_json::to_vec(&lengths)?,
            &data,
        )
    }
}
impl Entry {
    /// Recover named originals from a source::sync import into the neutral journal.
    pub fn documents(&self) -> Result<BTreeMap<String, &[u8]>> {
        let lengths: BTreeMap<String, usize> = serde_json::from_slice(&self.metadata)?;
        let mut rest = self.telemetry.as_slice();
        let mut files = BTreeMap::new();
        for (name, len) in lengths {
            let (file, tail) = rest
                .split_at_checked(len)
                .ok_or_else(|| anyhow::anyhow!("truncated journal entry"))?;
            files.insert(name, file);
            rest = tail;
        }
        ensure!(rest.is_empty(), "trailing journal data");
        Ok(files)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn namespace_history_and_idempotence() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("test.db");
        let db = Store::open(&path).unwrap();
        let mut r = Roast {
            id: "1".into(),
            ..Default::default()
        };
        for source in ["manual", "artisan", ""] {
            assert_eq!(
                db.save(source, Record::new(&r, &[]), b"a", &[]).unwrap(),
                Change::Inserted
            );
            assert_eq!(
                db.save(source, Record::new(&r, &[]), b"a", &[]).unwrap(),
                Change::Unchanged
            );
        }
        r.green_weight = Some(42.);
        assert_eq!(
            db.save("manual", Record::new(&r, &[]), b"a", &[]).unwrap(),
            Change::Updated
        );
        drop(db);
        let db = Store::open(&path).unwrap();
        assert_eq!(db.list("", None).unwrap().len(), 1);
        assert_eq!(
            db.get("manual", "1", Some(1))
                .unwrap()
                .unwrap()
                .roast
                .green_weight,
            None
        );
        assert_eq!(
            db.get("manual", "1", None)
                .unwrap()
                .unwrap()
                .roast
                .green_weight,
            Some(42.)
        );
        assert_eq!(db.status("artisan", "1").unwrap().unwrap().revision, 1);
        assert!(
            Store::read_only(&path)
                .unwrap()
                .save("manual", Record::new(&r, &[]), b"a", &[])
                .is_err()
        );
    }
}
