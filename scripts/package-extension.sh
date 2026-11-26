#!/usr/bin/env bash
# Kemas extension (tanpa tes) menjadi zip untuk halaman rilis.
#
# Hasil: build/release/OpenDownloader-extension-<versi extension>.zip
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/build/release"
version="$(plutil -extract version raw -o - "$ROOT/chrome-extension/manifest.json")"
zip_path="$OUT/OpenDownloader-extension-$version.zip"

mkdir -p "$OUT"
[[ ! -e "$zip_path" ]] || { echo "Sudah ada: $zip_path (pindahkan dulu)" >&2; exit 1; }
cd "$ROOT/chrome-extension"
zip -q -r "$zip_path" . -x 'test/*' -x '*.DS_Store'
echo "Selesai: $zip_path"
