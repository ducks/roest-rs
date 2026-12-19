use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use clap::{Args, Parser, Subcommand, ValueEnum};
use roest_rs::{
    adapter::samples,
    api::{Api, Response},
    dataset::{self, Capture, Store},
    model::Roast,
};
use serde_json::{Value, json};
use std::os::unix::fs::DirBuilderExt;
use std::{collections::BTreeSet, fs, io::Write, path::PathBuf};

#[derive(Parser)]
#[command(name = "roest", version, about = "Read-only ROEST roast data")]
struct Cli {
    #[arg(long, global = true, value_enum, default_value = "human")]
    format: Format,
    /// Replay saved responses without credentials or network access
    #[arg(long, global = true)]
    raw: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Human,
    Json,
    Csv,
}
#[derive(Subcommand)]
enum Command {
    #[cfg(feature = "analysis")]
    /// Compute an exact trailing-window rate of rise and event readings
    Analyze {
        id: u64,
        #[arg(long, default_value_t = 30)]
        window: u32,
    },
    #[cfg(feature = "analysis")]
    /// Compare selected log IDs using the same window in seconds
    Compare {
        #[arg(num_args=2..,required=true)]
        ids: Vec<u64>,
        #[arg(long, default_value_t = 30)]
        window: u32,
    },
    #[cfg(feature = "analysis")]
    /// Summarize duration and development variability
    Stats(Filter),
    /// List machines and profiles observed in matching summaries
    Catalog(Filter),
    /// Report field coverage, configuration labels and exact probe matches
    Sensors {
        id: u64,
    },
    /// Show logged event codes alongside coincident timestamps
    Timeline {
        id: u64,
    },
    Roasts(Filter),
    Roast {
        id: u64,
    },
    Datapoints {
        id: u64,
    },
    Inspect {
        id: u64,
    },
    Export {
        #[command(flatten)]
        filter: Filter,
        #[arg(long, default_value = "data/export")]
        out: PathBuf,
    },
    Sync {
        #[command(flatten)]
        filter: Filter,
        #[arg(long, env = "ROEST_DB", default_value = "data/roests.sqlite")]
        db: PathBuf,
        #[arg(long)]
        refresh: bool,
    },
}
#[derive(Args)]
struct Filter {
    #[arg(long, env = "ROEST_MACHINE")]
    machine: u64,
    #[arg(long, env = "ROEST_SINCE")]
    since: Option<NaiveDate>,
    /// Inclusive upper bound on UTC start date
    #[arg(long, env = "ROEST_UNTIL")]
    until: Option<NaiveDate>,
    #[arg(long, env = "ROEST_BATCHES")]
    batches: Option<String>,
    #[arg(long, env = "ROEST_MAX_PAGES", default_value = "1")]
    max_pages: u32,
}
fn range(s: &str) -> Result<std::ops::RangeInclusive<u64>> {
    let (lo, hi) = s.split_once('-').unwrap_or((s, s));
    let (lo, hi) = (lo.parse()?, hi.parse()?);

    Ok(lo..=hi)
}
async fn select(cli: &Cli, api: Option<&Api>, f: &Filter, save: bool) -> Result<Vec<Roast>> {
    let mut query = roest_rs::RoastQuery::new(f.machine).max_pages(f.max_pages);
    if let Some(date) = f.since {
        query = query.since(date)
    }
    if let Some(date) = f.until {
        query = query.until(date)
    }
    if let Some(b) = &f.batches {
        query = query.batches(range(b)?)
    }
    let result = match api {
        Some(api) => query.list(api).await?,
        None => query.replay(cli.raw.as_ref().unwrap()).await?,
    };
    if save && !result.raw_pages.is_empty() {
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create("data/listings")?;
        for page in result.raw_pages {
            let hash = <sha2::Sha256 as sha2::Digest>::digest(&page);
            fs::write(format!("data/listings/{hash:x}.json"), page)?;
        }
    }
    if result.truncated {
        eprintln!("Stopped at page limit. Increase --max-pages to scan more summaries.")
    }
    Ok(result.roasts)
}
fn output(fmt: Format, rows: Vec<Value>, one: bool, human: impl FnOnce()) -> Result<()> {
    match fmt {
        Format::Human => human(),
        Format::Json => println!(
            "{}",
            if one {
                rows.into_iter().next().context("no row")?
            } else {
                Value::Array(rows)
            }
        ),
        Format::Csv => std::io::stdout().write_all(&dataset::csv(&rows)?)?,
    }
    Ok(())
}
fn describe(row: &Roast) {
    println!(
        "{}  batch {}  {}  {}  duration {} s  development {} s",
        row.id,
        row.batch.map_or("?".into(), |b| b.to_string()),
        row.machine_name.as_deref().unwrap_or(&row.machine_id),
        row.start.map_or("?".into(), |s| s.to_rfc3339()),
        seconds(row.metrics.duration_ms),
        seconds(row.metrics.development_ms)
    );
}
fn seconds(ms: Option<i64>) -> String {
    ms.map_or("?".into(), |v| (v as f64 / 1000.).to_string())
}
async fn read_capture(cli: &Cli, api: Option<&Api>, id: u64) -> Result<Capture> {
    if let Some(a) = api {
        return Ok(Capture::fetch(a, id).await?);
    }
    if let Some(dir) = &cli.raw {
        return Ok(Capture::replay(dir, id)?);
    }
    anyhow::bail!("missing capture source")
}
#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let api = cli.raw.is_none().then(Api::from_env).transpose()?;
    let api = api.as_ref();
    let fmt = cli.format;
    match &cli.command {
        #[cfg(feature = "analysis")]
        Command::Stats(filter) => {
            let rows = select(&cli, api, filter, false).await?;
            let s = roest_rs::analysis::statistics(&rows);
            output(fmt, vec![json!(s)], true, || {
                println!(
                    "{} roasts                     n       mean     std dev",
                    s.roasts
                );
                for (name, d, scale) in [
                    ("Duration (s)", s.duration_ms, 0.001),
                    ("Drying (s)", s.drying_ms, 0.001),
                    ("Browning (s)", s.browning_ms, 0.001),
                    ("Development (s)", s.development_ms, 0.001),
                    ("Development (%)", s.development_ratio, 100.),
                ] {
                    let display =
                        |v: Option<f64>| v.map_or("—".into(), |n| format!("{:.2}", n * scale));
                    println!(
                        "{name:<26} {:>5} {:>10} {:>10}",
                        d.count,
                        display(d.mean),
                        display(d.population_sd)
                    );
                }
            })
        }
        #[cfg(feature = "analysis")]
        Command::Analyze { window, .. } | Command::Compare { window, .. } => {
            let ids = match &cli.command {
                Command::Analyze { id, .. } => std::slice::from_ref(id),
                Command::Compare { ids, .. } => ids.as_slice(),
                _ => unreachable!(),
            };
            ensure!(*window > 0, "window must be positive");
            let mut results = Vec::new();
            for &id in ids {
                let c = read_capture(&cli, api, id).await?;
                results.push(roest_rs::analysis::analyze(&c, i64::from(*window) * 1000)?);
            }
            output(
                fmt,
                results.iter().map(|a| json!(a)).collect(),
                ids.len() == 1,
                || {
                    println!(
                        "Window {window} s · bean temperatures in source units · rise per minute"
                    );
                    for a in results {
                        let val = |n: Option<f64>| n.map_or("—".into(), |x| format!("{x:.2}"));
                        println!(
                            "Log {}  duration {} s  development {} s ({}%)",
                            a.id,
                            seconds(a.metrics.duration_ms),
                            seconds(a.metrics.development_ms),
                            val(a.metrics.development_ratio.map(|r| 100. * r))
                        );
                        for (name, point) in [
                            ("Turning point (estimate)", a.estimated_turning_point),
                            ("Dry end", a.dry_end),
                            ("First crack", a.first_crack),
                            ("Drop", a.drop),
                        ] {
                            if let Some(p) = point {
                                println!(
                                    "  {name:<25} {:>8} s   BT {:>8}   RoR {:>8}",
                                    seconds(Some(p.elapsed_ms)),
                                    val(p.bean),
                                    val(p.rise_per_minute)
                                );
                            }
                        }
                        println!(
                            "  Repeated times {} · missing times {} · missing BT {} · backward steps {}",
                            a.duplicate_times, a.missing_times, a.missing_bean, a.backward_steps
                        );
                    }
                },
            )
        }

        Command::Catalog(f) => {
            let rows = select(&cli, api, f, false).await?;
            let groups = roest_rs::observations::catalog(&rows);
            output(
                fmt,
                groups.iter().map(|g| json!(g)).collect(),
                false,
                || {
                    for g in groups {
                        println!(
                            "Machine {} ({})  profile {} ({})  {} roasts  batches {}",
                            g.machine_id,
                            g.machine_name.as_deref().unwrap_or("?"),
                            g.profile_id.as_deref().unwrap_or("?"),
                            g.profile_name.as_deref().unwrap_or("?"),
                            g.roast_ids.len(),
                            g.batches
                                .iter()
                                .map(|v| v.map_or("?".into(), |b| b.to_string()))
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                },
            )
        }
        Command::Roast { id } | Command::Timeline { id } => {
            let log = match api {
                Some(a) => a.roast(*id).await?,
                None => Response::parse(fs::read(cli.raw.unwrap().join(format!("{id}.json")))?)?,
            };
            ensure!(log.value.id == *id, "log mismatch");
            if matches!(cli.command, Command::Timeline { .. }) {
                let events = log.value.timeline()?;
                return output(
                    fmt,
                    events.iter().map(|e| json!(e)).collect(),
                    false,
                    || {
                        println!("Elapsed (s)  Code  Coincident fields");
                        for e in events {
                            println!(
                                "{:>11}  {:>4}  {}",
                                seconds(e.elapsed_ms),
                                e.code,
                                e.coincident_fields.join(", ")
                            );
                        }
                    },
                );
            }
            let r = log.value.normalize();
            output(fmt, vec![json!(r)], true, || describe(&r))
        }
        Command::Datapoints { id } => {
            let p = match api {
                Some(a) => a.datapoints(*id).await?,
                None => Response::parse(fs::read(
                    cli.raw.unwrap().join(format!("{id}-points.json")),
                )?)?,
            };
            let s = samples(*id, None, p.value)?;
            output(fmt, s.iter().map(|x| json!(x)).collect(), false, || {
                println!(
                    "{id}  {} samples, {} bean temperature readings",
                    s.len(),
                    s.iter().filter(|x| x.bean_temperature.is_some()).count()
                )
            })
        }
        Command::Inspect { id } | Command::Sensors { id } => {
            let c = read_capture(&cli, api, *id).await?;
            if matches!(cli.command, Command::Sensors { .. }) {
                let channels = c.sensors()?;
                return output(
                    fmt,
                    channels.iter().map(|s| json!(s)).collect(),
                    false,
                    || {
                        println!(
                            "{id}  {} rows  ·  source units unless specified",
                            c.samples.len()
                        );
                        println!(
                            "{:<17} {:>6} {:>6} {:>6} {:>10} {:>10}  Interpretation",
                            "Field", "Values", "Null", "Absent", "Min", "Max"
                        );
                        let number =
                            |n: Option<f64>| n.map_or("—".to_owned(), |v| format!("{v:.3}"));
                        for s in channels {
                            print!(
                                "{:<17} {:>6} {:>6} {:>6} {:>10} {:>10}  {}",
                                s.field,
                                s.present,
                                s.nulls,
                                s.missing,
                                number(s.min),
                                number(s.max),
                                s.meaning
                            );
                            if let Some(unit) = s.unit {
                                print!(" ({unit})")
                            }
                            if let Some(label) = s.configured_label {
                                print!(" · {label}")
                            }
                            if !s.equal_to.is_empty() {
                                print!(" · matches {}", s.equal_to.join(", "))
                            }
                            println!();
                        }
                    },
                );
            }
            let times: Vec<_> = c.samples.iter().filter_map(|p| p.elapsed_ms).collect();
            let duplicates = times.len() - times.iter().collect::<BTreeSet<_>>().len();
            let channels = c
                .samples
                .iter()
                .flat_map(|s| s.channels.keys())
                .collect::<BTreeSet<_>>();
            output(
                fmt,
                vec![
                    json!({"roast":c.roast,"samples":c.samples.len(),"duplicate_times":duplicates,"channels":channels}),
                ],
                true,
                || {
                    describe(&c.roast);
                    println!(
                        "{} samples, {duplicates} repeated times\nAdditional channels: {channels:?}",
                        c.samples.len()
                    );
                },
            )
        }
        Command::Roasts(f) => {
            let rows = select(&cli, api, f, false).await?;
            output(fmt, rows.iter().map(|r| json!(r)).collect(), false, || {
                rows.iter().for_each(describe)
            })
        }
        Command::Export { filter, .. } | Command::Sync { filter, .. } => {
            let syncing = matches!(cli.command, Command::Sync { .. });
            ensure!(
                filter.since.is_some() || filter.batches.is_some(),
                "specify --since or --batches to scope imports"
            );
            if let Command::Export { out, .. } = &cli.command {
                ensure!(!out.exists(), "output already exists, use a new --out path")
            }
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create("data")?;
            let store = if let Command::Sync { db, .. } = &cli.command {
                Some(Store::open(db)?)
            } else {
                None
            };
            let rows = select(&cli, api, filter, true).await?;
            let mut records = vec![];
            let mut reused = 0;
            for row in rows {
                let id = row.id.parse()?;
                let cached = match &store {
                    Some(s)
                        if !matches!(cli.command, Command::Sync { refresh: true, .. })
                            && row.end.is_some() =>
                    {
                        s.load(id, &row)?
                    }
                    _ => None,
                };
                let c = if let Some(c) = cached {
                    reused += 1;
                    c
                } else {
                    let c = match api {
                        Some(a) => Capture::fetch(a, id).await?,
                        None => Capture::replay(cli.raw.as_ref().unwrap(), id)?,
                    };
                    ensure!(
                        c.roast.machine_id == row.machine_id
                            && c.roast.batch == row.batch
                            && c.roast.start == row.start,
                        "detail differs from listing"
                    );
                    ensure!(!c.samples.is_empty(), "empty telemetry for {id}");
                    if let Some(s) = &store {
                        s.save(&row, &c)?;
                    }
                    c
                };
                records.push(c);
            }
            if let Command::Export { out, .. } = &cli.command {
                dataset::export(out, &records)?;
            }
            let count = records.len();
            let points: usize = records.iter().map(|c| c.samples.len()).sum();
            let action = if syncing { "synced" } else { "exported" };
            output(
                fmt,
                vec![json!({"action":action,"roasts":count,"samples":points,"reused":reused})],
                true,
                || println!("{action} {count} roasts, {points} samples, {reused} cached"),
            )
        }
    }
}
