# First crates.io release

The distribution unit is one crate named roest-rs. Library users import
roest_rs and cargo install builds the roest executable. The initial target
is x86_64 Linux. There is no automated publication job.

## Rehearse

From a trusted checkout run make setup and make rehearse. This runs the local
release gate, compares the package inventory with scripts/crate-files, and
extracts the verified archive into a temporary directory. Only the temporary
manifest permits crates.io. Cargo runs publish with --dry-run and may contact
the registry. The installation smoke test uses the locked offline dependency
cache and a disposable install root. No ROEST account is required. The
repository keeps publish = false. For a registry-free check with dependencies
already cached, use CARGO_NET_OFFLINE=true make release-check.

Review the actual archive under target/package, including Cargo.toml.orig,
Cargo.lock, example identifiers and every fixture. An inventory check alone
cannot detect sensitive content inside an approved file. Never package data/,
sample.env, token files, capture scripts or the private replay test. Rebuild
from the reviewed version instead of distributing earlier preview archives.

## Decisions before enabling publication

1. Verify both LICENSE-MIT and LICENSE-APACHE appear in the crate and binary
   archive. The license is MIT OR Apache-2.0. Review fixtures, the public source
   URL and the full Git tree before distribution.
2. Keep YYYYMMDD.0.PATCH for all releases. Increment PATCH for a second release
   on the same date. A new date changes the Cargo major version, so document
   API changes and require downstream users to opt in to new dates.
3. Check default, library-only and SQLite builds. Run the private replay test
   locally. Confirm the crate name, registry ownership, verified email and
   publishing credentials outside the project. A successful dry run does not
   reserve a name or prove ownership.

## When authorized

Set publish to ["crates-io"] only for the reviewed candidate. Update the
version, lockfile and notes together. Commit only approved files. Run
make release-check and make rehearse on a clean revision. Run cargo publish
--dry-run --locked --registry crates-io directly on that revision too. Review
the final archive and CI results. Treat uploading, tagging and pushing as
separate actions requiring authorization.

After upload, verify the exact version with a clean cargo install --locked
--version '=VERSION' roest-rs and a small downstream Rust build. Check the
published documentation and CLI version. Record the revision and checksum.
If an upload times out, check the registry before retrying. Published versions
cannot be overwritten. For a defective release consider yanking the affected
version and ship a corrected new version. Keep existing tags intact.

Cargo publishing reference
https://doc.rust-lang.org/cargo/reference/publishing.html
