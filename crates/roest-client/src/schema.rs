//! Compare raw JSON response shapes without decoding the vendor model.
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Null,
    Boolean,
    Integer,
    Number,
    String,
    Array,
    Object,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct Field {
    pub types: BTreeSet<Kind>,
    pub present: usize,
    pub parents: usize,
}
#[derive(Debug, Serialize)]
pub struct Shape(pub BTreeMap<String, Field>);

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added,
    Missing,
    Types,
    NowOptional,
    NowRequired,
    NoObservations,
}

#[derive(Debug, Serialize)]
pub struct Drift {
    pub path: String,
    pub change: Change,
    pub before: Option<Field>,
    pub after: Option<Field>,
}

fn visit(
    v: &Value,
    path: &str,
    fields: &mut BTreeMap<String, Field>,
    parents: &mut BTreeMap<String, usize>,
) {
    let kind = match v {
        Value::Null => Kind::Null,
        Value::Bool(_) => Kind::Boolean,
        Value::Number(n) if n.is_f64() => Kind::Number,
        Value::Number(_) => Kind::Integer,
        Value::String(_) => Kind::String,
        Value::Array(_) => Kind::Array,
        Value::Object(_) => Kind::Object,
    };
    let field = fields.entry(path.to_owned()).or_default();
    field.present += 1;
    field.types.insert(kind);
    match v {
        Value::Array(items) => {
            let child = format!("{path}/*");
            for item in items {
                visit(item, &child, fields, parents);
            }
        }
        Value::Object(map) => {
            *parents.entry(path.to_owned()).or_default() += 1;
            for (name, value) in map {
                let key = name
                    .replace('~', "~0")
                    .replace('/', "~1")
                    .replace('*', "~2");
                visit(value, &format!("{path}/{key}"), fields, parents);
            }
        }
        _ => {}
    }
}

impl Shape {
    /// Aggregate all objects at each path. Values are discarded after inspection.
    pub fn parse(bytes: &[u8]) -> Result<Self, crate::Error> {
        let v: Value = serde_json::from_slice(bytes).map_err(|e| crate::Error::Decode {
            line: e.line(),
            column: e.column(),
        })?;
        let mut parents = BTreeMap::new();
        let mut fields = BTreeMap::new();
        visit(&v, "$", &mut fields, &mut parents);
        for (path, f) in &mut fields {
            f.parents = path
                .rsplit_once('/')
                .and_then(|(parent, key)| (key != "*").then(|| parents.get(parent)).flatten())
                .copied()
                .unwrap_or(f.present);
        }
        Ok(Self(fields))
    }
    /// Compare observed types and presence, independent of row counts.
    pub fn changes(&self, other: &Self) -> Vec<Drift> {
        let mut result = Vec::new();
        for path in self.0.keys().chain(other.0.keys()).collect::<BTreeSet<_>>() {
            let before = self.0.get(path);
            let after = other.0.get(path);
            let mut add = |change| {
                result.push(Drift {
                    path: path.clone(),
                    change,
                    before: before.cloned(),
                    after: after.cloned(),
                })
            };
            match (before, after) {
                (Some(a), Some(b)) => {
                    if a.types != b.types {
                        add(Change::Types)
                    }
                    match (a.present < a.parents, b.present < b.parents) {
                        (false, true) => add(Change::NowOptional),
                        (true, false) => add(Change::NowRequired),
                        _ => {}
                    }
                }
                (None, Some(_)) => add(Change::Added),
                (Some(_), None) => {
                    let empty = path.match_indices("/*").any(|(i, _)| {
                        other
                            .0
                            .get(&path[..i])
                            .is_some_and(|f| f.types.contains(&Kind::Array))
                            && !other.0.contains_key(&path[..i + 2])
                    });
                    add(if empty {
                        Change::NoObservations
                    } else {
                        Change::Missing
                    })
                }
                _ => unreachable!(),
            }
        }
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drift_is_structural() {
        let a = Shape::parse(br#"{"results":[{"bt":1,"x":true,"name":"private"}]}"#).unwrap();
        let b = Shape::parse(br#"{"results":[{"bt":"private","tc9":2},{"tc9":null}]}"#).unwrap();
        let d = a.changes(&b);
        assert!(
            d.iter()
                .any(|r| r.path == "$/results/*/bt" && r.change == Change::Types)
        );
        assert!(d.iter().any(|r| r.change == Change::NowOptional));
        assert!(
            d.iter()
                .any(|r| r.path == "$/results/*/tc9" && r.change == Change::Added)
        );
        assert!(d.iter().any(|r| r.change == Change::Missing));
        assert!(!serde_json::to_string(&d).unwrap().contains("private"));
        assert!(
            a.changes(&Shape::parse(br#"{"results":[]}"#).unwrap())
                .iter()
                .all(|r| r.change == Change::NoObservations)
        );
        assert!(a.changes(&a).is_empty());
        assert!(
            Shape::parse(br#"{"*/~":1}"#)
                .unwrap()
                .0
                .contains_key("$/~2~1~0")
        );
        assert!(Shape::parse(b"bad").is_err());
    }
}
