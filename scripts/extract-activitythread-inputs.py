#!/usr/bin/env python3
"""Extend verified Framework inputs with ActivityThread's original JNI closure.

Read the same local SDK image offline, including compressed Conscrypt APEX.
Original files, namespaces and boot jars are preserved. Nothing is downloaded.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

import android_cacerts as trust
from android_art_inputs import LIMIT
from android_aconfig import DESTINATIONS, prepare
from android_framework_inputs import (ACTIVITYTHREAD_JNI_ENTRYPOINTS, APK_INPUTS, APK_JNI_ENTRYPOINTS,
                                     apk_inputs_complete,
                                     activitythread_inputs_complete,
                                     service_inputs_complete, validate_inputs)
from android_sdk_image import Image, OfflineFiles, digest, require


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", type=Path, required=True)
    parser.add_argument("--system-image", type=Path, required=True)
    parser.add_argument("--sdk", type=Path, default=Path.home() / "Library/Android/sdk")
    parser.add_argument("--dump-erofs", type=Path, default=Path(shutil.which("dump.erofs") or "/opt/homebrew/opt/erofs-utils/bin/dump.erofs"))
    parser.add_argument("--debugfs", type=Path, default=Path(shutil.which("debugfs") or "/opt/homebrew/opt/e2fsprogs/sbin/debugfs"))
    parser.add_argument("--include-apk", action="store_true", help="include View JNI, original fonts, factory flags, system CAs and package policy")
    args = parser.parse_args()
    output = args.runtime.resolve()
    receipt = validate_inputs(output)
    require(service_inputs_complete(receipt), "complete verified Framework/service inputs are required")
    require((args.system_image / "source.properties").read_text() == receipt["source"]["package_properties"],
            "SDK package differs from the verified runtime source")
    source = args.system_image / "system.img"
    source_hash = digest(source)
    require(source_hash == receipt["services"]["source_image_sha256"],
            "SDK image differs from the verified service source")
    if activitythread_inputs_complete(receipt):
        require(receipt["activitythread"]["source_image_sha256"] == source_hash,
                "SDK image changed since ActivityThread extraction")
        if not args.include_apk or apk_inputs_complete(receipt, mapped=True):
            print(f"ACTIVITYTHREAD_INPUTS_ALREADY_COMPLETE path={output}")
            return
    require(args.dump_erofs.is_file() and args.debugfs.is_file(), "erofs-utils and e2fsprogs debugfs are required")
    readelf = sorted((args.sdk / "ndk/27.1.12297006/toolchains/llvm/prebuilt").glob("*/bin/llvm-readelf"))
    require(bool(readelf), "installed NDK llvm-readelf is required")
    baseline = output / ("apk-base-provenance.json" if args.include_apk else "activitythread-base-provenance.json")
    if not baseline.exists():
        with baseline.open("x") as stream:
            stream.write(json.dumps(receipt, indent=2) + "\n")
    files, dependencies = receipt["files"], receipt["dependencies"]
    total, added = receipt["total_bytes"], []
    anchors = ["/system/bin/app_process64", "/apex/com.android.conscrypt/javalib/conscrypt.jar"]
    with tempfile.TemporaryDirectory(prefix="bndroid-activitythread-inputs-") as temporary, Image(source) as image:
        offline = OfflineFiles(image, temporary, output / "apex-info-list.xml", args.dump_erofs, args.debugfs)
        # Bind both the platform and the unwrapped APEX to previously verified
        # runtime bytes before importing any additional file.
        for path in anchors:
            data = offline.read(path)
            require(len(data) == files[path]["size"] and hashlib.sha256(data).hexdigest() == files[path]["sha256"],
                    f"offline source differs from frozen runtime anchor: {path}")

        def pull(path):
            nonlocal total
            target = output / "root" / path.lstrip("/")
            if path in files:
                return target
            data = offline.read(path)
            require(total + len(data) <= LIMIT, "ActivityThread inputs exceed acquisition limit")
            if target.exists():
                require(target.read_bytes() == data, f"unreceipted input differs: {path}")
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                with target.open("xb") as stream:
                    stream.write(data)
            files[path] = dict(size=len(data), sha256=hashlib.sha256(data).hexdigest(),
                               source_path=path, source_image_sha256=source_hash)
            total += len(data)
            added.append(path)
            return target

        inventory = set((output / "framework-inventory.txt").read_text().splitlines()) | set(files)
        search = receipt["framework"]["dependency_search_paths"]
        queue, visited = list(ACTIVITYTHREAD_JNI_ENTRYPOINTS), set()
        if args.include_apk:
            queue.extend(APK_JNI_ENTRYPOINTS)
        while queue:
            path = queue.pop(0)
            if path in visited:
                continue
            visited.add(path)
            target = pull(path)
            if path not in dependencies:
                dynamic = subprocess.run([str(readelf[0]), "--dynamic", "--wide", str(target)],
                                         check=True, capture_output=True, text=True, timeout=30).stdout
                resolved = []
                for name in re.findall(r"\(NEEDED\).*?\[([^\]]+)\]", dynamic):
                    require(re.fullmatch(r"[A-Za-z0-9_+@.-]+", name), "noncanonical DT_NEEDED name")
                    matches = [directory + "/" + name for directory in [str(Path(path).parent), *search]
                               if directory + "/" + name in inventory]
                    require(matches, f"unresolved ActivityThread dependency: {path} -> {name}")
                    resolved.append(matches[0])
                dependencies[path] = resolved
            queue.extend(dependencies[path])
        if args.include_apk:
            for path in APK_INPUTS:
                pull(path)
            # Read the complete factory directory from the anchored boot APEX.
            paths = trust.files_in_image(args.debugfs, offline.apexes[trust.MODULE])
            for path in paths:
                cert = pull(path).read_bytes()
                require(cert.count(b"-----BEGIN CERTIFICATE-----") == 1
                        and cert.count(b"-----END CERTIFICATE-----") == 1, "invalid factory certificate")
            require(sorted(p for p in files if p.startswith(trust.PREFIX)) == paths,
                    "unexpected cached certificate")
            # Validate all tables together before switching the cache manifest.
            flags = prepare({dest: pull(path).read_bytes() for path, dest in DESTINATIONS.items()}).facts
            payloads = dict(receipt.get("apk", {}).get("apex_payloads", {}))
            payloads.update({key: digest(path) for key, path in offline.apexes.items()})
            receipt["apk"] = dict(inputs=list(APK_INPUTS), source_image_sha256=source_hash,
                                  apex_payloads=payloads, aconfig=flags)
        require(digest(source) == source_hash, "SDK source changed during extraction")
        receipt.setdefault("activitythread", dict(entrypoints=list(ACTIVITYTHREAD_JNI_ENTRYPOINTS),
            source_image_sha256=source_hash, anchors=anchors,
            apex_payloads={module: digest(path) for module, path in offline.apexes.items()},
            acquisition="read-only GPT/liblp, EROFS, bounded APEX ZIP, ext4 debugfs; no mounts or source writes"))
        if args.include_apk:
            receipt["apk"]["cacerts"] = trust.facts(receipt)
        receipt["total_bytes"] = total
        receipt["framework"].update(total_files=len(files), total_bytes=total)
        require(activitythread_inputs_complete(receipt), "incomplete ActivityThread JNI dependency graph")
        require(not args.include_apk or apk_inputs_complete(receipt, mapped=True), "incomplete APK inputs")
        staged = output / "art-provenance.activitythread.tmp"
        staged.write_text(json.dumps(receipt, indent=2) + "\n")
        staged.replace(output / "art-provenance.json")
        (output / "framework-inventory.json").write_text(json.dumps(receipt["framework"], indent=2) + "\n")
    print(f"ACTIVITYTHREAD_INPUTS_OK added={len(added)} files={len(files)} bytes={total} path={output}")
    for path in added:
        if not path.startswith(trust.PREFIX):
            print(path)
    if args.include_apk:
        print(f"ANDROID_FACTORY_ROOTS count={receipt['apk']['cacerts']['count']}")


if __name__ == "__main__":
    main()
