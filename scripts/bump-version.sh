#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "Usage: $0 <new-version>   (e.g. $0 0.2.0)" >&2
  exit 1
fi

VER="${1#v}"
if [[ ! "$VER" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "ERROR: version must be MAJOR.MINOR.PATCH (got '$VER')" >&2
  exit 1
fi

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

printf '%s\n' "$VER" > VERSION
perl -0777 -i -pe "s/(\[workspace\.package\]\nversion = \")[^\"]+(\")/\${1}${VER}\${2}/" Cargo.toml
perl -0777 -i -pe "s/(name = \"dualsense-installer\"\nversion = \")[^\"]+(\")/\${1}${VER}\${2}/" crates/dualsense-installer/Cargo.toml

echo "Updated DualSense Bridge version to v${VER}:"
echo "  - VERSION"
echo "  - Cargo.toml ([workspace.package])"
echo "  - crates/dualsense-installer/Cargo.toml"
echo ""
echo "Next steps:"
echo "  1. Update CHANGELOG.md"
echo "  2. git commit -am \"Release v${VER}\""
echo "  3. git tag v${VER} && git push origin main v${VER}"
