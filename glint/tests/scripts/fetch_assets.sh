#!/usr/bin/env bash
# Download the glTF sample assets used by the optional integration tests into
# tests/assets/ (git-ignored). Assets are from KhronosGroup/glTF-Sample-Assets;
# Damaged Helmet is CC-BY 4.0 (author: theblueturtle_), see its LICENSE.md.
set -euo pipefail
mkdir -p "$(dirname "$0")/../assets"
cd "$(dirname "$0")/../assets"
BASE=https://raw.githubusercontent.com/KhronosGroup/glTF-Sample-Assets/main/Models
curl -fL -o DamagedHelmet.glb "$BASE/DamagedHelmet/glTF-Binary/DamagedHelmet.glb"
echo "fetched $(pwd)/DamagedHelmet.glb"
