#!/bin/bash
set -eu
ROOT="$(cd -- "$(dirname -- "$0")" && pwd)"
if [[ $# -gt 0 && "$1" != -* ]]; then
    apps=(--apk "$1")
    shift
    while [[ $# -gt 0 && "$1" != -* ]]; do
        apps+=(--install "$1")
        shift
    done
    exec "$ROOT/Bndroid.command" --android --bndroid-keyboard "${apps[@]}" "$@"
fi
if [[ $# -gt 0 ]]; then
    exec "$ROOT/Bndroid.command" --android --bndroid-keyboard "$@"
fi
exec "$ROOT/Bndroid.command" --demo phone
