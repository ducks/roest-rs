//! Per-capture evidence. Equality and timestamp matches are local observations,
//! never global mappings between probes, event codes or profile types.
use crate::{Capture, Error, Response, Roast};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Summary of a source field. Only numeric values contribute to min and max.
#[derive(Debug, Serialize)]
pub struct Channel {
    pub field: String,
    pub meaning: &'static str,
    /// Explicit API units only. A display convention alone does not establish storage units.
    pub unit: Option<&'static str>,
    pub configured_label: Option<String>,
    pub sensor_type: Option<Value>,
    pub present: usize,
    pub nulls: usize,
    pub missing: usize,
    pub numeric: usize,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Named temperatures with identical numeric values on every row of this capture.
    pub equal_to: Vec<String>,
}

impl Channel {
    /// Prefer ROEST's configured label and otherwise keep the source field name.
    pub fn display_name(&self) -> &str {
        self.configured_label.as_deref().unwrap_or(&self.field)
    }
}

fn meaning(k: &str) -> &'static str {
    match k {
        "msec" => "Elapsed time",
        "bt" => "Bean temperature",
        "et" => "Drum air temperature",
        "drum_temp" => "Drum temperature",
        "inlet_temp" => "Inlet temperature",
        "target" => "Profile target (temperature or power)",
        "fan" => "Exhaust fan setting",
        "heat" => "Heater setting",
        "airflow" => "Airflow",
        "rpm" => "Agitator speed",
        "air_pressure" => "Air pressure",
        "crack" => "Crack signal",
        "event_type" => "Event code",
        "data_type" => "Data code",
        "pcb_temperature" => "PCB temperature",
        "pcb_humidity" => "PCB humidity",
        _ if indexed(k, "rtd") => "RTD",
        _ if indexed(k, "tc") => "Thermocouple",
        _ => "Unknown",
    }
}
fn indexed(k: &str, prefix: &str) -> bool {
    k.strip_prefix(prefix)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}
impl Capture {
    /// Read events from the original log and compare against named timestamps.
    pub fn timeline(&self) -> Result<Vec<EventObservation>, Error> {
        Response::<crate::adapter::Log>::parse(self.log.clone())?
            .value
            .timeline()
    }

    /// Inspect raw keys so absent fields, explicit nulls and zeroes remain distinct.
    /// Includes configured probes that reported no samples.
    pub fn sensors(&self) -> Result<Vec<Channel>, Error> {
        let rows = Response::<Vec<Map<String, Value>>>::parse(self.points.clone())?.value;
        let mut fields: BTreeSet<&str> = rows
            .iter()
            .flat_map(|r| r.keys().map(String::as_str))
            .collect();
        let configuration = self.roast.sensor_config();
        if let Some(config) = configuration {
            fields.extend(config.enabled_sensors().map(|s| s.name));
        }
        fields.remove("url");
        fields.remove("log");
        Ok(fields
            .into_iter()
            .map(|k| {
                let config = configuration.and_then(|c| c.sensor(k));
                let mut channel = Channel {
                    field: k.into(),
                    meaning: meaning(k),
                    unit: match k {
                        "msec" => Some("ms"),
                        "rpm" => Some("rpm"),
                        _ => None,
                    },
                    configured_label: config.and_then(|s| s.label).map(String::from),
                    sensor_type: config.and_then(|s| s.sensor_type).cloned(),
                    present: 0,
                    nulls: 0,
                    missing: 0,
                    numeric: 0,
                    min: None,
                    max: None,
                    equal_to: vec![],
                };
                for row in &rows {
                    match row.get(k) {
                        None => channel.missing += 1,
                        Some(Value::Null) => channel.nulls += 1,
                        Some(value) => {
                            channel.present += 1;
                            if let Some(n) = value.as_f64() {
                                channel.numeric += 1;
                                channel.min = Some(channel.min.map_or(n, |x| x.min(n)));
                                channel.max = Some(channel.max.map_or(n, |x| x.max(n)));
                            }
                        }
                    }
                }
                if (indexed(k, "rtd") || indexed(k, "tc"))
                    && channel.numeric == rows.len()
                    && rows.len() >= 2
                    && channel.min != channel.max
                {
                    for key in ["bt", "et", "inlet_temp", "drum_temp"] {
                        if rows
                            .iter()
                            .all(|r| r.get(key).and_then(Value::as_f64) == r[k].as_f64())
                        {
                            channel.equal_to.push(key.into());
                        }
                    }
                }
                channel
            })
            .collect())
    }
}

/// One original event and any named metadata fields at precisely the same instant.
#[derive(Debug, Serialize)]
pub struct EventObservation {
    pub sequence: usize,
    pub elapsed_ms: Option<i64>,
    pub code: Value,
    pub coincident_fields: Vec<&'static str>,
    pub raw: Value,
}
impl crate::adapter::Log {
    /// Retain the supplied order and unknown fields. Match recorded offsets exactly.
    pub fn timeline(&self) -> Result<Vec<EventObservation>, Error> {
        let meta = &self.meta;
        let mut offsets = Vec::new();
        if let Some(start) = meta.start_timestamp {
            offsets.push(("start_timestamp", 0));
            for (field, time) in [
                ("drop_timestamp", meta.drop_timestamp),
                ("end_timestamp", meta.end_timestamp),
                ("firstcrack_timestamp", meta.firstcrack_timestamp),
            ] {
                if let Some(t) = time {
                    let diff = t - start;
                    if diff.subsec_nanos() % 1_000_000 == 0 {
                        offsets.push((field, diff.num_milliseconds()))
                    }
                }
            }
        }
        for (field, ms) in [
            ("dryend_event_msec", meta.dryend_event_msec),
            ("firstcrack_event_msec", meta.firstcrack_event_msec),
        ] {
            if let Some(ms) = ms {
                offsets.push((field, ms))
            }
        }
        let events = match &meta.events {
            Value::Array(a) => a.as_slice(),
            Value::Null => &[],
            _ => return Err(Error::InvalidEvents),
        };
        Ok(events
            .iter()
            .enumerate()
            .map(|(sequence, raw)| {
                let elapsed_ms = raw["msec"].as_i64();
                EventObservation {
                    sequence,
                    elapsed_ms,
                    code: raw["type"].clone(),
                    raw: raw.clone(),
                    coincident_fields: offsets
                        .iter()
                        .filter_map(|&(k, v)| (Some(v) == elapsed_ms).then_some(k))
                        .collect(),
                }
            })
            .collect())
    }
}

/// Machine and profile associations observed in selected summaries.
/// Profile type codes are opaque. Missing profiles remain unassigned.
#[derive(Debug, Serialize)]
pub struct ProfileUse {
    pub machine_id: String,
    pub machine_name: Option<String>,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub profile_type: Value,
    pub roast_ids: Vec<String>,
    pub batches: Vec<Option<u64>>,
}
/// Group only the supplied records, preserving name and type changes.
pub fn catalog(roasts: &[Roast]) -> Vec<ProfileUse> {
    let mut groups = BTreeMap::new();
    for r in roasts {
        let kind = &r.profile["profile_type"];
        let key = (
            &r.machine_id,
            &r.machine_name,
            &r.profile_id,
            &r.profile_name,
            kind.to_string(),
        );
        let group = groups.entry(key).or_insert_with(|| ProfileUse {
            machine_id: r.machine_id.clone(),
            machine_name: r.machine_name.clone(),
            profile_id: r.profile_id.clone(),
            profile_name: r.profile_name.clone(),
            profile_type: kind.clone(),
            roast_ids: vec![],
            batches: vec![],
        });
        group.roast_ids.push(r.id.clone());
        group.batches.push(r.batch);
    }
    groups.into_values().collect()
}
