#!/usr/bin/env bash
# Builds dist/peformance_tracker.exe (UI) and dist/sensor-bridge.exe (sensor helper).
set -euo pipefail
cd "$(dirname "$0")/.."

export DOTNET_ROOT="${DOTNET_ROOT:-$HOME/.dotnet}"
export PATH="$DOTNET_ROOT:$PATH"

mkdir -p dist

dotnet publish helper -c Release -r win-x64 --self-contained true \
  -p:PublishSingleFile=true -p:DebugType=None -p:DebugSymbols=false -o dist

cargo xwin build --release --target x86_64-pc-windows-msvc
cp target/x86_64-pc-windows-msvc/release/peformance_tracker.exe dist/

echo
echo "Selesai:"
ls -lh dist/peformance_tracker.exe dist/sensor-bridge.exe
