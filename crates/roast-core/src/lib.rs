//! Neutral coffee roasting records and borrowed telemetry, independent of I/O.
pub mod events;
pub mod model;
pub mod profile;
pub mod sensors;
pub mod source;
pub mod units;
pub use model::{Metrics, Roast, Sample, Time};
pub use profile::ProfileSnapshot;
pub use sensors::{Sensor, SensorConfig};

/// A zero-copy view over a roast and its samples, regardless of their source.
#[derive(Clone, Copy, Debug)]
pub struct Record<'a> {
    pub roast: &'a Roast,
    pub samples: &'a [Sample],
}

impl<'a> Record<'a> {
    pub fn new(roast: &'a Roast, samples: &'a [Sample]) -> Self {
        Self { roast, samples }
    }
}
