#!/usr/bin/env bash
# Bangun libopendownloader_core.a dan hasilkan binding Swift (UniFFI).
#
# Pakai:
#   scripts/build-core.sh [--no-typecheck]
#
# Hasil di build/core/:
#   lib/libopendownloader_core.a      staticlib (universal kalau kedua target macOS terpasang)
#   swift/opendownloader_core.swift   binding Swift
#   include/*.h, module.modulemap     header C dan modulemap untuk modul opendownloader_coreFFI
#
# Target yang dibangun: aarch64-apple-darwin, ditambah x86_64-apple-darwin kalau
# sudah dipasang lewat `rustup target add x86_64-apple-darwin`.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/build/core"
LIB_NAME="libopendownloader_core.a"
typecheck=1
[[ "${1:-}" == "--no-typecheck" ]] && typecheck=0

cd "$ROOT/rust-core"

# Samakan dengan platforms: [.macOS(.v14)] di App/Package.swift. Tanpa ini objek Rust dan C
# (SQLite, aws-lc) dikompilasi untuk versi macOS SDK saat ini dan linker memperingatkan.
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"

targets=(aarch64-apple-darwin)
if rustup target list --installed 2>/dev/null | grep -qx "x86_64-apple-darwin"; then
  targets+=(x86_64-apple-darwin)
fi

libs=()
for target in "${targets[@]}"; do
  echo "==> cargo build --release --target $target"
  cargo build --release -p opendownloader-core --target "$target"
  libs+=("target/$target/release/$LIB_NAME")
done

rm -rf "$OUT"
mkdir -p "$OUT/lib" "$OUT/swift" "$OUT/include"

if [[ ${#libs[@]} -eq 1 ]]; then
  cp "${libs[0]}" "$OUT/lib/$LIB_NAME"
else
  echo "==> lipo (${targets[*]})"
  lipo -create "${libs[@]}" -output "$OUT/lib/$LIB_NAME"
fi

# Metadata UniFFI dibaca dari arsip thin pertama; hasilnya sama untuk semua arsitektur.
echo "==> uniffi-bindgen-swift"
bindgen=(cargo run --quiet -p uniffi-bindgen-swift --)
"${bindgen[@]}" "${libs[0]}" "$OUT/swift" --swift-sources
"${bindgen[@]}" "${libs[0]}" "$OUT/include" --headers
# Nama modul harus sama dengan yang di-import binding Swift (`import opendownloader_coreFFI`).
"${bindgen[@]}" "${libs[0]}" "$OUT/include" --modulemap --modulemap-filename module.modulemap \
  --module-name opendownloader_coreFFI

if [[ $typecheck -eq 1 ]]; then
  if command -v swiftc >/dev/null; then
    echo "==> swiftc -typecheck"
    swiftc -typecheck -swift-version 5 -I "$OUT/include" "$OUT"/swift/*.swift
  else
    echo "swiftc tidak ditemukan: typecheck dilewati" >&2
  fi
fi

echo
echo "Selesai: $OUT"
ls -lh "$OUT/lib" "$OUT/swift" "$OUT/include"
