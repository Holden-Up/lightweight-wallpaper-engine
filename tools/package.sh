#!/usr/bin/env bash
# Build the installer from Linux/WSL (MinGW cross-compile):
#   tools/package.sh   ->   dist/lwe-setup-<version>.exe
# The programs are built first, because the installer embeds them.
set -euo pipefail
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu

# Luau is C++. By default it links libstdc++-6.dll, which Windows doesn't
# ship, so the exes would fail on other PCs. Link libstdc++.a instead; its
# folder differs between distros, so ask the MinGW compiler where it is.
stdcxx=$(x86_64-w64-mingw32-gcc -print-file-name=libstdc++.a)
[ -f "$stdcxx" ] || { echo "libstdc++.a not found (install the MinGW C++ compiler)" >&2; exit 1; }
export CXXSTDLIB_x86_64_pc_windows_gnu=static=stdc++
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C target-feature=+crt-static -L native=$(dirname "$stdcxx")"

cargo build --release --target "$target" -p lightweight-wallpaper -p lwe-settings
cargo build --release --target "$target" -p lwe-setup

# Refuse to ship anything that needs a MinGW runtime DLL.
for exe in lightweight-wallpaper lwe-settings lwe-setup; do
    if x86_64-w64-mingw32-objdump -p "target/$target/release/$exe.exe" |
        grep -iE "DLL Name: (libstdc\+\+|libgcc|libwinpthread)"; then
        echo "$exe.exe depends on a MinGW DLL; it would not run on other PCs" >&2
        exit 1
    fi
done

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
mkdir -p dist
cp "target/$target/release/lwe-setup.exe" "dist/lwe-setup-$version.exe"
echo "dist/lwe-setup-$version.exe"
