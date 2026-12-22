mod auth;
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use clap::{Args, Parser, Subcommand, ValueEnum};
use roest_client::{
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
    #[cfg(feature = "artisan")]
    /// Import an Artisan profile locally into a new directory
    ArtisanImport {
        file: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    #[cfg(feature = "artisan")]
    /// Export one unsigned Artisan .alog with an explicit source scale
    Artisan {
        id: u64,
        #[arg(long,value_parser=["C","F"])]
        unit: String,
        #[arg(long)]
        out: PathBuf,
    },
    #[cfg(feature = "analysis")]
    /// Measure phase rates, optional target errors and reference differences
    Study {
        id: u64,
        #[arg(long)]
        reference: Option<u64>,
        #[arg(long,default_value_t=30,value_parser=clap::value_parser!(u32).range(1..))]
        window: u32,
        #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u16).range(1..))]
        smooth: u16,
        #[arg(long)]
        min_reversal: Option<f64>,
        #[arg(long,value_parser=["bean","environment","heater"])]
        target_channel: Option<String>,
    },
    #[cfg(feature = "analysis")]
    /// Compute an exact trailing-window rate of rise and event readings
    Analyze {
        id: u64,
        #[arg(long, default_value_t = 30)]
        window: u32,
    },
    #[cfg(feature = "analysis")]
    /// Align candidate curves to the first log at a common marker
    Align {
        #[arg(num_args=2..,required=true)]
        ids: Vec<u64>,
        #[arg(long, value_enum, default_value = "charge")]
        by: roest_client::analysis::Anchor,
        #[arg(long,default_value_t=30,value_parser=clap::value_parser!(u32).range(1..))]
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
    /// Compare exact bean readings grouped by machine and profile
    Repeatability {
        #[arg(required=true,num_args=2..)]
        ids: Vec<u64>,
        #[arg(long,default_value="start",value_parser=["start","first-crack","drop"])]
        by: String,
    },
    /// Manage local ROEST Connect credentials
    #[command(subcommand)]
    Auth(auth::Auth),
    /// Write a private standalone HTML laboratory report
    Report {
        #[arg(required=true,num_args=1..)]
        ids: Vec<u64>,
        #[arg(long, value_delimiter = ',', default_value = "bt")]
        channels: Vec<String>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Overlay recorded channels in a standalone SVG
    Plot {
        #[arg(required=true,num_args=1..)]
        ids: Vec<u64>,
        #[arg(long, value_delimiter = ',', default_value = "bt,et")]
        channels: Vec<String>,
        #[arg(long)]
        out: PathBuf,
    },
    /// List machines and profiles observed in matching summaries
    Catalog(Filter),
    /// Show machines observed in selected logs
    Machines(Filter),
    /// Show historical profile snapshots for each selected roast
    Profiles(Filter),
    /// Flag timing and channel anomalies without modifying samples
    TelemetryQuality {
        id: u64,
        #[arg(long, default_value = "bt")]
        channel: String,
        #[arg(long, default_value_t = 2000)]
        gap_ms: u64,
        #[arg(long)]
        spike: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        min: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        max: Option<f64>,
    },
    /// Inspect recorded inventory, latest score and comments for a single log
    Quality {
        id: u64,
    },
    /// Read the first page at the configured inventory collection path
    InventoryItems,
    /// Read the first page at the configured cupping collection path
    Cuppings,
    /// List available coffee and inventory references from logs
    Inventory(Filter),
    /// Follow a selected log's machine link, returning live settings
    Machine {
        #[arg(long)]
        log: u64,
    },
    /// Follow a selected log's profile link, returning live settings
    Profile {
        #[arg(long)]
        log: u64,
    },
    /// Inspect raw JSON shape or compare it to a saved response
    Schema {
        file: PathBuf,
        #[arg(long)]
        baseline: Option<PathBuf>,
    },
    /// Report field coverage, configuration labels and exact probe matches
    Sensors {
        id: u64,
    },
    /// Inspect recorded temperatures, colors and vendor identifiers
    Metadata {
        id: u64,
    },
    /// Rank selected candidates by bean curve shape relative to the first ID
    Similar {
        #[arg(required=true,num_args=2..)]
        ids: Vec<u64>,
        #[arg(long, default_value_t = 32)]
        bins: usize,
    },
    /// Show named roast markers and their provenance
    Markers {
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
    /// Export a regular time grid with explicit value provenance
    Resample {
        id: u64,
        #[arg(long, default_value = "bt")]
        channel: String,
        #[arg(long, default_value_t = 1000)]
        step_ms: u64,
        #[arg(long, default_value_t = 2000)]
        max_gap_ms: u64,
        #[arg(long, default_value_t = 1)]
        smooth: usize,
    },
    Datapoints {
        id: u64,
    },
    Inspect {
        id: u64,
    },
    Export {
        #[cfg(feature = "formats")]
        /// Include Parquet, NDJSON and versioned row schemas
        #[arg(long)]
        extended: bool,
        /// Simultaneous live captures, from 1 to 16
        #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u8).range(1..=16))]
        concurrency: u8,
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
        /// Recheck cached details and telemetry after this many seconds
        #[arg(long, conflicts_with = "refresh")]
        max_age: Option<u32>,
    },
    /// Show one local roast revision and last check time
    SyncStatus {
        id: u64,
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
    let mut query = roest_client::RoastQuery::new(f.machine).max_pages(f.max_pages);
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
pub async fn run() -> Result<()> {
    let cli = Cli::parse();
    #[cfg(feature = "artisan")]
    if let Command::ArtisanImport { file, out } = &cli.command {
        ensure!(
            cli.offline_db.is_none() && cli.raw.is_none(),
            "pass an Artisan file directly"
        );
        let imported = roest_client::artisan::Imported::from_alog(fs::read(file)?)?;
        imported.write(out)?;
        return output(
            cli.format,
            vec![
                json!({"id":imported.roast.id,"samples":imported.samples.len(),"scale":imported.scale}),
            ],
            true,
            || {
                println!(
                    "Imported {} samples ({:?}) into {}",
                    imported.samples.len(),
                    imported.scale,
                    out.display()
                )
            },
        );
    }
    if cli.offline_db.is_some() {
        ensure!(
            !matches!(cli.command, Command::Auth(_) | Command::Sync { .. }),
            "--offline-db is for reading only"
        );
    }
    if matches!(cli.command, Command::SyncStatus { .. }) {
        ensure!(
            cli.offline_db.is_some(),
            "sync-status requires --offline-db"
        );
    }
    let api = if cli.offline_db.is_none()
        && cli.raw.is_none()
        && !matches!(cli.command, Command::Auth(_) | Command::Schema { .. })
    {
        Some(auth::client()?)
    } else {
        None
    };
    let api = api.as_ref();
    let fmt = cli.format;
    match &cli.command {
        #[cfg(feature = "artisan")]
        Command::ArtisanImport { .. } => unreachable!("handled before authentication"),
        #[cfg(feature = "artisan")]
        Command::Artisan { id, unit, out } => {
            use roest_client::artisan::Scale;
            use std::os::unix::fs::OpenOptionsExt;
            ensure!(!out.try_exists()?, "choose a new output path");
            let c = read_capture(&cli, api, *id).await?;
            let converted = c.artisan(if unit == "C" { Scale::C } else { Scale::F })?;
            let bytes = converted.profile.to_alog()?;
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(out)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            let n = converted.profile.timex.len();
            output(
                fmt,
                vec![
                    json!({"log":id,"samples":n,"duplicates":converted.duplicate_times,
              "incomplete":converted.incomplete_rows,"omitted_events":converted.omitted_events}),
                ],
                true,
                || {
                    println!(
                        "Exported {n} pairs · {} duplicates collapsed · {} incomplete rows skipped · omitted markers {:?}",
                        converted.duplicate_times,
                        converted.incomplete_rows,
                        converted.omitted_events
                    );
                },
            )
        }

        #[cfg(feature = "analysis")]
        Command::Study {
            id,
            reference,
            window,
            smooth,
            min_reversal,
            target_channel,
        } => {
            use roest_client::analysis::{StudyOptions, TargetChannel, study};
            let options = StudyOptions {
                window_ms: i64::from(*window) * 1000,
                smooth_samples: usize::from(*smooth),
                min_reversal: *min_reversal,
                target: target_channel.as_deref().map(|s| match s {
                    "bean" => TargetChannel::Bean,
                    "environment" => TargetChannel::Environment,
                    _ => TargetChannel::Heater,
                }),
            };
            let c = read_capture(&cli, api, *id).await?;
            let other = match reference {
                Some(other) if other != id => Some(read_capture(&cli, api, *other).await?),
                _ => None,
            };
            let report = study(&c, other.as_ref().or(reference.map(|_| &c)), options)?;
            output(fmt, vec![json!(report)], true, || {
                let value = |v: Option<f64>| v.map_or("—".into(), |x| format!("{x:.2}"));
                println!(
                    "Log {id}  phase RoR (source units/min)  drying {}  browning {}  development {}",
                    value(report.phase_ror.drying),
                    value(report.phase_ror.browning),
                    value(report.phase_ror.development)
                );
                println!(
                    "Crack signal  n={}  mean {}",
                    report.crack_signal.count,
                    value(report.crack_signal.mean)
                );
                for (label, d) in [
                    ("Reference BT", report.reference_bt),
                    ("Target", report.target_error),
                ] {
                    if let Some(d) = d {
                        println!(
                            "{label}  n={}  RMSE {:.3}  mean error {:.3}",
                            d.pairs, d.rmse, d.mean_signed
                        );
                    }
                }
                for r in report.candidates {
                    println!(
                        "{} s  possible {}  prominence {:.2}",
                        seconds(Some(r.elapsed_ms)),
                        r.kind,
                        r.prominence
                    );
                }
            })
        }
        #[cfg(feature = "analysis")]
        Command::Stats(filter) => {
            let rows = select(&cli, api, filter, false).await?;
            let s = roest_client::analysis::statistics(&rows);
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
        Command::Align { ids, by, window } => {
            let reference = read_capture(&cli, api, ids[0]).await?;
            let mut reports = Vec::new();
            for id in &ids[1..] {
                let candidate = read_capture(&cli, api, *id).await?;
                reports.push(roest_client::analysis::align(
                    &reference,
                    &candidate,
                    *by,
                    i64::from(*window) * 1000,
                )?);
            }
            output(
                fmt,
                reports.iter().map(|a| json!(a)).collect(),
                false,
                || {
                    println!("Reference {}  anchor {by:?}  RoR window {window} s", ids[0]);
                    for a in reports {
                        println!(
                            "Log {}  marker {} s  reference {} s",
                            a.id,
                            seconds(Some(a.offset_ms)),
                            seconds(Some(a.reference_offset_ms))
                        );
                        for (name, d) in [("BT", a.bean), ("RoR", a.ror)] {
                            if let Some(d) = d {
                                println!(
                                    "  {name}  n={}  mean delta {:.3}  MAE {:.3}  RMSE {:.3}",
                                    d.pairs, d.mean_signed, d.mean_absolute, d.rmse
                                )
                            } else {
                                println!("  {name}  no matched readings")
                            }
                        }
                    }
                },
            )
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
                results.push(roest_client::analysis::analyze(
                    &c,
                    i64::from(*window) * 1000,
                )?);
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

        Command::Repeatability { ids, by } => {
            ensure!(
                ids.iter().collect::<BTreeSet<_>>().len() == ids.len(),
                "select each roast once"
            );
            let mut captures = Vec::new();
            for id in ids {
                captures.push(read_capture(&cli, api, *id).await?);
            }
            let records: Vec<_> = captures.iter().map(Capture::record).collect();
            use roast_repeatability::Anchor;
            let anchor = match by.as_str() {
                "first-crack" => Anchor::FirstCrack,
                "drop" => Anchor::Drop,
                _ => Anchor::Start,
            };
            let groups = roast_repeatability::compare(&records, anchor)?;
            output(
                fmt,
                groups.iter().map(|g| json!(g)).collect(),
                false,
                || {
                    for g in groups {
                        println!(
                            "Machine {}  profile {}  {} roasts  {} shared points  RMS population SD {}  snapshot changes {}",
                            g.machine,
                            g.profile,
                            g.ids.len(),
                            g.curve.len(),
                            g.rms_sd.map_or("—".into(), |v| format!("{v:.3}")),
                            g.snapshot_changed
                        );
                    }
                },
            )
        }
        Command::Auth(action) => {
            ensure!(cli.raw.is_none(), "--raw cannot be combined with auth");
            auth::run(action, fmt).await
        }
        Command::Machine { log } | Command::Profile { log } => {
            let client = api.context("linked details need live access, use catalog for replay")?;
            let record = client.roast(*log).await?.value;
            let detail = match cli.command {
                Command::Machine { .. } => client.machine_for(&record).await?,
                _ => client
                    .profile_for(&record)
                    .await?
                    .context("no profile link on this log")?,
            };
            let id = detail.value["id"].as_u64().context("missing ID")?;
            let fields = detail.value.as_object().context("missing fields")?.len();
            output(fmt, vec![detail.value], true, || {
                println!(
                    "Linked resource {id} · {fields} fields · use --format json for private details"
                )
            })
        }
        Command::TelemetryQuality {
            id,
            channel,
            gap_ms,
            spike,
            min,
            max,
        } => {
            let c = read_capture(&cli, api, *id).await?;
            let flags = roast_quality::inspect(
                c.record(),
                channel,
                roast_quality::Limits {
                    gap_ms: *gap_ms,
                    spike: *spike,
                    min: *min,
                    max: *max,
                },
            )?;
            output(fmt, flags.iter().map(|f| json!(f)).collect(), false, || {
                println!(
                    "{id}  {channel}  {} samples  {} findings",
                    c.samples.len(),
                    flags.len()
                );
                for f in flags {
                    println!("row {}  {:?}  {:?}", f.row, f.elapsed_ms, f.issue);
                }
            })
        }
        Command::Quality { id } => {
            use roest_client::resources::Quality;
            let q = if let Some(a) = api {
                Quality::from_log(*id, &a.roast(*id).await?.raw)?
            } else if let Some(dir) = &cli.raw {
                Quality::from_log(*id, &fs::read(dir.join(format!("{id}.json")))?)?
            } else {
                read_capture(&cli, None, *id).await?.quality()?
            };
            output(fmt, vec![json!(q)], true, || {
                println!(
                    "Log {}  bean {}  inventory {}  latest score {}",
                    id,
                    q.bean_name.as_deref().unwrap_or("?"),
                    q.inventory_id,
                    q.latest_cupping_score
                );
                if !q.first_comment.is_null() {
                    println!("First comment  {}", q.first_comment);
                }
            })
        }
        Command::InventoryItems | Command::Cuppings => {
            let var = if matches!(cli.command, Command::Cuppings) {
                "ROEST_CUPPING_PATH"
            } else {
                "ROEST_INVENTORY_PATH"
            };
            let path = roest_client::resources::CollectionPath::new(
                &std::env::var(var)
                    .with_context(|| format!("set {var} to a confirmed collection path"))?,
            )?;
            let page = api
                .context("collections require live access")?
                .collection(&path)
                .await?
                .value;
            if page.has_next() {
                eprintln!("More results available. Only the first page was requested.")
            }
            output(
                fmt,
                page.rows().iter().cloned().map(Value::Object).collect(),
                false,
                || {
                    println!("{} records on this page", page.rows().len());
                    for row in page.rows() {
                        println!(
                            "{}  {}",
                            row.get("id").unwrap_or(&Value::Null),
                            row.get("name").and_then(Value::as_str).unwrap_or("unnamed")
                        );
                    }
                },
            )
        }
        Command::Machines(f) | Command::Profiles(f) | Command::Inventory(f) => {
            use roest_client::resources;
            let rows = select(&cli, api, f, false).await?;
            if matches!(cli.command, Command::Machines(_)) {
                let list = resources::machines(&rows);
                return output(fmt, list.iter().map(|v| json!(v)).collect(), false, || {
                    for m in list {
                        println!(
                            "{}  {}  {} logs",
                            m.id,
                            m.name.unwrap_or("?"),
                            m.log_ids.len()
                        );
                    }
                });
            }
            let list = if matches!(cli.command, Command::Profiles(_)) {
                resources::profiles(&rows)
            } else {
                resources::inventory(&rows)
            };
            output(fmt, list.iter().map(|v| json!(v)).collect(), false, || {
                if list.is_empty() {
                    println!("No references in selected logs");
                }
                for r in list {
                    println!(
                        "Log {}  {}  {}",
                        r.log_id,
                        r.profile_id.unwrap_or(""),
                        r.name.unwrap_or("unlabeled")
                    )
                }
            })
        }
        Command::Report { ids, channels, out } => {
            use std::os::unix::fs::OpenOptionsExt;
            ensure!(
                ids.iter().collect::<BTreeSet<_>>().len() == ids.len(),
                "select each roast once"
            );
            let mut captures = Vec::new();
            for id in ids {
                captures.push(read_capture(&cli, api, *id).await?);
            }
            let records: Vec<_> = captures.iter().map(Capture::record).collect();
            let names: Vec<_> = channels.iter().map(String::as_str).collect();
            let html = roast_report::render(&records, &names)?;
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(out)?;
            file.write_all(html.as_bytes())?;
            output(
                fmt,
                vec![json!({"path":out,"roasts":ids.len()})],
                true,
                || println!("{}", out.display()),
            )
        }
        Command::Plot { ids, channels, out } => {
            use std::os::unix::fs::OpenOptionsExt;
            let mut captures = Vec::new();
            for id in ids {
                captures.push(read_capture(&cli, api, *id).await?);
            }
            let records: Vec<_> = captures.iter().map(Capture::record).collect();
            let names: Vec<_> = channels.iter().map(String::as_str).collect();
            let svg = roast_plot::render(&records, &names)?;
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(out)?;
            file.write_all(svg.as_bytes())?;
            output(
                fmt,
                vec![json!({"path":out,"roasts":ids.len()})],
                true,
                || println!("{}", out.display()),
            )
        }
        Command::Catalog(f) => {
            let rows = select(&cli, api, f, false).await?;
            let groups = roest_client::observations::catalog(&rows);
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
        Command::Similar { ids, bins } => {
            ensure!(
                ids.iter().collect::<BTreeSet<_>>().len() == ids.len(),
                "select each roast once"
            );
            let mut captures = Vec::new();
            for id in ids {
                captures.push(read_capture(&cli, api, *id).await?);
            }
            let records: Vec<_> = captures.iter().map(Capture::record).collect();
            let matches = roast_fingerprints::rank(records[0], &records[1..], *bins)?;
            output(
                fmt,
                matches.iter().map(|m| json!(m)).collect(),
                false,
                || {
                    for m in matches {
                        println!(
                            "{}  shape distance {:.5}  duration change {:+} ms",
                            m.id, m.distance, m.duration_delta_ms
                        );
                    }
                },
            )
        }
        Command::Markers { id } => {
            let c = read_capture(&cli, api, *id).await?;
            #[cfg(feature = "analysis")]
            let markers = roast_analysis::markers(c.record())?;
            #[cfg(not(feature = "analysis"))]
            let markers = c.roast.markers();
            output(
                fmt,
                markers.iter().map(|m| json!(m)).collect(),
                false,
                || {
                    for m in markers {
                        println!(
                            "{:>9} s  {:<18} {:?} ({})",
                            seconds(Some(m.elapsed_ms)),
                            m.kind.label(),
                            m.provenance,
                            m.source
                        );
                    }
                },
            )
        }
        Command::Metadata { id } | Command::Roast { id } | Command::Timeline { id } => {
            let log = match api {
                Some(a) => a.roast(*id).await?,
                None if cli.offline_db.is_some() => {
                    Response::parse(read_capture(&cli, None, *id).await?.log)?
                }
                None => Response::parse(fs::read(cli.raw.unwrap().join(format!("{id}.json")))?)?,
            };
            ensure!(log.value.id == *id, "log mismatch");
            if matches!(cli.command, Command::Metadata { .. }) {
                let mut data = json!(log.value.meta.recorded);
                data["log_id"] = json!(id);
                data["profile_type"] = log.value.meta.profile_data["profile_type"].clone();
                data["reversed_drum_direction"] =
                    log.value.meta.profile_data["reversed_drum_direction"].clone();
                return output(fmt, vec![data.clone()], true, || {
                    for (name, value) in data.as_object().unwrap() {
                        if !value.is_null() {
                            println!("{name:<26} {value}");
                        }
                    }
                });
            }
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
        Command::Resample {
            id,
            channel,
            step_ms,
            max_gap_ms,
            smooth,
        } => {
            let c = read_capture(&cli, api, *id).await?;
            let rows = roast_resample::resample(
                c.record(),
                channel,
                roast_resample::Grid {
                    step_ms: *step_ms,
                    max_gap_ms: *max_gap_ms,
                    smooth: *smooth,
                },
            )?;
            output(fmt, rows.iter().map(|r| json!(r)).collect(), false, || {
                println!(
                    "{id}  {channel}  {} grid points  {} interpolated  {} missing",
                    rows.len(),
                    rows.iter()
                        .filter(|r| r.origin == roast_resample::Origin::Interpolated)
                        .count(),
                    rows.iter().filter(|r| r.value.is_none()).count()
                );
            })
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
        Command::Schema { file, baseline } => {
            use roest_client::schema::Shape;
            let shape = Shape::parse(&fs::read(file)?)?;
            if let Some(path) = baseline {
                let changes = Shape::parse(&fs::read(path)?)?.changes(&shape);
                output(
                    fmt,
                    changes.iter().map(|c| json!(c)).collect(),
                    false,
                    || {
                        println!("{} observed changes", changes.len());
                        for c in changes {
                            println!(
                                "{:?}  {}  {:?} -> {:?}",
                                c.change,
                                c.path,
                                c.before.map(|f| f.types),
                                c.after.map(|f| f.types)
                            );
                        }
                    },
                )
            } else {
                output(fmt,shape.0.iter().map(|(p,f)|json!({"path":p,"types":f.types,"present":f.present,"parents":f.parents})).collect(),false,||{
                    for (path,f) in shape.0{println!("{}/{}  {:?}  {path}",f.present,f.parents,f.types);}
                })
            }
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
        Command::SyncStatus { id } => {
            let db = Store::read_only(cli.offline_db.as_ref().context("use --offline-db")?)?;
            let s = db.status(*id)?.context("roast absent from cache")?;
            output(fmt, vec![json!(s)], true, || {
                println!(
                    "Log {}  revision {}  {} samples  checked {}  pending refresh {}",
                    s.id,
                    s.revision,
                    s.samples,
                    s.checked_at
                        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                        .map_or_else(|| "unknown".to_owned(), |t| t.to_rfc3339()),
                    s.pending_refresh
                )
            })
        }
        Command::Export { filter, .. } | Command::Sync { filter, .. } => {
            let syncing = matches!(cli.command, Command::Sync { .. });
            ensure!(
                filter.since.is_some() || filter.batches.is_some(),
                "specify --since or --batches to scope imports"
            );
            if let Command::Export {
                out, concurrency, ..
            } = &cli.command
            {
                ensure!(
                    *concurrency == 1 || api.is_some(),
                    "concurrency applies only to live exports"
                );
                ensure!(!out.exists(), "output already exists, use a new --out path")
            }
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create("data")?;
            let rows = select(&cli, api, filter, true).await?;
            let (count, points, reused) = if let Command::Sync {
                db,
                refresh,
                max_age,
                ..
            } = &cli.command
            {
                let report = Store::open(db)?
                    .sync_with_age(&rows, *refresh, *max_age, async |id| {
                        read_capture(&cli, api, id).await
                    })
                    .await?;
                (report.roasts, report.samples, report.reused)
            } else {
                let Command::Export {
                    out, concurrency, ..
                } = &cli.command
                else {
                    unreachable!()
                };
                let mut records = Vec::new();
                if let Some(client) = api {
                    use futures_util::StreamExt;
                    let ids = rows
                        .iter()
                        .map(|r| r.id.parse())
                        .collect::<Result<Vec<u64>, _>>()?;
                    let mut stream = Capture::stream(client, &ids, usize::from(*concurrency))?;
                    for row in &rows {
                        let c = stream.next().await.context("missing capture")??;
                        c.check_summary(row)?;
                        records.push(c);
                    }
                } else {
                    for row in rows {
                        let c = read_capture(&cli, None, row.id.parse()?).await?;
                        c.check_summary(&row)?;
                        records.push(c);
                    }
                }
                #[cfg(feature = "formats")]
                if matches!(cli.command, Command::Export { extended: true, .. }) {
                    roest_client::formats::export(out, &records)?;
                } else {
                    dataset::export(out, &records)?;
                }
                #[cfg(not(feature = "formats"))]
                dataset::export(out, &records)?;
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
