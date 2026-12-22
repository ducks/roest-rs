//! Repeatability of explicit selections in comparable source units.
use anyhow::{Context, Result, ensure};
use roast_analysis::{Statistics, statistics};
use roast_core::Record;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Start,
    FirstCrack,
    Drop,
}
#[derive(Debug, Serialize)]
pub struct Band {
    pub relative_ms: i64,
    pub mean: f64,
    pub population_sd: f64,
    pub min: f64,
    pub max: f64,
}
#[derive(Debug, Serialize)]
pub struct Group {
    pub machine: String,
    pub profile: String,
    pub anchor: Anchor,
    pub ids: Vec<String>,
    pub snapshot_changed: bool,
    pub phases: Statistics,
    pub rms_sd: Option<f64>,
    pub rms_by_id: BTreeMap<String, f64>,
    pub curve: Vec<Band>,
}
/// Align only recorded readings that every member of the group has in common.
pub fn compare(records: &[Record<'_>], anchor: Anchor) -> Result<Vec<Group>> {
    ensure!(records.len() >= 2, "select at least two records");
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut seen = BTreeSet::new();
    for r in records {
        let row = r.roast;
        ensure!(
            !row.machine_id.trim().is_empty()
                && !row.id.trim().is_empty()
                && seen.insert((&row.machine_id, &row.id)),
            "missing or duplicate identity"
        );
        let profile = row
            .profile_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
            .context("missing profile ID")?;
        groups
            .entry((row.machine_id.as_str(), profile))
            .or_default()
            .push(*r);
    }
    groups
        .into_iter()
        .map(|((machine, profile), records)| {
            let mut values = BTreeMap::<i64, Vec<f64>>::new();
            for r in &records {
                let a = roast_analysis::analyze(*r, 30000)?;
                let shift = match anchor {
                    Anchor::Start => 0,
                    Anchor::FirstCrack => a.first_crack.context("missing first crack")?.elapsed_ms,
                    Anchor::Drop => a.drop.context("missing drop")?.elapsed_ms,
                };
                for p in a.curve {
                    if let Some(v) = p.bean.filter(|x| x.is_finite()) {
                        values
                            .entry(p.elapsed_ms.checked_sub(shift).context("offset overflow")?)
                            .or_default()
                            .push(v);
                    }
                }
            }
            let n = records.len();
            let mut curve = vec![];
            let mut errors = vec![0.; n];
            let mut variance = 0.;
            for (relative_ms, vs) in values {
                if vs.len() != n || n < 2 {
                    continue;
                }
                let mean = vs.iter().sum::<f64>() / n as f64;
                let mut sum = 0.;
                for (error, v) in errors.iter_mut().zip(&vs) {
                    let sq = (v - mean).powi(2);
                    *error += sq;
                    sum += sq;
                }
                variance += sum / n as f64;
                ensure!(variance.is_finite(), "nonfinite variance");
                curve.push(Band {
                    relative_ms,
                    mean,
                    population_sd: (sum / n as f64).sqrt(),
                    min: vs.iter().copied().fold(f64::INFINITY, f64::min),
                    max: vs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                });
            }
            let ids: Vec<_> = records.iter().map(|r| r.roast.id.clone()).collect();
            let rms = |v: f64| (v / curve.len() as f64).sqrt();
            let rms_by_id = if curve.is_empty() {
                BTreeMap::new()
            } else {
                ids.iter()
                    .cloned()
                    .zip(errors.into_iter().map(rms))
                    .collect()
            };
            let phases = statistics(&records.iter().map(|r| r.roast.clone()).collect::<Vec<_>>());
            Ok(Group {
                machine: machine.into(),
                profile: profile.into(),
                anchor,
                ids,
                snapshot_changed: records
                    .iter()
                    .any(|r| r.roast.profile != records[0].roast.profile),
                phases,
                rms_sd: (!curve.is_empty()).then(|| rms(variance)),
                rms_by_id,
                curve,
            })
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_common_support() {
        let roast = |id: &str, profile: &str| roast_core::Roast {
            id: id.into(),
            machine_id: "a".into(),
            profile_id: Some(profile.into()),
            ..Default::default()
        };
        let (a, b, c) = (roast("a", "1"), roast("b", "1"), roast("c", "2"));
        let s = |(t, v)| roast_core::Sample {
            elapsed_ms: Some(t),
            bean_temperature: Some(v),
            ..Default::default()
        };
        let x = [(0, 9.), (0, 2.), (1, 5.)].map(s);
        let y = [(0, 6.), (2, 1.)].map(s);
        let rows = [
            Record::new(&a, &x),
            Record::new(&b, &y),
            Record::new(&c, &x),
        ];
        let g = compare(&rows, Anchor::Start).unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].rms_sd, Some(2.));
        assert_eq!(g[0].curve.len(), 1);
        assert_eq!(g[0].curve[0].mean, 4.);
        assert!(g[1].rms_sd.is_none());
        assert!(compare(&rows, Anchor::Drop).is_err());
        assert!(compare(&[rows[0], rows[0]], Anchor::Start).is_err());
    }
}
