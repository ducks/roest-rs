//! Compatibility entry points for captured logs.
use crate::{Capture, Error};
pub use roast_analysis::{
    AlignedReading, Alignment, Analysis, Anchor, Difference, Distribution, PhaseRates, Reading,
    Reversal, Statistics, Study, StudyOptions, TargetChannel, Trend, statistics,
};

impl From<roast_analysis::Error> for Error {
    fn from(roast_analysis::Error::InvalidSelection(message): roast_analysis::Error) -> Self {
        Self::InvalidSelection(message)
    }
}
pub fn analyze(c: &Capture, window_ms: i64) -> Result<Analysis, Error> {
    Ok(roast_analysis::analyze(c.record(), window_ms)?)
}
pub fn study(c: &Capture, reference: Option<&Capture>, opt: StudyOptions) -> Result<Study, Error> {
    Ok(roast_analysis::study(
        c.record(),
        reference.map(Capture::record),
        opt,
    )?)
}
pub fn align(
    reference: &Capture,
    candidate: &Capture,
    anchor: Anchor,
    window_ms: i64,
) -> Result<Alignment, Error> {
    Ok(roast_analysis::align(
        reference.record(),
        candidate.record(),
        anchor,
        window_ms,
    )?)
}

#[cfg(test)]
mod study_tests {
    use super::*;
    fn sample() -> Capture {
        let mut c=Capture::from_raw(2,include_bytes!("../tests/fixtures/log.json").to_vec(),br#"[{"msec":0,"bt":100,"heat":20,"target":17,"crack":0},{"msec":1000,"bt":101},{"msec":2000,"bt":102},{"msec":3000,"bt":102,"crack":2},{"msec":4000,"bt":104},{"msec":5000,"bt":105},{"msec":6000,"bt":null}]"#.to_vec()).unwrap();
        let start = c.roast.start.unwrap();
        c.roast.dry_end = Some(start + chrono::Duration::seconds(1));
        c.roast.first_crack = Some(start + chrono::Duration::seconds(2));
        c.roast.drop = Some(start + chrono::Duration::seconds(5));
        c
    }
    #[test]
    fn exact_phases_reversals_and_comparison() {
        let c = sample();
        let mut other = sample();
        other.samples[0].bean_temperature = Some(98.);
        let opt = StudyOptions {
            window_ms: 1000,
            smooth_samples: 1,
            min_reversal: Some(30.),
            target: Some(TargetChannel::Heater),
        };
        let s = study(&c, Some(&other), opt).unwrap();
        assert_eq!(s.phase_ror.development, Some(60.));
        assert_eq!(
            s.candidates.iter().map(|v| v.kind).collect::<Vec<_>>(),
            ["crash", "flick"]
        );
        assert_eq!(s.crack_signal.mean, Some(1.));
        assert_eq!(s.target_error.unwrap().rmse, 3.);
        let d = s.reference_bt.unwrap();
        assert_eq!(d.pairs, 6);
        assert!((d.rmse - (4f64 / 6.).sqrt()).abs() < 1e-9);
        let s = study(
            &c,
            None,
            StudyOptions {
                smooth_samples: 2,
                target: None,
                ..opt
            },
        )
        .unwrap();
        assert!(s.target_error.is_none());
        assert_eq!(s.trend[3].smoothed_ror, Some(30.));
        assert!(s.trend[6].smoothed_ror.is_none());
        assert!(
            study(
                &c,
                None,
                StudyOptions {
                    smooth_samples: 0,
                    ..opt
                }
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod alignment_tests {
    use super::*;
    #[test]
    fn aligns_without_interpolation() {
        let make = |points: &[u8]| {
            Capture::from_raw(
                2,
                include_bytes!("../tests/fixtures/log.json").to_vec(),
                points.to_vec(),
            )
            .unwrap()
        };
        let a = make(br#"[{"msec":0,"bt":30},{"msec":1000,"bt":10},{"msec":2000,"bt":12}]"#);
        let mut b=make(br#"[{"msec":1000,"bt":32},{"msec":2000,"bt":99},{"msec":2000,"bt":12},{"msec":3000,"bt":14},{"msec":3100,"bt":null}]"#);
        b.roast.first_crack = b
            .roast
            .first_crack
            .map(|t| t + chrono::Duration::seconds(1));
        for anchor in [Anchor::TurningPoint, Anchor::FirstCrack] {
            let r = align(&a, &b, anchor, 1000).unwrap();
            assert_eq!(r.offset_ms - r.reference_offset_ms, 1000);
            assert_eq!(r.curve.len(), 4);
            let d = r.bean.unwrap();
            assert_eq!((d.pairs, d.mean_signed, d.rmse), (3, 2., 2.));
            assert_eq!(r.ror.unwrap().rmse, 0.);
        }
        assert_eq!(
            align(&a, &b, Anchor::Charge, 1000)
                .unwrap()
                .bean
                .unwrap()
                .pairs,
            2
        );
        b.roast.drop = None;
        assert!(align(&a, &b, Anchor::Drop, 1000).is_err());
    }
}
