#!/usr/bin/env bash
set -euo pipefail

case "${BNDROID_GIC_VERSION:-2}" in
  2|3) GIC_VERSION="${BNDROID_GIC_VERSION:-2}" ;;
  *) echo "BNDROID_GIC_VERSION must be 2 or 3" >&2; exit 2 ;;
esac
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
source "$ROOT/scripts/lib/storage-evidence.sh"
export BNDROID_ART_MODE="${BNDROID_ART_MODE:-java}"
INPUT_SET=art
[[ "$BNDROID_ART_MODE" != framework* ]] || INPUT_SET=framework
RUNTIME="${BNDROID_ART_RUNTIME_DIR:-$ROOT/.bndroid/runtime-inputs/$INPUT_SET}"
[[ -f "$RUNTIME/art-provenance.json" ]] || { echo "Extract local inputs with --include-$INPUT_SET first" >&2; exit 1; }
RUNTIME="$(cd -- "$RUNTIME" && pwd)"
mkdir -p "$ROOT/.bndroid/art-runtime"
ARTIFACTS="$(mktemp -d "$ROOT/.bndroid/art-runtime/check.XXXXXX")"
export BNDROID_ART_PROBE_DIR="$ARTIFACTS"
echo "Building $BNDROID_ART_MODE in $ARTIFACTS"
if [[ "$BNDROID_ART_MODE" == framework-apk && "${BNDROID_KEEP_RUNTIME_IMAGES:-0}" != 1 ]]; then
  # These two files were created solely for our own QEMU invocation.
  # Keep receipts, diagnostics, screenshots and signed test APKs.
  trap 'rm -f -- "$ARTIFACTS/rootfs.tar" "$ARTIFACTS/storage.raw"' EXIT
fi
"$ROOT/fixtures/art-runtime/build.sh" >"$ARTIFACTS/dex-build.log" 2>&1 || { tail -60 "$ARTIFACTS/dex-build.log" >&2; exit 1; }
bash "$ROOT/tools/bndroid/host.sh" rootfs art --runtime "$RUNTIME" --dex "$ARTIFACTS/probe.dex" --mode "$BNDROID_ART_MODE" --output "$ARTIFACTS/rootfs.tar" >"$ARTIFACTS/rootfs-build.log"
export BNDROID_LINUX_APP_ELF="$RUNTIME/linker64"
export BNDROID_LINUX_LAUNCH_CONFIG="$ARTIFACTS/rootfs.launch"
if [[ "$BNDROID_ART_MODE" == framework-apk ]]; then
  # Compile only the immutable launch policy. The five APK-specific fields
  # arrive through an independent fw_cfg record on reusable kernel builds.
  # The stable path lets Cargo reuse the kernel when that policy is unchanged.
  POLICY="$(bash "$ROOT/tools/bndroid/host.sh" rootfs policy "$ARTIFACTS/rootfs.tar" "$ROOT/target/art-build/launch")"
  ROOTFS_FEATURE="${POLICY%% *}"
  BNDROID_LINUX_LAUNCH_CONFIG="${POLICY#* }"
fi
FEATURES=art-runtime
USER_FEATURES=art-runtime
CPU_ARGS=(-accel tcg -cpu cortex-a72)
SOUND_ARGS=()
RNG_ARGS=()
if [[ "$BNDROID_ART_MODE" == framework-apk ]]; then
  RNG_ARGS=(-object rng-random,id=bndroid_entropy,filename=/dev/urandom
    -device virtio-rng-device,rng=bndroid_entropy,event_idx=off,indirect_desc=off,in_order=off,packed=off,queue_reset=off)
fi
if [[ "$BNDROID_ART_MODE" == binder ]]; then
  FEATURES+=,binder-runtime
  USER_FEATURES+=,binder-runtime
fi
MEMORY=512M
DISPLAY_ARGS=(-display none)
if [[ "$BNDROID_ART_MODE" == framework* ]]; then
  FEATURES=framework-runtime
  MEMORY=1G
fi
if [[ "$BNDROID_ART_MODE" == framework-identities ]]; then
  FEATURES+=,linux-launch-runtime
  USER_FEATURES+=,linux-launch-runtime
elif [[ "$BNDROID_ART_MODE" == framework-services ]]; then
  FEATURES+=,service-manager-runtime
  USER_FEATURES+=,service-manager-runtime
elif [[ "$BNDROID_ART_MODE" == framework-bridge || "$BNDROID_ART_MODE" == framework-client ]]; then
  FEATURES+=,service-bridge-runtime
  USER_FEATURES+=,service-bridge-runtime
elif [[ "$BNDROID_ART_MODE" == framework-apk ]]; then
  FEATURES+=,apk-runtime
  if [[ -n "${BNDROID_APK_PROFILE:-}" || -n "${BNDROID_APK_SHARE_OUT:-}" ]]; then
    FEATURES+=,apk-checkpoint
  fi
  if [[ -n "${BNDROID_APK_TCP:-}" ]]; then
    FEATURES+=,apk-tcp
  fi
  USER_FEATURES+=,apk-runtime
  # Match the validated launch policy for both automatic and explicit pools.
  if grep -Fxq 'arg=--nice-name=bndroid.worker' "$BNDROID_LINUX_LAUNCH_CONFIG"; then
    FEATURES+=,apk-workers,apk-ram-3g
    USER_FEATURES+=,apk-workers
    MEMORY=3G
  fi
  if grep -Fxq 'arg=--nice-name=bndroid.webview' "$BNDROID_LINUX_LAUNCH_CONFIG"; then
    FEATURES+=,apk-webview
    USER_FEATURES+=,apk-webview
  fi
  if [[ -n "${BNDROID_APK_PAIR:-}" ]]; then
    FEATURES+=,apk-pair
    USER_FEATURES+=,apk-pair
    MEMORY=2G
  fi
  # Select from the actual USTAR extent, including runtime, libraries, splits
  # and record padding. Keep the normal kernel layout for smaller sessions.
  if [[ "$ROOTFS_FEATURE" != default ]]; then
    FEATURES+=",$ROOTFS_FEATURE"
    if [[ "$ROOTFS_FEATURE" == apk-webview-large-rootfs ]]; then
      MEMORY=3G
      echo "本次会话启用 1216 MiB 只读系统镜像和 3 GiB 临时内存。"
    elif [[ "$ROOTFS_FEATURE" == apk-extended-rootfs ]]; then
      FEATURES+=,apk-ram-3g
      MEMORY=3G
      echo "本次会话启用 960 MiB 只读系统镜像和 3 GiB 临时内存。"
    elif [[ "$ROOTFS_FEATURE" == apk-expanded-rootfs ]]; then
      if [[ "$MEMORY" != 3G ]]; then MEMORY=2G; fi
      echo "本次会话启用 640 MiB 只读系统镜像和 ${MEMORY%G} GiB 临时内存。"
    else
      echo "本次会话启用 352 MiB 只读系统镜像。"
    fi
  fi
  if [[ -n "${BNDROID_APK_SCREEN:-}" ]]; then
    FEATURES+=,apk-display
    # Only expose an output stream. The optional WAV sink stays in this
    # run's private directory and never opens a host audio device.
    audio="${BNDROID_QEMU_AUDIO:-auto}"
    if [[ "$audio" == auto ]]; then
      audio=off
      if [[ "$BNDROID_APK_SCREEN" == --window && "$(uname -s)" == Darwin ]]; then
        audio=coreaudio
      fi
    fi
    case "$audio" in
      off) ;;
      coreaudio|wav)
        backends="$(qemu-system-aarch64 -audiodev help 2>&1 || true)"
        sound_props="$(qemu-system-aarch64 -device virtio-sound-device,help 2>&1 || true)"
        if grep -Fxq "$audio" <<<"$backends" && [[ "$sound_props" == *'streams=<'* ]]; then
          if [[ "$audio" == wav ]]; then
            sink="wav,id=bndroid_pcm,path=${ARTIFACTS//,/,,}/playback.wav"
          else
            sink="coreaudio,id=bndroid_pcm"
          fi
          SOUND_ARGS=(-audiodev "$sink,out.frequency=48000,out.channels=2,out.format=s16"
            -device virtio-sound-device,streams=1,audiodev=bndroid_pcm,event_idx=off,indirect_desc=off,in_order=off,packed=off,queue_reset=off)
        else
          echo "当前 QEMU 未提供 virtio-sound 或 $audio，继续无声运行。" >&2
        fi
        ;;
      *) echo "BNDROID_QEMU_AUDIO must be auto, off, coreaudio or wav" >&2; exit 2 ;;
    esac
    if [[ "$BNDROID_APK_SCREEN" == --window ]]; then
      if [[ -n "${BNDROID_QEMU_DISPLAY:-}" ]]; then
        DISPLAY_ARGS=(-name "Bndroid APK" -display "$BNDROID_QEMU_DISPLAY")
      elif [[ "$(uname -s)" == Darwin ]]; then
        DISPLAY_ARGS=(-name "Bndroid APK" -display cocoa,show-cursor=on,zoom-to-fit=on)
      else
        DISPLAY_ARGS=(-name "Bndroid APK")
      fi
    fi
  fi
elif [[ "$BNDROID_ART_MODE" == framework-activitythread ]]; then
  FEATURES+=,activity-thread-runtime
  USER_FEATURES+=,activity-thread-runtime
fi
[[ "${BNDROID_ART_SYSCALL_TRACE:-0}" != 1 ]] || FEATURES+=,linux-syscall-trace
case "${BNDROID_ART_ACCEL:-tcg}" in
  hvf)
    CPU_ARGS=(-accel hvf -cpu host)
    FEATURES+=,virtual-timer
    ;;
  tcg) ;;
  *) echo "Unsupported BNDROID_ART_ACCEL (use tcg or hvf)" >&2; exit 2 ;;
esac
CARGO_TARGET_DIR="$ROOT/target/art-build" BNDROID_PROFILE=release \
  BNDROID_KERNEL_FEATURES="$FEATURES" BNDROID_USERSPACE_FEATURES="$USER_FEATURES" \
  "$ROOT/scripts/build-kernel.sh" >"$ARTIFACTS/kernel-build.log" 2>&1 || { tail -60 "$ARTIFACTS/kernel-build.log" >&2; exit 1; }
BNDROID_STORAGE_IMAGE="$ARTIFACTS/storage.raw" "$ROOT/scripts/build-storage-image.sh" >"$ARTIFACTS/storage-build.log"
build_storage_qemu_args "$ARTIFACTS/storage.raw" modern writable-temporary
echo "Starting $BNDROID_ART_MODE in QEMU (${BNDROID_ART_ACCEL:-tcg}) with temporary storage"
python3 "$ROOT/scripts/art_runtime_evidence.py" "$ARTIFACTS" \
  qemu-system-aarch64 -machine "virt,gic-version=$GIC_VERSION,secure=off,virtualization=off" \
  "${CPU_ARGS[@]}" -smp 1 -m "$MEMORY" "${DISPLAY_ARGS[@]}" -monitor none -nic none \
  -serial "file:$ARTIFACTS/serial.log" -no-reboot \
  -kernel "$ROOT/target/art-build/aarch64-unknown-none/release/bndroid-kernel.img" -device ramfb \
  "${BNDROID_STORAGE_QEMU_ARGS[@]}" \
  -initrd "$ARTIFACTS/rootfs.tar" \
  -device virtio-keyboard-device,event_idx=off,indirect_desc=off,in_order=off,packed=off,queue_reset=off \
  -device virtio-tablet-device,event_idx=off,indirect_desc=off,in_order=off,packed=off,queue_reset=off,wheel-axis=on \
  ${SOUND_ARGS[@]+"${SOUND_ARGS[@]}"} \
  ${RNG_ARGS[@]+"${RNG_ARGS[@]}"}
