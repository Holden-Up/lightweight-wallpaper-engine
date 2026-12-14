# Build the installer natively on Windows (MSVC toolchain):
#   powershell -ExecutionPolicy Bypass -File tools\package.ps1   ->   dist\lwe-setup-<version>.exe
# Needs Rust (rustup) and Visual Studio or the Build Tools with "Desktop development with C++".
# The programs are built first, because the installer embeds them.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$target = 'x86_64-pc-windows-msvc'
cargo build --release --target $target -p lightweight-wallpaper -p lwe-settings
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --release --target $target -p lwe-setup
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"$' | Select-Object -First 1).Matches[0].Groups[1].Value
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item "target\$target\release\lwe-setup.exe" "dist\lwe-setup-$version.exe"
Write-Output "dist\lwe-setup-$version.exe"
