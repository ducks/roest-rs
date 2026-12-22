//! Printable HTML without scripts, external assets, or raw source payloads.
use anyhow::{Result, ensure};
use roast_core::Record;
use std::fmt::Write;

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn text(s: Option<&str>) -> String {
    escape(s.filter(|v| !v.trim().is_empty()).unwrap_or("—"))
}
fn number(v: Option<f64>, scale: f64) -> String {
    v.map(|n| n * scale)
        .filter(|n| n.is_finite())
        .map_or("—".into(), |n| format!("{n:.2}"))
}
const HEAD: &str = r##"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Roast laboratory · comparative record</title>
<style>
*{box-sizing:border-box}body{max-width:1100px;margin:auto;padding:3vw;color:#35271c;background:#fcf8ec;font:14px/1.5 monospace}
header,footer{border-block:2px solid;display:flex;justify-content:space-between;padding:8px 0;letter-spacing:.11em}
h1{font:normal clamp(34px,5vw,64px)/1 Georgia,serif;margin:.6em 0}
h2{font-size:15px;color:#903713;border-bottom:2px solid;letter-spacing:.1em;text-transform:uppercase;margin:28px 0 0}
div{overflow:auto}table{width:100%;border-collapse:collapse;font-variant-numeric:tabular-nums}
th,td{text-align:right;border-bottom:1px solid #b7a991;padding:7px 5px;overflow-wrap:anywhere}
td:first-child,th:first-child{text-align:left}th{font-size:.9em}tr{break-inside:avoid}
tbody tr:hover{background:#efe6ce}p{font-size:.92em}svg{width:100%;height:auto}figure{margin:1rem 0;break-inside:avoid}
footer{margin-top:2em} @page{margin:13mm}
@media print{body{padding:0;background:white;font-size:10px}h1{font-size:32px}h2{break-after:avoid;font-size:12px;margin:14px 0 0}
div{overflow:visible}th,td{padding:4px 2px}svg{max-height:220mm}section{break-before:page}}
</style></head><body>"##;

/// Use the first roast as the reference. Compare records with compatible units.
pub fn render(records: &[Record<'_>], channels: &[&str]) -> Result<String> {
    ensure!(
        !records.is_empty() && !channels.is_empty(),
        "select records and channels"
    );
    let mut html = String::from(HEAD);
    write!(
        html,
        "<header><b>ROAST LABORATORY</b><span>{:02} RECORDS</span></header><h1>Comparative roast record</h1>",
        records.len()
    )?;
    html.push_str("<h2>01 / Specimens</h2><div><table><thead><tr><th>Log</th><th>Batch</th><th>UTC start</th><th>Machine</th><th>Profile</th><th>Coffee</th><th>Samples</th></tr></thead><tbody>");
    for rec in records {
        let r = rec.roast;
        write!(
            html,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&r.id),
            r.batch.map_or("—".into(), |n| n.to_string()),
            r.start
                .map_or("—".into(), |t| t.format("%Y-%m-%d %H:%M:%S").to_string()),
            text(r.machine_name.as_deref().or(Some(&r.machine_id))),
            text(r.profile_name.as_deref().or(r.profile_id.as_deref())),
            text(r.coffee_name.as_deref()),
            rec.samples.len()
        )?;
    }
    html.push_str("</tbody></table></div><h2>02 / Phase timings and yield</h2><div><table><thead><tr><th>Log</th><th>Total s</th><th>Δ s</th><th>Dry s</th><th>Brown s</th><th>Dev s</th><th>Dev %</th><th>Green</th><th>Roasted</th><th>Loss %</th></tr></thead><tbody>");
    let base = records[0].roast.calculate().duration_ms;
    for rec in records {
        let r = rec.roast;
        let m = r.calculate();
        let secs = |v: Option<i64>| number(v.map(|n| n as f64), 0.001);
        write!(html, "<tr><td>{}</td>", escape(&r.id))?;
        for cell in [
            secs(m.duration_ms),
            secs(m.duration_ms.zip(base).map(|(n, b)| n - b)),
            secs(m.drying_ms),
            secs(m.browning_ms),
            secs(m.development_ms),
            number(m.development_ratio, 100.),
            number(r.green_weight, 1.),
            number(r.roasted_weight, 1.),
            number(m.weight_loss_ratio, 100.),
        ] {
            write!(html, "<td>{cell}</td>")?;
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table></div><p>Δ compares total time with the first log. Total ends at drop or, when unavailable, recording end. Weights retain source units. A dash indicates unavailable data.</p><section><h2>03 / Measured curves</h2><p>Aligned by elapsed time. Annotations refer to the first log. Compare matching source units only.</p>");
    for panel in channels.chunks(2) {
        write!(
            html,
            "<figure>{}</figure>",
            roast_plot::render(records, panel)?
        )?;
    }
    html.push_str(
        "</section><footer>PRIVATE RECORD<span>ROAST LABORATORY</span></footer></body></html>",
    );
    Ok(html)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_active_content_or_private_payloads() {
        let r = roast_core::Roast {
            id: "<script>x</script>".into(),
            coffee_name: Some("E & <img>".into()),
            comments: "private notes".into(),
            ..Default::default()
        };
        let s = [roast_core::Sample {
            elapsed_ms: Some(0),
            bean_temperature: Some(3.),
            ..Default::default()
        }];
        let records = [Record::new(&r, &s)];
        let doc = render(&records, &["bt"]).unwrap();
        assert!(doc.contains("E &amp; &lt;img&gt;"));
        assert!(doc.contains("<svg") && doc.contains("<td>—</td>"));
        assert!(!doc.contains("<script") && !doc.contains("private notes"));
        assert!(render(&records, &["missing"]).is_err());
        assert!(render(&[], &["bt"]).is_err());
    }
}
