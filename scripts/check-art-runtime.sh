#!/usr/bin/env bash
set -euo pipefail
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
python3 "$ROOT/scripts/build-art-rootfs.py" --runtime "$RUNTIME" --dex "$ARTIFACTS/probe.dex" --mode "$BNDROID_ART_MODE" --output "$ARTIFACTS/rootfs.tar" >"$ARTIFACTS/rootfs-build.log"
export BNDROID_LINUX_APP_ELF="$RUNTIME/linker64"
export BNDROID_LINUX_LAUNCH_CONFIG="$ARTIFACTS/rootfs.launch"
if [[ "$BNDROID_ART_MODE" == framework-apk ]]; then
  # Compile only the immutable launch policy. The five APK-specific fields
  # arrive through an independent fw_cfg record on reusable kernel builds.
  # The stable path lets Cargo reuse the kernel when that policy is unchanged.
  BNDROID_LINUX_LAUNCH_CONFIG="$(python3 - "$ARTIFACTS/rootfs.launch" "$ROOT/target/art-build/launch" <<'PY'
import hashlib
from pathlib import Path
import sys
import tempfile
source, cache = map(Path, sys.argv[1:])
data = source.read_bytes()
cache.mkdir(parents=True, exist_ok=True)
dest = cache / (hashlib.sha256(data).hexdigest() + ".launch")
if dest.is_symlink() or not dest.is_file() or dest.read_bytes() != data:
    with tempfile.NamedTemporaryFile(dir=cache, delete=False) as output:
        output.write(data)
    Path(output.name).replace(dest)
print(dest)
PY
)"
fi
FEATURES=art-runtime
USER_FEATURES=art-runtime
CPU_ARGS=(-accel tcg -cpu cortex-a72)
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
  if [[ -n "${BNDROID_APK_PAIR:-}" ]]; then
    FEATURES+=,apk-pair
    USER_FEATURES+=,apk-pair
    MEMORY=2G
  fi
  # Select from the actual USTAR extent, including runtime, libraries, splits
  # and record padding. Keep the normal kernel layout for smaller sessions.
  ROOTFS_FEATURE="$(python3 - "$ARTIFACTS/rootfs.json" <<'PY'
import json
from pathlib import Path
import sys
from scripts.android_apk_input import EXPANDED_ROOTFS, LARGE_ROOTFS, archive_capacity
path = Path(sys.argv[1])
size = path.with_suffix(".tar").stat().st_size
receipt = json.loads(path.read_text())
capacity = archive_capacity(size, framework=True, apk=True)
if receipt["bytes"] != size or receipt["rootfs_capacity"] != capacity:
    raise SystemExit("Rootfs size changed after assembly")
if capacity == EXPANDED_ROOTFS:
    print("apk-expanded-rootfs")
elif capacity == LARGE_ROOTFS:
    print("apk-large-rootfs")
PY
)"
  if [[ -n "$ROOTFS_FEATURE" ]]; then
    FEATURES+=",$ROOTFS_FEATURE"
    if [[ "$ROOTFS_FEATURE" == apk-expanded-rootfs ]]; then
      MEMORY=2G
      echo "本次会话启用 640 MiB 只读系统镜像和 2 GiB 临时内存。"
    else
      echo "本次会话启用 352 MiB 只读系统镜像。"
    fi
  fi
  if [[ -n "${BNDROID_APK_SCREEN:-}" ]]; then
    FEATURES+=,apk-display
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
  qemu-system-aarch64 -machine virt,gic-version=2,secure=off,virtualization=off \
  "${CPU_ARGS[@]}" -smp 1 -m "$MEMORY" "${DISPLAY_ARGS[@]}" -monitor none -nic none \
  -serial "file:$ARTIFACTS/serial.log" -no-reboot \
  -kernel "$ROOT/target/art-build/aarch64-unknown-none/release/bndroid-kernel.img" -device ramfb \
  "${BNDROID_STORAGE_QEMU_ARGS[@]}" \
  -fw_cfg "name=opt/bndroid/rootfs,file=$ARTIFACTS/rootfs.tar" \
  -device virtio-keyboard-device,event_idx=off,indirect_desc=off,in_order=off,packed=off,queue_reset=off \
  -device virtio-tablet-device,event_idx=off,indirect_desc=off,in_order=off,packed=off,queue_reset=off,wheel-axis=on
