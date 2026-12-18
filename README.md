# roest-rs

Read ROEST Connect roasts into a portable dataset. The Rust crate is
roest_rs and the Linux CLI is roest. The client uses read-only requests and requires
no browser or automated login.

## Install

    cargo install roest-rs --locked

Use a current stable Rust toolchain and a C compiler for bundled SQLite.

## Library

The crate exposes a read-only client and offline replay. Each capture includes
the normalized roast and samples alongside both original response bodies.

```rust
use roest_rs::{Api, Capture, Error};

async fn load(id: u64) -> Result<Capture, Error> {
    let api = Api::from_env()?;
    Capture::fetch(&api, id).await
}
```

For the library alone, disable default features.

```toml
[dependencies]
roest-rs = { version = "20261218.0.0", default-features = false }
```

The default cli feature enables the executable and sqlite. Enable only
features = ["sqlite"] with defaults disabled to use dataset::Store without
Clap. Network operations require a Tokio runtime with I/O and timers.

Api::from_token and Api::from_token_file support caller-managed credentials.
Api::from_env reads the environment. Cloning the client shares its connection
pool. Match Error::AccessDenied, Error::RateLimited and Error::Http to handle
remote failures. Error is non-exhaustive. A catch-all arm handles future cases.

RoastQuery::new(machine).batches(3..=4).max_pages(2).list(&api).await
discovers summaries. Check Selection::truncated before treating a date search
as exhaustive. Selection::raw_pages contains full unfiltered pages, including
other records. Protect these as private data. Use query.replay(raw_dir).await
to apply the same filters offline. Capture::from_raw(id, log_bytes, point_bytes)
validates the log ID and any supplied telemetry links without a filesystem.
The adapter and api modules expose the lower-level wire format when needed.

## Quick start from a source checkout

Use x86_64 Linux with Nix flakes enabled, or provide current stable Rust with
Clippy and rustfmt, Make, Git, a C compiler for bundled SQLite and GNU tools.
The flake pins Nixpkgs. Cargo.lock pins Rust dependencies. No database service
is needed. From the repository root run

    nix develop
    make setup
    make demo
    make check
    make build
    export PATH="$PWD/target/release:$PATH"

The demo runs a small sanitized offline export and cache test in a temporary
directory. HTTP tests use a local loopback listener and synthetic credentials.
For live use, replace the illustration IDs and dates below with your own. Point to a private file containing just the token. ROEST_TOKEN
takes precedence when set. Avoid shell tracing and do not put tokens in arguments,
source files, screenshots or issue reports.

    umask 077
    export ROEST_TOKEN_FILE="$HOME/.config/roest/auth"
    roest roasts --machine 1 --since 2020-01-01 --until 2020-01-31
    roest roast 2 --format json
    roest datapoints 2 --format csv
    roest inspect 2
    roest export --machine 1 --batches 3-4 --since 2020-01-01
    export ROEST_MACHINE=1 ROEST_BATCHES=3-4 ROEST_SINCE=2020-01-01
    roest sync

The example sets ROEST_MACHINE, ROEST_BATCHES and ROEST_SINCE for all
list-based commands. CLI flags override each setting. Unset ROEST_BATCHES to
include newer batches since the date. Both --since and --until (ROEST_UNTIL) use inclusive UTC start dates.
Rows without a start time are excluded when filtering by date.
Export and sync require --batches or --since. Discovery defaults to one page.
Use --max-pages or ROEST_MAX_PAGES to explicitly search further. Date-only
results can be partial when the limit is reached. A requested batch interval
must be complete. Results are ordered by batch. Export requires a fresh output
directory (default data/export). Its parent must exist. Use --out to change it.
The default display is human-readable. --format json or csv changes stdout,
including the import/export summary. Both file formats are always exported.

For a 401 or 403 check account access and replace the token manually. Use chmod
600 on the file. If network requests keep failing, check DNS and connectivity.
Use a private working directory. Treat raw responses, comments, share identifiers,
normalized output and SQLite as confidential. Keep exports in ignored data/.
Review CSV as data with formula evaluation disabled when using spreadsheet tools.

## Portable schema 1

Start with manifest.json. Verify the SHA-256 of every listed file before import.
A missing manifest indicates an incomplete export. Replay a previous
export from its raw/ directory without credentials or network access.

    roest --raw data/export/raw export --machine 1 --batches 3-4 --out data/rebuilt
    roest --raw data/export/raw inspect 2

* roasts.json is an array of normalized records. Key them by (manifest source,
  id) across integrations. Identifiers are strings. The metrics object holds
  durations in milliseconds, ratios as fractions, and loss in source weight units.
* samples.json is an array joined via roast_id. Use (roast_id, sequence) as
  the key. Sequence is zero-based API order. Duplicate times are meaningful
  for preservation. Timestamp is UTC start plus elapsed_ms. Standalone
  datapoints leaves absolute time null because it fetches only the array.
* The matching CSV files encode nested fields as JSON and null as blank.
  Prefer JSON when empty strings and null must be distinguished.
* raw/ holds the original response bytes for each numeric ID as ID.json and
  ID-points.json. The separate discovery response can contain unrelated
  summaries. Live export/sync saves it under data/listings/ by SHA-256.
  An initial manual capture can also be replayed from data/raw/page-1.json
  with detail and points files alongside. Additional pages use page-N.json.
* src/model.rs defines neutral Roast, Metrics and Sample. src/adapter.rs maps
  wire types. src/api.rs returns typed values plus response bytes. src/dataset.rs
  handles replay, export and SQLite. Other roaster integrations can populate
  model types independently. Preserve opaque event, profile, coffee and channel
  objects for future interpretation.

Sync uses data/roests.sqlite, configurable via ROEST_DB or --db. One row per
ROEST ID stores raw bodies and normalized JSON. It revisits the scoped listing,
reuses finished records with an unchanged normalized summary and replaces
changed rows atomically. Use --refresh for edits invisible to the listing or
after model changes. A failed run can leave earlier records imported. Rerun
the same scope to resume. Export reads live or replay data independently.
Keep ranges small because exports assemble the selected data in memory.

## Evidence and open questions

A ten-roast capture used GET on https://api.roestcoffee.com
with bearer authorization and Accept application/json; version=1.0.

* /logs/?event_flags=36&machine={id} returned 25 summaries on page one,
  navigation metadata and an absolute next link. Ten were selected for detail. The client validates origin, path and filters,
  disables redirects, and runs serially with 8 s connect and 30 s request
  timeouts. Transport errors, 429 and server failures get up to three attempts.
* /logs/{id}/ returned metadata including start, end, drop and first crack.
  For all ten, drop matched end and the first crack offset matched the UTC
  timestamp. Duration uses start to drop (fallback end), drying uses start
  to dry end, browning uses dry end to first crack and development uses first
  crack to finish. Explicit first crack takes priority over its millisecond
  event offset. Loss is green minus roasted, divided by green for its ratio.
  All roasted weights were null. Comments, coffee and scores were sparse.
* /datapoints/?page_size=all&log={id} returned arrays, 3,095 rows in total,
  with 48 repeated offsets across four batches. Adjacent bean temperature
  differences are scaled to one minute. Missing data and nonpositive time
  differences yield null. No smoothing or interpolation is applied.
* bt and et map to bean and environmental readings. heat and fan retain
  control values. No flow sensor was reported. Fan does not establish measured
  airflow. RTD, TC, PCB and additional fields remain in channels. Temperature,
  pressure, weight, fan and heat scales need confirmation. No Celsius, grams,
  percentages or crack count semantics are assumed. Numeric event types and
  flags remain uninterpreted. Sort order, pagination stability, historical
  edits, token lifetime and server rate limits are unverified.

## Development and local delivery

Run make help for targets. make format rewrites Rust. make check combines lint
and tests. make clean removes project Cargo output and retains data and dist.
In the source checkout only, maintainers with the private capture can run

    cargo test --locked --test private private_capture -- --ignored

CI uses stable Rust on Ubuntu and make release-check. The local release gate
checks tests, optimized binaries, notes, package contents and Cargo package
verification. Set YYYYMMDD.0.PATCH in Cargo.toml, update Cargo.lock deliberately
and add truthful CHANGELOG.md notes. make release creates local archives and
checksums under dist/ and records Git state. Review dirty or unborn builds as
previews only. Require a clean reviewed revision for distribution and
verify the checksums and extracted CLI. No
registry publication, commits, tags or deployment are automated. Never replace
an existing tag. Inspect partial artifacts and move them aside before retrying
the same revision. For a regression restore the previous verified binary and
database backup, then prepare a new patch. Binary reproducibility across
toolchains is unverified.


## License

Choose either the MIT license (LICENSE-MIT) or the Apache License, Version 2.0
(LICENSE-APACHE). The package uses the SPDX expression MIT OR Apache-2.0.
