//! Times are UTC, offsets and durations milliseconds. Sensor magnitudes
//! stay in source units unless a unit is explicit in the field name.
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
pub type Time = DateTime<Utc>;

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Roast {
    pub id: String,
    pub batch: Option<u64>,
    pub machine_id: String,
    pub machine_name: Option<String>,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub profile: Value,
    pub start: Option<Time>,
    pub end: Option<Time>,
    pub drop: Option<Time>,
    pub dry_end: Option<Time>,
    pub first_crack: Option<Time>,
    pub first_crack_event: Option<Time>,
    pub green_weight: Option<f64>,
    pub roasted_weight: Option<f64>,
    pub coffee_name: Option<String>,
    pub coffee: Value,
    pub comments: Value,
    pub cupping_score: Value,
    pub sensor_config: Value,
    pub events: Value,
    pub metrics: Metrics,
}
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Metrics {
    pub duration_ms: Option<i64>,
    pub drying_ms: Option<i64>,
    pub browning_ms: Option<i64>,
    pub development_ms: Option<i64>,
    pub development_ratio: Option<f64>,
    pub weight_loss: Option<f64>,
    pub weight_loss_ratio: Option<f64>,
}
fn interval(a: Option<Time>, b: Option<Time>) -> Option<i64> {
    let delta = b? - a?;
    (delta >= chrono::Duration::zero()).then(|| delta.num_milliseconds())
}
impl Roast {
    pub fn calculate(&self) -> Metrics {
        let finish = self.drop.or(self.end);
        let fc = self.first_crack.or(self.first_crack_event);
        let duration_ms = interval(self.start, finish);
        let development_ms = interval(fc, finish).filter(|v| duration_ms.is_none_or(|d| *v <= d));
        let drying_ms = interval(self.start, self.dry_end).filter(|v| {
            interval(self.start, fc)
                .or(duration_ms)
                .is_none_or(|d| *v <= d)
        });
        let weight_loss = self
            .green_weight
            .zip(self.roasted_weight)
            .filter(|(g, r)| *g > 0. && *r >= 0.)
            .map(|(g, r)| g - r);
        Metrics {
            duration_ms,
            drying_ms,
            browning_ms: drying_ms.and_then(|_| interval(self.dry_end, fc)),
            development_ms,
            development_ratio: development_ms
                .zip(duration_ms)
                .filter(|(_, d)| *d > 0)
                .map(|(v, d)| v as f64 / d as f64),
            weight_loss,
            weight_loss_ratio: weight_loss.zip(self.green_weight).map(|(v, g)| v / g),
        }
    }
}
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Sample {
    pub sequence: usize,
    pub elapsed_ms: Option<i64>,
    pub timestamp: Option<Time>,
    pub bean_temperature: Option<f64>,
    pub environmental_temperature: Option<f64>,
    pub drum_temperature: Option<f64>,
    pub inlet_temperature: Option<f64>,
    /// Legacy schema 1 name for the source target. Depending on the profile,
    /// this may be a power setpoint. Do not assume a temperature unit.
    pub target_temperature: Option<f64>,
    pub heater_power: Option<f64>,
    pub fan: Option<f64>,
    pub airflow: Option<f64>,
    /// Legacy schema 1 name for the agitator drive speed in RPM.
    pub drum_rpm: Option<f64>,
    pub air_pressure: Option<f64>,
    pub crack: Value,
    pub event_type: Value,
    pub bean_rise_per_minute: Option<f64>,
    pub channels: BTreeMap<String, Value>,
}

impl Sample {
    /// Finite numeric value in source units. Prefix raw fields with raw: to bypass aliases.
    pub fn numeric(&self, name: &str) -> Option<f64> {
        match name {
            "bt" => self.bean_temperature,
            "et" => self.environmental_temperature,
            "drum" => self.drum_temperature,
            "inlet" => self.inlet_temperature,
            "target" => self.target_temperature,
            "power" => self.heater_power,
            "rpm" => self.drum_rpm,
            "fan" => self.fan,
            "airflow" => self.airflow,
            "pressure" => self.air_pressure,
            "ror" => self.bean_rise_per_minute,
            "crack" => self.crack.as_f64(),
            _ => self
                .channels
                .get(name.strip_prefix("raw:").unwrap_or(name))?
                .as_f64(),
        }
        .filter(|v| v.is_finite())
    }
}
