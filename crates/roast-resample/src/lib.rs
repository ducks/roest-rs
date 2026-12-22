//! Regular time grids for continuous sensor readings.
use anyhow::{Context, Result, ensure};
use roast_core::Record;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub step_ms: u64,
    pub max_gap_ms: u64,
    pub smooth: usize,
}
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Recorded,
    Interpolated,
    Missing,
}
#[derive(Debug, Serialize)]
pub struct Point {
    pub elapsed_ms: i64,
    pub value: Option<f64>,
    pub origin: Origin,
    pub mean: Option<f64>,
}
/// Grid anchored at the first recorded offset. Never smooth across a break,
/// even if the grid skipped every missing row.
pub fn resample(r: Record<'_>, channel: &str, g: Grid) -> Result<Vec<Point>> {
    ensure!(
        g.step_ms > 0 && g.smooth > 0 && g.smooth <= 1_000_000,
        "invalid grid"
    );
    let rows: BTreeMap<_, _> = r
        .samples
        .iter()
        .filter_map(|s| Some((s.elapsed_ms?, s.numeric(channel))))
        .collect();
    ensure!(
        rows.values().any(Option::is_some),
        "no timed values for {channel}"
    );
    let (&start, _) = rows.first_key_value().context("empty input")?;
    let (&end, _) = rows.last_key_value().unwrap();
    let steps = end.abs_diff(start) / g.step_ms;
    ensure!(steps < 1_000_000, "grid too large");
    let mut out = Vec::with_capacity(steps as usize + 1);
    let mut window = VecDeque::new();
    let mut sum = 0.;
    let mut it = rows.into_iter().peekable();
    let mut left = None;
    for i in 0..=steps {
        let t = start
            .checked_add_unsigned(i * g.step_ms)
            .context("time overflow")?;
        while let Some((time, v)) = it.next_if(|(time, _)| *time <= t) {
            if v.is_none() || left.is_some_and(|(p, _)| time.abs_diff(p) > g.max_gap_ms) {
                window.clear();
                sum = 0.;
            }
            left = Some((time, v));
        }
        let (a, x) = left.unwrap();
        let (value, origin) = match (x, it.peek().copied()) {
            (Some(v), _) if a == t => (Some(v), Origin::Recorded),
            (Some(x), Some((b, Some(y)))) if b.abs_diff(a) <= g.max_gap_ms => {
                let w = t.abs_diff(a) as f64 / b.abs_diff(a) as f64;
                (Some((1. - w) * x + w * y), Origin::Interpolated)
            }
            _ => (None, Origin::Missing),
        };
        if let Some(v) = value {
            if window.len() == g.smooth {
                sum -= window.pop_front().unwrap();
            }
            window.push_back(v);
            sum += v;
            ensure!(sum.is_finite(), "non-finite moving sum");
        } else {
            window.clear();
            sum = 0.;
        }
        out.push(Point {
            elapsed_ms: t,
            value,
            origin,
            mean: (window.len() == g.smooth).then_some(sum / g.smooth as f64),
        });
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorted_last_duplicate_and_breaks() {
        let r = roast_core::Roast::default();
        let s = [
            (0, Some(2.)),
            (-2, Some(0.)),
            (0, Some(4.)),
            (1, None),
            (2, Some(9.)),
            (6, Some(10.)),
        ]
        .map(|(t, bean_temperature)| roast_core::Sample {
            elapsed_ms: Some(t),
            bean_temperature,
            ..Default::default()
        });
        let record = Record::new(&r, &s);
        let grid = Grid {
            step_ms: 1,
            max_gap_ms: 2,
            smooth: 2,
        };
        let p = resample(record, "bt", grid).unwrap();
        assert_eq!(p[1].origin, Origin::Interpolated);
        assert_eq!(p[1].value, Some(2.));
        assert_eq!(p[2].mean, Some(3.));
        assert_eq!(p[3].origin, Origin::Missing);
        assert_eq!(p[6].value, None);
        let coarse = resample(record, "bt", Grid { step_ms: 2, ..grid }).unwrap();
        assert_eq!(coarse[2].mean, None);
        assert!(resample(record, "bt", Grid { step_ms: 0, ..grid }).is_err());
        assert!(resample(record, "nope", grid).is_err());
    }
    #[test]
    fn bounded_extreme_offsets() {
        let s = [i64::MIN, i64::MAX].map(|t| roast_core::Sample {
            elapsed_ms: Some(t),
            bean_temperature: Some(1.),
            ..Default::default()
        });
        assert!(
            resample(
                Record::new(&Default::default(), &s),
                "bt",
                Grid {
                    step_ms: 1,
                    max_gap_ms: 2,
                    smooth: 1
                }
            )
            .is_err()
        );
    }
}
