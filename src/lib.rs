//! Read-only ROEST adapter, neutral records and local storage.
//!
//! Load a record without contacting the API.
//! ```no_run
//! use roest_rs::Capture;
//! use std::path::Path;
//!
//! let capture = Capture::replay(Path::new("data/export/raw"), 2)?;
//! println!("{} measurements", capture.samples.len());
//! # Ok::<(), roest_rs::Error>(())
//! ```
//!
//! Fetch one selected roast using environment configuration.
//! ```no_run
//! use roest_rs::{Api, Capture, Error};
//!
//! async fn load(id: u64) -> Result<Capture, Error> {
//!     let api = Api::from_env()?;
//!     Capture::fetch(&api, id).await
//! }
//! ```
//!
//! Discover summaries without downloading telemetry.
//! ```no_run
//! use roest_rs::{Api, Error, RoastQuery, Selection};
//! async fn list(api: &Api, machine: u64) -> Result<Selection, Error> {
//!     RoastQuery::new(machine).batches(3..=4).max_pages(2).list(api).await
//! }
//! ```
//!
//! Disable default features to omit the CLI and SQLite. The optional
//! `sqlite` feature provides a local cache without requiring the CLI.
pub mod adapter;
#[cfg(feature = "analysis")]
pub mod analysis;
pub mod api;
#[cfg(feature = "artisan")]
pub mod artisan;
pub mod dataset;
mod error;
#[cfg(feature = "formats")]
pub mod formats;
pub mod model;
pub mod observations;
pub mod profile;
pub use profile::ProfileSnapshot;
mod query;
pub mod resources;
pub use api::{Api, Response};
pub use dataset::Capture;
pub use error::Error;
pub use model::{Metrics, Roast, Sample};
pub use query::{RoastQuery, SelectedPage, Selection};
pub mod schema;
pub mod sensors;
pub use sensors::{Sensor, SensorConfig};
