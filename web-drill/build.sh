#!/usr/bin/env bash
# Build the drill page into web-drill/dist. Needs the wasm32-unknown-unknown
# target, clang, wasm-bindgen-cli 0.2.132 and binaryen.
set -euo pipefail
cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-target} out=web-drill/dist
export CC_wasm32_unknown_unknown=${CC_wasm32_unknown_unknown:-clang} AR_wasm32_unknown_unknown=${AR_wasm32_unknown_unknown:-llvm-ar}
"${CARGO:-cargo}" build --release --locked -p web-drill --target wasm32-unknown-unknown
rm -rf "$out" && mkdir -p "$out"
wasm-bindgen --target no-modules --no-typescript --out-name drill --out-dir "$out" "$target/wasm32-unknown-unknown/release/web_drill.wasm"
wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
  --enable-mutable-globals --enable-reference-types --enable-multivalue "$out/drill_bg.wasm" -o "$out/core.wasm"
# The page reads the core as packed text, so any plain file server will do.
printf '["%s"]\n' "$(gzip -9nc "$out/core.wasm" | base64 -w0)" > "$out/core.json"
rm "$out/core.wasm" "$out/drill_bg.wasm"
cp web-drill/page/worker.js "$out/"
sed "s/CORE_SIZE/$(stat -c %s "$out/core.json")/" web-drill/page/index.html > "$out/index.html"
ls -l "$out"
