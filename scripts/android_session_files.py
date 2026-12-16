"""Stage APK scenario files for the Rust guest catalog in a private directory.

No rootfs path or runtime directory is available here. Rust binds the files
to the input receipts and decides their final locations, flags and aliases.
"""
import json
import os
from pathlib import Path
import sys

from android_apk_input import include_apk


def snapshot(directory, label, package, files):
    order = sorted(files)
    for index, name in enumerate(order):
        (directory / f"{label}-{index}").write_bytes(files[name])
    return {"private_services": package.pop("private_services", False),
            "uses_webview": package.pop("uses_webview", False), "package": package, "order": order}


def main():
    work, directory = map(Path, sys.argv[1:])
    request = json.loads((directory / "request.json").read_bytes())
    permissions = (directory / "splits.bin").read_bytes()
    files = {}
    contract = request["contract"]
    package = include_apk(files, work, contract, request["timezone"], request["locale"],
                          permissions=permissions)
    plan = {}
    if os.environ.get("BNDROID_APK_PAIR"):
        from android_pair import stage_peer
        extra, peer_files = stage_peer(files, package, work, contract, permissions)
        plan["peer"] = snapshot(directory, "peer", extra, peer_files)
    plan["app"] = snapshot(directory, "app", package, files)
    (directory / "files.json").write_text(json.dumps(plan, separators=(",", ":")))


if __name__ == "__main__":
    main()
