# Release history

## 20261220.0.0

Expand the workspace with roast-store and roast-plot. Sync explicitly selected
records from live or saved ROEST data and local Artisan profiles. Preserve
source documents, declare units and distinguish recorded and inferred events.

Split the project into a Cargo workspace. Use roast-core, roast-analysis and
roast-formats independently of the ROEST API. Capture::record and
Imported::record borrow the same model for analysis without copying samples.

The root roest-rs package keeps the existing imports, feature names and
roest executable. roest-client contains the adapter and optional SQLite
cache. roest-cli provides command handling. All packages use MIT OR Apache-2.0.

## 20261219.0.0

- Compare raw API response shapes and inspect recorded machine, batch, profile and color metadata.
- Stream selected pages, bound concurrent downloads, resume interrupted refreshes and inspect SQLite revisions.
- Export Parquet, NDJSON and versioned JSON Schemas with the optional formats feature.
- Import Artisan profiles from JSON or a restricted Python literal subset and preserve the original bytes.
- Align curves at charge, estimated turning point, first crack or drop. Compare phase rates, targets and reference curves.
- Read recorded inventory and cupping information. Live collections and API key headers require explicit configuration. Their ROEST contracts remain unverified.

This date-based release changes the Cargo major version. Update existing dependency requirements to 20261219.0.0. The Linux archive includes all optional features. For the equivalent Cargo installation, run

    cargo install roest-rs --locked --version 20261219.0.0 --features analysis,artisan,formats

## 20261218.0.1

Added offline SQLite queries and resumable imports. List machines, profiles and inventory references from selected roasts.

Added optional analysis and Artisan features. Compare roasts, calculate windowed rate of rise and export unsigned .alog profiles with an explicit temperature scale.

Added named accounts, optional Linux keyring storage, session expiry checks and local logout. Automatic renewal remains unsupported.

Added experimental interactive Connect login with an optional one-time code and a single token request.

Added CLI bearer login, private credential storage, optional browser handoff and local or remote authentication status checks.

Added offline profile snapshots and opt-in reads of machine and profile links. Live detail schemas remain unverified.

Added typed sensor configuration and label lookup on log summaries and normalized roasts. Added per-roast channel inspection, event timing correlations and machine/profile discovery from selected logs.

## 20261218.0.0

Dual MIT or Apache-2.0 licensing. Added reusable discovery and date ranges, typed API errors, in-memory replay, and optional CLI and SQLite features.

## 20261217.0.0

Initial local preview with read-only capture, offline replay, normalized JSON and CSV, and incremental SQLite imports.
