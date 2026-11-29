#!/bin/sh
# a Splitter felület összeállítása: ui/m/splitter/ (splitter.js + workerek + ONNX Runtime wasm)
set -e
cd "$(dirname "$0")"
G="$(cd .. && pwd)"
O="$G/ui/m/splitter"
[ -d node_modules ] || npm ci --silent
mkdir -p "$O/workers" "$O/ort"
node build.mjs
# ONNX Runtime (WebGPU + WASM) futtatómotor
cp node_modules/onnxruntime-web/dist/ort-wasm-simd-threaded.jsep.wasm node_modules/onnxruntime-web/dist/ort-wasm-simd-threaded.jsep.mjs "$O/ort/"
cp node_modules/unblend/LICENSE "$O/LICENSE-unblend.txt" 2>/dev/null || true
ls -la "$O" "$O/workers" | awk '{print $5, $9}'
