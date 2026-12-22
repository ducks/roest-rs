//! Portable event markers. Unrecognized source events remain in Roast::events.
use crate::{Roast, Time};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Charge,
    TurningPoint,
    Yellowing,
    DryEnd,
    FirstCrack,
    FirstCrackEnd,
    SecondCrack,
    SecondCrackEnd,
    Drop,
    CoolEnd,
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Charge => "Charge",
            Self::TurningPoint => "Turning point",
            Self::Yellowing => "Yellowing",
            Self::DryEnd => "Dry end",
            Self::FirstCrack => "First crack",
            Self::FirstCrackEnd => "First crack end",
            Self::SecondCrack => "Second crack",
            Self::SecondCrackEnd => "Second crack end",
            Self::Drop => "Drop",
            Self::CoolEnd => "Cooling end",
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    Recorded,
    Manual,
    Inferred,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Marker {
    pub kind: Kind,
    pub elapsed_ms: i64,
    pub provenance: Provenance,
    /// Source field, manual annotation or method used to derive the marker.
    pub source: String,
}
impl Marker {
    pub fn timestamp(&self, start: Time) -> Option<Time> {
        start.checked_add_signed(chrono::Duration::try_milliseconds(self.elapsed_ms)?)
    }
}
impl Roast {
    /// Read explicit named markers and normalized timestamps. The start of
    /// recording alone is only a candidate for charge. No numeric codes are interpreted.
    pub fn markers(&self) -> Vec<Marker> {
        let mut markers = Vec::new();
        for item in self.events.as_array().into_iter().flatten() {
            if let Ok(m) = serde_json::from_value::<Marker>(item.clone()) {
                markers.push(m);
            } else if let (Some(name), Some(t)) =
                (item["name"].as_str(), item["elapsed_ms"].as_i64())
                && item.get("provenance").is_none()
                && let Ok(kind) = serde_json::from_value(name.into())
            {
                markers.push(Marker {
                    kind,
                    elapsed_ms: t,
                    provenance: Provenance::Recorded,
                    source: "events.name".into(),
                });
            }
        }
        if let Some(start) = self.start {
            if !markers.iter().any(|m| m.kind == Kind::Charge) {
                markers.push(Marker {
                    kind: Kind::Charge,
                    elapsed_ms: 0,
                    provenance: Provenance::Inferred,
                    source: "start".into(),
                });
            }
            for (kind, at, source) in [
                (Kind::DryEnd, self.dry_end, "dry_end"),
                (Kind::FirstCrack, self.first_crack, "first_crack"),
                (
                    Kind::FirstCrack,
                    self.first_crack_event,
                    "first_crack_event",
                ),
                (Kind::Drop, self.drop, "drop"),
            ] {
                let Some(at) = at else { continue };
                let dt = at - start;
                let t = dt.num_milliseconds();
                if dt.subsec_nanos() % 1_000_000 == 0
                    && !markers.iter().any(|m| m.kind == kind && m.elapsed_ms == t)
                {
                    markers.push(Marker {
                        kind,
                        elapsed_ms: t,
                        provenance: Provenance::Recorded,
                        source: source.into(),
                    });
                }
            }
        }
        markers.sort_by_key(|m| m.elapsed_ms);
        markers
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn respects_known_sources_and_distinct_events() {
        let start = "2026-01-01T12:00:00Z".parse::<Time>().unwrap();
        let r = Roast {
            start: Some(start),
            first_crack: Some(start + chrono::Duration::seconds(20)),
            first_crack_event: Some(start + chrono::Duration::seconds(21)),
            end: Some(start + chrono::Duration::seconds(25)),
            events: serde_json::json!([{"type":42,"msec":100},{"name":"dry_end","elapsed_ms":1000},
            {"kind":"yellowing","elapsed_ms":1000,"provenance":"manual","source":"operator"}]),
            ..Default::default()
        };
        let ms = r.markers();
        assert_eq!(ms.len(), 5);
        assert_eq!(ms[0].provenance, Provenance::Inferred);
        assert_eq!(ms[1].kind, Kind::DryEnd);
        assert_eq!(ms[2].kind, Kind::Yellowing);
        assert_eq!(ms[2].provenance, Provenance::Manual);
        assert_eq!(ms[3].timestamp(start), r.first_crack);
        assert_eq!(ms[4].timestamp(start), r.first_crack_event);
        assert_eq!(r.events[0]["type"], 42);
    }
}
