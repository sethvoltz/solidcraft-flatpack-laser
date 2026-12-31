#!/bin/sh
# Builds dist/flatpack.zip, ready for Plugins > Install.
set -eu
cd "$(dirname "$0")"
for dir in /opt/homebrew/opt/rustup/bin "$HOME/.cargo/bin"; do
  [ -d "$dir" ] && PATH="$dir:$PATH"
done
export PATH
CLI="${SOLIDCRAFT_CLI:-/Applications/SolidCraft.app/Contents/MacOS/solidcraft-cli}"

# solidcraft-workshop.json holds the version, so plugin.json has a placeholder.
VERSION=$(sed -n 's/.*"version": "\(.*\)".*/\1/p' solidcraft-workshop.json)
export VERSION # The SVG's metadata says which version made it.

# Keep this machine's paths out of the published plugin.
export RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/flatpack"
cargo build --locked --release --lib --target wasm32-unknown-unknown
rm -rf dist
mkdir -p dist/flatpack
sed "s/\"version\": \"0.0.0\"/\"version\": \"$VERSION\"/" plugin/plugin.json > dist/flatpack/plugin.json
wasm-tools component new target/wasm32-unknown-unknown/release/flatpack.wasm -o dist/flatpack/flatpack.wasm
"$CLI" plugin check dist/flatpack
(cd dist && zip -qr flatpack.zip flatpack)
echo "Built $PWD/dist/flatpack.zip"
