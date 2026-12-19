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
    for args in [
        &["sensors", "2"][..],
        &["timeline", "2"],
        &["catalog", "--machine", "1", "--batches", "3"],
    ] {
        let result = run(args);
        assert!(result.status.success());
        assert!(
            !serde_json::from_slice::<Vec<Value>>(&result.stdout)
                .unwrap()
                .is_empty()
        );
    }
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

#[test]
fn source_channel_evidence_is_local() {
    use roest_rs::Capture;
    let log = include_bytes!("fixtures/log.json").to_vec();
    let raw = br#"[{"bt":1,"rtd2":1,"tc0":0,"extra":null,"fan":70,"target":55},
                 {"bt":2,"rtd2":2,"tc0":0,"extra":"ok","fan":80,"target":null},
                 {"bt":3,"rtd2":3,"tc0":0,"fan":85}]"#;
    let c = Capture::from_raw(2, log, raw.to_vec()).unwrap();
    let channels = c.sensors().unwrap();
    let get = |name: &str| channels.iter().find(|r| r.field == name).unwrap();
    assert_eq!(get("tc0").configured_label.as_deref(), Some("Drum"));
    assert_eq!(get("tc0").min, Some(0.));
    assert!(get("tc0").equal_to.is_empty());
    assert_eq!(get("tc1").missing, 3);
    assert_eq!(get("rtd2").equal_to, ["bt"]);
    let x = get("extra");
    assert_eq!((x.present, x.nulls, x.missing, x.numeric), (1, 1, 1, 0));
    assert_eq!(get("target").unit, None);
    assert!(channels.iter().all(|r| r.field != "airflow"));
    assert_eq!(c.points, raw);
}
#[test]
fn timeline_does_not_assign_global_codes() {
    use roest_rs::{Capture, observations::catalog};
    let mut log: Value = serde_json::from_slice(include_bytes!("fixtures/log.json")).unwrap();
    log["events"] = serde_json::json!([
        {"msec":151000,"type":871,"unknown":true},
        {"msec":151000,"type":"note"},
        {"type":4,"msec":123},
        {"type":5}
    ]);
    let c = Capture::from_raw(2, serde_json::to_vec(&log).unwrap(), b"[]".to_vec()).unwrap();
    let events = c.timeline().unwrap();
    assert_eq!(events[0].coincident_fields, ["dryend_event_msec"]);
    assert_eq!(events[0].raw["unknown"], true);
    assert_eq!(events[1].code, "note");
    assert!(events[2].coincident_fields.is_empty());
    assert!(events[3].coincident_fields.is_empty());
    let mut other = c.roast.clone();
    other.id = "3".into();
    other.profile_id = Some("9".into());
    assert_eq!(catalog(&[c.roast, other]).len(), 2);
}

#[test]
fn sensor_config_is_available_before_telemetry() {
    let log: Log = serde_json::from_slice(include_bytes!("fixtures/log.json")).unwrap();
    let config = log.sensor_config().unwrap();
    assert_eq!(config.has_flow_rate, Some(false));
    assert_eq!(config.has_pressure, Some(true));
    assert_eq!((config.rtd_count, config.tc_count), (Some(2), Some(4)));
    assert_eq!(
        config.enabled_sensors().map(|s| s.name).collect::<Vec<_>>(),
        ["tc0", "tc1", "tc2"]
    );
    assert_eq!(config.label("tc2"), Some("Exhaust temp"));
    assert_eq!(
        config
            .sensor("tc0")
            .unwrap()
            .sensor_type
            .and_then(Value::as_i64),
        Some(2)
    );
    assert!(config.sensor("tc3").is_none());
    let normalized = log.normalize();
    assert_eq!(
        normalized.sensor_config().unwrap().label("tc1"),
        Some("Inlet")
    );
}

#[test]
fn configured_labels_are_independent_of_matching_values() {
    let raw = serde_json::json!({
      "id":2,"machine":"1","sensor_config":{
        "new_capability":true,
        "enabled_sensors":[null,{"name":null},{"name":"rtd2","label":"Custom","sensor_type":"new","order":9,"calibration":[1,2]},
        {"name":"tc7","label":"  "},{"name":"aux","label":"Probe"}]
      }
    });
    let c = roest_rs::Capture::from_raw(
        2,
        serde_json::to_vec(&raw).unwrap(),
        br#"[{"bt":1,"rtd2":1,"tc7":1},{"bt":2,"rtd2":2,"tc7":2}]"#.to_vec(),
    )
    .unwrap();
    let cfg = c.roast.sensor_config().unwrap();
    assert_eq!(cfg.has_pressure, None);
    assert_eq!(cfg.raw["new_capability"], true);
    let s = cfg.sensor("rtd2").unwrap();
    assert_eq!(s.order, Some(9));
    assert_eq!(s.raw["calibration"][1], 2);
    assert_eq!(cfg.label("tc7"), None);
    let channels = c.sensors().unwrap();
    let get = |name: &str| channels.iter().find(|s| s.field == name).unwrap();
    assert_eq!(get("rtd2").display_name(), "Custom");
    assert_eq!(get("rtd2").equal_to, ["bt"]);
    assert_eq!(get("tc7").display_name(), "tc7");
    assert_eq!(get("aux").missing, 2);
    assert_eq!(get("aux").display_name(), "Probe");
    assert!(roest_rs::SensorConfig::from_value(&Value::Null).is_none());
    assert_eq!(c.roast.sensor_config, raw["sensor_config"]);
}

#[cfg(feature = "analysis")]
#[test]
fn analysis_windows_and_anomalies() {
    use roest_rs::{Capture, analysis::*};
    let raw=br#"[{"msec":0,"bt":100},{"msec":10000,"bt":40},{"msec":10000,"bt":50},
 {"msec":30000,"bt":110},{"msec":40000,"bt":120},{"msec":35000,"bt":111},{"bt":10},{"msec":50000}]"#;
    let c = Capture::from_raw(
        2,
        include_bytes!("fixtures/log.json").to_vec(),
        raw.to_vec(),
    )
    .unwrap();
    assert!(analyze(&c, 0).is_err());
    let a = analyze(&c, 30000).unwrap();
    assert_eq!(
        (
            a.missing_times,
            a.duplicate_times,
            a.missing_bean,
            a.backward_steps
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(a.estimated_turning_point.unwrap().bean, Some(50.));
    assert_eq!(a.curve[2].rise_per_minute, Some(20.));
    assert_eq!(a.curve[3].rise_per_minute, None);
    assert_eq!(a.curve[4].rise_per_minute, Some(140.));
    assert_eq!(a.drop.unwrap().bean, None);
    assert_eq!(c.samples.len(), 8);
    let mut missing = c.roast.clone();
    missing.start = None;
    let s = statistics(&[c.roast, missing]);
    assert_eq!(s.duration_ms.count, 1);
    assert_eq!(s.duration_ms.population_sd, Some(0.));
    assert_eq!(statistics(&[]).duration_ms.mean, None);
}
