#!/usr/bin/env bash
# GlassHub fordítása Windowsra (Linuxról, mingw-w64-gyel)
# Kell: Rust, rustup target add x86_64-pc-windows-gnu i686-pc-windows-gnu, mingw-w64
set -euo pipefail
cd "$(dirname "$0")"
# 1) a GlassCam virtuális kamera DLL-ek (64 és 32 bites programokhoz)
( cd crates/gc-vcam && cargo build --release --target x86_64-pc-windows-gnu && cargo build --release --target i686-pc-windows-gnu )
# 2) maga a program (a DLL-ek és a felület beágyazva)
cargo build --release --target x86_64-pc-windows-gnu -p glasshub
cp target/x86_64-pc-windows-gnu/release/glasshub.exe GlassHub.exe
echo "Kész: GlassHub.exe"
