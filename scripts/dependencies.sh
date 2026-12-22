#!/usr/bin/env bash
set -euo pipefail
for crate in roast-core roast-analysis roast-formats roast-plot roast-quality roast-resample roast-repeatability roast-fingerprints roast-report; do
  tree=$(cargo tree --locked -p "$crate" --all-features --edges normal --prefix none)
  if grep -E '^(roest-.*|reqwest|rusqlite|tokio|rpassword) v' <<<"$tree"; then
    echo "Unexpected adapter or runtime dependency in $crate" >&2
    exit 1
  fi
done
tree=$(cargo tree --locked -p roast-store --all-features --edges normal --prefix none)
if grep -E '^(roest-.*|reqwest|tokio|rpassword) v' <<<"$tree"; then
  echo "Unexpected adapter or runtime dependency in roast-store" >&2
  exit 1
fi
