//! Diagnose timing and sensor anomalies without editing the source.
use anyhow::{Result, ensure};
use roast_core::Record;
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub gap_ms: u64,
    pub spike: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    MissingTime,
    DuplicateTime,
    Backward,
    Gap,
    MissingValue,
    OutsideLimits,
    Spike,
}
#[derive(Debug, Serialize)]
pub struct Finding {
    pub id: String,
    pub channel: String,
    pub row: usize,
    pub elapsed_ms: Option<i64>,
    pub value: Option<f64>,
    pub issue: Issue,
    pub gap_ms: Option<u64>,
}

/// A spike must reverse direction within three consecutive timed readings.
pub fn inspect(r: Record<'_>, channel: &str, limits: Limits) -> Result<Vec<Finding>> {
    let Limits {
        gap_ms,
        spike,
        min,
        max,
    } = limits;
    ensure!(
        gap_ms > 0
            && spike.is_none_or(|v| v.is_finite() && v > 0.)
            && [min, max].into_iter().flatten().all(f64::is_finite)
            && min.zip(max).is_none_or(|(l, h)| l <= h),
        "invalid thresholds"
    );
    ensure!(
        !channel.trim().is_empty() && !r.samples.is_empty(),
        "select a channel and nonempty record"
    );
    let mut seen = BTreeSet::new();
    let mut flags = vec![];
    let mut prev = None;
    for (row, s) in r.samples.iter().enumerate() {
        let value = s.numeric(channel);
        let mut flag = |issue, gap_ms| {
            flags.push(Finding {
                id: r.roast.id.clone(),
                channel: channel.into(),
                row,
                elapsed_ms: s.elapsed_ms,
                value,
                issue,
                gap_ms,
            })
        };
        if let Some(t) = s.elapsed_ms {
            if !seen.insert(t) {
                flag(Issue::DuplicateTime, None);
            }
            if let Some(p) = prev {
                if t < p {
                    flag(Issue::Backward, None)
                } else if t.abs_diff(p) > gap_ms {
                    flag(Issue::Gap, Some(t.abs_diff(p)))
                }
            }
        } else {
            flag(Issue::MissingTime, None)
        }
        prev = s.elapsed_ms;
        let Some(v) = value else {
            flag(Issue::MissingValue, None);
            continue;
        };
        if min.is_some_and(|x| v < x) || max.is_some_and(|x| v > x) {
            flag(Issue::OutsideLimits, None);
        }
        if let (Some(start), Some(delta), Some(t)) = (row.checked_sub(1), spike, s.elapsed_ms)
            && let Some([a, _, b]) = r.samples.get(start..=row + 1)
            && let (Some(l), Some(h), Some(x), Some(y)) = (
                a.elapsed_ms,
                b.elapsed_ms,
                a.numeric(channel),
                b.numeric(channel),
            )
            && l < t
            && t < h
            && t.abs_diff(l) <= gap_ms
            && h.abs_diff(t) <= gap_ms
            && ((v - x >= delta && v - y >= delta) || (x - v >= delta && y - v >= delta))
        {
            flag(Issue::Spike, None);
        }
    }
    Ok(flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_dropouts_and_isolated_spikes() {
        use Issue::*;
        let samples = [
            (Some(0), Some(1.)),
            (Some(1), Some(10.)),
            (Some(2), Some(1.)),
            (Some(5), None),
            (Some(1), Some(2.)),
            (None, Some(0.)),
        ]
        .map(|(elapsed_ms, bean_temperature)| roast_core::Sample {
            elapsed_ms,
            bean_temperature,
            ..Default::default()
        });
        let r = roast_core::Roast::default();
        let limits = Limits {
            gap_ms: 2,
            spike: Some(5.),
            min: None,
            max: Some(9.),
        };
        let flags = inspect(Record::new(&r, &samples), "bt", limits).unwrap();
        assert_eq!(flags[2].gap_ms, Some(3));
        assert_eq!(
            flags.into_iter().map(|f| f.issue).collect::<Vec<_>>(),
            [
                OutsideLimits,
                Spike,
                Gap,
                MissingValue,
                DuplicateTime,
                Backward,
                MissingTime
            ]
        );
        assert!(
            inspect(
                Record::new(&r, &samples),
                "bt",
                Limits {
                    gap_ms: 0,
                    ..limits
                }
            )
            .is_err()
        );
    }
}
