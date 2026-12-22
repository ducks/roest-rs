//! Explicit source units. A missing declaration never implies a scale.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[default]
    Unknown,
    Celsius,
    Fahrenheit,
    Kelvin,
    CelsiusPerMinute,
    FahrenheitPerMinute,
    Gram,
    Kilogram,
    Ounce,
    Pound,
    Pascal,
    Kilopascal,
    Millibar,
    LitresPerMinute,
    CubicMetresPerHour,
    CubicFeetPerMinute,
    Percent,
    Rpm,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ConversionError {
    UnknownUnit,
    Incompatible,
    NotFinite,
}

impl std::fmt::Display for ConversionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnknownUnit => "unknown unit",
            Self::Incompatible => "incompatible dimensions",
            Self::NotFinite => "non-finite measurement",
        })
    }
}
impl std::error::Error for ConversionError {}

#[derive(PartialEq)]
enum Dimension {
    Temperature,
    Rate,
    Mass,
    Pressure,
    VolumeFlow,
    Ratio,
    Speed,
}
impl Unit {
    pub fn symbol(self) -> &'static str {
        use Unit::*;
        match self {
            Unknown => "?",
            Celsius => "°C",
            Fahrenheit => "°F",
            Kelvin => "K",
            CelsiusPerMinute => "°C/min",
            FahrenheitPerMinute => "°F/min",
            Gram => "g",
            Kilogram => "kg",
            Ounce => "oz",
            Pound => "lb",
            Pascal => "Pa",
            Kilopascal => "kPa",
            Millibar => "mbar",
            LitresPerMinute => "L/min",
            CubicMetresPerHour => "m³/h",
            CubicFeetPerMinute => "ft³/min",
            Percent => "%",
            Rpm => "rpm",
        }
    }
    // Base value = (input + offset) * scale. Rate changes have no offset.
    fn definition(self) -> Result<(Dimension, f64, f64), ConversionError> {
        use Dimension::*;
        use Unit::*;
        Ok(match self {
            Unknown => return Err(ConversionError::UnknownUnit),
            Celsius => (Temperature, 1., 0.),
            Fahrenheit => (Temperature, 5. / 9., -32.),
            Kelvin => (Temperature, 1., -273.15),
            CelsiusPerMinute => (Rate, 1., 0.),
            FahrenheitPerMinute => (Rate, 5. / 9., 0.),
            Gram => (Mass, 1., 0.),
            Kilogram => (Mass, 1000., 0.),
            Ounce => (Mass, 28.349523125, 0.),
            Pound => (Mass, 453.59237, 0.),
            Pascal => (Pressure, 1., 0.),
            Kilopascal => (Pressure, 1000., 0.),
            Millibar => (Pressure, 100., 0.),
            LitresPerMinute => (VolumeFlow, 1., 0.),
            CubicMetresPerHour => (VolumeFlow, 1000. / 60., 0.),
            CubicFeetPerMinute => (VolumeFlow, 28.316846592, 0.),
            Percent => (Ratio, 1., 0.),
            Rpm => (Speed, 1., 0.),
        })
    }
    pub fn convert(self, value: f64, to: Unit) -> Result<f64, ConversionError> {
        let (dimension, scale, offset) = self.definition()?;
        let (dest, factor, shift) = to.definition()?;
        if dimension != dest {
            return Err(ConversionError::Incompatible);
        }
        let converted = if self == to {
            value
        } else {
            (value + offset) * (scale / factor) - shift
        };
        if !value.is_finite() || !converted.is_finite() {
            return Err(ConversionError::NotFinite);
        }
        Ok(converted)
    }
}
/// Caller-supplied unit declarations keyed by normalized or custom channel name.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Units(pub BTreeMap<String, Unit>);
impl Units {
    pub fn unit(&self, field: &str) -> Unit {
        self.0.get(field).copied().unwrap_or_default()
    }
    /// Missing data remains missing. An undeclared non-null reading fails closed.
    pub fn convert(
        &self,
        field: &str,
        value: Option<f64>,
        to: Unit,
    ) -> Result<Option<f64>, ConversionError> {
        value.map(|v| self.unit(field).convert(v, to)).transpose()
    }
}
#[cfg(test)]
mod tests {
    use super::{Unit::*, *};
    #[test]
    fn conversions_preserve_dimensions() {
        for (a, x, b, y) in [
            (Celsius, 100., Fahrenheit, 212.),
            (Fahrenheit, 32., Kelvin, 273.15),
            (CelsiusPerMinute, 10., FahrenheitPerMinute, 18.),
            (Kilogram, 1., Gram, 1000.),
            (Pound, 1., Ounce, 16.),
            (Millibar, 10., Kilopascal, 1.),
            (LitresPerMinute, 1000., CubicMetresPerHour, 60.),
            (CubicFeetPerMinute, 1., LitresPerMinute, 28.316846592),
        ] {
            assert!((a.convert(x, b).unwrap() - y).abs() < 1e-9);
            assert!((b.convert(y, a).unwrap() - x).abs() < 1e-9);
        }
        assert!(Percent.convert(20., LitresPerMinute).is_err());
        assert!(Celsius.convert(0., CelsiusPerMinute).is_err());
        assert!(Gram.convert(f64::NAN, Gram).is_err());
        let units: Units = serde_json::from_str(r#"{"tc1":"celsius"}"#).unwrap();
        assert_eq!(
            units.convert("tc1", Some(0.), Fahrenheit).unwrap(),
            Some(32.)
        );
        assert_eq!(units.convert("tc9", None, Fahrenheit).unwrap(), None);
        assert_eq!(
            units.convert("tc9", Some(1.), Celsius),
            Err(ConversionError::UnknownUnit)
        );
    }
}
