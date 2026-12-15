#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
export BNDROID_ART_PROBE_DIR="${BNDROID_ART_PROBE_DIR:-$ROOT/target/art-runtime/fixture}"
mkdir -p "$BNDROID_ART_PROBE_DIR"
exec bash "$ROOT/fixtures/art-runtime/build-app.sh" --abi "${BNDROID_ART_MODE:-java}"
