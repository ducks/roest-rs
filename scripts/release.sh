#!/usr/bin/env bash
set -euo pipefail
version=$(awk -F '"' '/^version =/{print $2;exit}' Cargo.toml)
[[ $version =~ ^[0-9]{8}\.0\.[0-9]+$ ]]
grep -Fx "## $version" CHANGELOG.md
test "$(target/release/roest --version)" = "roest $version"
crates=(roast-core roast-analysis roast-formats roast-plot roast-store roast-quality roast-resample roast-repeatability roast-fingerprints roast-report roest-client roest-cli roest-rs)
bash scripts/inventory.sh >target/reviewed-files
diff -u scripts/crate-files target/reviewed-files
cargo package --workspace --allow-dirty --locked --registry crates-io
if [[ $1 == prepare ]]; then
  test ! -L dist
  mkdir -p dist
  dest="dist/$version-$(uname -m)-$(uname -s)"
  mkdir "$dest"
  for crate in "${crates[@]}"; do
    cp "target/package/$crate-$version.crate" "$dest/"
  done
  tar czf "$dest/roest.tar.gz" README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE -C target/release roest
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  tar xzf "$dest/roest.tar.gz" -C "$tmp"
  cmp "$tmp/roest" target/release/roest
  "$tmp/roest" --version
  (git rev-parse --verify HEAD 2>/dev/null || echo unborn) > "$dest/revision"
  git status --porcelain >> "$dest/revision"
  (cd "$dest" && sha256sum *.crate *.tar.gz revision >SHA256SUMS && sha256sum -c SHA256SUMS)
fi
