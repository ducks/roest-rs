# roest-rs

Read ROEST Connect roasts into a portable dataset. The Rust crate is
roest_rs and the Linux CLI is roest. Roast data access is read-only. The optional CLI Connect login makes a single
POST to obtain an access token. Bearer login requires no password exchange.

## Workspace

| Package | Purpose |
| --- | --- |
| roast-core | Metadata, measurements, derived metrics and borrowed records |
| roast-analysis | Rate of rise, phase statistics, curve alignment and comparison |
| roast-formats | Artisan import and export, NDJSON, Parquet and row schemas |
| roast-plot | Standalone SVG overlays, phase timings and event markers |
| roast-store | Local SQLite journals with namespaced IDs and revision history |
| roast-quality | Telemetry quality checks |
| roast-resample | Regular sampling and smoothing |
| roast-repeatability | Within-profile repeatability |
| roast-fingerprints | Roast curve fingerprints |
| roast-report | Printable roast laboratory reports |
| roest-client | ROEST API, source responses, normalization and optional SQLite |
| roest-cli | CLI command handling and credential storage in crates/roast-cli |
| roest-rs | Existing library entry point and roest executable at the root |

The first four packages work without a ROEST account, HTTP client, async
runtime or database. Capture::record and artisan::Imported::record return
the same borrowed roast_core::Record view. Other adapters can construct
Record::new from a Roast and a slice of Sample. Raw files stay with the
source adapter. The root package keeps the existing feature switches.

Run a self-contained example or pass an Artisan profile after --.

    cargo run --locked -p roast-formats --example artisan-analysis
    cargo run --locked -p roast-formats --example artisan-analysis -- roast.alog

## Install

    cargo install roest-rs --locked

For the optional analysis, Artisan and extended export commands, install with

    cargo install roest-rs --locked --features analysis,artisan,formats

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
roest-rs = { version = "20261220.0.0", default-features = false }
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

### Interactive Connect login (experimental)

    roest auth login --connect --roast 2
    roest auth status --roast 2

Replace 2 with a known roast ID. Alternatively supply --machine ID. The CLI
prompts for the OAuth client ID (or reads ROEST_CLIENT_ID), username, password
and one-time code with terminal echo disabled. Use an authorized client ID.
Leave the code blank when unused. No account values are built into the CLI.
Do not pass a password or one-time code on the command line.

This opt-in mode implements a legacy password grant observed in the
Connect web client. Current OAuth security guidance prohibits this grant
for new integrations (https://www.rfc-editor.org/rfc/rfc9700.html#section-2.4).
Prefer bearer login when available. Only use Connect login with a trusted
build and terminal, since the CLI handles the account password directly.

The request sends JSON to https://api.roestcoffee.com/o/token/ once with
grant_type=password, username, password, otp and client_id. No redirects,
automatic retries or existing access token are used. The request format
comes from a browser capture. The success response is an unverified
assumption tested with mocks. The CLI expects a nonempty access_token and,
when present, a Bearer token_type. It discards any refresh token. It saves
the access token after a separate read-only check succeeds. When expires_in
is present, the session includes the absolute Unix expiry and is checked locally. No login
responses or account passwords are written to disk. An unsuccessful login
leaves the previous credential file unchanged.

### Bearer login

    roest auth login --open --roast 2
    roest auth status
    roest auth status --roast 2

Replace 2 with a log ID you can access. The optional --open flag launches
ROEST Connect API settings with xdg-open on Linux. You sign in and create any
key there yourself. The CLI prompts for a bearer credential with echo disabled.
Never enter your account password at the bearer prompt. Successful verification replaces the local
credential using a private temporary file and an atomic rename. A failed
check leaves the previous credential intact.

Login checks the selected roast with a single detail GET and no telemetry.
Alternatively use --machine ID to check a nonempty first page of summaries.
Without a target login uses ROEST_MACHINE or prompts for a roast ID.
Bare auth status checks local configuration only. Supply --roast or --machine
to test access online. These checks discard response bodies after validation.

For scripts use roest auth login --stdin --roast 2 with standard input
redirected from a private file or secret manager. Do not pass the credential
as a command argument. --stdin refuses interactive terminals. Login never
prints the credential. File credentials use mode 0600. Plain tokens remain supported. JSON sessions may contain access_token
and expires_at (Unix seconds). Status reports known expiry and expired sessions
are rejected locally. Renewal requires login until a refresh flow is verified.

### Accounts and local logout

Set ROEST_ACCOUNT to a short name using letters, digits, underscores and
hyphens. The default file remains auth and named accounts use auth-NAME.
Set ROEST_KEYRING=1 to use Linux Secret Service through secret-tool from
libsecret instead. Keyring storage requires an unlocked session. Failure
does not fall back to file storage. Unset ROEST_TOKEN and ROEST_TOKEN_FILE
before selecting named accounts or keyring mode to prevent accidental mixing.

    ROEST_ACCOUNT=lab roest auth login --roast 2
    ROEST_ACCOUNT=lab roest auth status
    ROEST_ACCOUNT=lab roest auth logout

Logout clears only the selected managed credential. External environment
variables and explicit token files remain under your control. Logout does
not revoke a token on the server.

CLI credential precedence is ROEST_TOKEN, ROEST_TOKEN_FILE, then
$XDG_CONFIG_HOME/roest/auth (default ~/.config/roest/auth). Login writes to
ROEST_TOKEN_FILE when set, otherwise to the default location. An existing
ROEST_TOKEN overrides the saved credential until unset. The library's
Api::from_env remains environment-only. Use Api::from_token_file explicitly
to share the CLI file with a library consumer. No automatic renewal, key
generation or revocation is implemented.

### Authentication references

Artisan documents an API key workflow for importing ROEST roasts and beans.
Its instructions point to https://connect.roestcoffee.com/settings/api.
See https://docs.artisan.tools/web-platform/roasting/roasts/#roest-import and
https://docs.artisan.tools/web-platform/inventory/beans/ for the import workflows.
These describe the Artisan integration. They do not establish a header scheme,
key lifetime, scope or refresh protocol for the endpoints used here. The integration contract for these endpoints remains unverified.

### Explicit API key mode

Use only with provider-confirmed settings. Set exactly one of ROEST_API_KEY_FILE
(private regular file) or ROEST_API_KEY. Explicitly set ROEST_API_KEY_HEADER
to the confirmed header. Supported transports are X-API-Key without a scheme,
or Authorization with ROEST_API_KEY_SCHEME set to the confirmed scheme name.
These are configurable HTTP transports tested with mocks. Neither is a claim
about what ROEST accepts. There is no automatic probing or bearer fallback.

Unset bearer, account and keyring settings first. Check configuration with
roest auth status. Add --roast ID for a read-only check. Keys are managed
externally and cannot be overwritten or removed by login or logout.
Library callers can use Api::from_api_key or Api::from_env.

For a 401 or 403 check account access and replace the token manually. Use chmod
600 on the file. If network requests keep failing, check DNS and connectivity.
Use a private working directory. Treat raw responses, comments, share identifiers,
normalized output and SQLite as confidential. Keep exports in ignored data/.
Review CSV as data with formula evaluation disabled when using spreadsheet tools.

## Streaming retrieval

    roest export --machine 1 --batches 3-4 --concurrency 2 --out data/example

Live exports default to one request at a time. Set --concurrency from 1 to
16 for bounded retrieval after selection. The CLI retains completed captures
until the portable export is written. Sync remains serial and resumable.

RoastQuery::visit_pages awaits an async consumer for each SelectedPage in
server order. Raw bytes include unselected summaries. Returning an error stops
pagination. A later error can invalidate an earlier partial range. The result
is true when the page limit truncated discovery. Capture::stream yields only
requested IDs in input order. Use futures_util::StreamExt::next for incremental
consumption. Dropping the stream cancels pending work.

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
* crates/roast-core/src/model.rs defines Roast, Metrics and Sample. In
  crates/roest-client/src, adapter.rs maps wire types, api.rs returns typed
  values and response bytes, and dataset.rs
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

### Analytical files

    cargo build --features formats --locked
    target/debug/roest export --machine 1 --batches 3-4 --extended --out data/table

formats::export includes the portable archive plus roasts and samples as
NDJSON and Parquet. Each table has a v1.schema.json JSON Schema for a single
JSON row. formats::ndjson also accepts a writer and an iterator. Parquet
preserves sequence, duplicate offsets and nulls. Numeric model fields use
signed 64-bit integers or doubles. Strings use UTF-8. Nested and arbitrary
JSON fields use compact JSON text. All additional files are checksummed.

## Recorded metadata

    roest metadata 2 --format json

Use log.meta.recorded on summaries or details and Capture::recorded on saved
responses. Temperatures, color values and numeric codes retain their source
scale. Batch identifiers may be numeric despite the UUID field name.
ProfileSnapshot::type_code and reversed_drum_direction read the embedded profile.
Sharing identifiers stay out of serialized metadata. Raw captures remain private.

## Profile snapshots and linked details

Use log.profile_snapshot() or roast.profile_snapshot() to read the ID, name,
opaque profile type, batch weight and drum direction from profile_data without
another request. The raw object retains unfamiliar fields. A missing boolean
stays unknown, and batch weight is separate from the measured roast weights.

The optional API methods below follow links already present on an individual
log. They are experimental. The response contract has been tested against
mock HTTP servers only. A live request returned 401 on the known log as well
as the linked resources.

```rust
use roest_rs::{Api, Error};

async fn related(api: &Api, id: u64) -> Result<(), Error> {
    let log = api.roast(id).await?.value;
    let machine = api.machine_for(&log).await?;
    let profile = api.profile_for(&log).await?;
    // Each response retains the raw bytes and the complete JSON value.
    Ok(())
}
```

A missing profile link yields Ok(None). The client verifies the exact API
origin, resource path, numeric ID and trailing slash. It rejects redirects,
query strings, fragments, conflicting snapshot IDs and responses without a
matching numeric id. No discovery, sync or export command follows links
automatically. Keep linked responses private. Live profile settings may have
changed since the roast.

## Inspect raw API shapes

    roest schema tests/fixtures/points.json
    roest schema current.json --baseline previous.json --format json

schema::Shape::parse examines a raw page, log or telemetry array locally,
even when model deserialization fails. Shape::changes reports observed fields
added or missing, type changes (including nulls) and changes in optionality.
Array items share /*. Field names escape ~, / and * as ~0, ~1 and ~2.
An empty array provides no evidence about its children. Compare like responses
from similar machines. Optional sensors and integer versus decimal encodings
can change the observed shape. Reports include field names, never scalar values.

## Event provenance

    roest markers 2 --format json

Roast::markers returns recorded, manual and inferred markers in elapsed order.
The analysis feature adds an estimated turning point if none was recorded.
A recording start alone supplies an inferred charge. Yellowing and dry end
remain distinct. The two first crack fields are both shown when they disagree.
Use timeline for original numeric codes. Their meaning is never inferred.

## Sensor configuration from a log

Both listing entries and individual log responses expose sensor_config().
This borrows the original metadata and requires no datapoints request.

```rust
use roest_rs::adapter::Log;

fn print_probes(log: &Log) {
    if let Some(config) = log.sensor_config() {
        for sensor in config.enabled_sensors() {
            println!("{}  {}", sensor.name, sensor.label.unwrap_or(sensor.name));
        }
    }
}
```

Use config.label("tc0") for an explicit label, or config.sensor("tc0") for the
type code, order, color and raw entry. The same view is available on a normalized
Roast. Absent capability flags stay unknown. Probe counts do not define channel
numbers. Channel::display_name() uses the configured label or the original key.
Observed matches are reported separately in equal_to.

## Discover profiles, sensors and events

    roest catalog --machine 1 --batches 3-4
    roest sensors 2 --format csv
    roest timeline 2 --format json

Use --raw data/export/raw with any of these commands to work offline. The
default format is a terminal table. JSON and CSV preserve the source codes
and structured fields. CLI examples use illustrative IDs.

* catalog groups only the selected summaries by machine, profile, names and
  profile type. Missing profiles stay unassigned. It makes no extra API calls
  to enumerate an account. Use observations::catalog(&selection.roasts) from Rust.
* sensors uses detail and telemetry. Capture::sensors() reports every source
  field except log and url, plus probes from sensor_config.enabled_sensors.
  Values counts non-null rows, including strings and zero. Null means an explicit
  JSON null. Absent means the key was missing. Min/max use numbers only. A probe
  match requires at least two rows, a changing signal and exact numeric equality
  on every row in this capture. It does not establish a permanent wiring map.
* timeline uses only log detail. Log::timeline() and Capture::timeline() preserve
  source order, raw event payloads and unknown codes. Coincident fields are exact
  matches with named offsets or UTC timestamps relative to start. The command
  never creates events from a temperature curve or a nonzero crack signal.

### Measurement reference

ROEST describes the graph conventions in its roasting graph guide
https://www.roestcoffee.com/support/getting-started/roasting-graph-explained-v2
and adjustable parameters guide
https://www.roestcoffee.com/support/getting-started/roasting-parameters-v2.
These describe the instrument display. They do not specify every wire encoding.

| Raw key | Interpretation and limits |
| --- | --- |
| msec | Elapsed milliseconds. Equal offsets preserve API order. |
| bt, et | Bean and drum-air readings. ET is air inside the drum, distinct from exhaust. |
| drum_temp, inlet_temp | Drum and inlet readings. No conversion of temperature scale. |
| target | Profile-dependent setpoint. The graph can target air temperature, bean temperature or power. Treat schema 1 target_temperature as a legacy field name. |
| heat, fan | Heater and exhaust fan settings. The graph presents percentages. The API scale is unverified. Fan does not measure air volume. |
| rpm | Paddle drive revolutions per minute. Schema 1 uses drum_rpm. |
| air_pressure | Source pressure. Reference, sign convention and unit unknown. |
| crack | Values 0, 1 and 2 observed. Counting semantics unverified. |
| rtdN, tcN | Raw RTD and thermocouple channels. Inspect configured labels per roast. |
| pcb_temperature, pcb_humidity | Board readings. Constant zero humidity in the sample cannot distinguish a real zero from a placeholder. |
| data_type, event_type | Opaque per-row codes, separate from the log events array. |

The graph guide describes a 30-second BT window for rate of rise. The exported
bean_rise_per_minute is an adjacent-sample calculation in source units per
minute. It is not a replication of ROEST's graph algorithm.

### Findings from the ten-roast sample

There were three profile IDs and one opaque profile_type value (5). All ten
logs linked machine and profile resources under /machines/{id}/ and
/profiles/{id}/. The saved logs establish those links only. A follow-up request
returned 401 even on a previously accessible log. No linked detail response
schema or collection endpoint is assumed. All ten inventory links were null.

* Across 3,095 rows, rtd2 matched bt, tc0 matched drum_temp and tc1 matched
  inlet_temp exactly. The configuration also labeled tc2 as exhaust. tc3
  reported readings without a configured label. No raw probe matched et
  across all samples. Target was null in the final row of every roast.
* The ten logs each had four events. Codes 0, 4, 5 and 1 coincided respectively
  with start, dry end, first crack and drop/end. These are observations from
  these logs. No global code table is inferred. Datapoint event_type was null
  throughout, even when log events were present.

## Evidence and open questions

A ten-roast capture used GET on https://api.roestcoffee.com
with bearer authorization and Accept application/json; version=1.0.

* /logs/?event_flags=36&machine={id} returned 25 summaries on page one,
  navigation metadata and an absolute next link. Ten were selected for detail. The client validates origin, path and filters,
  disables redirects, and defaults to serial requests with 8 s connect and 30 s request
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
verification. Set YYYYMMDD.0.PATCH in the workspace package and local dependency entries
in Cargo.toml, update Cargo.lock deliberately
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

## Resource discovery

    roest machines --machine 1 --batches 3-4
    roest profiles --machine 1 --since 2020-01-01
    roest inventory --machine 1 --batches 3-4 --format json
    roest machine --log 2
    roest profile --log 2

The plural commands use selected summaries and support --raw. They describe
observed associations, not a complete account inventory. The machine filter
is required by the verified listing endpoint. Use resources::machines,
resources::profiles and resources::inventory with any set of normalized
roasts, including mixed-machine selections. An empty inventory means no
references were present. Profiles preserve per-roast snapshots.

The two singular commands fetch one log then follow its validated link only.
These live detail reads are provisional. Human output omits sensitive fields,
while JSON and CSV expose private detail. No additional routes are assumed.

## Inventory and cupping records

    roest quality 2 --format json
    roest --raw data/export/raw quality 2

Quality::from_log and Capture::quality retain inventory IDs and payloads,
the latest score and the general first comment. No session or score scale
is inferred. Quality works with live details, raw log files and SQLite.

For provider-confirmed collection paths only, set ROEST_INVENTORY_PATH or
ROEST_CUPPING_PATH and run roest inventory-items or roest cuppings. These
explicit requests may include account-wide data. No routes are built in.
Use a slash-delimited path with leading and trailing slashes and no host,
query or credentials. Api::collection accepts a validated CollectionPath.
One page is read. Arrays and results envelopes are supported with opaque
object fields and original response bytes. Live schemas remain unverified.

## Local roast journal

roast-store stores normalized roasts, samples and two original byte streams
per revision. A source namespace and record ID identify each entry. Use
Store::save, list, get and status for local records. The existing ROEST
adapter retains its numeric identifiers and opens older journals in place.
Back up important journals before migrating. Only writable opens migrate.

## Offline queries and backfills

    roest sync --machine 1 --batches 3-4 --db data/journal.sqlite
    roest --offline-db data/journal.sqlite roasts --machine 1
    roest --offline-db data/journal.sqlite inspect 2
    roest --offline-db data/journal.sqlite export --machine 1 --batches 3-4 --out data/copy

Store::read_only opens an existing SQLite database. Store::query accepts the
same RoastQuery filters as discovery and scans all matching local metadata.
Store::capture reconstructs one record from its original bodies. No credentials
are required in offline mode. Linked live requests and sync cannot use it.

Store::sync_with accepts selected summaries and an async fetch function.
Each complete record commits separately. Repeat a failed sync with identical
filters to resume. Finished records whose summaries still match are counted
without downloading or decoding telemetry. Use --refresh for invisible edits.

### Revision history and interrupted refreshes

    roest sync --machine 1 --batches 3-4 --max-age 86400
    roest --offline-db data/roests.sqlite sync-status 2

Default sync reuses completed rows while the summary matches. --max-age
is in seconds and detects historical edits hidden from listings on the next
eligible sync. Zero always checks. --refresh rechecks the selection and can
resume an interrupted refresh with the same ordered summaries. Completed
refreshes clear their checkpoints. Interrupted runs may leave checkpoints
until that selection is retried. Progress is per complete roast.

Store::open initializes history on existing caches. Open once in write mode
before using status on a legacy cache. Store::status reports the last successful
fetch time in Unix seconds. Store::revision reads one-based original bodies.
Changes to either response (including formatting) archive the preceding
pair atomically. Identical responses update check time only. Archives retain
private data and grow with revisions.

## Optional analysis

    cargo build --locked --features analysis
    target/debug/roest analyze 2 --window 30
    target/debug/roest compare 2 3 --window 15
    target/debug/roest stats --machine 1 --batches 3-4

All three accept --offline-db or --raw. For a library-only build enable
analysis without default features. analysis::analyze accepts milliseconds.
The CLI uses seconds. A 30-second window is the default. This is an exact
endpoint difference scaled to one minute, with no interpolation or smoothing.
An absent endpoint yields null. The analysis curve sorts timestamps and uses
the last row at each offset. Missing BT, missing timestamps, backwards steps
and duplicates are counted independently. Raw captures remain unchanged.

Event temperatures and slopes use exact timestamps. The estimated turning point
is the lowest strict local BT minimum after charge before dry end (fallback
first crack, drop or end of available samples). It can be absent or sensitive
to noise. Statistics report population standard deviation and the available
count per metric. JSON uses milliseconds and ratios. Human output uses seconds
and percentages. Temperatures retain the original scale.

### Curve alignment

    roest align 2 3 4 --by first-crack --window 15 --format json

With the analysis feature, analysis::align compares each candidate to the
first log. Choose charge (elapsed zero), turning-point (estimated), first-crack
or drop. A missing marker fails the comparison. Negative offsets precede the
marker. JSON retains unmatched times with null readings. Signed differences,
MAE and RMSE use exact overlapping BT and RoR pairs in compatible source units.
No match yields null statistics. RoR uses the specified window in seconds.

### Advanced curve analysis

    roest study 2 --reference 3 --window 15 --smooth 3 --format json

analysis::study computes net phase rates from exact BT endpoints and reports
numeric crack signal statistics without interpreting the signal as a count.
The reference compares BT at matching elapsed times with the last sample per
offset. Use compatible units. Differences are actual minus reference, with
mean signed error, mean absolute error and RMSE. Supply --target-channel bean,
environment or heater only when the profile confirms its scale and meaning.

The trailing RoR average uses --smooth consecutive readings. Missing RoR
resets the average. Optional --min-reversal selects local minima (possible
crash) and maxima (possible flick) between first crack and drop. Both adjacent
differences must meet this threshold in source units per minute. These are
sampling-sensitive heuristics. Missing markers produce no candidates.

## Artisan export

    cargo build --locked --features artisan
    target/debug/roest --raw data/export/raw artisan 2 --unit C --out roast.alog

Specify the recorded scale (C or F). No temperatures are converted. The
unsigned profile contains seconds, ET, BT and exact charge, dry end, first
crack and drop indices where available. The export requires two distinct
times with complete pairs and keeps the last complete pair at each time.
It reports skipped rows, duplicates and markers without usable indices.
Keep the raw capture for all other channels. Existing files are never overwritten.

Capture::artisan returns the profile and conversion report. Profile::from_json
reads this JSON subset, including files written by Profile::to_alog. It does
not parse arbitrary Python literals. Artisan may ask you to confirm an
unsigned file. Field definitions and loader reference follow.

https://github.com/artisan-roaster-scope/artisan/blob/47c7b78e6abea1ac87bd044c23da5b3de4b50641/src/artisanlib/atypes.py#L139
https://github.com/artisan-roaster-scope/artisan/blob/47c7b78e6abea1ac87bd044c23da5b3de4b50641/src/artisanlib/main.py#L15611

## Local Artisan import

    cargo build --locked --features artisan
    target/debug/roest artisan-import roast.alog --out data/imported

artisan::Imported::from_alog accepts JSON profiles and the common Python
literal subset with quoted keys, lists, numbers, booleans and None. No code
is executed. Unsupported structures fail. Keep the original for all fields
outside the ET/BT subset. The output includes original.alog, roast.json,
samples.json and manifest.json. IDs use the original SHA-256. The directory
must be new. This importer never contacts ROEST or writes its SQLite cache.

Times are rounded to milliseconds relative to charge or, if absent, recording
zero. The recording epoch supplies absolute times when available. No epoch
means absolute timestamps stay null. Missing machine ID uses an empty string.
Temperature mode stays explicit. A -1 reading is treated as missing, following
the Artisan reader and statistics conventions in the upstream source.

https://github.com/artisan-roaster-scope/artisan/blob/47c7b78e6abea1ac87bd044c23da5b3de4b50641/src/artisanlib/canvas.py#L2681

### Offline plots

`roest --raw raw plot 2 --channels bt,et,power --out roast.svg`
creates a private standalone SVG. Pass multiple IDs to overlay elapsed time.
Available channels include bt, et, drum, inlet, target, power, rpm, fan,
airflow, pressure, ror, crack and arbitrary numeric keys via raw:KEY.
Missing values break the trace. Compare records with compatible units.
Annotations refer to the first roast. Existing files are never replaced.

## Telemetry quality checks

    roest telemetry-quality 2 --channel bt --gap-ms 2000 --spike 8

inspect checks one channel in source order. Use plot aliases or raw:KEY.
Rows are zero based. Missing readings, missing times, repeated timestamps,
backward steps and gaps longer than the threshold are flagged individually.
Optional --min and --max are inclusive source-unit limits. A spike is an
isolated reversal at least --spike away from both neighbors. Breaks and
missing values interrupt that test. Findings are candidates for review.
Use --format json or csv for the full list.

## Regular sampling and smoothing

    roest resample 2 --channel bt --step-ms 500 --max-gap-ms 2000 --smooth 3 --format csv

resample sorts timed rows, keeps the last duplicate and starts the grid
at the earliest timed row. No extrapolation. Linear interpolation requires
adjacent finite readings at most max-gap-ms apart. Nulls break a segment.
The separate mean uses a full trailing window of --smooth grid points in
one segment. Each value is marked recorded, interpolated or missing.
Use plot aliases or raw:KEY. Data stays in source units. Choose continuous
channels for interpolation. The grid is limited to one million points.

## Within-profile repeatability

    roest repeatability 2 3 4 --by first-crack --format json

compare groups explicit IDs by machine and profile ID. Both are required.
The snapshot_changed flag warns when embedded profile data differs.
Select comparable source units and coffee lots. This measures variation
within the selection without attributing it to a particular cause.

Choose start, first-crack or drop. A missing requested marker is an error.
Only finite bean readings at identical offsets across the whole group
contribute. The last duplicate wins. No interpolation. The summary reports
the root mean square of per-offset population standard deviations in
source units. Singletons and disjoint curves have no spread estimate.
JSON includes each roast's RMS deviation from the group mean, pointwise
ranges and phase statistics.

## Roast curve fingerprints

    roest similar 2 3 4 --bins 32 --format json

rank compares the first selected roast to each remaining ID. Smaller
distances mean closer bean-temperature shapes. Duration differences are
reported separately. This comparison cannot establish flavor similarity.

fingerprint computes equally spaced time bins from elapsed zero through
drop (or end when drop is absent). Each bin uses the arithmetic mean of
finite recorded readings, keeping the last duplicate. No interpolation.
Every bin must contain data. Use 4 to 1024 bins. The vector is centered and
scaled by its population standard deviation. Distance is the RMS difference
of these dimensionless vectors. Positive affine temperature conversions
preserve shape. Flat curves and incomplete coverage return errors.

## Printable roast laboratory reports

    roest report 2 3 --channels bt,et,ror --out comparison.html

render produces a standalone HTML report with embedded SVG, recorded
identities, phase timings, weight changes and a timing comparison against
the first record. Use plot aliases or raw:KEY. Select compatible scales.
An unavailable channel across the entire selection is an error. Missing
fields display as a dash. No scripts, tracking or remote resources.
The CLI creates a new owner-only file. Treat it as private.
