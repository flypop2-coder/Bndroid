"""Bounded single-APK admission for the temporary Framework rootfs."""
import hashlib
import io
import os
from pathlib import Path, PurePosixPath
import re
import stat
import struct
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile
import zlib


def split_permissions(xml):
    """Parcel typed-list body for IPermissionManager.getSplitPermissions."""
    def string(value):
        if not re.fullmatch(r"[A-Za-z0-9_.]{1,255}", value):
            raise ValueError("Invalid platform permission name")
        data = value.encode("utf-16-le") + b"\0\0"
        return struct.pack("<i", len(value)) + data + b"\0" * (-len(data) % 4)

    entries = []
    for rule in ET.fromstring(xml).findall("split-permission"):
        # No optional permission feature flags are activated by this product.
        if "featureFlag" in rule.attrib:
            continue
        children = [string(child.attrib["name"]) for child in rule.findall("new-permission")]
        threshold = int(rule.get("targetSdk", "10001"))
        if not children or not 0 < threshold <= 10001:
            raise ValueError("Malformed platform split permission")
        entries.append(struct.pack("<i", 1) + string(rule.attrib["name"]) +
                       struct.pack("<i", len(children)) + b"".join(children) + struct.pack("<i", threshold))
    data = struct.pack("<i", len(entries)) + b"".join(entries)
    if not entries or len(data) >= 65536:
        raise ValueError("Missing or oversized platform split permissions")
    return data


MAX_APK_BYTES = 24 * 1024 * 1024
MAX_SPLITS = 16
ANDROID = "http://schemas.android.com/apk/res/android:"
COMPONENT = r"[A-Za-z_$][A-Za-z0-9_$]*(?:\.[A-Za-z_$][A-Za-z0-9_$]*)+"


def tree(dump):
    """Read the element structure from the pinned aapt2 xmltree format.

    This is an advisory index. Only the guest PackageParser admits launches.
    Ignore raw display labels and resolve no resource references on the host.
    """
    stack, roots = [], []
    for line in dump.splitlines():
        entry = re.fullmatch(r"( *)E: ([\w.-]+)(?: \(line=\d+\))?", line)
        if entry:
            level = len(entry[1])
            while stack and stack[-1][0] >= level:
                stack.pop()
            node = (level, entry[2], {}, [])
            if stack:
                stack[-1][3].append(node)
            else:
                roots.append(node)
            stack.append(node)
        elif stack and line.lstrip().startswith("A: "):
            name, sep, raw = line.lstrip()[3:].partition("=")
            if name.startswith(ANDROID):
                name = name[len(ANDROID):]
            elif name not in ("split", "package", "configForSplit"):
                continue
            if not sep:
                continue
            key = name.partition("(")[0]
            string = re.fullmatch(r'"([^"]*)"(?: \(Raw: .*\))?', raw)
            stack[-1][2][key] = string[1] if string else raw
    return roots


def component_name(name):
    return len(name) <= 255 and bool(re.fullmatch(COMPONENT, name))


def package_metadata(badging):
    def match(pattern):
        found = re.findall(pattern, badging, re.MULTILINE)
        if len(found) != 1:
            raise ValueError("Expected one package, numeric SDK and exported launcher in the APK")
        return found[0]

    name, version = match(r"^package: name='([\w.]+)' versionCode='(\d+)'")
    target = int(match(r"^targetSdkVersion:'(\d+)'"))
    minimum = int(match(r"^(?:minSdkVersion|sdkVersion):'(\d+)'"))
    if (not re.fullmatch(r"[A-Za-z][A-Za-z0-9_]*(?:\.[A-Za-z][A-Za-z0-9_]*)+", name)
            or len(name) > 64
            or not 0 < minimum <= 36 or not 0 < target <= 36
            or int(version) >= 2**63 or re.search(r"^package: .* split='", badging, re.MULTILINE)):
        raise ValueError("APK requires an unsupported package name, component, SDK, version or split")
    return dict(package=name, target=target, minimum=minimum, version=int(version), uid=10000)


def manifest(badging, component=None):
    info = package_metadata(badging)
    # The guest always rechecks the actual binary manifest and exported MAIN
    # filter, including when the host selected an explicit component.
    launchers = re.findall(r"^launchable-activity: name='([^']+)'", badging, re.MULTILINE)
    launcher = component if component is not None else (launchers[0] if len(launchers) == 1 else "")
    if not component_name(launcher):
        raise ValueError("Expected a single launcher or an explicit MAIN component")
    info["launcher"] = launcher
    if component is not None:
        info["explicit_main"] = True
    return info


def check_archive(archive):
    """Check paths and declared sizes before invoking SDK tools or inflating entries."""
    names = archive.namelist()
    if (len(names) > 16384 or len(set(names)) != len(names) or "AndroidManifest.xml" not in names
            or sum(item.file_size for item in archive.infolist()) > 128 * 1024 * 1024):
        raise ValueError("Missing DEX/manifest, duplicate entries or oversized APK")
    for name in names:
        path = PurePosixPath(name)
        if (not path.parts or path.is_absolute() or ".." in path.parts or "\\" in name
                or str(path) != name.removesuffix("/")):
            raise ValueError("Noncanonical APK entry")
    if any(item.flag_bits & 1 or item.filename != item.orig_filename for item in archive.infolist()):
        raise ValueError("Unreadable APK archive")


def inspect_archive(data):
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        check_archive(archive)
        return extract_libraries(archive)


def extract_libraries(archive, configuration=False):
    names = archive.namelist()
    if configuration and any(name.lower().endswith(".dex") for name in names):
        raise ValueError("Executable split APK")
    if archive.testzip() or (not configuration and
            ("classes.dex" not in names or not archive.read("classes.dex").startswith(b"dex\n"))):
        raise ValueError("Corrupt APK or missing standard DEX")
    libs = [name for name in names if name.startswith("lib/") and name.endswith(".so")]
    native = {}
    for name in libs:
        if name.startswith("lib/arm64-v8a/"):
            if not re.fullmatch(r"lib/arm64-v8a/lib[A-Za-z0-9_.+-]+\.so", name):
                raise ValueError("Unsupported native library path")
            elf = archive.read(name)
            if elf[:6] != b"\x7fELF\x02\x01" or elf[16:20] != b"\x03\x00\xb7\x00":
                raise ValueError("Expected little-endian AArch64 shared library")
            native[PurePosixPath(name).name] = elf
    if libs and not native:
        raise ValueError("APK does not include arm64-v8a libraries")
    return native


def verified_apk(source, tools, discover=False, *, configuration=False, minimum=None, budget=None):
    """Verify an immutable snapshot. Never use SDK tool output as a shell command."""
    # Folder members must be ordinary files within the supplied directory.
    with open(source, "rb", opener=lambda path, flags: os.open(path, flags | os.O_NOFOLLOW | os.O_NONBLOCK)) as stream:
        if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
            raise ValueError("Invalid APK member")
        data = stream.read(MAX_APK_BYTES + 1)
    if len(data) > MAX_APK_BYTES:
        raise ValueError("APK exceeds the temporary rootfs budget")
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            check_archive(archive)
            if budget is not None:
                budget[0] -= len(data)
                budget[1] -= sum(item.file_size for item in archive.infolist())
                if min(budget) < 0:
                    raise ValueError("APK exceeds the temporary rootfs budget")
            if configuration or "classes.dex" in archive.namelist():
                libraries = extract_libraries(archive, configuration)
            else:
                libraries = None
    except (zipfile.BadZipFile, NotImplementedError, RuntimeError, EOFError, zlib.error) as error:
        raise ValueError("Unreadable APK archive") from error
    # Verify a snapshot of the exact bytes packaged below, even if the user's
    # input path is replaced during this build.
    with tempfile.TemporaryDirectory(prefix="bndroid-apk-") as temporary:
        snapshot = Path(temporary) / "base.apk"
        snapshot.write_bytes(data)
        # A configuration APK may omit uses-sdk. It runs under the base
        # APK's minimum SDK, including the required signature schemes.
        sdk = ["--min-sdk-version", str(minimum)] if configuration else []
        signature = subprocess.run([tools / "apksigner", "verify", "--verbose", "--print-certs", *sdk, snapshot],
                                   capture_output=True, text=True, timeout=60)
        if signature.returncode:
            raise ValueError("APK signature verification failed")
        badging = ""
        if not configuration:
            badging = subprocess.run([tools / "aapt2", "dump", "badging", snapshot], check=True,
                                     capture_output=True, text=True, timeout=30).stdout
        xml = ""
        if discover or configuration:
            xml = subprocess.run([tools / "aapt2", "dump", "xmltree", "--file", "AndroidManifest.xml", snapshot],
                                 capture_output=True, text=True, timeout=30, check=True).stdout
    if re.search(r"^package: .* split='", badging, re.MULTILINE):
        raise ValueError("Split APK requires the full application")
    if libraries is None:
        raise ValueError("Corrupt APK or missing standard DEX")
    certificates = re.findall(r"^Signer #\d+ certificate SHA-256 digest: ([\da-f]{64})$",
                              signature.stdout, re.MULTILINE)
    if not 1 <= len(certificates) <= 16 or len(set(certificates)) != len(certificates):
        raise ValueError("Missing, oversized or ambiguous signer set")
    return data, libraries, certificates, badging, xml


def configuration_name(xml, base):
    roots = tree(xml)
    if len(roots) != 1 or roots[0][1] != "manifest":
        raise ValueError("Invalid split manifest")
    _, _, attrs, children = roots[0]
    name = attrs.get("split", "")
    # aapt2 prints integer attributes as decimal or hexadecimal.
    version = attrs.get("versionCode", "")
    if (attrs.get("package") != base["package"] or not re.fullmatch(r"(?:0x[0-9a-fA-F]+|[0-9]+)", version)
            or int(version, 16 if version.startswith("0x") else 10) != base["version"]):
        raise ValueError("Mismatched split identity")
    if (not re.fullmatch(r"config\.[A-Za-z0-9_]{1,96}", name)
            or attrs.get("isFeatureSplit", "false") != "false"
            or attrs.get("configForSplit") or attrs.get("versionCodeMajor", "0") != "0"
            or any(node[1] not in {"uses-sdk", "application"} for node in children)):
        raise ValueError("Invalid split manifest")
    apps = [node for node in children if node[1] == "application"]
    if len(apps) != 1 or apps[0][2].get("hasCode") != "false" or apps[0][3]:
        raise ValueError("Executable split APK")
    return name


def verified_package(source, tools, discover=False):
    """Resolve a monolithic APK or a flat base.apk + configuration directory."""
    if not source.is_dir():
        return (*verified_apk(source, tools, discover), [])
    paths = []
    for path in source.iterdir():
        if path.suffix.lower() != ".apk":
            continue
        if path.is_symlink() or not path.is_file() or len(paths) >= MAX_SPLITS + 1:
            raise ValueError("Invalid APK member")
        paths.append(path)
    base_path = source / "base.apk"
    if base_path not in paths:
        raise ValueError("Missing base APK")
    paths.remove(base_path)
    budget = [MAX_APK_BYTES, 128 * 1024 * 1024]
    data, libs, signers, badging, xml = verified_apk(base_path, tools, discover, budget=budget)
    base = package_metadata(badging)
    members = {}
    for path in sorted(paths):
        blob, native, certs, _, manifest_xml = verified_apk(
            path, tools, configuration=True, minimum=base["minimum"], budget=budget)
        if sorted(certs) != sorted(signers):
            raise ValueError("Mismatched split signers")
        name = configuration_name(manifest_xml, base)
        if name in members or native.keys() & libs.keys():
            raise ValueError("Duplicate split or native library")
        members[name] = blob
        libs.update(native)
    return data, libs, signers, badging, xml, sorted(members.items())


def split_records(splits):
    return [dict(name=name, sha256=hashlib.sha256(content).hexdigest()) for name, content in splits]


def install_digest(base_digest, records):
    if not records:
        return base_digest
    manifest = base_digest + "\n" + "".join(f"{item['name']}={item['sha256']}\n" for item in records)
    return hashlib.sha256(manifest.encode("ascii")).hexdigest()


def include_apk(inputs, work, contract, timezone="UTC", locale="en-US"):
    sdk = Path(os.environ.get("ANDROID_SDK_ROOT") or os.environ.get("ANDROID_HOME")
               or Path.home() / "Library/Android/sdk")
    tools = sdk / "build-tools/36.1.0"
    local = os.environ.get("BNDROID_APK")
    notes = os.environ.get("BNDROID_APK_NOTES") == "1"
    if notes and (local or os.environ.get("BNDROID_APK_NATIVE") == "1"):
        raise ValueError("Select one local APK, Notes or Counter")
    source = Path(local).expanduser() if local else work / ("notes.apk" if notes else "counter.apk")
    data, libraries, certificates, badging, _, splits = verified_package(source, tools)
    checksum = hashlib.sha256(data).hexdigest()
    expected = os.environ.get("BNDROID_APK_SHA256")
    if expected is not None and checksum != expected:
        raise ValueError("APK changed after inspection")
    info = manifest(badging, os.environ.get("BNDROID_APK_COMPONENT"))
    members = split_records(splits)
    install = install_digest(checksum, members)
    if os.environ.get("BNDROID_APK_SET_SHA256", install) != install:
        raise ValueError("APK set changed after inspection")
    if members:
        info.update(split_count=len(members), install_sha256=install)
    info["signer_sha256"] = ",".join(sorted(certificates))
    info.update(sha256=checksum, native=str(bool(libraries)).lower(), timezone=timezone, locale=locale,
                bind=contract["transactions"]["APPLICATION_BIND"])
    if os.environ.get("BNDROID_APK_ACTIVITY") == "1":
        info.update(activity=True, transaction=contract["transactions"]["APPLICATION_TRANSACTION"])
        screen = os.environ.get("BNDROID_APK_SCREEN")
        if screen:
            if screen not in ("--window", "--capture"):
                raise ValueError("Unknown APK preview mode")
            info.update(screen=screen[2:], input_devices=True, window_metrics=True)
    if os.environ.get("BNDROID_APK_SDK_CLOCK") == "1":
        from android_clock import eligible
        if not local or members or not eligible(info):
            raise ValueError("Automatic tab navigation requires the frozen SDK Clock Activity")
        info["clock_demo"] = True
    if os.environ.get("BNDROID_APK_SDK_PAINT") == "1":
        from android_paint import COMPONENT, EXPECTED
        if (not local or members or info.get("screen") != "capture" or info["launcher"] != COMPONENT
                or info["sha256"] != EXPECTED or not info.get("explicit_main")):
            raise ValueError("Automatic tablet stroke requires the frozen SDK Paint Activity")
        info["paint_demo"] = True
    app = "data/app/" + info["package"]
    props = "".join(f"{k}={v}\n" for k, v in info.items())
    for index, record in enumerate(members):
        props += f"split.{index}.name={record['name']}\nsplit.{index}.sha256={record['sha256']}\n"
    files = {
        app + "/base.apk": data,
        "system/p.dex": (work / "stage/dex/classes.dex").read_bytes(),
        "system/etc/bndroid-package.properties": props.encode("ascii"),
        "system/etc/bndroid-splits.bin": split_permissions(inputs["system/etc/permissions/platform.xml"]),
    }
    if local and info.get("screen") == "capture" and not info.get("paint_demo"):
        from android_preview import settle_seconds
        info["settle_seconds"] = settle_seconds(os.environ.get("BNDROID_APK_SETTLE_SECONDS", 5))
    if members:
        info["configuration_splits"] = members
        for i, (_, content) in enumerate(splits):
            files[f"{app}/split_{i}.apk"] = content
    if info.get("screen"):
        if info["package"] == "org.bndroid.preview":
            raise ValueError("APK name collides with the preview adapter")
        build = Path(__file__).resolve().parents[1] / "fixtures/art-runtime/build-app.sh"
        subprocess.run(["bash", build, "--preview", info["package"]], check=True,
                       env={**os.environ, "BNDROID_ART_PROBE_DIR": str(work)}, timeout=120)
        files["system/preview.apk"] = (work / "preview.apk").read_bytes()
    files.update({app + "/lib/arm64/" + name: elf for name, elf in libraries.items()})
    if files.keys() & inputs.keys() or not files["system/p.dex"].startswith(b"dex\n"):
        raise ValueError("Invalid staging DEX or existing rootfs package entry")
    inputs.update(files)
    if notes and (info["package"] != "org.bndroid.notes" or info["launcher"] != "org.bndroid.notes.NoteActivity"):
        raise ValueError("Unexpected notebook entry point")
    info.update(certificates=certificates, offline_services=True, counter_demo=not local and not notes, notes_demo=notes,
                native_demo=not local and not notes and bool(libraries),
                inputs={name: hashlib.sha256(data).hexdigest() for name, data in files.items()})
    return info
