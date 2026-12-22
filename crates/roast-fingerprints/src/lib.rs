//! Dimensionless descriptors of the shape of recorded bean curves.
use anyhow::{Context, Result, ensure};
use roast_core::Record;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
pub struct Fingerprint {
    pub id: String,
    pub duration_ms: i64,
    pub readings: usize,
    pub shape: Vec<f64>,
}
#[derive(Debug, Serialize)]
pub struct Match {
    pub reference_id: String,
    pub id: String,
    pub distance: f64,
    pub duration_delta_ms: i64,
    pub bins: usize,
    pub readings: usize,
}

/// Divide the recorded duration into equal intervals, including the final endpoint.
pub fn fingerprint(r: Record<'_>, bins: usize) -> Result<Fingerprint> {
    ensure!((4..=1024).contains(&bins), "expected 4 to 1024 bins");
    let duration_ms = r
        .roast
        .calculate()
        .duration_ms
        .filter(|v| *v > 0)
        .with_context(|| format!("{} has no positive duration", r.roast.id))?;
    let rows: BTreeMap<_, _> = r
        .samples
        .iter()
        .filter_map(|s| Some((s.elapsed_ms?, s.bean_temperature)))
        .collect();
    let mut sums = vec![0.; bins];
    let mut counts = vec![0usize; bins];
    for (t, value) in rows {
        if !(0..=duration_ms).contains(&t) {
            continue;
        }
        let Some(v) = value.filter(|v| v.is_finite()) else {
            continue;
        };
        let slot = ((t as u128 * bins as u128 / duration_ms as u128) as usize).min(bins - 1);
        counts[slot] += 1;
        sums[slot] += v;
    }
    ensure!(
        !counts.contains(&0),
        "{} has empty bins, try fewer bins",
        r.roast.id
    );
    for (v, n) in sums.iter_mut().zip(&counts) {
        *v /= *n as f64;
    }
    let mean = sums.iter().sum::<f64>() / bins as f64;
    let sd = (sums.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / bins as f64).sqrt();
    let scale = sums.iter().map(|v| v.abs()).fold(0., f64::max);
    ensure!(
        sd.is_finite() && sd > scale * f64::EPSILON * bins as f64,
        "{} has no resolvable curve variation",
        r.roast.id
    );
    for v in &mut sums {
        *v = (*v - mean) / sd;
    }
    Ok(Fingerprint {
        id: r.roast.id.clone(),
        duration_ms,
        readings: counts.iter().sum(),
        shape: sums,
    })
}
impl Fingerprint {
    pub fn distance(&self, other: &Self) -> Result<f64> {
        let n = self.shape.len();
        ensure!(
            n > 0 && n == other.shape.len(),
            "incompatible fingerprint lengths"
        );
        let d = (self
            .shape
            .iter()
            .zip(&other.shape)
            .map(|(x, y)| (x - y).powi(2))
            .sum::<f64>()
            / n as f64)
            .sqrt();
        ensure!(d.is_finite(), "invalid fingerprint");
        Ok(d)
    }
}
/// Sort by ascending shape distance, breaking ties by identifier.
pub fn rank(reference: Record<'_>, candidates: &[Record<'_>], bins: usize) -> Result<Vec<Match>> {
    let a = fingerprint(reference, bins)?;
    let mut seen = BTreeSet::from([a.id.as_str()]);
    let mut out = vec![];
    for &r in candidates {
        ensure!(seen.insert(r.roast.id.as_str()), "duplicate ID");
        let b = fingerprint(r, bins)?;
        out.push(Match {
            reference_id: a.id.clone(),
            distance: a.distance(&b)?,
            duration_delta_ms: b.duration_ms - a.duration_ms,
            id: b.id,
            bins,
            readings: b.readings,
        });
    }
    out.sort_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn affine_invariance_and_rank() {
        let roast = |id: &str| roast_core::Roast {
            id: id.into(),
            start: Some("2020-01-01T00:00:00Z".parse().unwrap()),
            drop: Some("2020-01-01T00:00:04Z".parse().unwrap()),
            ..Default::default()
        };
        let (a, b, c) = (roast("a"), roast("b"), roast("c"));
        let samples = |vs: [f64; 4]| {
            [0usize, 1, 2, 3].map(|i| roast_core::Sample {
                elapsed_ms: Some([0, 1000, 2000, 4000][i]),
                bean_temperature: Some(vs[i]),
                ..Default::default()
            })
        };
        let x = samples([0., 1., 2., 3.]);
        let y = samples([32., 33.8, 35.6, 37.4]);
        let z = samples([3., 2., 1., 0.]);
        let r = Record::new(&a, &x);
        let out = rank(r, &[Record::new(&c, &z), Record::new(&b, &y)], 4).unwrap();
        assert_eq!(out[0].id, "b");
        assert!(out[0].distance < 1e-12);
        assert!((out[1].distance - 2.).abs() < 1e-12);
        assert!(fingerprint(r, 5).is_err());
        assert!(fingerprint(Record::new(&a, &samples([1.; 4])), 4).is_err());
        assert!(rank(r, &[r], 4).is_err());
    }
}
