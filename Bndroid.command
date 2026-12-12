#!/bin/bash
set -eu
ROOT="$(cd -- "$(dirname -- "$0")" && pwd)"
# Finder may launch Terminal without Cargo or Homebrew on PATH.
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if ! command -v python3 >/dev/null || ! python3 -c 'import sys; sys.exit(sys.version_info < (3, 10))'; then
    echo "需要 Python 3.10 或更新版本。请参阅 docs/milestones/androidbox/APK_BINDING.md" >&2
    exit 1
fi
exec python3 "$ROOT/scripts/android_demo.py" "$@"
