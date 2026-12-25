#!/usr/bin/env bash
# Builds the Windows files against MinGW's libraries, linked by the LLD that comes with Rust.
# GNU ld 2.40 writes address fixes for thread-local offsets, which crash the plugin once Windows
# moves it, so the result is checked for them.
set -euo pipefail
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
libraries() { dirname "$(realpath "$(x86_64-w64-mingw32-gcc "$1")")"; }
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=rust-lld
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-Clinker-flavor=ld.lld \
-Clink-self-contained=yes -Lnative=$(libraries -print-file-name=libmsvcrt.a) \
-Lnative=$(libraries -print-libgcc-file-name)"
cargo +stable build --release --locked --workspace --target $target

release=${CARGO_TARGET_DIR:-target}/$target/release
for file in larp_ma_radio_plugin.dll proof_driver.dll; do
  headers=$(x86_64-w64-mingw32-objdump -p "$release/$file")
  grep -q DIR64 <<<"$headers" || { echo "$file: no address fixes found"; exit 1; }
  ! grep -q HIGHLOW <<<"$headers" || { echo "$file has 32-bit address fixes"; exit 1; }
done
