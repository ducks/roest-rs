//! Optional analytical exports alongside the portable source archive.
use crate::{Capture, Roast, Sample, dataset};
use anyhow::{Context, Result, ensure};
use parquet::{
    data_type::{ByteArray, ByteArrayType, DoubleType, Int64Type},
    file::writer::SerializedFileWriter,
    schema::parser::parse_message_type,
};
use schemars::{JsonSchema, schema_for};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

#[derive(JsonSchema, Serialize)]
struct SampleRow<'a> {
    roast_id: &'a str,
    #[serde(flatten)]
    sample: &'a Sample,
}
/// Write exactly one compact JSON value per line.
pub fn ndjson<T: Serialize>(
    mut writer: impl Write,
    rows: impl IntoIterator<Item = T>,
) -> Result<()> {
    for row in rows {
        serde_json::to_writer(&mut writer, &row)?;
        writer.write_all(b"\n")?;
    }
    Ok(())
}

fn parquet(rows: &[Value], schema: &Value) -> Result<Vec<u8>> {
    let fields = schema["properties"]
        .as_object()
        .context("missing schema properties")?;
    let mut definition = String::from("message records {");
    let mut columns = Vec::new();
    for (key, property) in fields {
        let ty = &property["type"];
        let kind = ty.as_str().or_else(|| {
            ty.as_array()?
                .iter()
                .filter_map(Value::as_str)
                .find(|s| *s != "null")
        });
        let physical = match kind {
            Some("integer") => "INT64",
            Some("number") => "DOUBLE",
            _ => "BINARY",
        };
        let logical = if physical == "BINARY" { "(UTF8)" } else { "" };
        definition.push_str(&format!(" OPTIONAL {physical} {key} {logical};"));
        columns.push((key, kind));
    }
    definition.push_str(" }");
    let mut file = SerializedFileWriter::new(
        Vec::new(),
        parse_message_type(&definition)?.into(),
        Default::default(),
    )?;
    for chunk in rows.chunks(8192) {
        let mut group = file.next_row_group()?;
        for &(key, kind) in &columns {
            let mut col = group.next_column()?.context("missing parquet column")?;
            let levels: Vec<i16> = chunk.iter().map(|r| i16::from(!r[key].is_null())).collect();
            let values = chunk.iter().map(|r| &r[key]).filter(|v| !v.is_null());
            match kind {
                Some("integer") => {
                    let v = values
                        .map(|v| v.as_i64().context("integer outside signed Parquet range"))
                        .collect::<Result<Vec<_>>>()?;
                    col.typed::<Int64Type>()
                        .write_batch(&v, Some(&levels), None)?;
                }
                Some("number") => {
                    let v = values
                        .map(|v| v.as_f64().context("expected numeric reading"))
                        .collect::<Result<Vec<_>>>()?;
                    col.typed::<DoubleType>()
                        .write_batch(&v, Some(&levels), None)?;
                }
                _ => {
                    let v: Vec<ByteArray> = values
                        .map(|v| {
                            let s = if kind == Some("string") {
                                v.as_str().context("expected string")?.to_owned()
                            } else {
                                serde_json::to_string(v)?
                            };
                            Ok(ByteArray::from(s.into_bytes()))
                        })
                        .collect::<Result<_>>()?;
                    col.typed::<ByteArrayType>()
                        .write_batch(&v, Some(&levels), None)?;
                }
            }
            col.close()?;
        }
        group.close()?;
    }
    Ok(file.into_inner()?)
}

/// Export both portable and analytical files. Use a new, private destination.
pub fn export(out: &Path, records: &[Capture]) -> Result<()> {
    dataset::export(out, records)?;
    let path = out.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path)?)?;
    ensure!(manifest["schema"] == 1, "unsupported portable schema");
    for (table, mut schema) in [
        ("roasts", json!(schema_for!(Roast))),
        ("samples", json!(schema_for!(SampleRow))),
    ] {
        schema["$id"] = json!(format!("urn:roest-rs:1:{table}"));
        let rows: Vec<Value> =
            serde_json::from_slice(&fs::read(out.join(format!("{table}.json")))?)?;
        let mut lines = Vec::new();
        ndjson(&mut lines, &rows)?;
        for (ext, bytes) in [
            ("ndjson", lines),
            ("parquet", parquet(&rows, &schema)?),
            ("v1.schema.json", serde_json::to_vec_pretty(&schema)?),
        ] {
            let name = format!("{table}.{ext}");
            fs::write(out.join(&name), &bytes)?;
            manifest["sha256"][name] = json!(format!("{:x}", Sha256::digest(&bytes)));
        }
    }
    fs::write(path, serde_json::to_vec_pretty(&manifest)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use parquet::file::reader::{FileReader, SerializedFileReader};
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
