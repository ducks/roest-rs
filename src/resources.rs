//! Catalogs derived from a caller's selection. No account-wide endpoints are assumed.
use crate::Roast;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// One association, retaining its source log so callers can follow a link explicitly.
#[derive(Debug, Serialize)]
pub struct ResourceUse<'a> {
    pub log_id: &'a str,
    pub batch: Option<u64>,
    pub machine_id: &'a str,
    pub name: Option<&'a str>,
    pub profile_id: Option<&'a str>,
    pub data: &'a Value,
}

/// An observed machine ID and its most recent nonempty label in the selection.
#[derive(Debug, Serialize)]
pub struct Machine<'a> {
    pub id: &'a str,
    pub name: Option<&'a str>,
    pub log_ids: Vec<&'a str>,
}

pub fn machines(rows: &[Roast]) -> Vec<Machine<'_>> {
    let mut machines = BTreeMap::new();
    let mut ordered: Vec<_> = rows.iter().collect();
    ordered.sort_by_key(|r| r.start);
    for r in ordered {
        let id = r.machine_id.as_str();
        let entry = machines.entry(id).or_insert_with(|| Machine {
            id,
            name: None,
            log_ids: vec![],
        });
        if let Some(name) = r.machine_name.as_deref().filter(|v| !v.is_empty()) {
            entry.name = Some(name)
        }
        entry.log_ids.push(&r.id);
    }
    machines.into_values().collect()
}

/// Retain distinct historical snapshots, even if two logs share a profile ID.
pub fn profiles(rows: &[Roast]) -> Vec<ResourceUse<'_>> {
    rows.iter()
        .filter(|r| r.profile_id.is_some() || r.profile_name.is_some() || !r.profile.is_null())
        .map(|r| ResourceUse {
            log_id: &r.id,
            batch: r.batch,
            machine_id: &r.machine_id,
            profile_id: r.profile_id.as_deref(),
            name: r.profile_name.as_deref(),
            data: &r.profile,
        })
        .collect()
}

/// Only embedded inventory references and coffee names. No inferred stock or remote lookups.
pub fn inventory(rows: &[Roast]) -> Vec<ResourceUse<'_>> {
    rows.iter()
        .filter(|r| r.coffee_name.is_some() || !r.coffee.is_null())
        .map(|r| ResourceUse {
            log_id: &r.id,
            batch: r.batch,
            machine_id: &r.machine_id,
            profile_id: None,
            name: r.coffee_name.as_deref(),
            data: &r.coffee,
        })
        .collect()
}

/// Source information recorded at roast time. No inferred stock, score scale,
/// session ID, or relationship between a general comment and a cupping.
#[derive(serde::Deserialize, Serialize)]
pub struct Quality {
    #[serde(rename(deserialize = "id"))]
    pub log_id: u64,
    pub batch_no: Option<u64>,
    pub bean_name: Option<String>,
    #[serde(default)]
    pub inventory_id: Value,
    #[serde(default)]
    pub inventory: Value,
    #[serde(default)]
    pub latest_cupping_score: Value,
    #[serde(default)]
    pub first_comment: Value,
}
impl Quality {
    /// Read a log body and check its identity before exposing associations.
    pub fn from_log(id: u64, body: &[u8]) -> Result<Self, crate::Error> {
        let q: Self = serde_json::from_slice(body).map_err(|e| crate::Error::Decode {
            line: e.line(),
            column: e.column(),
        })?;
        if q.log_id != id {
            return Err(crate::Error::Mismatch);
        }
        Ok(q)
    }
    pub fn numeric_score(&self) -> Option<f64> {
        self.latest_cupping_score.as_f64()
    }
}
impl crate::Capture {
    pub fn quality(&self) -> Result<Quality, crate::Error> {
        Quality::from_log(
            self.roast.id.parse().map_err(|_| crate::Error::Mismatch)?,
            &self.log,
        )
    }
}

/// A caller-confirmed collection path on the configured ROEST API origin.
/// No default routes are assumed. Only the requested page is fetched.
pub struct CollectionPath(String);
impl CollectionPath {
    pub fn new(path: &str) -> Result<Self, crate::Error> {
        let inner = path
            .strip_prefix('/')
            .and_then(|p| p.strip_suffix('/'))
            .ok_or(crate::Error::InvalidLink)?;
        if !inner.split('/').all(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        }) {
            return Err(crate::Error::InvalidLink);
        }
        Ok(Self(path.to_owned()))
    }
    pub(crate) fn path(&self) -> &str {
        &self.0
    }
}

/// Read either an array or a results envelope. Individual record fields
/// remain opaque until the provider's inventory and session schemas are known.
#[derive(serde::Deserialize, Serialize)]
#[serde(untagged)]
pub enum Collection {
    Rows(Vec<serde_json::Map<String, Value>>),
    Page {
        results: Vec<serde_json::Map<String, Value>>,
        next: Option<String>,
    },
}
impl Collection {
    pub fn rows(&self) -> &[serde_json::Map<String, Value>] {
        match self {
            Self::Rows(rows) | Self::Page { results: rows, .. } => rows,
        }
    }
    pub fn has_next(&self) -> bool {
        matches!(self, Self::Page { next: Some(_), .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_quality_and_unknown_records() {
        let q = Quality::from_log(2, include_bytes!("../tests/fixtures/log.json")).unwrap();
        assert!(q.numeric_score().is_none());
        let raw=br#"{"id":2,"inventory_id":7,"latest_cupping_score":0,"inventory":{"custom":"lot"},"first_comment":"test"}"#;
        let q = Quality::from_log(2, raw).unwrap();
        assert_eq!(q.numeric_score(), Some(0.));
        assert_eq!(q.inventory_id, 7);
        assert_eq!(q.inventory["custom"], "lot");
        assert!(Quality::from_log(3, raw).is_err());
        for p in [
            "//other/",
            "/../",
            "/a/%2e/",
            "/a/?x=1",
            "https://example.org/",
            "/a//b/",
            "/",
        ] {
            assert!(CollectionPath::new(p).is_err());
        }
        let c: Collection = serde_json::from_str(r#"[{"custom":42}]"#).unwrap();
        assert_eq!(c.rows()[0]["custom"], 42);
        assert!(!c.has_next());
    }
}
