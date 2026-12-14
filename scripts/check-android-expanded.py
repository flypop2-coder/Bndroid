#!/usr/bin/env python3
"""Build and operate an oversized temporary APKS using the large RAM map."""
import sys

from android_apk_input import EXPANDED_ROOTFS, LARGE_ROOTFS, MIB
from android_bill import launch
from android_demo import ERRORS, ROOT, environment, preflight, run, validate_capture


def main():
    env = environment()
    env["BNDROID_ANDROID_LOCALE"] = "zh-CN"
    preflight(env, False, False)
    folder = launch(ROOT, env, True, run, expanded=True)
    name, row, images = validate_capture(folder)
    sizes = row["storage"]
    if (name != "bill" or "draft-restore" not in row["checks"] or "step_11.png" not in images
            or sizes["size"] <= 56 * MIB or sizes["rootfs_capacity"] != EXPANDED_ROOTFS
            or not LARGE_ROOTFS < sizes["rootfs_bytes"] <= EXPANDED_ROOTFS):
        raise ValueError("Missing expanded APKS, verified RAM profile or restored split bill")
    print(f"EXPANDED_APKS_OK bytes={sizes['size']} rootfs={sizes['rootfs_bytes']} evidence={folder}")


if __name__ == "__main__":
    try:
        main()
    except ERRORS as error:
        print(error, file=sys.stderr)
        sys.exit(1)
