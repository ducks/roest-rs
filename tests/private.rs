use roest_rs::Capture;
use std::{fs, path::Path};

#[test]
#[ignore = "requires local raw captures"]
fn private_capture() {
    let dir = Path::new("data/raw");
    let mut count = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let Some(id) = path.file_name().and_then(|name| {
            name.to_str()?
                .strip_suffix("-points.json")?
                .parse::<u64>()
                .ok()
        }) else {
            continue;
        };
        let capture = Capture::replay(dir, id).unwrap();
        let rows: Vec<serde_json::Value> = serde_json::from_slice(&capture.points).unwrap();
        assert_eq!(capture.samples.len(), rows.len());
        for (index, (sample, raw)) in capture.samples.iter().zip(rows).enumerate() {
            assert_eq!(sample.sequence, index);
            assert_eq!(sample.elapsed_ms, raw["msec"].as_i64());
            assert_eq!(sample.bean_temperature, raw["bt"].as_f64());
        }
        let log: roest_rs::adapter::Log = serde_json::from_slice(&capture.log).unwrap();
        if let Some(profile) = log.profile_snapshot() {
            assert_eq!(profile.raw, capture.roast.profile_snapshot().unwrap().raw);
            if let (Some(id), Some(link)) = (profile.id, &log.meta.profile) {
                assert!(link.ends_with(&format!("/profiles/{id}/")));
            }
        }
        for field in capture.sensors().unwrap() {
            assert_eq!(
                field.present + field.missing + field.nulls,
                capture.samples.len()
            );
        }
        if let Some(events) = capture.roast.events.as_array() {
            assert_eq!(capture.timeline().unwrap().len(), events.len());
        }
        count += 1;
    }
    assert!(count > 0, "expected at least one captured roast");
}
