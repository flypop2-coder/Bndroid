#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
exec bash "$ROOT/tools/bndroid/host.sh" build-shell --runtime "$@"
