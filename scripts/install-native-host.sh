#!/usr/bin/env bash
# Pasang (atau hapus) manifest Native Messaging host OpenDownloader untuk browser Chromium di macOS.
#
# Pakai:
#   scripts/install-native-host.sh [--browser chrome|brave|edge|chromium]
#                                  [--host-binary /path/ke/opendownloader-host]
#                                  [--extension-id ID]
#                                  [--uninstall]
#
# Default: Chrome, host di build/OpenDownloader.app (atau rust-core/target/release), dan
# extension ID yang dihitung dari field "key" di chrome-extension/manifest.json.
set -euo pipefail

HOST_NAME="com.opendownloader.chrome_host"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SUPPORT="$HOME/Library/Application Support"

browser="chrome"
# Host di dalam bundel aplikasi (hasil scripts/build-app.sh) lebih disukai karena bisa membuka aplikasinya.
host_binary="$ROOT/build/OpenDownloader.app/Contents/MacOS/opendownloader-host"
[[ -x "$host_binary" ]] || host_binary="$ROOT/rust-core/target/release/opendownloader-host"
extension_id=""
uninstall=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --browser)      browser="${2:?--browser butuh nilai}"; shift 2 ;;
    --host-binary)  host_binary="${2:?--host-binary butuh nilai}"; shift 2 ;;
    --extension-id) extension_id="${2:?--extension-id butuh nilai}"; shift 2 ;;
    --uninstall)    uninstall=1; shift ;;
    -h|--help)      sed -n '2,12p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *)              echo "Argumen tidak dikenal: $1" >&2; exit 2 ;;
  esac
done

case "$browser" in
  chrome)   dir="$SUPPORT/Google/Chrome/NativeMessagingHosts" ;;
  brave)    dir="$SUPPORT/BraveSoftware/Brave-Browser/NativeMessagingHosts" ;;
  edge)     dir="$SUPPORT/Microsoft Edge/NativeMessagingHosts" ;;
  chromium) dir="$SUPPORT/Chromium/NativeMessagingHosts" ;;
  *) echo "Browser tidak didukung: $browser (chrome|brave|edge|chromium)" >&2; exit 2 ;;
esac
target="$dir/$HOST_NAME.json"

if [[ $uninstall -eq 1 ]]; then
  if [[ -f "$target" ]]; then rm -- "$target"; echo "Dihapus: $target"; else echo "Tidak ada: $target"; fi
  exit 0
fi

# ID extension = 32 hex pertama SHA-256 dari kunci publik DER, dipetakan 0-9a-f -> a-p.
if [[ -z "$extension_id" ]]; then
  key_b64="$(plutil -extract key raw -o - "$ROOT/chrome-extension/manifest.json")"
  extension_id="$(printf '%s' "$key_b64" | openssl base64 -d -A | openssl dgst -sha256 -binary \
    | xxd -p -c 64 | cut -c1-32 | tr '0-9a-f' 'a-p')"
fi
if [[ ! "$extension_id" =~ ^[a-p]{32}$ ]]; then
  echo "Extension ID tidak valid: '$extension_id'" >&2; exit 1
fi

if [[ "$host_binary" != /* ]]; then host_binary="$PWD/$host_binary"; fi
if [[ ! -x "$host_binary" ]]; then
  echo "Biner host tidak ada atau tidak executable: $host_binary" >&2
  echo "Build dulu: scripts/build-app.sh" >&2
  exit 1
fi
# Path ditulis apa adanya ke JSON; tolak karakter yang butuh escaping.
if [[ "$host_binary" == *'"'* || "$host_binary" == *'\'* ]]; then
  echo "Path biner tidak boleh mengandung \" atau \\: $host_binary" >&2; exit 1
fi

mkdir -p "$dir"
tmp="$(mktemp "$dir/.$HOST_NAME.XXXXXX")"
trap 'rm -f "$tmp"' EXIT
cat > "$tmp" <<JSON
{
  "name": "$HOST_NAME",
  "description": "OpenDownloader Chrome Native Messaging Host",
  "path": "$host_binary",
  "type": "stdio",
  "allowed_origins": [
    "chrome-extension://$extension_id/"
  ]
}
JSON
chmod 644 "$tmp"
mv -- "$tmp" "$target"
trap - EXIT

echo "Terpasang: $target"
echo "  host      : $host_binary"
echo "  extension : chrome-extension://$extension_id/"
