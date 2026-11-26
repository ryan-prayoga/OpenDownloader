#!/usr/bin/env bash
# Smoke test jembatan: kompilasi program Swift + binding UniFFI, link ke libopendownloader_core.a,
# lalu unduh dari server Range lokal. Jalankan scripts/build-core.sh lebih dulu.
#
# Pakai: scripts/smoke-swift-bridge.sh [ukuran_byte]   (default 3 MiB)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE="$ROOT/build/core"
SMOKE_DIR="$ROOT/scripts/swift-smoke"
SIZE="${1:-3145728}"

[[ -f "$CORE/lib/libopendownloader_core.a" ]] || { echo "Jalankan scripts/build-core.sh dulu." >&2; exit 1; }

WORK="$(mktemp -d "${TMPDIR:-/tmp}/odl-smoke.XXXXXX")"
server_pid=""
cleanup() {
  if [[ -n "$server_pid" ]]; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
  fi
  rm -rf "$WORK"
}
trap cleanup EXIT

echo "==> swiftc"
# Framework yang dipakai rustls-platform-verifier dan deteksi proxy sistem.
swiftc -O -swift-version 5 \
  -I "$CORE/include" \
  "$CORE/swift/opendownloader_core.swift" "$SMOKE_DIR/main.swift" \
  -L "$CORE/lib" -lopendownloader_core \
  -framework Security -framework CoreFoundation -framework SystemConfiguration \
  -o "$WORK/smoke"

echo "==> server Range lokal ($SIZE byte)"
python3 "$SMOKE_DIR/range_server.py" "$SIZE" "$WORK/server.info" &
server_pid=$!
for _ in $(seq 1 100); do [[ -s "$WORK/server.info" ]] && break; sleep 0.05; done
[[ -s "$WORK/server.info" ]] || { echo "server tidak siap" >&2; exit 1; }
read -r port sha < "$WORK/server.info"

echo "==> jalankan smoke (port $port)"
mkdir -p "$WORK/out"
"$WORK/smoke" "http://127.0.0.1:$port/file.bin" "$WORK/out" "$SIZE" "$sha"
