//! Artisan compatibility for ROEST captures.
pub use roast_formats::artisan::*;
impl crate::Capture {
    pub fn artisan(&self, mode: Scale) -> anyhow::Result<Conversion> {
        convert(self.record(), mode)
    }
}
