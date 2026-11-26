#!/usr/bin/env bash
# Jalankan tes Swift Package (App/) dengan Swift Testing.
#
# Di toolchain Command Line Tools (tanpa Xcode.app) plugin makro `TestingMacros` kadang
# tidak termuat saat kompilasi ("plugin for module 'TestingMacros' not found"), sekitar
# separuh dari build pada macOS 27.2 / Swift 6.4.2. Itu kegagalan lingkungan, bukan tes,
# jadi hanya kegagalan itu yang diulang. Kegagalan tes sungguhan langsung dilaporkan.
#
# Pakai: scripts/test-app.sh [argumen swift test, mis. --filter FormattingTests]
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT/App"

max_attempts=20
for attempt in $(seq 1 "$max_attempts"); do
  log="$(mktemp)"
  swift test "$@" 2>&1 | tee "$log"
  status=${PIPESTATUS[0]}
  if [[ $status -eq 0 ]]; then rm -f "$log"; exit 0; fi
  if grep -q "plugin for module 'TestingMacros' not found" "$log"; then
    echo ">>> plugin TestingMacros tidak termuat (percobaan $attempt/$max_attempts), mengulang build..." >&2
    rm -f "$log"
    continue
  fi
  rm -f "$log"
  exit "$status"
done
echo "Plugin TestingMacros gagal termuat $max_attempts kali berturut-turut." >&2
exit 1
