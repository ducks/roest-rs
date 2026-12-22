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
#[cfg(feature = "cli")]
#[test]
fn offline_quality() {
    let tmp = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_roest"))
            .env_clear()
            .current_dir(tmp.path())
            .args(["--raw", ".", "--format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    fs::write(
        tmp.path().join("2.json"),
        include_bytes!("fixtures/log.json"),
    )
    .unwrap();
    fs::write(
        tmp.path().join("2-points.json"),
        include_bytes!("fixtures/points.json"),
    )
    .unwrap();
    let report = run(&["telemetry-quality", "2"]);
    assert!(report.status.success());
    let issues: Vec<Value> = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(issues.len(), 3);
    assert!(issues.iter().all(|i| i["issue"] == "duplicate_time"));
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
#[cfg(feature = "cli")]
#[test]
fn offline_resample() {
    let tmp = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_roest"))
            .env_clear()
            .current_dir(tmp.path())
            .args(["--raw", ".", "--format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    fs::write(
        tmp.path().join("2.json"),
        include_bytes!("fixtures/log.json"),
    )
    .unwrap();
    fs::write(
        tmp.path().join("2-points.json"),
        include_bytes!("fixtures/points.json"),
    )
    .unwrap();
    let out = run(&["resample", "2", "--step-ms", "500"]);
    assert!(out.status.success());
    let points: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(points.len(), 5);
    assert_eq!(points[1]["origin"], "interpolated");
    assert_eq!(points[2]["origin"], "recorded");
    assert!(!run(&["resample", "2", "--step-ms", "0"]).status.success());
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
#[cfg(feature = "cli")]
#[test]
fn offline_repeatability() {
    let tmp = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_roest"))
            .env_clear()
            .current_dir(tmp.path())
            .args(["--raw", ".", "--format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    for id in [5, 6] {
        let mut log: Value = serde_json::from_str(include_str!("fixtures/log.json")).unwrap();
        log["id"] = id.into();
        log["profile"] = "profile/1/".into();
        fs::write(tmp.path().join(format!("{id}.json")), log.to_string()).unwrap();
        fs::write(tmp.path().join(format!("{id}-points.json")),br#"[{"msec":0,"bt":3},{"msec":90000,"bt":2},{"msec":180000,"bt":6},{"msec":300000,"bt":7}]"#).unwrap();
    }
    let out = run(&["repeatability", "5", "6", "--by", "drop"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let groups: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(groups[0]["rms_sd"], 0.);
    assert_eq!(groups[0]["curve"].as_array().unwrap().len(), 4);
    assert!(!run(&["repeatability", "5", "5"]).status.success());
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
#[cfg(feature = "cli")]
#[test]
fn offline_fingerprints() {
    let tmp = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_roest"))
            .env_clear()
            .current_dir(tmp.path())
            .args(["--raw", ".", "--format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    for id in [5, 6] {
        let mut log: Value = serde_json::from_str(include_str!("fixtures/log.json")).unwrap();
        log["id"] = id.into();
        log["profile"] = "profile/1/".into();
        fs::write(tmp.path().join(format!("{id}.json")), log.to_string()).unwrap();
        fs::write(tmp.path().join(format!("{id}-points.json")),br#"[{"msec":0,"bt":3},{"msec":90000,"bt":2},{"msec":180000,"bt":6},{"msec":300000,"bt":7}]"#).unwrap();
    }
    let out = run(&["similar", "5", "6", "--bins", "4"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let matches: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(matches[0]["distance"], 0.);
    assert!(!run(&["similar", "5", "6", "--bins", "20"]).status.success());
}

#[test]
fn profile_snapshot_survives_normalization() {
    let mut log: Log = serde_json::from_slice(include_bytes!("fixtures/log.json")).unwrap();
    assert!(log.profile_snapshot().is_none());
    log.meta.profile_data = serde_json::json!({
        "id":9,"name":"Test","profile_type":781,"batch_weight":50.5,
        "reversed_drum_direction":false,"new_field":"preserved"
    });
    let snapshot = log.profile_snapshot().unwrap();
    assert_eq!(snapshot.name, Some("Test"));
    assert_eq!(snapshot.id, Some(9));
    assert_eq!(snapshot.batch_weight, Some(50.5));
    assert_eq!(snapshot.reversed_drum_direction, Some(false));
    assert_eq!(snapshot.profile_type.and_then(Value::as_u64), Some(781));
    let roast = log.normalize();
    assert_eq!(
        roast.profile_snapshot().unwrap().raw["new_field"],
        "preserved"
    );
    assert_eq!(
        roest_rs::ProfileSnapshot::from_value(&serde_json::json!({"batch_weight":null}))
            .unwrap()
            .batch_weight,
        None
    );
}
#[cfg(feature = "cli")]
#[test]
fn offline_report() {
    let tmp = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_roest"))
            .env_clear()
            .current_dir(tmp.path())
            .args(["--raw", ".", "--format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    fs::write(
        tmp.path().join("2.json"),
        include_bytes!("fixtures/log.json"),
    )
    .unwrap();
    fs::write(
        tmp.path().join("2-points.json"),
        include_bytes!("fixtures/points.json"),
    )
    .unwrap();
    let args = ["report", "2", "--out", "lab.html"];
    assert!(run(&args).status.success());
    assert!(!run(&args).status.success());
    let report = fs::read_to_string(tmp.path().join("lab.html")).unwrap();
    assert!(report.contains("<svg") && report.contains("326.00"));
}

#[cfg(feature = "cli")]
#[test]
fn cli_auth_status_and_login_errors_do_not_disclose_input() {
    use std::{io::Write, os::unix::fs::PermissionsExt, process::Stdio};
    let tmp = tempfile::tempdir().unwrap();
    let cmd = || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_roest"));
        c.env_clear().env("XDG_CONFIG_HOME", tmp.path()).arg("auth");
        c
    };
    let path = tmp.path().join("roest/auth");
    assert!(!cmd().arg("status").output().unwrap().status.success());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "mock-previous").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let out = cmd().args(["status", "--format", "json"]).output().unwrap();
    assert!(out.status.success());
    let status: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(status["status"], "configured, unchecked");
    assert_eq!(status["source"], "file");
    let input = "mock-invalid value";
    let mut child = cmd()
        .args(["login", "--stdin", "--roast", "2"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let failed = child.wait_with_output().unwrap();
    assert!(!failed.status.success());
    for o in [out, failed] {
        for b in [o.stdout, o.stderr] {
            assert!(!String::from_utf8_lossy(&b).contains("mock-"));
        }
    }
    assert!(fs::read(&path).unwrap() == b"mock-previous");
    let override_status = cmd()
        .env("ROEST_TOKEN", "mock-override")
        .args(["status", "--format", "json"])
        .output()
        .unwrap();
    assert!(override_status.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&override_status.stdout).unwrap()["source"],
        "ROEST_TOKEN"
    );
    assert!(
        !cmd()
            .args(["status", "--raw", "."])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[cfg(feature = "cli")]
#[test]
fn connect_login_is_interactive_and_exclusive() {
    let dir = tempfile::tempdir().unwrap();
    for flag in [None, Some("--stdin"), Some("--open")] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_roest"));
        cmd.env_clear().env("HOME", dir.path()).args([
            "auth",
            "login",
            "--connect",
            "--roast",
            "2",
        ]);
        if let Some(extra) = flag {
            cmd.arg(extra);
        }
        let out = cmd.output().unwrap();
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(if flag.is_some() {
                "cannot be used"
            } else {
                "interactive terminal"
            })
        );
        assert!(!dir.path().join(".config/roest/auth").exists());
    }
}

#[test]
fn session_expiry_is_checked_before_requests() {
    use roest_rs::{Api, Error};
    assert!(matches!(
        Api::from_session(r#"{"access_token":"synthetic","expires_at":1}"#),
        Err(Error::Expired)
    ));
    assert_eq!(Api::from_session("synthetic").unwrap().expires_at(), None);
}

#[cfg(feature = "cli")]
#[test]
fn account_logout_is_scoped() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("roest");
    fs::create_dir(&dir).unwrap();
    for n in ["auth", "auth-a", "auth-b"] {
        let p = dir.join(n);
        fs::write(&p, "mock").unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let run = |account: &str| {
        Command::new(env!("CARGO_BIN_EXE_roest"))
            .env_clear()
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("ROEST_ACCOUNT", account)
            .args(["auth", "logout"])
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(!run("../auth"));
    assert!(run("a"));
    assert!(!dir.join("auth-a").exists());
    assert!(dir.join("auth-b").exists() && dir.join("auth").exists());
}

#[cfg(feature = "cli")]
#[test]
fn keyring_lookup_is_isolated_and_fails_closed() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let tool = tmp.path().join("secret-tool");
    fs::write(
        &tool,
        r#"#!/bin/sh
test "$*" = "lookup application roest-rs account named-lab" || exit 1
echo mock-lookup
"#,
    )
    .unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |a: &str| {
        Command::new(env!("CARGO_BIN_EXE_roest"))
            .env_clear()
            .env("PATH", tmp.path())
            .env("ROEST_ACCOUNT", a)
            .env("ROEST_KEYRING", "1")
            .args(["auth", "status"])
            .output()
            .unwrap()
    };
    let out = run("lab");
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("mock-lookup"));
    assert!(!run("other").status.success());
}

#[test]
fn resource_index_only_exposes_observed_records() {
    use roest_rs::resources::*;
    let a = serde_json::from_str::<Log>(include_str!("fixtures/log.json"))
        .unwrap()
        .normalize();
    assert!(inventory(std::slice::from_ref(&a)).is_empty());
    let mut b = a.clone();
    b.id = "4".into();
    b.coffee_name = Some("Test bean".into());
    b.profile_id = Some("42".into());
    let rows = [a, b];
    assert_eq!(machines(&rows)[0].log_ids, ["2", "4"]);
    assert_eq!(profiles(&rows)[1].profile_id, Some("42"));
    assert_eq!(inventory(&rows)[0].log_id, "4");
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn interrupted_backfill_resumes_without_reloading_finished_roasts() {
    use roest_rs::{Capture, RoastQuery, dataset::Store};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("test.sqlite");
    assert!(Store::read_only(&db).is_err());
    let store = Store::open(&db).unwrap();
    let capture = |id: u64| {
        let mut log: Value = serde_json::from_str(include_str!("fixtures/log.json")).unwrap();
        log["id"] = id.into();
        log["batch_no"] = id.into();
        Capture::from_raw(
            id,
            serde_json::to_vec(&log).unwrap(),
            include_bytes!("fixtures/points.json").to_vec(),
        )
        .unwrap()
    };
    let rows = [capture(1).roast, capture(2).roast];
    let first = store
        .sync_with(&rows, false, async |id| {
            anyhow::ensure!(id == 1, "interrupted");
            Ok(capture(id))
        })
        .await;
    assert!(first.is_err());
    drop(store);
    let store = Store::open(&db).unwrap();
    let resumed = store
        .sync_with(&rows, false, async |id| {
            assert_eq!(id, 2);
            Ok(capture(id))
        })
        .await
        .unwrap();
    assert_eq!((resumed.roasts, resumed.reused), (2, 1));
    let ro = Store::read_only(&db).unwrap();
    let q = RoastQuery::new(1).batches(1..=2);
    assert_eq!(ro.query(&q).unwrap().len(), 2);
    assert!(ro.query(&RoastQuery::new(2)).unwrap().is_empty());
    assert!(
        ro.query(&RoastQuery::new(1).since("2021-01-01".parse().unwrap()))
            .unwrap()
            .is_empty()
    );
    assert!(ro.query(&RoastQuery::new(1).batches(1..=3)).is_err());
    assert!(ro.save(&rows[0], &capture(1)).is_err());
    assert!(store.save(&rows[0], &capture(2)).is_err());
    assert_eq!(ro.capture(2).unwrap().unwrap().points, capture(2).points);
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

#[cfg(feature = "artisan")]
#[test]
fn artisan_keeps_complete_pairs_and_exact_markers() {
    use roest_rs::artisan::{Profile, Scale};
    let c = roest_rs::Capture::from_raw(
        2,
        include_bytes!("fixtures/log.json").to_vec(),
        br#"[{"msec":0,"bt":10,"et":12},{"msec":0,"bt":11,"et":13},
        {"msec":0,"bt":12},{"msec":151000,"bt":20,"et":23},
        {"msec":286000,"bt":30,"et":33},{"msec":326000,"bt":40,"et":43}]"#
            .to_vec(),
    )
    .unwrap();
    let result = c.artisan(Scale::C).unwrap();
    assert_eq!((result.duplicate_times, result.incomplete_rows), (1, 1));
    let mut p = Profile::from_json(&result.profile.to_alog().unwrap()).unwrap();
    assert_eq!(p.timeindex, [0, 1, 2, 0, 0, 0, 3, 0]);
    assert_eq!(p.timex, [0., 151., 286., 326.]);
    assert_eq!(p.temp1, [13., 23., 33., 43.]);
    assert_eq!(p.temp2, [11., 20., 30., 40.]);
    p.timeindex[6] = 4;
    assert!(p.to_alog().is_err());
    let mut shifted = c;
    shifted.samples.last_mut().unwrap().elapsed_ms = Some(326001);
    assert_eq!(shifted.artisan(Scale::F).unwrap().omitted_events, ["drop"]);
}

#[cfg(feature = "cli")]
#[test]
fn explicit_key_config_isolated() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("key");
    fs::write(&file, "synthetic-key").unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roest"));
    cmd.env_clear()
        .args(["auth", "status"])
        .env("ROEST_API_KEY_FILE", &file)
        .env("ROEST_API_KEY_HEADER", "X-API-Key");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!cmd.output().unwrap().status.success());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let out = cmd.output().unwrap();
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("synthetic-key"));
    assert!(
        !cmd.env("ROEST_TOKEN", "unrelated")
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[cfg(feature = "cli")]
#[test]
fn status_accepts_global_database_before_command() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("journal.sqlite");
    let c = Capture::from_raw(
        2,
        include_bytes!("fixtures/log.json").to_vec(),
        include_bytes!("fixtures/points.json").to_vec(),
    )
    .unwrap();
    roest_rs::dataset::Store::open(&db)
        .unwrap()
        .save(&c.roast, &c)
        .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_roest"))
        .env_clear()
        .arg("--offline-db")
        .arg(db)
        .args(["sync-status", "2", "--format", "json"])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["revision"],
        1
    );
}
