//! Source-independent ingestion. Discovery never implicitly selects a record.
use crate::{Record, Roast};
use std::{collections::BTreeSet, future::Future};

/// Borrow a normalized view without losing original source documents.
pub trait ImportedRecord {
    fn record(&self) -> Record<'_>;
    fn originals(&self) -> impl Iterator<Item = (&str, &[u8])>;
}

/// Adapter-specific queries keep pagination and machine filters local.
pub trait Source {
    type Query;
    type Item: ImportedRecord;
    type Error;
    fn namespace(&self) -> &str;
    fn discover(&self, query: &Self::Query)
    -> impl Future<Output = Result<Discovery, Self::Error>>;
    fn import(&self, id: &str) -> impl Future<Output = Result<Self::Item, Self::Error>>;
}
pub struct Discovery {
    pub roasts: Vec<Roast>,
    pub truncated: bool,
    pub original_pages: Vec<Vec<u8>>,
}

/// Implementations should commit one record at a time and report unchanged data.
pub trait Destination {
    type Error;
    fn save(&mut self, source: &str, item: &impl ImportedRecord) -> Result<Change, Self::Error>;
}
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Inserted,
    Updated,
    Unchanged,
}
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Report {
    pub inserted: usize,
    pub updated: usize,
    pub unchanged: usize,
}
#[derive(Debug)]
pub enum SyncError<S, D> {
    Source(S),
    Destination(D),
    InvalidSelection,
    Mismatch,
}
impl<S: std::fmt::Display, D: std::fmt::Display> std::fmt::Display for SyncError<S, D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Source(e) => write!(f, "import failed ({e})"),
            Self::Destination(e) => write!(f, "save failed ({e})"),
            Self::InvalidSelection => f.write_str("invalid source or empty selection"),
            Self::Mismatch => f.write_str("source returned a different record"),
        }
    }
}
impl<S: std::fmt::Display + std::fmt::Debug, D: std::fmt::Display + std::fmt::Debug>
    std::error::Error for SyncError<S, D>
{
}

/// Import only explicitly selected summaries. Duplicate IDs are fetched once.
/// A subsequent failure leaves completed writes available for idempotent retries.
pub async fn sync<S: Source, D: Destination>(
    source: &S,
    selected: &[Roast],
    dest: &mut D,
) -> Result<Report, SyncError<S::Error, D::Error>> {
    if selected.is_empty()
        || source.namespace().trim().is_empty()
        || selected.iter().any(|r| r.id.trim().is_empty())
    {
        return Err(SyncError::InvalidSelection);
    }
    let mut seen = BTreeSet::new();
    let mut report = Report::default();
    for summary in selected {
        if !seen.insert(&summary.id) {
            continue;
        }
        let item = source
            .import(&summary.id)
            .await
            .map_err(SyncError::Source)?;
        let r = item.record().roast;
        if r.id != summary.id
            || r.machine_id != summary.machine_id
            || r.batch != summary.batch
            || r.start != summary.start
        {
            return Err(SyncError::Mismatch);
        }
        match dest
            .save(source.namespace(), &item)
            .map_err(SyncError::Destination)?
        {
            Change::Inserted => report.inserted += 1,
            Change::Updated => report.updated += 1,
            Change::Unchanged => report.unchanged += 1,
        }
    }
    Ok(report)
}
