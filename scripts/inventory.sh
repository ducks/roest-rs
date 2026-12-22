#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
# Keep package boundaries in the allowlist. Cargo adds VCS metadata at packaging.
for crate in roast-core roast-analysis roast-formats roast-plot roast-store roast-quality roast-resample roast-repeatability roast-fingerprints roast-report roest-client roest-cli roest-rs; do
  cargo package --locked --allow-dirty --list -p "$crate" |
    sed -e '/^\.cargo_vcs_info\.json$/d' -e "s|^|$crate/|" | sort
done
