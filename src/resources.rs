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
