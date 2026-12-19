//! Derived observations only. Source temperatures retain their original scale.
use crate::{Capture, Error, Roast};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Serialize, Clone, Copy)]
pub struct Reading {
    pub elapsed_ms: i64,
    pub bean: Option<f64>,
    pub rise_per_minute: Option<f64>,
}
#[derive(Debug, Serialize)]
pub struct Analysis {
    pub id: String,
    pub batch: Option<u64>,
    pub window_ms: i64,
    pub duplicate_times: usize,
    pub missing_times: usize,
    pub missing_bean: usize,
    pub backward_steps: usize,
    pub estimated_turning_point: Option<Reading>,
    pub dry_end: Option<Reading>,
    pub first_crack: Option<Reading>,
    pub drop: Option<Reading>,
    pub metrics: crate::Metrics,
    pub curve: Vec<Reading>,
}

/// One value per elapsed time, using the last recorded row at duplicate offsets.
/// Compare exact window endpoints only. No interpolated temperatures.
pub fn analyze(c: &Capture, window_ms: i64) -> Result<Analysis, Error> {
    if window_ms <= 0 {
        return Err(Error::InvalidSelection("window must be positive"));
    }
    let mut duplicate_times = 0;
    let mut missing_times = 0;
    let mut missing_bean = 0;
    let mut backward_steps = 0;
    let mut previous = None;
    let mut points = BTreeMap::new();
    for s in &c.samples {
        if s.bean_temperature.is_none() {
            missing_bean += 1
        }
        let Some(t) = s.elapsed_ms else {
            missing_times += 1;
            continue;
        };
        if previous.is_some_and(|prev| prev > t) {
            backward_steps += 1
        }
        previous = Some(t);
        if points.insert(t, s.bean_temperature).is_some() {
            duplicate_times += 1
        }
    }
    let reading = |t: i64| {
        let bean = points.get(&t).copied().flatten();
        let old = t
            .checked_sub(window_ms)
            .and_then(|start| points.get(&start))
            .copied()
            .flatten();
        Reading {
            elapsed_ms: t,
            bean,
            rise_per_minute: bean
                .zip(old)
                .map(|(b, a)| (b - a) * 60000. / window_ms as f64),
        }
    };
    let r = &c.roast;
    let event = |time: Option<crate::model::Time>| {
        let d = time? - r.start?;
        (d.subsec_nanos() % 1_000_000 == 0).then(|| reading(d.num_milliseconds()))
    };
    let dry_end = event(r.dry_end);
    let first_crack = event(r.first_crack.or(r.first_crack_event));
    let drop = event(r.drop);
    let limit = dry_end
        .or(first_crack)
        .or(drop)
        .map_or(i64::MAX, |x| x.elapsed_ms);
    let curve: Vec<_> = points.keys().copied().map(reading).collect();
    // Require an observed decline and rebound, excluding charge and endpoints.
    let estimated_turning_point = curve
        .windows(3)
        .filter_map(|w| {
            let [a, b, c] = w else { return None };
            (a.elapsed_ms >= 0 && c.elapsed_ms <= limit && a.bean? > b.bean? && b.bean? < c.bean?)
                .then_some(*b)
        })
        .min_by(|a, b| {
            a.bean
                .partial_cmp(&b.bean)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    Ok(Analysis {
        id: r.id.clone(),
        batch: r.batch,
        window_ms,
        duplicate_times,
        missing_times,
        missing_bean,
        backward_steps,
        estimated_turning_point,
        dry_end,
        first_crack,
        drop,
        metrics: r.calculate(),
        curve,
    })
}

#[derive(Debug, Serialize)]
pub struct Distribution {
    pub count: usize,
    pub mean: Option<f64>,
    pub population_sd: Option<f64>,
}
fn distribution(values: impl Iterator<Item = f64>) -> Distribution {
    let (mut count, mut mean, mut m2) = (0usize, 0., 0.);
    for x in values {
        count += 1;
        let delta = x - mean;
        mean += delta / count as f64;
        m2 += delta * (x - mean);
    }
    Distribution {
        count,
        mean: (count > 0).then_some(mean),
        population_sd: (count > 0).then(|| (m2 / count as f64).sqrt()),
    }
}
#[derive(Debug, Serialize)]
pub struct Statistics {
    pub roasts: usize,
    pub duration_ms: Distribution,
    pub drying_ms: Distribution,
    pub browning_ms: Distribution,
    pub development_ms: Distribution,
    pub development_ratio: Distribution,
}
/// Compute each distribution independently, excluding missing values.
pub fn statistics(rows: &[Roast]) -> Statistics {
    let metrics: Vec<_> = rows.iter().map(Roast::calculate).collect();
    let phase = |get: fn(&crate::Metrics) -> Option<i64>| {
        distribution(metrics.iter().filter_map(get).map(|n| n as f64))
    };
    Statistics {
        roasts: rows.len(),
        duration_ms: phase(|m| m.duration_ms),
        drying_ms: phase(|m| m.drying_ms),
        browning_ms: phase(|m| m.browning_ms),
        development_ms: phase(|m| m.development_ms),
        development_ratio: distribution(metrics.iter().filter_map(|m| m.development_ratio)),
    }
}
