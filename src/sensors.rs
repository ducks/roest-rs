//! Borrowed views of ROEST sensor configuration. No telemetry or network
//! request is needed. All original fields remain accessible through `raw`.
use crate::{Roast, adapter::Log};
use serde_json::Value;

/// Machine capabilities recorded at the time of a roast. An omitted flag
/// differs from an explicit false. Counts do not imply channel numbering.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct SensorConfig<'a> {
    pub has_inlet: Option<bool>,
    pub has_drum: Option<bool>,
    pub has_pressure: Option<bool>,
    pub has_flow_rate: Option<bool>,
    pub has_reversible_drum: Option<bool>,
    pub rtd_count: Option<u64>,
    pub tc_count: Option<u64>,
    pub raw: &'a Value,
}

/// One named entry in `enabled_sensors`. Type codes have no assumed meaning.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Sensor<'a> {
    pub name: &'a str,
    pub label: Option<&'a str>,
    pub sensor_type: Option<&'a Value>,
    pub order: Option<i64>,
    pub color: Option<&'a str>,
    pub raw: &'a Value,
}

impl<'a> SensorConfig<'a> {
    /// Borrow an existing configuration object. Missing or non-object
    /// configurations have no view. Unknown fields remain in the original JSON.
    pub fn from_value(raw: &'a Value) -> Option<Self> {
        let obj = raw.as_object()?;
        let flag = |key: &str| obj.get(key).and_then(Value::as_bool);
        Some(Self {
            has_inlet: flag("has_inlet"),
            has_drum: flag("has_drum"),
            has_pressure: flag("has_pressure"),
            has_flow_rate: flag("has_flow_rate"),
            has_reversible_drum: flag("has_reversible_drum"),
            rtd_count: raw["rtd_count"].as_u64(),
            tc_count: raw["tc_count"].as_u64(),
            raw,
        })
    }

    /// Iterate named entries in source order. Unnamed entries remain in `raw`.
    pub fn enabled_sensors(&self) -> impl Iterator<Item = Sensor<'a>> + 'a {
        self.raw["enabled_sensors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|raw| {
                let name = raw["name"].as_str()?;
                if name.trim().is_empty() {
                    return None;
                }
                Some(Sensor {
                    name,
                    label: raw["label"].as_str().filter(|s| !s.trim().is_empty()),
                    sensor_type: raw.get("sensor_type").filter(|v| !v.is_null()),
                    order: raw["order"].as_i64(),
                    color: raw["color"].as_str(),
                    raw,
                })
            })
    }

    /// Look up the first matching channel, using the exact source identifier.
    pub fn sensor(&self, name: &str) -> Option<Sensor<'a>> {
        self.enabled_sensors().find(|s| s.name == name)
    }

    /// Only an explicit nonblank label qualifies. Equal readings never supply a label.
    pub fn label(&self, name: &str) -> Option<&'a str> {
        self.sensor(name)?.label
    }
}

impl Log {
    /// Read the configuration in a listing summary or detail response.
    ///
    /// ```
    /// use roest_rs::Response;
    /// use roest_rs::adapter::Log;
    /// let log = Response::<Log>::parse(include_bytes!("../tests/fixtures/log.json").to_vec())?.value;
    /// let config = log.sensor_config().unwrap();
    /// assert_eq!(config.label("tc0"), Some("Drum"));
    /// assert_eq!(config.label("rtd2"), None);
    /// # Ok::<(), roest_rs::Error>(())
    /// ```
    pub fn sensor_config(&self) -> Option<SensorConfig<'_>> {
        SensorConfig::from_value(&self.meta.sensor_config)
    }
}

impl Roast {
    /// Borrow ROEST configuration without altering the normalized record or export.
    pub fn sensor_config(&self) -> Option<SensorConfig<'_>> {
        SensorConfig::from_value(&self.sensor_config)
    }
}
