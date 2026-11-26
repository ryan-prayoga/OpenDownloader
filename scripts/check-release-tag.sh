#!/usr/bin/env bash
# Pastikan tag rilis (vX.Y.Z) sama dengan versi aplikasi. App membandingkan keduanya saat cek update.
#
# Pakai: scripts/check-release-tag.sh v0.1.0
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tag="${1:?pakai: check-release-tag.sh vX.Y.Z}"
version="$(grep -m1 '^version' "$ROOT/rust-core/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"

if [[ "$tag" != "v$version" ]]; then
  echo "Tag $tag tidak sama dengan versi $version di rust-core/Cargo.toml" >&2
  exit 1
fi
echo "Tag $tag cocok dengan versi aplikasi."
