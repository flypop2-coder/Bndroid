#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
export BNDROID_ART_PROBE_DIR="${BNDROID_DYNAMIC_PROBE_DIR:-$ROOT/target/bionic-dynamic}"
export CARGO_NET_OFFLINE=true
mkdir -p "$BNDROID_ART_PROBE_DIR"
exec bash "$ROOT/tools/bndroid/host.sh" build-shell --ndk-check dynamic
