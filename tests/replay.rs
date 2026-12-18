#[cfg(feature = "cli")]
use roest_rs::Capture;
use roest_rs::adapter::{Log, Point, samples};
use serde_json::Value;
#[cfg(feature = "cli")]
use std::{fs, process::Command};
#[test]
fn metrics_and_nullable_channels() {
    let mut r = serde_json::from_str::<Log>(include_str!("fixtures/log.json"))
        .unwrap()
        .normalize();
    assert_eq!(r.metrics.duration_ms, Some(326000));
    assert_eq!(r.metrics.drying_ms, Some(151000));
    assert_eq!(r.metrics.browning_ms, Some(135000));
    assert_eq!(r.metrics.development_ms, Some(40000));
    assert_eq!(r.metrics.weight_loss, None);
    r.roasted_weight = Some(40.);
    assert_eq!(r.calculate().weight_loss_ratio, Some(0.2));
    let points:Vec<Point>=serde_json::from_str(r#"[{"msec":0,"bt":1},{"msec":1000,"bt":2,"event_type":901,"probe":35},{"msec":1000,"bt":2},{"msec":null}]"#).unwrap();
    let s = samples(2, r.start, points).unwrap();
    assert_eq!(s[1].bean_rise_per_minute, Some(60.));
    assert_eq!(s[1].channels["probe"], 35);
    assert_eq!(s[1].event_type, 901);
    assert!(s[2].bean_rise_per_minute.is_none());
    assert!(s[3].timestamp.is_none());
}
#[test]
#[cfg(feature = "cli")]
fn offline_export_and_incremental_sync() {
    let tmp = tempfile::tempdir().unwrap();
    for (from, to) in [("log", "2"), ("points", "2-points"), ("page", "page-1")] {
        fs::copy(
            format!("tests/fixtures/{from}.json"),
            tmp.path().join(format!("{to}.json")),
        )
        .unwrap();
    }
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_roest"))
            .env_clear()
            .current_dir(tmp.path())
            .args(["--raw", ".", "--format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    for name in ["first", "second"] {
        assert!(
            run(&["export", "--machine", "1", "--batches", "3", "--out", name])
                .status
                .success()
        );
        let dir = tmp.path().join(name);
        let c = Capture::replay(&dir.join("raw"), 2).unwrap();
        assert_eq!(c.log, include_bytes!("fixtures/log.json"));
        assert_eq!(c.points, include_bytes!("fixtures/points.json"));
        assert_eq!(
            csv::Reader::from_path(dir.join("samples.csv"))
                .unwrap()
                .records()
                .count(),
            c.samples.len()
        );
    }
    let file = |d: &str| fs::read(tmp.path().join(d).join("manifest.json")).unwrap();
    assert_eq!(file("first"), file("second"));
    assert!(
        !run(&["export", "--machine", "1", "--batches", "2-3"])
            .status
            .success()
    );
    for expected in 0..2 {
        let out = run(&["sync", "--machine", "1", "--batches", "3"]);
        assert!(out.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["reused"],
            expected
        );
    }
}

#[test]
fn memory_replay_and_typed_errors() {
    use roest_rs::{Api, Capture, Error};
    let log = include_bytes!("fixtures/log.json").to_vec();
    let points = include_bytes!("fixtures/points.json").to_vec();
    let c = Capture::from_raw(2, log.clone(), points.clone()).unwrap();
    assert_eq!(c.log, log);
    assert_eq!(c.points, points);
    assert!(matches!(
        Capture::from_raw(4, log, points),
        Err(Error::Mismatch)
    ));
    assert!(matches!(
        Capture::from_raw(2, b"bad".to_vec(), vec![]),
        Err(Error::Decode { .. })
    ));
    assert!(matches!(Api::from_token(" "), Err(Error::InvalidToken)));
}
#[tokio::test]
async fn offline_selection() {
    use roest_rs::{Error, RoastQuery};
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("2.json"), include_bytes!("fixtures/log.json")).unwrap();
    let date = "2020-01-01".parse().unwrap();
    let earlier = "2019-12-31".parse().unwrap();
    let q = RoastQuery::new(1);
    let s = q
        .clone()
        .since(date)
        .until(date)
        .batches(3..=3)
        .replay(d.path())
        .await
        .unwrap();
    assert_eq!(s.roasts[0].id, "2");
    assert!(!s.truncated && s.raw_pages.is_empty());
    assert!(
        q.clone()
            .until(earlier)
            .replay(d.path())
            .await
            .unwrap()
            .roasts
            .is_empty()
    );
    assert!(matches!(
        q.clone().since(date).until(earlier).replay(d.path()).await,
        Err(Error::InvalidSelection(_))
    ));
    assert!(matches!(
        q.batches(3..=4).replay(d.path()).await,
        Err(Error::IncompleteRange)
    ));
}
