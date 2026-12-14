#!/usr/bin/env bash
# Compile the Android userspace workspace independently of the bare-metal
# image. Share dependency artifacts, copy only the selected executables.
set -eu -o pipefail
HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$HERE/../.." && pwd)"
OUT="${BNDROID_ART_PROBE_DIR:?missing session directory}"
SDK_ROOT="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Library/Android/sdk}}"
NDK_ROOT="${BNDROID_NDK_ROOT:-$SDK_ROOT/ndk/27.1.12297006}"
case "$(uname -s)" in
  Darwin) host=darwin-x86_64 ;;
  Linux) host=linux-x86_64 ;;
  *) exit 2 ;;
esac
target=aarch64-linux-android
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK_ROOT/toolchains/llvm/prebuilt/$host/bin/aarch64-linux-android35-clang"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=4096 -C link-arg=-Wl,-z,separate-loadable-segments"
if [[ ! -x "$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER" ]]; then
  echo "Missing NDK 27.1 toolchain at $NDK_ROOT" >&2
  exit 2
fi
if [[ ! -d "$(rustc --print target-libdir --target="$target")" ]]; then
  echo "Android services require rustup target add $target" >&2
  exit 2
fi
export CARGO_TARGET_DIR="$ROOT/target/android-runtime"
features=()
packages=()
outputs=()
for mode in "$@"; do
  case "$mode" in
    service)
      packages+=(-p bndroid-runtime-service)
      outputs+=(bndroid-runtime-service service-bridge-client) ;;
    manager|controller)
      export BNDROID_FRAMEWORK_CODES="$OUT/activitythread-contract.codes"
      if [[ "$mode" == manager ]]; then
        packages+=(-p bndroid-app-manager)
        outputs+=(bndroid-app-manager)
        if [[ -n "${BNDROID_APK_PAIR:-}" ]]; then
          features+=(--features bndroid-app-manager/paired)
        fi
      else
        packages+=(-p activitythread-client)
        outputs+=(activitythread-client)
        if [[ "${BNDROID_ART_MODE:-}" == framework-apk && "${BNDROID_APK_SCREEN:-}" == --capture ]]; then
          features+=(--features activitythread-client/capture-pointers)
        fi
      fi ;;
    stage)
      packages+=(-p bndroid-stage)
      outputs+=(libbndroid_stage.so) ;;
    *) echo "Unknown Android process: $mode" >&2; exit 2 ;;
  esac
done
[[ ${#packages[@]} -gt 0 ]] || exit 2
cargo build --manifest-path "$HERE/Cargo.toml" --release --locked --target "$target" \
  "${packages[@]}" ${features[@]+"${features[@]}"}
for binary in "${outputs[@]}"; do
  cp "$CARGO_TARGET_DIR/$target/release/$binary" "$OUT/$binary"
done
