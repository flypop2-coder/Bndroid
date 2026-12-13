#!/bin/bash
set -eu
ROOT="$(cd -- "$(dirname -- "$0")" && pwd)"
if [[ $# -gt 0 ]]; then
    exec "$ROOT/Bndroid.command" --android --bndroid-keyboard "$@"
fi
exec "$ROOT/Bndroid.command" --demo phone
