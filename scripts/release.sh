#!/usr/bin/env bash
# Rakit rilis: build app -> tanda tangan (hardened runtime) -> DMG -> notarization -> staple.
#
# Pakai: scripts/release.sh [--skip-core] [--skip-build] [--no-layout]
#   --skip-core   teruskan ke build-app.sh (pakai build/core yang ada)
#   --skip-build  pakai build/OpenDownloader.app apa adanya (hanya tanda tangan + DMG)
#   --no-layout   DMG polos lewat hdiutil (tanpa Finder/AppleScript; untuk CI tanpa GUI)
#
# Lingkungan:
#   SIGN_IDENTITY   nama identitas, mis. "Developer ID Application: Nama (TEAMID)".
#                   Default "-" (ad-hoc): hardened runtime tetap aktif, tapi TIDAK bisa dinotarisasi.
#   NOTARY_PROFILE  nama profil dari `xcrun notarytool store-credentials`. Kosong = lewati notarization.
#
# Hasil: build/release/OpenDownloader-<versi>.dmg
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SIGN_IDENTITY="${SIGN_IDENTITY:--}"
NOTARY_PROFILE="${NOTARY_PROFILE:-}"
ENTITLEMENTS="$ROOT/scripts/release/OpenDownloader.entitlements"
APP="$ROOT/build/OpenDownloader.app"
OUT="$ROOT/build/release"

build_args=(); skip_build=0; layout=1
for arg in "$@"; do
  case "$arg" in
    --skip-core) build_args+=(--skip-core) ;;
    --skip-build) skip_build=1 ;;
    --no-layout) layout=0 ;;
    *) echo "Argumen tidak dikenal: $arg" >&2; exit 2 ;;
  esac
done

if [[ "$SIGN_IDENTITY" == "-" ]]; then
  timestamp=(--timestamp=none)
  [[ -z "$NOTARY_PROFILE" ]] || { echo "NOTARY_PROFILE butuh SIGN_IDENTITY Developer ID; ad-hoc ditolak Apple." >&2; exit 2; }
else
  timestamp=(--timestamp)   # wajib untuk notarization
  security find-identity -v -p codesigning | grep -qF "$SIGN_IDENTITY" \
    || { echo "Identitas tidak ada di keychain: $SIGN_IDENTITY" >&2; exit 1; }
fi

if [[ $skip_build -eq 0 ]]; then
  "$ROOT/scripts/build-app.sh" ${build_args[@]+"${build_args[@]}"}
fi
[[ -d "$APP" ]] || { echo "Tidak ada $APP" >&2; exit 1; }
VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist")"

echo "==> codesign ($SIGN_IDENTITY, hardened runtime)"
# Urutan: biner bersarang dulu, bundel terakhir. Tanpa --deep (Apple tidak menyarankannya).
codesign --force --options runtime "${timestamp[@]}" --sign "$SIGN_IDENTITY" "$APP/Contents/MacOS/opendownloader-host"
codesign --force --options runtime "${timestamp[@]}" --entitlements "$ENTITLEMENTS" --sign "$SIGN_IDENTITY" "$APP"
codesign --verify --strict --verbose=2 "$APP"
# Ditampung dulu: `codesign | grep -q` di bawah pipefail bisa gagal palsu (grep menutup pipa lebih
# dulu, codesign mati kena SIGPIPE).
signature="$(codesign -dv "$APP" 2>&1)"
grep -q 'flags=.*runtime' <<<"$signature" || { echo "Hardened runtime tidak aktif" >&2; exit 1; }
entitlements="$(codesign -d --entitlements - --xml "$APP" 2>/dev/null)"
grep -q 'automation.apple-events' <<<"$entitlements" \
  || { echo "Entitlement apple-events tidak tertanam" >&2; exit 1; }

mkdir -p "$OUT"
DMG="$OUT/OpenDownloader-$VERSION.dmg"
rm -f "$DMG"
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/odl-dmg.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
cp -R "$APP" "$STAGE/"

echo "==> DMG"
if [[ $layout -eq 1 ]] && command -v create-dmg >/dev/null; then
  swift "$ROOT/scripts/release/make-dmg-background.swift" "$OUT/dmg-background.png"
  create-dmg --volname "OpenDownloader" --background "$OUT/dmg-background.png" \
    --window-pos 200 120 --window-size 600 400 --icon-size 112 \
    --icon "OpenDownloader.app" 160 200 --hide-extension "OpenDownloader.app" \
    --app-drop-link 440 200 --no-internet-enable "$DMG" "$STAGE"
else
  ln -s /Applications "$STAGE/Applications"
  hdiutil create -volname "OpenDownloader" -srcfolder "$STAGE" -format UDZO -ov "$DMG" >/dev/null
fi
hdiutil verify "$DMG" >/dev/null
[[ "$SIGN_IDENTITY" == "-" ]] || codesign --force "${timestamp[@]}" --sign "$SIGN_IDENTITY" "$DMG"

if [[ -n "$NOTARY_PROFILE" ]]; then
  echo "==> notarization (bisa beberapa menit)"
  xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" --wait
  xcrun stapler staple "$DMG"
  xcrun stapler validate "$DMG"
  spctl -a -t open --context context:primary-signature -v "$DMG"
else
  echo "==> notarization DILEWATI (SIGN_IDENTITY/NOTARY_PROFILE tidak diisi): DMG ini hanya untuk mesin ini."
fi

shasum -a 256 "$DMG"
echo "Selesai: $DMG"
