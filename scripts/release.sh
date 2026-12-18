#!/usr/bin/env bash
set -euo pipefail
version=$(awk -F '"' '/^version =/{print $2;exit}' Cargo.toml)
[[ $version =~ ^[0-9]{8}\.0\.[0-9]+$ ]]
grep -Fx "## $version" CHANGELOG.md
test "$(target/release/roest --version)" = "roest $version"
cargo package --allow-dirty --locked --list >target/contents
# Cargo adds revision metadata when HEAD exists.
export LC_ALL=C
sed '/^\.cargo_vcs_info\.json$/d' target/contents | sort >target/reviewed-files
diff -u scripts/crate-files target/reviewed-files
cargo package --allow-dirty --locked
if [[ $1 == prepare ]]; then
  test ! -L dist
  mkdir -p dist
  dest="dist/$version-$(uname -m)-$(uname -s)"
  mkdir "$dest"
  cp "target/package/roest-rs-$version.crate" "$dest/"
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
