#!/usr/bin/env bash
# Bangun OpenDownloader.app: core Rust, binding Swift, aplikasi SwiftUI, lalu rakit bundel.
#
# Pakai: scripts/build-app.sh [--skip-core] [--debug]
#   --skip-core  pakai build/core yang sudah ada (lewati cargo dan uniffi)
#   --debug      konfigurasi debug (default: release)
#
# Hasil: build/OpenDownloader.app (ditandatangani ad-hoc, hanya untuk dijalankan di mesin ini).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CONFIG=release
skip_core=0
for arg in "$@"; do
  case "$arg" in
    --skip-core) skip_core=1 ;;
    --debug) CONFIG=debug ;;
    *) echo "Argumen tidak dikenal: $arg" >&2; exit 2 ;;
  esac
done

if [[ $skip_core -eq 0 ]]; then
  "$ROOT/scripts/build-core.sh" --no-typecheck
fi
"$ROOT/scripts/sync-bridge.sh"

echo "==> opendownloader-host (native messaging host)"
(cd "$ROOT/rust-core" && MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}" \
  cargo build --release -p opendownloader-host --target aarch64-apple-darwin)
HOST_BINARY="$ROOT/rust-core/target/aarch64-apple-darwin/release/opendownloader-host"
[[ -x "$HOST_BINARY" ]] || { echo "Biner host tidak ditemukan: $HOST_BINARY" >&2; exit 1; }

echo "==> swift build -c $CONFIG"
cd "$ROOT/App"
# SwiftPM menautkan lewat clang dengan --sysroot, sehingga versi SDK tidak terbaca dan biner
# dicap "sdk 14.0". macOS lalu menggambarnya dengan tampilan lama (popover bersudut lancip,
# tombol pra-Liquid Glass). -isysroot membuat linker mencatat versi SDK yang sebenarnya.
SDK_PATH="$(xcrun --sdk macosx --show-sdk-path)"
SDK_VERSION="$(xcrun --sdk macosx --show-sdk-version)"
swift build -c "$CONFIG" --product OpenDownloader \
  -Xswiftc -Xclang-linker -Xswiftc -isysroot -Xswiftc -Xclang-linker -Xswiftc "$SDK_PATH"
BIN_DIR="$(swift build -c "$CONFIG" --show-bin-path)"
BINARY="$BIN_DIR/OpenDownloader"
[[ -x "$BINARY" ]] || { echo "Biner tidak ditemukan: $BINARY" >&2; exit 1; }
# Tanpa `grep -q`: di bawah pipefail ia bisa menutup pipa lebih dulu dan membuat otool gagal palsu.
otool -l "$BINARY" | grep "^ *sdk $SDK_VERSION\$" >/dev/null \
  || { echo "Biner tidak dicap SDK $SDK_VERSION; tampilannya akan memakai gaya lama." >&2; exit 1; }

APP="$ROOT/build/OpenDownloader.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BINARY" "$APP/Contents/MacOS/OpenDownloader"
# Host ditaruh di bundel supaya path-nya stabil dan host bisa menemukan aplikasi untuk dibuka.
cp "$HOST_BINARY" "$APP/Contents/MacOS/opendownloader-host"

echo "==> ikon"
swift "$ROOT/scripts/make-icon.swift" "$ROOT/build/icon"
cp "$ROOT/build/icon/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"

VERSION="$(grep -m1 '^version' "$ROOT/rust-core/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>OpenDownloader</string>
  <key>CFBundleDisplayName</key><string>OpenDownloader</string>
  <key>CFBundleIdentifier</key><string>dev.opendownloader.app</string>
  <key>CFBundleExecutable</key><string>OpenDownloader</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>OpenDownloader can shut down your Mac when all downloads finish, if you choose that in Settings.</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null

echo "==> codesign (ad-hoc)"
codesign --force --sign - "$APP/Contents/MacOS/opendownloader-host"
codesign --force --sign - "$APP"

echo
echo "Selesai: $APP"
echo "Jalankan: open \"$APP\""
