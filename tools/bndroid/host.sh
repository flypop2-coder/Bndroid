#!/usr/bin/env bash
# Select the host toolchain even when Finder started in another directory.
# Resolve relative user paths in the caller's directory after building.
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
case "$1" in
  launch|build-shell|sdk-demo|rootfs) tool="$1"; shift ;;
  *) exit 2 ;;
esac
if ! command -v cargo >/dev/null || ! command -v rustc >/dev/null; then
    echo "请先安装 Rust 和 rustup，详见 README.md。" >&2
    exit 1
fi
target="$ROOT/target/bndroid-tools"
host="$(cd "$ROOT" && rustc -vV | awk '/^host:/ {print $2}')"
(cd "$ROOT" && CARGO_TARGET_DIR="$target" cargo build --quiet --release --locked \
    --manifest-path tools/bndroid/Cargo.toml --target "$host" --bin "$tool")
exec "$target/$host/release/$tool" "$@"
