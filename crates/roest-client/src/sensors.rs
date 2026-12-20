use crate::adapter::Log;
pub use roast_core::sensors::{Sensor, SensorConfig};

impl Log {
    /// Read the configuration in a listing summary or detail response.
    ///
    /// ```
    /// use roest_client::Response;
    /// use roest_client::adapter::Log;
    /// let log = Response::<Log>::parse(include_bytes!("../tests/fixtures/log.json").to_vec())?.value;
    /// let config = log.sensor_config().unwrap();
    /// assert_eq!(config.label("tc0"), Some("Drum"));
    /// assert_eq!(config.label("rtd2"), None);
    /// # Ok::<(), roest_client::Error>(())
    /// ```
    pub fn sensor_config(&self) -> Option<SensorConfig<'_>> {
        SensorConfig::from_value(&self.meta.sensor_config)
    }
}
