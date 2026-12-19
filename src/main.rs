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
    /// Query an existing SQLite cache without network access
    #[arg(long, global = true, conflicts_with = "raw")]
    offline_db: Option<PathBuf>,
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
    if let Some(db) = &cli.offline_db {
        return Store::read_only(db)?.query(&query);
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
    Store::read_only(cli.offline_db.as_ref().context("missing offline source")?)?
        .capture(id)?
        .context("roast absent from cache")
}
#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if cli.offline_db.is_some() {
        ensure!(
            !matches!(cli.command, Command::Sync { .. }),
            "--offline-db is for reading only"
        );
    }
    let api = if cli.offline_db.is_none() && cli.raw.is_none() {
        Some(Api::from_env()?)
    } else {
        None
    };
    let api = api.as_ref();
    let fmt = cli.format;
    match &cli.command {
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
                None if cli.offline_db.is_some() => {
                    Response::parse(read_capture(&cli, None, *id).await?.log)?
                }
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
                None if cli.offline_db.is_some() => {
                    Response::parse(read_capture(&cli, None, *id).await?.points)?
                }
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
            let rows = select(&cli, api, filter, true).await?;
            let (count, points, reused) = if let Command::Sync { db, refresh, .. } = &cli.command {
                let report = Store::open(db)?
                    .sync_with(&rows, *refresh, async |id| {
                        read_capture(&cli, api, id).await
                    })
                    .await?;
                (report.roasts, report.samples, report.reused)
            } else {
                let mut records = vec![];
                for row in rows {
                    let c = read_capture(&cli, api, row.id.parse()?).await?;
                    c.check_summary(&row)?;
                    records.push(c);
                }
                if let Command::Export { out, .. } = &cli.command {
                    dataset::export(out, &records)?;
                }
                (
                    records.len(),
                    records.iter().map(|c| c.samples.len()).sum(),
                    0,
                )
            };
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
