#!/usr/bin/env bash
# Salin binding UniFFI hasil scripts/build-core.sh ke Swift Package (App/), tanpa mengubah isinya.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE="$ROOT/build/core"
APP="$ROOT/App/Sources"

[[ -f "$CORE/swift/opendownloader_core.swift" ]] || { echo "Jalankan scripts/build-core.sh dulu." >&2; exit 1; }

mkdir -p "$APP/CoreBridge" "$APP/opendownloader_coreFFI/include"
cp "$CORE/include/opendownloader_coreFFI.h" "$APP/opendownloader_coreFFI/include/opendownloader_coreFFI.h"
cp "$CORE/swift/opendownloader_core.swift" "$APP/CoreBridge/opendownloader_core.swift"

echo "Binding disalin ke App/Sources/{CoreBridge,opendownloader_coreFFI}"
