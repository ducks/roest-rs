use crate::adapter::Log;
pub use roast_core::profile::ProfileSnapshot;

impl Log {
    /// Inspect profile_data on a summary or detail, independent of its profile link.
    pub fn profile_snapshot(&self) -> Option<ProfileSnapshot<'_>> {
        ProfileSnapshot::from_value(&self.meta.profile_data)
    }
}
