//! Read the profile snapshot recorded on a log, even during offline replay.
use crate::{Roast, adapter::Log};
use serde_json::Value;

/// Embedded profile data from roast time. No current profile request is made.
/// The meaning of numeric profile types and the unit of batch weight are unverified.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct ProfileSnapshot<'a> {
    pub id: Option<u64>,
    pub name: Option<&'a str>,
    pub profile_type: Option<&'a Value>,
    pub batch_weight: Option<f64>,
    pub reversed_drum_direction: Option<bool>,
    /// Complete snapshot, including unknown and null fields.
    pub raw: &'a Value,
}

impl<'a> ProfileSnapshot<'a> {
    /// Numeric source code when present. Unknown values remain in profile_type.
    pub fn type_code(&self) -> Option<i64> {
        self.profile_type?.as_i64()
    }
    /// Borrow a profile_data object. Null and non-object values have no view.
    pub fn from_value(raw: &'a Value) -> Option<Self> {
        raw.as_object()?;
        Some(Self {
            id: raw["id"].as_u64(),
            name: raw["name"].as_str(),
            profile_type: raw.get("profile_type").filter(|v| !v.is_null()),
            batch_weight: raw["batch_weight"].as_f64(),
            reversed_drum_direction: raw["reversed_drum_direction"].as_bool(),
            raw,
        })
    }
}

impl Log {
    /// Inspect profile_data on a summary or detail, independent of its profile link.
    pub fn profile_snapshot(&self) -> Option<ProfileSnapshot<'_>> {
        ProfileSnapshot::from_value(&self.meta.profile_data)
    }
}

impl Roast {
    /// The original embedded profile, without any overrides from the live API.
    pub fn profile_snapshot(&self) -> Option<ProfileSnapshot<'_>> {
        ProfileSnapshot::from_value(&self.profile)
    }
}
