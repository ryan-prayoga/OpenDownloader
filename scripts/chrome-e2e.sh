#!/usr/bin/env bash
# Menyiapkan uji manual ekstensi Chrome: server lokal lambat dengan halaman berisi tautan test.zip,
# lalu membuka app. Tekan Ctrl+C untuk berhenti (server dimatikan; app tetap berjalan).
#
# Prasyarat: scripts/build-app.sh, scripts/install-native-host.sh, dan ekstensi di
# chrome-extension/ sudah dimuat (chrome://extensions > Developer mode > Load unpacked / Reload).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$ROOT/build/OpenDownloader.app"
[[ -d "$APP" ]] || { echo "Jalankan scripts/build-app.sh dulu." >&2; exit 1; }

WORK="$(mktemp -d "${TMPDIR:-/tmp}/odl-chrome-e2e.XXXXXX")"
server_pid=""
trap '[[ -n "$server_pid" ]] && kill "$server_pid" 2>/dev/null; rm -rf "$WORK"' EXIT

python3 "$ROOT/scripts/swift-smoke/range_server.py" 16777216 "$WORK/server.info" 60 >/dev/null 2>&1 &
server_pid=$!
for _ in $(seq 1 100); do [[ -s "$WORK/server.info" ]] && break; sleep 0.2; done
read -r port sha < "$WORK/server.info"

echo "Halaman uji : http://127.0.0.1:$port/"
echo "SHA-256 file: $sha"
echo "Buka halaman itu di Chrome dan klik 'Download test.zip'."
echo "Unduhan harus muncul di OpenDownloader, bukan di daftar unduhan Chrome."
echo "(Ctrl+C untuk berhenti)"
wait "$server_pid"
