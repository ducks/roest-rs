//! Analyze a local profile or use a synthetic example without an account.
use roast_formats::artisan::Imported;

fn main() -> anyhow::Result<()> {
    let bytes = match std::env::args_os().nth(1) {
        Some(file) => std::fs::read(file)?,
        None => br#"{"title":"Example","mode":"C","timex":[0,30,60,90],
            "temp1":[190,180,175,180],"temp2":[135,100,107,114],
            "timeindex":[0,1,2,0,0,0,3,0],"roastepoch":1700000000}"#
            .to_vec(),
    };
    let imported = Imported::from_alog(bytes)?;
    let analysis = roast_analysis::analyze(imported.record(), 30_000)?;
    println!(
        "{} samples, temperature scale {:?}",
        analysis.curve.len(),
        imported.scale
    );
    if let Some(rate) = analysis.drop.and_then(|p| p.rise_per_minute) {
        println!("Rate of rise at drop {rate:.2} degrees per minute");
    }
    Ok(())
}
