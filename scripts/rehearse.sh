#!/usr/bin/env bash
# Exercise the publication path in an isolated copy of the reviewed archive.
set -euo pipefail
version=$(awk -F '"' '/^version =/{print $2;exit}' Cargo.toml)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
tar -xzf "target/package/roest-rs-$version.crate" -C "$tmp"
cd "$tmp/roest-rs-$version"
cp Cargo.toml.orig Cargo.toml
sed -i 's/^publish = false$/publish = ["crates-io"]/' Cargo.toml
cargo publish --dry-run --locked --registry crates-io
cargo install --locked --offline --path . --root "$tmp/install"
test "$("$tmp/install/bin/roest" --version)" = "roest $version"
"$tmp/install/bin/roest" --help
