use crate::Error;
use crate::model::*;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Page {
    pub count: u64,
    pub next: Option<String>,
    pub previous: Option<String>,
    pub current_page_no: u64,
    pub final_page_no: u64,
    pub page_list: Value,
    pub results: Vec<Log>,
}
#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Metadata {
    pub profile: Option<String>,
    pub profile_name: Option<String>,
    pub profile_data: Value,
    pub machine_name: Option<String>,
    pub start_timestamp: Option<Time>,
    pub end_timestamp: Option<Time>,
    pub drop_timestamp: Option<Time>,
    pub firstcrack_timestamp: Option<Time>,
    pub dryend_event_msec: Option<i64>,
    pub firstcrack_event_msec: Option<i64>,
    pub start_weight: Option<f64>,
    pub end_weight: Option<f64>,
    pub sensor_config: Value,
    pub events: Value,
    pub first_comment: Value,
    pub latest_cupping_score: Value,
    pub bean_name: Option<String>,
    pub inventory: Value,
}
#[derive(Deserialize)]
pub struct Log {
    pub id: u64,
    pub batch_no: Option<u64>,
    pub machine: String,
    #[serde(flatten)]
    pub meta: Metadata,
}
fn key(url: &str) -> &str {
    url.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
}
fn offset(start: Option<Time>, ms: Option<i64>) -> Option<Time> {
    start?.checked_add_signed(chrono::Duration::try_milliseconds(ms?)?)
}
impl Log {
    pub fn normalize(self) -> Roast {
        let m = self.meta;
        let mut r = Roast {
            id: self.id.to_string(),
            batch: self.batch_no,
            machine_id: key(&self.machine).into(),
            machine_name: m.machine_name,
            profile_id: m.profile.as_deref().map(|s| key(s).into()),
            profile_name: m
                .profile_name
                .or_else(|| m.profile_data["name"].as_str().map(String::from)),
            profile: m.profile_data,
            start: m.start_timestamp,
            end: m.end_timestamp,
            drop: m.drop_timestamp,
            first_crack: m.firstcrack_timestamp,
            dry_end: offset(m.start_timestamp, m.dryend_event_msec),
            first_crack_event: offset(m.start_timestamp, m.firstcrack_event_msec),
            green_weight: m.start_weight,
            roasted_weight: m.end_weight,
            coffee_name: m.bean_name,
            coffee: m.inventory,
            comments: m.first_comment,
            cupping_score: m.latest_cupping_score,
            sensor_config: m.sensor_config,
            events: m.events,
            metrics: Metrics::default(),
        };
        r.metrics = r.calculate();
        r
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Point {
    pub log: Option<String>,
    pub msec: Option<i64>,
    pub bt: Option<f64>,
    pub et: Option<f64>,
    pub drum_temp: Option<f64>,
    pub inlet_temp: Option<f64>,
    pub target: Option<f64>,
    pub heat: Option<f64>,
    pub fan: Option<f64>,
    pub airflow: Option<f64>,
    pub rpm: Option<f64>,
    pub air_pressure: Option<f64>,
    pub crack: Value,
    pub event_type: Value,
    #[serde(skip_serializing, rename = "url")]
    _url: Option<String>,
    #[serde(flatten)]
    pub channels: BTreeMap<String, Value>,
}
pub fn samples(id: u64, start: Option<Time>, points: Vec<Point>) -> Result<Vec<Sample>, Error> {
    let mut prev: Option<(i64, f64)> = None;
    points
        .into_iter()
        .enumerate()
        .map(|(sequence, p)| {
            if p.log.as_deref().is_some_and(|s| key(s).parse() != Ok(id)) {
                return Err(Error::Mismatch);
            }
            let current = p.msec.zip(p.bt);
            let rise = prev.zip(current).and_then(|((a, x), (b, y))| {
                let dt = b.checked_sub(a)?;
                (dt > 0).then(|| (y - x) * 60000. / dt as f64)
            });
            prev = current;
            Ok(Sample {
                sequence,
                elapsed_ms: p.msec,
                timestamp: offset(start, p.msec),
                bean_temperature: p.bt,
                environmental_temperature: p.et,
                drum_temperature: p.drum_temp,
                inlet_temperature: p.inlet_temp,
                target_temperature: p.target,
                heater_power: p.heat,
                fan: p.fan,
                airflow: p.airflow,
                drum_rpm: p.rpm,
                air_pressure: p.air_pressure,
                crack: p.crack,
                event_type: p.event_type,
                bean_rise_per_minute: rise,
                channels: p.channels,
            })
        })
        .collect()
}
