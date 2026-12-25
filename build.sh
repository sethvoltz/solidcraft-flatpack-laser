#!/bin/sh
# Builds dist/laser-svg.zip, ready for Plugins > Install.
set -eu
cd "$(dirname "$0")"
for dir in /opt/homebrew/opt/rustup/bin "$HOME/.cargo/bin"; do
  [ -d "$dir" ] && PATH="$dir:$PATH"
done
export PATH
CLI="${SOLIDCRAFT_CLI:-/Applications/SolidCraft.app/Contents/MacOS/solidcraft-cli}"

cargo build --release --lib --target wasm32-unknown-unknown
rm -rf dist
mkdir -p dist/laser-svg
cp plugin/plugin.json dist/laser-svg/
wasm-tools component new target/wasm32-unknown-unknown/release/laser_svg.wasm -o dist/laser-svg/laser-svg.wasm
"$CLI" plugin check dist/laser-svg
(cd dist && zip -qr laser-svg.zip laser-svg)
echo "Built $PWD/dist/laser-svg.zip"
