#!/usr/bin/env bash
# Check Android's target-SDK branching through the ordinary signed APK runner.
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
work="$(mktemp -d "${TMPDIR:-/tmp}/bndroid-permissions.XXXXXX")"
trap 'rm -rf -- "$work"' EXIT
BNDROID_ART_PROBE_DIR="$work" bash fixtures/art-runtime/build-app.sh --permissions
for target in 32 36; do
  apk="$work/permissions-$target.apk"
  scripts/run-android-apk.sh -- "$apk" | tee "$work/launch.log"
  PYTHONPATH=scripts python3 - "$work/launch.log" "$apk" "$target" <<'PY'
import hashlib
from pathlib import Path
import re
import sys

from android_apk_report import inspect
from linux_runtime_evidence import parse_marker

log, apk = map(Path, sys.argv[1:3])
target = int(sys.argv[3])
match, = re.findall(r"^ART_RUNTIME_RESULT status=framework-apk-passed evidence=(.+)$",
                    log.read_text(), re.MULTILINE)
folder = Path(match)
record = inspect(folder)
if (record["package"] != "org.bndroid.permissions" or record["target"] != target
        or record["sha256"] != hashlib.sha256(apk.read_bytes()).hexdigest()
        or record["mode"] != "application" or record["status"] != "framework-apk-passed"
        or "Aconfig" not in record["checks"] or not record["disk_unchanged"]):
    raise SystemExit("Unexpected permission test receipt")
text = (folder / "serial.log").read_text()
pid = parse_marker(text, "APK_PROCESS_END")["pid"]
implicit = {32: 3, 36: 0}[target]
expected = f"PERMISSION_SPLIT_OK target={target} implicit={implicit} denied=4 network_split=0"
messages = [line for line in text.splitlines() if "tag=bndroid-permissions " in line]
if messages != [f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-permissions message={expected}"]:
    raise SystemExit("Missing verified application permission results")
print(folder.name, expected)
PY
done
