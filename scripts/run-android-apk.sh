#!/usr/bin/env bash
# Admission and supervised Application startup on a per-run temporary disk.
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
usage() {
  echo "Usage: scripts/run-android-apk.sh [--activity|--window|--capture] [--native|--notes|[--component CLASS] local-signed.apk]"
  echo "A local path can also be a folder with base.apk, install-time features and configuration APKs."
  echo "An indexed .apks is selected for API 36, arm64-v8a, 320 dpi and BNDROID_ANDROID_LOCALE."
  echo "An unencrypted .apks without toc.pb, .xapk or .apkm ZIP must contain one preselected set."
  echo "Omit the path for the signed Counter. All modes use temporary storage."
  echo "By default, run the Application callback headlessly."
  echo "--native builds Counter with its arm64-v8a JNI library."
  echo "--notes opens a temporary notebook with physical and touch keyboard input. Defaults to --window."
  echo "--activity launches the declared MAIN/LAUNCHER through onStart."
  echo "--component CLASS selects a fully qualified, public matching activity in a supplied APK."
  echo "--window opens a software preview. Click inside QEMU. Esc goes back. F12 finishes the session."
  echo "--capture saves guest screens and exercises Counter or Notes input headlessly."
  echo "BNDROID_ART_ACCEL=hvf selects Apple Silicon acceleration. Default is tcg."
  echo "Set BNDROID_KEEP_RUNTIME_IMAGES=1 to retain the generated rootfs and disk."
}
mode=""
native=""
notes=""
component=""
while [[ "$#" -gt 0 ]]; do
  case "$1" in
    -h|--help) usage; exit 0 ;;
    --activity|--window|--capture)
      if [[ -n "$mode" ]]; then usage >&2; exit 2; fi
      mode="$1" ;;
    --component)
      if [[ "$#" -lt 2 || -n "$component" || -z "$2" || "$2" == -* ]]; then usage >&2; exit 2; fi
      component="$2"
      shift ;;
    --native) native=1 ;;
    --notes) notes=1 ;;
    --) shift; break ;;
    -*) usage >&2; exit 2 ;;
    *) break ;;
  esac
  shift
done
if [[ "$#" -gt 1 || ( "$#" -gt 0 && -n "$native" ) ]]; then usage >&2; exit 2; fi
if [[ -n "$notes" ]]; then
  if [[ "$#" -gt 0 || -n "$native" || -n "$component" ]]; then usage >&2; exit 2; fi
  export BNDROID_APK_NOTES=1
  if [[ -z "$mode" ]]; then mode=--window; fi
fi
if [[ -n "$component" ]]; then
  if [[ "$#" -ne 1 ]]; then usage >&2; exit 2; fi
  export BNDROID_APK_COMPONENT="$component"
  if [[ -z "$mode" ]]; then mode=--activity; fi
fi
if [[ -n "$mode" ]]; then export BNDROID_APK_ACTIVITY=1; fi
if [[ "$mode" == --capture || "$mode" == --window ]]; then export BNDROID_APK_SCREEN="$mode"; fi
if [[ -n "$native" ]]; then export BNDROID_APK_NATIVE=1; fi
if [[ "$#" -eq 1 ]]; then
  if [[ -d "$1" && -f "$1/base.apk" && -r "$1/base.apk" ]]; then
    export BNDROID_APK="$(cd -- "$1" && pwd)"
  elif [[ -f "$1" && -r "$1" ]]; then
    export BNDROID_APK="$(cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")"
  else
    echo "Expected a readable APK or directory containing base.apk" >&2
    exit 2
  fi
fi
cd "$ROOT"
SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Library/Android/sdk}}"
RUNTIME="${BNDROID_ART_RUNTIME_DIR:-$ROOT/.bndroid/runtime-inputs/framework}"
IMAGE="${BNDROID_ANDROID_IMAGE:-$SDK/system-images/android-36.1/google_apis_playstore/arm64-v8a}"
stage="$(PYTHONPATH="$ROOT/scripts" python3 - "$RUNTIME/art-provenance.json" <<'PY'
import json
import os
from pathlib import Path
import sys
from android_framework_inputs import apk_inputs_complete, framework_inputs_complete, service_inputs_complete
receipt = Path(sys.argv[1])
data = json.loads(receipt.read_text()) if receipt.is_file() else {}
if not framework_inputs_complete(data):
    print("framework")
elif not service_inputs_complete(data):
    print("services")
elif not apk_inputs_complete(data, mapped=bool(os.environ.get("BNDROID_APK_TCP"))):
    print("apk")
else:
    print("ready")
PY
)"
if [[ "$stage" != ready ]]; then
  echo "Preparing verified runtime inputs from the local Android SDK ($stage)."
  if [[ "$stage" == framework ]]; then
    options=(--include-framework)
    if [[ -f "$RUNTIME/art-provenance.json" ]]; then options+=(--resume-framework); fi
    python3 scripts/extract-bionic-runtime.py --sdk "$SDK" --system-image "$IMAGE" \
      --output "$RUNTIME" "${options[@]}"
  fi
  if [[ "$stage" != apk ]]; then
    python3 scripts/extract-android-services.py --sdk "$SDK" --runtime "$RUNTIME" --system-image "$IMAGE"
  fi
  python3 scripts/extract-activitythread-inputs.py --sdk "$SDK" --runtime "$RUNTIME" \
    --system-image "$IMAGE" --include-apk
fi
export BNDROID_ART_RUNTIME_DIR="$RUNTIME"
export BNDROID_ART_MODE=framework-apk
exec "$ROOT/scripts/check-art-runtime.sh"
