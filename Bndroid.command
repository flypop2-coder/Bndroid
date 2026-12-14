#!/bin/bash
# Finder may open Terminal without Cargo or Homebrew on PATH.
set -eu
ROOT="$(cd -- "$(dirname -- "$0")" && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if ! command -v cargo >/dev/null || ! command -v rustc >/dev/null; then
    echo "请先安装 Rust 和 rustup，详见 README.md。" >&2
    exit 1
fi
target="$ROOT/target/bndroid-tools"
host="$(cd "$ROOT" && rustc -vV | awk '/^host:/ {print $2}')"
(cd "$ROOT" && CARGO_TARGET_DIR="$target" cargo build --quiet --release --locked --manifest-path tools/bndroid/Cargo.toml --target "$host" --bin launch)
exec "$target/$host/release/launch" "$@"
