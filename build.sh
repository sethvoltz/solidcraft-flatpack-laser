#!/bin/sh
# Builds dist/flatpack.zip, ready for Plugins > Install.
set -eu
cd "$(dirname "$0")"
for dir in /opt/homebrew/opt/rustup/bin "$HOME/.cargo/bin"; do
  [ -d "$dir" ] && PATH="$dir:$PATH"
done
export PATH
CLI="${SOLIDCRAFT_CLI:-/Applications/SolidCraft.app/Contents/MacOS/solidcraft-cli}"

# Tags hold the version, so plugin.json has a placeholder. CI sets VERSION for a release.
VERSION="${VERSION:-$(git describe --tags --abbrev=0 --match 'v[0-9]*' | sed 's/^v//')}"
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
