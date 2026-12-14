#!/usr/bin/env bash
# Build the installer from Linux/WSL (MinGW cross-compile):
#   tools/package.sh   ->   dist/lwe-setup-<version>.exe
# The programs are built first, because the installer embeds them.
set -euo pipefail
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
cargo build --release --target "$target" -p lightweight-wallpaper -p lwe-settings
cargo build --release --target "$target" -p lwe-setup
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
mkdir -p dist
cp "target/$target/release/lwe-setup.exe" "dist/lwe-setup-$version.exe"
echo "dist/lwe-setup-$version.exe"
