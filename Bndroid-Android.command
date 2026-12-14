#!/bin/bash
set -eu
ROOT="$(cd -- "$(dirname -- "$0")" && pwd)"
exec "$ROOT/Bndroid.command" --bndroid-sdk-shortcut "$@"
