#!/usr/bin/env bash
# Cargo stages unpublished workspace dependencies in a temporary local registry.
set -euo pipefail
version=$(awk -F '"' '/^version =/{print $2;exit}' Cargo.toml)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cargo publish --dry-run --workspace --locked --registry crates-io
cargo install --locked --offline --path . --root "$tmp/install" --all-features
test "$("$tmp/install/bin/roest" --version)" = "roest $version"
"$tmp/install/bin/roest" --help
