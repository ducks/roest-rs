//! Derived observations only. Source temperatures retain their original scale.
use roast_core::{Record, Roast};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid selection: {0}")]
    InvalidSelection(&'static str),
}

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
    pub metrics: roast_core::Metrics,
    pub curve: Vec<Reading>,
}

/// One value per elapsed time, using the last recorded row at duplicate offsets.
/// Compare exact window endpoints only. No interpolated temperatures.
pub fn analyze(c: Record<'_>, window_ms: i64) -> Result<Analysis, Error> {
    if window_ms <= 0 {
        return Err(Error::InvalidSelection("window must be positive"));
    }
    let mut duplicate_times = 0;
    let mut missing_times = 0;
    let mut missing_bean = 0;
    let mut backward_steps = 0;
    let mut previous = None;
    let mut points = BTreeMap::new();
    for s in c.samples {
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
    let r = c.roast;
    let event = |time: Option<roast_core::Time>| {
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
    let phase = |get: fn(&roast_core::Metrics) -> Option<i64>| {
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

/// Set only when the profile's target channel and scale are known.
#[derive(Clone, Copy, Debug, Serialize)]
pub enum TargetChannel {
    Bean,
    Environment,
    Heater,
}

#[derive(Clone, Copy, Debug)]
pub struct StudyOptions {
    pub window_ms: i64,
    /// Trailing number of consecutive valid RoR readings.
    pub smooth_samples: usize,
    /// Minimum prominence in source temperature units per minute.
    pub min_reversal: Option<f64>,
    pub target: Option<TargetChannel>,
}

#[derive(Debug, Serialize)]
pub struct Difference {
    pub pairs: usize,
    pub mean_signed: f64,
    pub mean_absolute: f64,
    pub rmse: f64,
}
fn difference(pairs: impl Iterator<Item = (f64, f64)>) -> Option<Difference> {
    let (mut n, mut sum, mut abs, mut sq) = (0, 0., 0., 0.);
    for (actual, expected) in pairs {
        let delta = actual - expected;
        n += 1;
        sum += delta;
        abs += delta.abs();
        sq += delta * delta;
    }
    let count = n as f64;
    (n > 0).then(|| Difference {
        pairs: n,
        mean_signed: sum / count,
        mean_absolute: abs / count,
        rmse: (sq / count).sqrt(),
    })
}
#[derive(Debug, Serialize)]
pub struct PhaseRates {
    pub drying: Option<f64>,
    pub browning: Option<f64>,
    pub development: Option<f64>,
}
#[derive(Debug, Serialize)]
pub struct Trend {
    pub elapsed_ms: i64,
    pub smoothed_ror: Option<f64>,
}
#[derive(Debug, Serialize)]
pub struct Reversal {
    pub elapsed_ms: i64,
    pub kind: &'static str,
    pub prominence: f64,
}
#[derive(Debug, Serialize)]
pub struct Study {
    pub id: String,
    pub reference_id: Option<String>,
    pub window_ms: i64,
    pub smooth_samples: usize,
    pub min_reversal: Option<f64>,
    pub phase_ror: PhaseRates,
    pub reference_bt: Option<Difference>,
    pub target_channel: Option<TargetChannel>,
    pub target_error: Option<Difference>,
    pub crack_signal: Distribution,
    pub trend: Vec<Trend>,
    pub candidates: Vec<Reversal>,
}

fn phase(start: Option<Reading>, end: Option<Reading>) -> Option<f64> {
    let (a, b) = (start?, end?);
    if a.elapsed_ms < 0 || b.elapsed_ms <= a.elapsed_ms {
        return None;
    }
    Some((b.bean? - a.bean?) * 60_000. / (b.elapsed_ms - a.elapsed_ms) as f64)
}

/// Compare aligned measurements at exact elapsed offsets, in caller-compatible
/// units. Reversal candidates describe local RoR shapes, not diagnosed defects.
pub fn study(
    c: Record<'_>,
    reference: Option<Record<'_>>,
    opt: StudyOptions,
) -> Result<Study, Error> {
    if opt.smooth_samples == 0 || opt.min_reversal.is_some_and(|v| !v.is_finite() || v <= 0.) {
        return Err(Error::InvalidSelection(
            "positive smoothing count and finite positive reversal threshold required",
        ));
    }
    let a = analyze(c, opt.window_ms)?;
    let charge = a.curve.iter().find(|r| r.elapsed_ms == 0).copied();
    let phase_ror = PhaseRates {
        drying: phase(charge, a.dry_end),
        browning: phase(a.dry_end, a.first_crack),
        development: phase(a.first_crack, a.drop),
    };
    let mut queue = std::collections::VecDeque::new();
    let mut sum = 0.;
    let mut trend = Vec::new();
    for r in &a.curve {
        if let Some(v) = r.rise_per_minute {
            sum += v;
            queue.push_back(v);
            if queue.len() > opt.smooth_samples {
                sum -= queue.pop_front().unwrap();
            }
        } else {
            queue.clear();
            sum = 0.;
        }
        trend.push(Trend {
            elapsed_ms: r.elapsed_ms,
            smoothed_ror: (queue.len() == opt.smooth_samples)
                .then(|| sum / opt.smooth_samples as f64),
        });
    }
    let mut candidates = vec![];
    if let (Some(threshold), Some(fc), Some(drop)) = (opt.min_reversal, a.first_crack, a.drop) {
        for w in trend.windows(3) {
            if w[0].elapsed_ms < fc.elapsed_ms || w[2].elapsed_ms > drop.elapsed_ms {
                continue;
            }
            let (Some(l), Some(m), Some(r)) =
                (w[0].smoothed_ror, w[1].smoothed_ror, w[2].smoothed_ror)
            else {
                continue;
            };
            let (kind, prominence) = if m < l && m < r {
                ("crash", l.min(r) - m)
            } else if m > l && m > r {
                ("flick", m - l.max(r))
            } else {
                continue;
            };
            if prominence >= threshold {
                candidates.push(Reversal {
                    elapsed_ms: w[1].elapsed_ms,
                    kind,
                    prominence,
                });
            }
        }
    }
    let reference_bt = reference.and_then(|other| {
        let bt: BTreeMap<_, _> = other
            .samples
            .iter()
            .filter_map(|s| Some((s.elapsed_ms?, s.bean_temperature)))
            .collect();
        difference(
            a.curve
                .iter()
                .filter_map(|r| Some((r.bean?, (*bt.get(&r.elapsed_ms)?)?))),
        )
    });
    let rows: BTreeMap<_, _> = c
        .samples
        .iter()
        .filter_map(|s| Some((s.elapsed_ms?, s)))
        .collect();
    let target_error = opt.target.and_then(|channel| {
        difference(rows.values().filter_map(|s| {
            let actual = match channel {
                TargetChannel::Bean => s.bean_temperature,
                TargetChannel::Environment => s.environmental_temperature,
                TargetChannel::Heater => s.heater_power,
            };
            actual.zip(s.target_temperature)
        }))
    });
    Ok(Study {
        id: a.id,
        reference_id: reference.map(|r| r.roast.id.clone()),
        window_ms: opt.window_ms,
        smooth_samples: opt.smooth_samples,
        min_reversal: opt.min_reversal,
        phase_ror,
        reference_bt,
        target_channel: opt.target,
        target_error,
        crack_signal: distribution(rows.values().filter_map(|s| s.crack.as_f64())),
        trend,
        candidates,
    })
}

/// Time origin for comparing recorded curves. The turning point is estimated.
#[derive(Debug, Clone, Copy, Serialize)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum Anchor {
    Charge,
    TurningPoint,
    FirstCrack,
    Drop,
}

#[derive(Debug, Serialize)]
pub struct Alignment {
    pub anchor: Anchor,
    pub reference_id: String,
    pub id: String,
    pub window_ms: i64,
    pub reference_offset_ms: i64,
    pub offset_ms: i64,
    pub bean: Option<Difference>,
    pub ror: Option<Difference>,
    pub curve: Vec<AlignedReading>,
}
#[derive(Debug, Serialize)]
pub struct AlignedReading {
    pub relative_ms: i64,
    pub reference_bt: Option<f64>,
    pub bean: Option<f64>,
    pub reference_ror: Option<f64>,
    pub ror: Option<f64>,
}
fn offset(a: &Analysis, anchor: Anchor) -> Result<i64, Error> {
    let point = match anchor {
        Anchor::Charge => return Ok(0),
        Anchor::TurningPoint => a.estimated_turning_point,
        Anchor::FirstCrack => a.first_crack,
        Anchor::Drop => a.drop,
    };
    point.map(|r| r.elapsed_ms).ok_or(Error::InvalidSelection(
        "alignment marker missing or not representable in milliseconds",
    ))
}

/// Match the union of timestamps without interpolation. Only matched values
/// contribute to differences, computed as candidate minus reference.
pub fn align(
    reference: Record<'_>,
    candidate: Record<'_>,
    anchor: Anchor,
    window_ms: i64,
) -> Result<Alignment, Error> {
    let a = analyze(reference, window_ms)?;
    let b = analyze(candidate, window_ms)?;
    let left = offset(&a, anchor)?;
    let right = offset(&b, anchor)?;
    let mut rows = BTreeMap::new();
    for (source, shift, is_ref) in [(&a, left, true), (&b, right, false)] {
        for p in &source.curve {
            let t = p
                .elapsed_ms
                .checked_sub(shift)
                .ok_or(Error::InvalidSelection("alignment overflow"))?;
            let row = rows.entry(t).or_insert(AlignedReading {
                relative_ms: t,
                reference_bt: None,
                bean: None,
                reference_ror: None,
                ror: None,
            });
            if is_ref {
                row.reference_bt = p.bean;
                row.reference_ror = p.rise_per_minute;
            } else {
                row.bean = p.bean;
                row.ror = p.rise_per_minute;
            }
        }
    }
    let curve: Vec<_> = rows.into_values().collect();
    Ok(Alignment {
        anchor,
        reference_id: a.id,
        id: b.id,
        window_ms,
        reference_offset_ms: left,
        offset_ms: right,
        bean: difference(curve.iter().filter_map(|r| r.bean.zip(r.reference_bt))),
        ror: difference(curve.iter().filter_map(|r| r.ror.zip(r.reference_ror))),
        curve,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use roast_core::Sample;

    #[test]
    fn analyze_a_manual_record_without_an_adapter() {
        let roast = Roast {
            id: "manual".into(),
            ..Default::default()
        };
        let mut samples = [120.0, 125.5].map(|bean| Sample {
            bean_temperature: Some(bean),
            ..Default::default()
        });
        samples[0].elapsed_ms = Some(0);
        samples[1].elapsed_ms = Some(30_000);
        samples[1].sequence = 1;
        let record = Record::new(&roast, &samples);
        let report = analyze(record, 30_000).unwrap();
        assert_eq!(report.curve[1].rise_per_minute, Some(11.));
        assert!(report.drop.is_none());
        assert_eq!(
            align(record, record, Anchor::Charge, 30_000)
                .unwrap()
                .bean
                .unwrap()
                .rmse,
            0.
        );
    }
}

/// Include the estimated turning point only when no explicit marker exists.
pub fn markers(record: Record<'_>) -> Result<Vec<roast_core::events::Marker>, Error> {
    use roast_core::events::{Kind, Marker, Provenance};
    let mut markers = record.roast.markers();
    if !markers.iter().any(|m| m.kind == Kind::TurningPoint)
        && let Some(tp) = analyze(record, 30_000)?.estimated_turning_point
    {
        markers.push(Marker {
            kind: Kind::TurningPoint,
            elapsed_ms: tp.elapsed_ms,
            provenance: Provenance::Inferred,
            source: "local BT minimum".into(),
        });
        markers.sort_by_key(|m| m.elapsed_ms);
    }
    Ok(markers)
}
#[cfg(test)]
mod marker_tests {
    use super::*;
    #[test]
    fn prefer_explicit_turning_point() {
        let mut roast = Roast::default();
        let samples = [(0, 120.), (1, 115.), (2, 121.)].map(|(t, v)| roast_core::Sample {
            elapsed_ms: Some(t),
            bean_temperature: Some(v),
            ..Default::default()
        });
        let view = Record::new(&roast, &samples);
        let mut marker = markers(view).unwrap().remove(0);
        assert_eq!(marker.provenance, roast_core::events::Provenance::Inferred);
        marker.provenance = roast_core::events::Provenance::Manual;
        marker.elapsed_ms = 2;
        roast.events = serde_json::json!([marker]);
        assert_eq!(
            markers(Record::new(&roast, &samples)).unwrap(),
            vec![marker]
        );
    }
}
