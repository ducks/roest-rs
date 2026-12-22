# Workspace releases

The root package roest-rs keeps the roest executable and the existing Rust
imports. A release also ships roast-core, roast-analysis, roast-formats,
roast-plot, roast-store, roast-quality, roast-resample, roast-repeatability, roast-fingerprints, roast-report, roest-client and roest-cli. All packages use
the same date-based version and dual license. Nothing is published by CI.

## Prepare and verify

1. Update the workspace version and all local dependency versions in
   Cargo.toml together. Use YYYYMMDD.0.PATCH and increment PATCH for another
   release on the same date. A new date changes the Cargo major version.
   Update Cargo.lock, README.md and CHANGELOG.md together.
2. Run make setup, make demo and make release-check. Cargo packages the
   workspace together so it can verify unpublished dependencies locally.
   Run CARGO_NET_OFFLINE=true make release-check with a populated cache.
3. Compare bash scripts/inventory.sh against scripts/crate-files. Review
   additions before changing the allowlist. Inspect each package for both
   licenses, its normalized manifest and any private data. Never package
   data/, credentials, local capture tests or personal roast records.
4. Run cargo test --locked --all-features --test private -- --ignored only
   with the local captures available. Run make rehearse on a clean commit.
   It requests a Cargo dry run and installs the local sources in a temporary
   directory. It may need access to the crates.io index.
5. Run make release for local distribution archives. Check the revision,
   SHA256SUMS and extracted executable. Never distribute a dirty preview.
   Confirm the crates.io account can publish all workspace names before uploading.
   A dry run does not reserve package names.

## When authorized

Run cargo publish --workspace --locked --registry crates-io from the reviewed
commit. Cargo orders the dependencies. For individual publication, publish
roast-core first, then roast-analysis, roast-formats, roast-plot, roast-store, roast-quality, roast-resample, roast-repeatability, roast-fingerprints and roast-report,
then roest-client, roest-cli and finally roest-rs. In a partial release check
the registry before retrying. Published versions cannot be overwritten.

Verify a fresh cargo install roest-rs --locked --version '=VERSION', an
all-feature build, downstream imports and the package checksums. Tag the
reviewed revision once and upload the matching artifacts when authorized.
Keep existing tags intact. For a regression consider yanking the affected
version and ship a corrected patch.

https://doc.rust-lang.org/cargo/reference/publishing.html


## Rechecking a version during development

Cargo can reuse compiled dependencies from an earlier local package run
with the same version. If workspace tests pass but tarball verification
reports missing new APIs, clear the workspace packages' debug artifacts
and run the checks again.

    cargo clean --profile dev -p roast-core -p roast-analysis -p roast-formats -p roast-plot -p roast-store -p roast-quality -p roast-resample -p roast-repeatability -p roast-fingerprints -p roast-report -p roest-client -p roest-cli -p roest-rs
    CARGO_NET_OFFLINE=true make release-check
