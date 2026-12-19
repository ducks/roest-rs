use crate::{Api, Error, Response, Roast, adapter::Page};
use chrono::NaiveDate;
use serde_json::Value;
use std::{collections::BTreeSet, fs, ops::RangeInclusive, path::Path};

/// Discovery only. Neither details nor telemetry are downloaded by listing.
#[derive(Clone, Debug)]
pub struct RoastQuery {
    pub(crate) machine: u64,
    pub(crate) since: Option<NaiveDate>,
    pub(crate) until: Option<NaiveDate>,
    pub(crate) batches: Option<RangeInclusive<u64>>,
    pub(crate) max_pages: u32,
}
/// Filtered summaries and original unfiltered live response bodies.
pub struct Selection {
    pub roasts: Vec<Roast>,
    /// Live listing responses may contain unrelated metadata. Empty on replay.
    pub raw_pages: Vec<Vec<u8>>,
    /// True if discovery stopped at the page limit before exhausting results.
    pub truncated: bool,
}
/// A single page of matches in server order. Raw bytes contain all page rows.
pub struct SelectedPage {
    pub number: u32,
    pub roasts: Vec<Roast>,
    pub raw: Option<Vec<u8>>,
}
impl RoastQuery {
    /// Start with one page for the specified machine.
    pub fn new(machine: u64) -> Self {
        Self {
            machine,
            since: None,
            until: None,
            batches: None,
            max_pages: 1,
        }
    }
    /// Include roasts starting on or after this UTC date.
    pub fn since(mut self, date: NaiveDate) -> Self {
        self.since = Some(date);
        self
    }
    /// Include roasts starting on or before this UTC date.
    pub fn until(mut self, date: NaiveDate) -> Self {
        self.until = Some(date);
        self
    }
    /// Require a complete inclusive range of at most 10,000 batches.
    pub fn batches(mut self, range: RangeInclusive<u64>) -> Self {
        self.batches = Some(range);
        self
    }
    /// Limit the number of discovery pages, including the first.
    pub fn max_pages(mut self, n: u32) -> Self {
        self.max_pages = n;
        self
    }
    /// List matching summaries using the authenticated client.
    pub async fn list(&self, api: &Api) -> Result<Selection, Error> {
        self.run(Some(api), None).await
    }
    /// Read an existing raw export or saved listing pages without network access.
    pub async fn replay(&self, dir: impl AsRef<Path>) -> Result<Selection, Error> {
        self.run(None, Some(dir.as_ref())).await
    }
    pub(crate) fn validate(&self) -> Result<(), Error> {
        let batches = self.batches.as_ref();
        if self.max_pages == 0 {
            return Err(Error::InvalidSelection("max-pages must be positive"));
        }
        if self.since.zip(self.until).is_some_and(|(a, b)| a > b) {
            return Err(Error::InvalidSelection("reversed date range"));
        }
        if batches.is_some_and(|r| r.is_empty() || r.end() - r.start() >= 10000) {
            return Err(Error::InvalidSelection("invalid batch interval"));
        }
        Ok(())
    }
    async fn run(&self, api: Option<&Api>, dir: Option<&Path>) -> Result<Selection, Error> {
        let mut pages = Vec::new();
        let mut rows = Vec::new();
        let truncated = self
            .visit(api, dir, async |page: SelectedPage| {
                if let Some(raw) = page.raw {
                    pages.push(raw);
                }
                rows.extend(page.roasts);
                Ok(())
            })
            .await?;
        rows.sort_by_key(|r| (r.batch, r.start));
        Ok(Selection {
            roasts: rows,
            raw_pages: pages,
            truncated,
        })
    }
    /// Await the consumer before requesting each next page. Returns true if
    /// truncated at the page limit. A later page can still invalidate a batch
    /// selection, so defer irreversible work until this method succeeds.
    pub async fn visit_pages(
        &self,
        api: &Api,
        consume: impl AsyncFnMut(SelectedPage) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        self.visit(Some(api), None, consume).await
    }
    async fn visit(
        &self,
        api: Option<&Api>,
        dir: Option<&Path>,
        mut consume: impl AsyncFnMut(SelectedPage) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        self.validate()?;
        let batches = self.batches.as_ref();

        let mut truncated = false;
        let mut next = None::<String>;
        let mut ids = BTreeSet::new();
        let mut found = BTreeSet::new();

        let mut visited = BTreeSet::new();
        for page in 1..=self.max_pages {
            let mut raw = None;
            let mut rows = Vec::new();
            let list = if let Some(api) = api {
                let response = api.logs(self.machine, next.as_deref()).await?;
                raw = Some(response.raw);
                response.value
            } else {
                offline_page(
                    dir.ok_or(Error::InvalidSelection("missing replay path"))?,
                    page,
                )?
            };
            if list.current_page_no != u64::from(page) {
                return Err(Error::Pagination);
            }
            for log in list.results {
                let id = log.id;
                let row = log.normalize();
                if row.machine_id != self.machine.to_string() {
                    return Err(Error::Mismatch);
                }
                if !ids.insert(id)
                    || self
                        .until
                        .is_some_and(|d| row.start.is_none_or(|s| s.date_naive() > d))
                    || self
                        .since
                        .is_some_and(|d| row.start.is_none_or(|s| s.date_naive() < d))
                {
                    continue;
                }
                if let Some(r) = batches {
                    let Some(b) = row.batch.filter(|b| r.contains(b)) else {
                        continue;
                    };
                    if !found.insert(b) {
                        return Err(Error::AmbiguousBatch(b));
                    }
                }
                rows.push(row);
            }
            consume(SelectedPage {
                number: page,
                roasts: rows,
                raw,
            })
            .await?;
            next = list.next;
            if next.is_none() || batches.is_some_and(|r| r.clone().count() == found.len()) {
                break;
            }
            if !visited.insert(next.clone()) {
                return Err(Error::Pagination);
            }
            truncated = page == self.max_pages;
        }
        if batches.is_some_and(|r| found.len() != r.clone().count()) {
            return Err(Error::IncompleteRange);
        }
        Ok(truncated)
    }
}
// Portable exports omit the discovery page, which can include unrelated roasts.
fn offline_page(dir: &std::path::Path, page: u32) -> Result<Page, Error> {
    let path = dir.join(format!("page-{page}.json"));
    if page != 1 || path.try_exists()? {
        return Ok(Response::parse(fs::read(path)?)?.value);
    }
    let mut results = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json")
            && path
                .file_stem()
                .and_then(|s| s.to_str()?.parse::<u64>().ok())
                .is_some()
        {
            results.push(Response::parse(fs::read(path)?)?.value);
        }
    }
    if results.is_empty() {
        return Err(Error::InvalidSelection("no log files in raw directory"));
    }
    Ok(Page {
        count: results.len() as u64,
        next: None,
        previous: None,
        current_page_no: 1,
        final_page_no: 1,
        page_list: Value::Null,
        results,
    })
}
