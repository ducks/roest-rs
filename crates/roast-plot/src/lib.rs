//! Standalone, deterministic telemetry plots. No scripts or external resources.
use anyhow::{Result, ensure};
use roast_core::{
    Record, Sample,
    units::{Unit, Units},
};
use std::fmt::Write;

fn label(s: &str) -> String {
    s.replace(
        |c: char| c.is_control() || matches!(c, '\u{ffff}' | '\u{fffe}'),
        " ",
    )
    .replace('&', "&amp;")
    .replace('<', "&lt;")
    .replace('>', "&gt;")
}
fn value(s: &Sample, name: &str) -> Option<f64> {
    match name {
        "bt" => s.bean_temperature,
        "et" => s.environmental_temperature,
        "drum" => s.drum_temperature,
        "inlet" => s.inlet_temperature,
        "target" => s.target_temperature,
        "power" => s.heater_power,
        "rpm" => s.drum_rpm,
        "fan" => s.fan,
        "airflow" => s.airflow,
        "pressure" => s.air_pressure,
        "ror" => s.bean_rise_per_minute,
        "crack" => s.crack.as_f64(),
        _ => s
            .channels
            .get(name.strip_prefix("raw:").unwrap_or(name))?
            .as_f64(),
    }
    .filter(|v| v.is_finite())
}
const INKS: [&str; 10] = [
    "#983416", "#146269", "#534397", "#ac6a01", "#175399", "#53752c", "#a23367", "#423a31",
    "#168876", "#785134",
];
fn extent(mut values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    let first = values.next()?;
    Some(values.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v))))
}
/// One panel per channel. All traces use elapsed seconds from their own start.
/// Annotations describe only the first record. Supply comparable source units.
pub fn render(records: &[Record<'_>], channels: &[&str]) -> Result<String> {
    render_with_units(records, channels, &[])
}
/// Supply one declaration map per record. Mixed scales are rejected. No implicit conversions.
pub fn render_with_units(
    records: &[Record<'_>],
    channels: &[&str],
    units: &[Units],
) -> Result<String> {
    ensure!(
        units.is_empty() || units.len() == records.len(),
        "expected one unit declaration per roast"
    );
    ensure!(
        !records.is_empty() && !channels.is_empty(),
        "select roasts and channels"
    );
    let (lo, hi) = extent(
        records
            .iter()
            .flat_map(|r| r.samples)
            .filter_map(|s| Some(s.elapsed_ms? as f64 / 1000.)),
    )
    .ok_or_else(|| anyhow::anyhow!("no timed samples"))?;
    let lo = lo.min(0.);
    let hi = hi.max(lo + 1.);
    let x = |t: f64| 90. + 900. * (t - lo) / (hi - lo);
    let r = records[0].roast;
    let markers = r.markers();
    let legend = 78 + records.len().div_ceil(5) * 22;
    let top = legend + 52 + markers.len().div_ceil(3) * 20;
    let height = top + channels.len() * 228 + 52;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1040 {height}" font-family="monospace" font-size="13" fill="#382e23"><rect width="100%" height="100%" fill="#fcf8ec"/><text x="30" y="30" font-size="18" font-weight="bold">ROAST RECORD   /   elapsed seconds</text>"##
    );
    for (i, r) in records.iter().enumerate() {
        let id = label(&r.roast.id);
        write!(
            svg,
            r#"<text x="{}" y="{}" fill="{}" font-weight="bold"><title>{id}</title>━ {}</text>"#,
            30 + i % 5 * 200,
            56 + i / 5 * 22,
            INKS[i % 10],
            label(&r.roast.id.chars().take(22).collect::<String>())
        )
        .unwrap();
    }
    let mut notes = String::from("Reference 01");
    let metrics = &r.metrics;
    for (phase, duration) in [
        ("drying", metrics.drying_ms),
        ("browning", metrics.browning_ms),
        ("development", metrics.development_ms),
    ] {
        if let Some(ms) = duration {
            write!(notes, "   {phase} {:.1}s", ms as f64 / 1000.).unwrap();
        }
    }
    write!(svg, r#"<text x="30" y="{legend}">{notes}</text>"#).unwrap();
    for (i, m) in markers.iter().enumerate() {
        let t = m.elapsed_ms as f64 / 1000.;
        let text = format!("{} {t:.1}s ({:?})", m.kind.label(), m.provenance);
        write!(
            svg,
            r#"<text x="{}" y="{}">{text}</text>"#,
            30 + i % 3 * 328,
            legend + 20 + i / 3 * 20
        )
        .unwrap();
        if (lo..=hi).contains(&t) {
            write!(svg,r#"<path d="M{:.2} {}v{}" stroke="{}" stroke-dasharray="4 4"><title>{text}</title></path>"#,x(t),top,channels.len()*228-52,INKS[0]).unwrap();
        }
    }
    for (i, &name) in channels.iter().enumerate() {
        let base = (top + i * 228) as f64;
        let (min, max) = extent(
            records
                .iter()
                .flat_map(|r| r.samples)
                .filter(|s| s.elapsed_ms.is_some())
                .filter_map(|s| value(s, name)),
        )
        .ok_or_else(|| anyhow::anyhow!("no timed numeric values for {name}"))?;
        ensure!((max - min).is_finite(), "channel range too large");
        let field = match name {
            "bt" => "bean_temperature",
            "et" => "environmental_temperature",
            "drum" => "drum_temperature",
            "inlet" => "inlet_temperature",
            "target" => "target_temperature",
            "power" => "heater_power",
            "rpm" => "drum_rpm",
            "pressure" => "air_pressure",
            "ror" => "bean_rise_per_minute",
            _ => name.strip_prefix("raw:").unwrap_or(name),
        };
        let declared = units.first().map(|u| u.unit(field)).unwrap_or_default();
        ensure!(
            units.iter().all(|u| u.unit(field) == declared),
            "mixed units for {name}"
        );
        let unit = match (declared, name) {
            (Unit::Unknown, "rpm") => "rpm",
            (Unit::Unknown, "ror") => "source units/min",
            (Unit::Unknown, _) => "source units",
            (u, _) => u.symbol(),
        };
        write!(
            svg,
            r#"<text x="90" y="{}" font-weight="bold">{} / {unit}</text>"#,
            base - 12.0,
            label(name)
        )
        .unwrap();
        for j in 0..=10 {
            let a = j as f64 / 10.;
            let px = 90. + 900. * a;
            write!(svg,r##"<path d="M{px} {base}v176" stroke="#e4dccb"/><text x="{px}" y="{}" text-anchor="middle">{:.1}</text>"##,base+194.,lo+(hi-lo)*a).unwrap();
        }
        for j in 0..=4 {
            if min == max && j != 2 {
                continue;
            }
            let py = base + 44. * j as f64;
            write!(svg,r##"<path d="M90 {py}h900" stroke="#ddd4bf"/><text x="80" y="{}" text-anchor="end">{:.2}</text>"##,py+4.,max-(max-min)*(j as f64/4.)).unwrap();
        }
        for (k, rec) in records.iter().enumerate() {
            let mut path = String::new();
            let mut prev = None;
            for s in rec.samples {
                let Some((ms, v)) = s.elapsed_ms.zip(value(s, name)) else {
                    prev = None;
                    continue;
                };
                let px = x(ms as f64 / 1000.);
                let py = base
                    + if max == min {
                        88.
                    } else {
                        176. * ((max - v) / (max - min))
                    };
                if prev.is_none_or(|p| p > ms) {
                    write!(path, "M{px:.2} {py:.2}l0 0").unwrap()
                } else {
                    write!(path, "L{px:.2} {py:.2}").unwrap()
                }
                prev = Some(ms);
            }
            write!(svg,r#"<path d="{path}" fill="none" stroke="{}" stroke-width="1.6" stroke-linecap="round"><title>{}</title></path>"#,INKS[k%10],label(&rec.roast.id)).unwrap();
        }
    }
    svg.push_str("</svg>");
    Ok(svg)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gaps_duplicates_and_escaping() {
        let roast = roast_core::Roast {
            id: "<script>&".into(),
            ..Default::default()
        };
        let samples = [Some(1.), None, Some(2.), Some(3.)].map(|bean_temperature| Sample {
            bean_temperature,
            elapsed_ms: Some(0),
            ..Default::default()
        });
        let rs = [Record::new(&roast, &samples), Record::new(&roast, &samples)];
        let svg = render(&rs, &["bt"]).unwrap();
        assert!(svg.contains("&lt;script&gt;&amp;"));
        assert_eq!(svg.matches("l0 0").count(), 4);
        assert_eq!(svg.matches("L90.00").count(), 2);
        let c = Units([("bean_temperature".into(), Unit::Celsius)].into());
        let f = Units([("bean_temperature".into(), Unit::Fahrenheit)].into());
        assert!(render_with_units(&rs, &["bt"], &[c.clone(), f]).is_err());
        assert!(
            render_with_units(&rs, &["bt"], &[c.clone(), c])
                .unwrap()
                .contains("°C")
        );
        assert!(render(&rs, &["missing"]).is_err());
    }
}
