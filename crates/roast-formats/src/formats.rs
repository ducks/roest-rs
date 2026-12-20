//! Optional analytical exports alongside the portable source archive.
use anyhow::{Context, Result, ensure};
use parquet::{
    data_type::{ByteArray, ByteArrayType, DoubleType, Int64Type},
    file::writer::SerializedFileWriter,
    schema::parser::parse_message_type,
};
use roast_core::{Record, Roast, Sample};
use schemars::{JsonSchema, schema_for};
use serde::Serialize;
use serde_json::{Value, json};
use std::io::Write;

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

/// Emit schema 1 NDJSON, Parquet and JSON Schema files for any source.
/// The callback receives one filename and its bytes at a time. The stable
/// schema identifier preserves compatibility with existing portable archives.
pub fn write_tables(
    records: &[Record<'_>],
    mut emit: impl FnMut(&str, &[u8]) -> Result<()>,
) -> Result<()> {
    ensure!(!records.is_empty(), "no records selected");
    for (table, mut schema) in [
        ("roasts", json!(schema_for!(Roast))),
        ("samples", json!(schema_for!(SampleRow))),
    ] {
        schema["$id"] = json!(format!("urn:roest-rs:1:{table}"));
        let rows: Vec<Value> = if table == "roasts" {
            records.iter().map(|r| json!(r.roast)).collect()
        } else {
            records
                .iter()
                .flat_map(|r| {
                    r.samples.iter().map(|sample| {
                        json!(SampleRow {
                            roast_id: &r.roast.id,
                            sample
                        })
                    })
                })
                .collect()
        };
        let mut lines = Vec::new();
        ndjson(&mut lines, &rows)?;
        emit(&format!("{table}.ndjson"), &lines)?;
        emit(&format!("{table}.parquet"), &parquet(&rows, &schema)?)?;
        emit(
            &format!("{table}.v1.schema.json"),
            &serde_json::to_vec_pretty(&schema)?,
        )?;
    }
    Ok(())
}
