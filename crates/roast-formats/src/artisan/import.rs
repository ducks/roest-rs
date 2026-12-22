//! Read a restricted subset of Artisan's Python-literal and JSON files.
//! No execution, imports, evaluation, or external interpreter.
use super::{Profile, Scale};
use anyhow::{Context, Result, bail, ensure};
use roast_core::{Roast, Sample};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::DirBuilderExt, path::Path};

/// Native Artisan input has no ROEST log or machine identifier.
pub struct Imported {
    pub roast: Roast,
    pub samples: Vec<Sample>,
    pub scale: Scale,
    pub original: Vec<u8>,
}

fn literal(input: &str) -> Result<String> {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                let mut text = String::new();
                loop {
                    let v = chars.next().context("unterminated string")?;
                    if v == c {
                        break;
                    }
                    if v != '\\' {
                        text.push(v);
                        continue;
                    }
                    let escaped = chars.next().context("missing escape")?;
                    text.push(match escaped {
                        '\'' | '"' | '\\' | '/' => escaped,
                        'r' => '\r',
                        'n' => '\n',
                        't' => '\t',
                        'b' => '\x08',
                        'f' => '\x0c',
                        'a' => '\x07',
                        'v' => '\x0b',
                        'x' | 'u' | 'U' => {
                            let mut code = 0;
                            for _ in 0..match escaped {
                                'x' => 2,
                                'u' => 4,
                                _ => 8,
                            } {
                                code = code * 16
                                    + chars
                                        .next()
                                        .and_then(|d| d.to_digit(16))
                                        .context("invalid character escape")?;
                            }
                            char::from_u32(code).context("invalid Unicode scalar")?
                        }
                        _ => bail!("unsupported Artisan string escape"),
                    });
                }
                out.push_str(&serde_json::to_string(&text)?);
            }
            'T' | 'F' | 'N' => {
                let (word, json) = match c {
                    'T' => ("rue", "true"),
                    'F' => ("alse", "false"),
                    _ => ("one", "null"),
                };
                ensure!(
                    word.chars().all(|ch| Some(ch) == chars.next()),
                    "invalid literal"
                );
                out.push_str(json);
            }
            '(' => out.push('['),
            ')' => out.push(']'),
            _ => out.push(c),
        }
    }
    Ok(out)
}

fn ms(t: f64) -> Result<i64> {
    let n = (t * 1000.).round();
    ensure!(n.abs() < i64::MAX as f64, "time outside millisecond range");
    Ok(n as i64)
}
fn reading(v: f64) -> Option<f64> {
    (v != -1.).then_some(v)
}

impl Imported {
    /// Borrow this profile for analysis or conversion without an adapter.
    pub fn record(&self) -> roast_core::Record<'_> {
        roast_core::Record::new(&self.roast, &self.samples)
    }

    /// Preserve all input bytes and sample order. Time is relative to charge
    /// when marked, otherwise relative to the recording origin.
    pub fn from_alog(original: Vec<u8>) -> Result<Self> {
        let input = std::str::from_utf8(&original)?.trim_start_matches('\u{feff}');
        let p = match Profile::from_json(input.as_bytes()) {
            Ok(p) => p,
            Err(_) => Profile::from_json(literal(input)?.as_bytes())
                .map_err(|_| anyhow::anyhow!("invalid Artisan profile or unsupported literal"))?,
        };
        let hash = format!("{:x}", Sha256::digest(&original));
        let id = format!("artisan-{hash}");
        let index = |i: usize| {
            usize::try_from(p.timeindex[i])
                .ok()
                .filter(|&n| i == 0 || n != 0)
        };
        let charge = index(0).map(|n| p.timex[n]);
        let origin = charge.unwrap_or(0.);
        let epoch = p
            .roastepoch
            .map(|s| chrono::DateTime::from_timestamp(s, 0).context("invalid recording epoch"))
            .transpose()?;
        let mut samples = Vec::with_capacity(p.timex.len());
        for (i, t) in p.timex.iter().enumerate() {
            let timestamp = epoch
                .map(|e| -> Result<_> {
                    e.checked_add_signed(
                        chrono::Duration::try_milliseconds(ms(*t)?).context("invalid offset")?,
                    )
                    .context("timestamp overflow")
                })
                .transpose()?;
            samples.push(Sample {
                sequence: i,
                elapsed_ms: Some(ms(*t - origin)?),
                timestamp,
                bean_temperature: reading(p.temp2[i]),
                environmental_temperature: reading(p.temp1[i]),
                drum_temperature: None,
                inlet_temperature: None,
                target_temperature: None,
                heater_power: None,
                fan: None,
                airflow: None,
                drum_rpm: None,
                air_pressure: None,
                crack: Value::Null,
                event_type: Value::Null,
                bean_rise_per_minute: None,
                channels: Default::default(),
            });
        }
        let stamp = |i| index(i).and_then(|n| samples[n].timestamp);
        let names = [
            "charge",
            "dry_end",
            "first_crack",
            "first_crack_end",
            "second_crack",
            "second_crack_end",
            "drop",
            "cool_end",
        ];
        let events: Vec<_> = names
            .iter()
            .enumerate()
            .filter_map(|(i, name)| {
                let n = index(i)?;
                Some(json!({"name":name,"sequence":n,"elapsed_ms":samples[n].elapsed_ms}))
            })
            .collect();
        let mut roast = Roast {
            id,
            batch: p.roastbatchnr,
            machine_id: String::new(),
            machine_name: None,
            profile_id: None,
            profile_name: Some(p.title),
            profile: json!({"source":"artisan","mode":p.mode,"time_origin":if charge.is_some(){"charge"}else{"recording"}}),
            start: stamp(0),
            end: stamp(6),
            drop: stamp(6),
            first_crack: stamp(2),
            dry_end: stamp(1),
            first_crack_event: None,
            green_weight: None,
            roasted_weight: None,
            coffee_name: None,
            coffee: json!({"beans":p.beans}),
            comments: Value::Null,
            cupping_score: Value::Null,
            sensor_config: Value::Null,
            events: events.into(),
            metrics: Default::default(),
        };
        roast.metrics = roast.calculate();
        Ok(Self {
            roast,
            samples,
            scale: p.mode,
            original,
        })
    }

    /// Write a new private directory. The content-derived ID is stable across imports.
    pub fn write(&self, out: &Path) -> Result<()> {
        fs::DirBuilder::new().mode(0o700).create(out)?;
        fs::write(out.join("original.alog"), &self.original)?;
        fs::write(out.join("roast.json"), serde_json::to_vec(&self.roast)?)?;
        fs::write(out.join("samples.json"), serde_json::to_vec(&self.samples)?)?;
        fs::write(
            out.join("manifest.json"),
            serde_json::to_vec_pretty(&json!({
                "source":"artisan","schema":1,"temperature_scale":self.scale,"samples":self.samples.len(),
                "original_sha256":format!("{:x}",Sha256::digest(&self.original))
            }))?,
        )?;
        Ok(())
    }
}

impl roast_core::source::ImportedRecord for Imported {
    fn record(&self) -> roast_core::Record<'_> {
        self.record()
    }
    fn originals(&self) -> impl Iterator<Item = (&str, &[u8])> {
        std::iter::once(("original.alog", self.original.as_slice()))
    }
}

/// Explicit local files only. IDs are checked again when a file is read.
pub struct Profiles(pub Vec<std::path::PathBuf>);
impl roast_core::source::Source for Profiles {
    type Query = ();
    type Item = Imported;
    type Error = anyhow::Error;
    fn namespace(&self) -> &str {
        "artisan"
    }
    async fn discover(&self, _: &()) -> Result<roast_core::source::Discovery> {
        let mut roasts = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for path in &self.0 {
            let r = Imported::from_alog(fs::read(path)?)?.roast;
            if seen.insert(r.id.clone()) {
                roasts.push(r)
            }
        }
        Ok(roast_core::source::Discovery {
            roasts,
            truncated: false,
            original_pages: vec![],
        })
    }
    async fn import(&self, id: &str) -> Result<Imported> {
        for path in &self.0 {
            let bytes = fs::read(path)?;
            if format!("artisan-{:x}", Sha256::digest(&bytes)) == id {
                return Imported::from_alog(bytes);
            }
        }
        bail!("selected Artisan profile missing or modified")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_roundtrip_and_guards() {
        let raw=br#"{'mode':'F','title':"Don's True", 'beans':'caf\xe9', 'timex':[0.0,1.25,2.25,3.25,4.25],'temp1':[1,2,3,4,5],'temp2':[-1,4,5,6,7],'timeindex':[1,2,3,0,0,0,4,0],'roastepoch':10000,'extras':[None,False,True]}"#;
        let a = Imported::from_alog(raw.to_vec()).unwrap();
        assert_eq!(a.scale, Scale::F);
        assert_eq!(a.roast.coffee["beans"], "café");
        assert_eq!(a.samples[0].elapsed_ms, Some(-1250));
        assert_eq!(a.samples[0].bean_temperature, None);
        assert_eq!(a.roast.metrics.duration_ms, Some(3000));
        assert_eq!(a.roast.metrics.development_ms, Some(1000));
        assert_eq!(a.roast.profile_name.as_deref(), Some("Don's True"));
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("import");
        a.write(&dest).unwrap();
        assert!(a.write(&dest).is_err());
        assert_eq!(fs::read(dest.join("original.alog")).unwrap(), raw);
        assert!(Imported::from_alog(b"{'bad':call()}".to_vec()).is_err());
    }
}
