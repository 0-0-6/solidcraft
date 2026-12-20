#!/bin/sh
# Builds the component into the package folder. Needs Rust's wasm32-unknown-unknown target.
set -e
cd "$(dirname "$0")"
python3 make-manifest.py .
(cd command-line-src && cargo test --quiet && cargo build --release --quiet --target wasm32-unknown-unknown)
module=command-line-src/target/wasm32-unknown-unknown/release/command_line_src.wasm
if command -v wasm-tools >/dev/null; then
  wasm-tools component new "$module" -o command-line/command-line.wasm
else
  (cd wrap && cargo run --release --quiet -- "../$module" ../command-line/command-line.wasm)
fi
rm -f command-line.zip
(cd command-line && zip -q ../command-line.zip plugin.json command-line.wasm)
echo "built command-line.zip"
