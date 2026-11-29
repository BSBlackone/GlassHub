#!/bin/sh
# a Splitter felület összeállítása: ui/m/splitter/ (splitter.js + workerek + ONNX Runtime wasm)
set -e
cd "$(dirname "$0")"
G="$(cd .. && pwd)"
O="$G/ui/m/splitter"
[ -d node_modules ] || npm ci --silent
ES="npx esbuild --bundle --minify --format=esm --target=chrome113,safari17 --log-level=warning"
$ES src/app.js --outfile="$O/splitter.js"
$ES src/analysis-worker.js --outfile="$O/analysis-worker.js"
# az unblend workerei (a fő csomag ./workers/…-ként hivatkozik rájuk)
mkdir -p "$O/workers" "$O/ort"
for w in stft-worker istft-worker onnx-worker; do
  $ES node_modules/unblend/dist/workers/$w.js --outfile="$O/workers/$w.js"
done
# ONNX Runtime (WebGPU + WASM) futtatómotor
cp node_modules/onnxruntime-web/dist/ort-wasm-simd-threaded.jsep.wasm node_modules/onnxruntime-web/dist/ort-wasm-simd-threaded.jsep.mjs "$O/ort/"
cp node_modules/unblend/LICENSE "$O/LICENSE-unblend.txt" 2>/dev/null || true
ls -la "$O" "$O/workers" | awk '{print $5, $9}'
