"""Stream APK sets into the Android SDK's private staging directory.

Use the same signed module identities and module graph as AndroidBox. Disk
and memory budgets are independent of the small QEMU guest rootfs.
"""
from dataclasses import dataclass
from hashlib import sha256
import os
from pathlib import Path, PurePosixPath
import re
import stat
import subprocess
import zipfile
import zlib

from android_apk_input import check_archive
from android_expansion import Expansion, validate
from android_device_apps import ONE_APK, copy_single, metadata, signed
from android_package_set import OVERHEAD, choose_base, members
from android_splits import MAX_SPLITS, check_dex, split_manifest, split_metadata

UNPACKED = 3 * 1024**3


@dataclass(frozen=True)
class StagedSplit:
    name: str
    kind: str
    parent: str
    manifest: str
    sha256: str
    path: Path


def copy_member(outer, item, path, limit):
    if not 0 < item.file_size <= min(limit, ONE_APK):
        raise ValueError("Invalid APK size in device set")
    digest = sha256()
    size = 0
    with outer.open(item) as stream, path.open("xb") as out:
        while chunk := stream.read(1024**2):
            size += len(chunk)
            if size > item.file_size:
                raise ValueError("Unexpected APK member length")
            out.write(chunk)
            digest.update(chunk)
    if size != item.file_size:
        raise ValueError("Incomplete APK member")
    return digest.hexdigest()


def from_folder(source, folder, budget):
    paths = []
    for path in source.iterdir():
        if path.suffix.lower() != ".apk":
            continue
        if path.is_symlink() or not path.is_file() or len(paths) >= MAX_SPLITS + 1:
            raise ValueError("Invalid APK set member")
        paths.append(path)
    if not any(p.name == "base.apk" for p in paths):
        raise ValueError("Missing base.apk")
    entries = {}
    for i, path in enumerate(sorted(paths)):
        target = folder / f"member_{i:02}.apk"
        digest = copy_single(path, target, budget)
        budget -= target.stat().st_size
        entries[path.name] = target, digest
    return entries, None


def from_archive(source, folder, locale, budget, *, expansions=None):
    # Never use a ZIP name as a filesystem path. All further inspection
    # (including the certificate check) uses the private, numbered copies.
    entries = {}
    fd = os.open(source, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        initial = os.fstat(fd)
        if not stat.S_ISREG(initial.st_mode) or not 0 < initial.st_size <= ONE_APK+OVERHEAD:
            raise ValueError("Android SDK 安装包合集最大 1 GiB，另可附带 4 MiB 容器信息。")
        with zipfile.ZipFile(stream) as outer:
            extra = [] if expansions is not None and source.suffix.lower() == ".xapk" else None
            selected, index = members(outer, ONE_APK, source.suffix.lower() == ".apks", locale, expansions=extra)
            for i, item in enumerate(extra or ()):
                target = folder / f"expansion_{i}.bin"
                digest = copy_member(outer, item, target, budget)
                budget -= item.file_size
                expansions.append(Expansion(PurePosixPath(item.filename).name, item.file_size, digest, target))
            for i, item in enumerate(selected):
                target = folder / f"member_{i:02}.apk"
                digest = copy_member(outer, item, target, budget)
                budget -= item.file_size
                entries[item.filename] = target, digest
        final = os.fstat(fd)
        if (final.st_size, final.st_mtime_ns) != (initial.st_size, initial.st_mtime_ns):
            raise ValueError("读取安装包合集时文件已变化。")
    return entries, index


def manifest(path, tools):
    return subprocess.run([tools / "aapt2", "dump", "xmltree", "--file", "AndroidManifest.xml", path],
                          capture_output=True, text=True, errors="replace", timeout=60, check=True).stdout


def stage_set(source, folder, tools, locale, remaining, *, expansions=None):
    budget = min(remaining, ONE_APK)
    try:
        if source.is_dir():
            entries, index = from_folder(source, folder, budget)
        else:
            entries, index = from_archive(source, folder, locale, budget, expansions=expansions)
        unpacked = UNPACKED
        for path, _ in entries.values():
            with zipfile.ZipFile(path) as archive:
                check_archive(archive, unpacked_limit=unpacked, entry_limit=65535)
                unpacked -= sum(item.file_size for item in archive.infolist())
    except (zipfile.BadZipFile, NotImplementedError, RuntimeError, EOFError, zlib.error) as error:
        raise ValueError("Invalid Android SDK APK set") from error

    if source.is_dir():
        base = entries["base.apk"][0]
    elif index:
        targets = [entries[name][0] for name, split in index.paths.items() if not split]
        if len(targets) != 1:
            raise ValueError("Missing indexed base APK")
        base = targets[0]
    else:
        base = choose_base({PurePosixPath(name).name.lower(): p for name, (p, _) in entries.items()}, tools)

    certs, listing = signed(base, tools)
    name, version, _ = metadata(listing)
    if expansions:
        expansions.sort(key=lambda item: item.name)
        validate([item.receipt() for item in expansions], name, version,
                 budget - sum(path.stat().st_size for path, _ in entries.values()))
    xml = manifest(base, tools)
    requirements = re.findall(r"^(?:minSdkVersion|sdkVersion):'(\d+)'", listing, re.M)
    if len(requirements) > 1 or (requirements and not 0 < int(requirements[0]) <= 36):
        raise ValueError("Invalid minimum Android SDK")
    minimum = int(requirements[0]) if requirements else 1
    modules = {}
    signature = None
    for path, digest in entries.values():
        if path == base:
            signature = digest
            continue
        part_certs, _ = signed(path, tools, minimum=minimum)
        if sorted(certs) != sorted(part_certs):
            raise ValueError("Mismatched split signers")
        part_xml = manifest(path, tools)
        split, kind, parent = split_manifest(part_xml, dict(package=name, version=int(version)))
        if split in modules:
            raise ValueError("Duplicate split in APK set")
        try:
            check_dex(path, kind)
        except (zipfile.BadZipFile, NotImplementedError, RuntimeError, EOFError, zlib.error) as error:
            raise ValueError("Unreadable split DEX") from error
        modules[split] = StagedSplit(split, kind, parent, part_xml, digest, path)
    if signature is None:
        raise ValueError("Missing signed base")
    splits = [modules[split] for split in sorted(modules)]
    if index:
        index.verify(name, {key: digest for key, (_, digest) in entries.items()}, splits)
    root = split_metadata(signature, xml, splits).get("install_sha256", signature)
    # PackageInstaller derives split identity from each signed manifest.
    return root, certs, listing, [base] + [module.path for module in splits]
