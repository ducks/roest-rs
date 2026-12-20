//! Extended portable exports with original log and telemetry responses.
use crate::{Capture, dataset};
pub use roast_formats::ndjson;
use std::path::Path;
pub fn export(out: &Path, records: &[Capture]) -> anyhow::Result<()> {
    dataset::export(out, records)?;
    use sha2::{Digest, Sha256};
    use std::fs;
    let path = out.join("manifest.json");
    let mut manifest: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    let views: Vec<_> = records.iter().map(Capture::record).collect();
    roast_formats::write_tables(&views, |name, bytes| {
        fs::write(out.join(name), bytes)?;
        manifest["sha256"][name] = format!("{:x}", Sha256::digest(bytes)).into();
        Ok(())
    })?;
    fs::write(path, serde_json::to_vec_pretty(&manifest)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use serde_json::Value;
    use std::fs;
    #[test]
    fn round_trip_with_null_and_duplicate_offsets() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("dataset");
        let c = Capture::from_raw(
            2,
            include_bytes!("../tests/fixtures/log.json").to_vec(),
            br#"[{"msec":0,"bt":12.5,"extra":7},{"msec":0,"bt":null}]"#.to_vec(),
        )
        .unwrap();
        export(&out, &[c]).unwrap();
        let file = SerializedFileReader::new(fs::File::open(out.join("samples.parquet")).unwrap())
            .unwrap();
        let rows: Vec<_> = file
            .get_row_iter(None)
            .unwrap()
            .map(|r| r.unwrap().into_columns())
            .collect();
        assert_eq!(rows.len(), 2);
        use parquet::record::Field;
        let field = |i: usize, k: &str| &rows[i].iter().find(|(name, _)| name == k).unwrap().1;
        assert_eq!(field(0, "bean_temperature"), &Field::Double(12.5));
        assert_eq!(field(1, "bean_temperature"), &Field::Null);
        assert_eq!(field(0, "roast_id"), &Field::Str("2".into()));
        assert_eq!(field(0, "channels"), &Field::Str(r#"{"extra":7}"#.into()));
        let lines = fs::read_to_string(out.join("samples.ndjson")).unwrap();
        let restored: Vec<Value> = lines
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(
            restored,
            serde_json::from_slice::<Vec<Value>>(&fs::read(out.join("samples.json")).unwrap())
                .unwrap()
        );
        assert!(
            fs::read_to_string(out.join("samples.v1.schema.json"))
                .unwrap()
                .contains("urn:roest-rs:1:samples")
        );
    }
}
