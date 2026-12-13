"""Read one bounded device APK set. Archive names never become filesystem paths."""
import io
import os
from pathlib import Path, PurePosixPath
import stat
import subprocess
import tempfile
import zipfile
import zlib

if __package__:
    from .android_splits import MAX_SPLITS, manifest_root
else:
    from android_splits import MAX_SPLITS, manifest_root

EXTENSIONS = (".apks", ".xapk", ".apkm")
# Extra space is only for container metadata, headers and artwork.
OVERHEAD = 4 * 1024 * 1024
MAX_ENTRIES = 128


def snapshot(path, limit, message):
    """Reject a symlink, FIFO or a growing file without following or blocking on it."""
    if path.is_symlink():
        raise ValueError("Invalid APK member")
    with open(path, "rb", opener=lambda name, flags: os.open(name, flags | os.O_NOFOLLOW | os.O_NONBLOCK)) as stream:
        info = os.fstat(stream.fileno())
        if not stat.S_ISREG(info.st_mode):
            raise ValueError("Invalid APK member")
        if info.st_size > limit:
            raise ValueError(message)
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError(message)
    return data


def members(outer, limit):
    if not 1 <= len(outer.infolist()) <= MAX_ENTRIES:
        raise ValueError("Invalid APK container")
    names = set()
    apks = []
    total = metadata = 0
    for item in outer.infolist():
        name = item.filename
        path = PurePosixPath(name)
        folded = name.removesuffix("/").casefold()
        kind = stat.S_IFMT(item.external_attr >> 16)
        if (not path.parts or path.is_absolute() or ".." in path.parts or "\\" in name
                or len(name) > 256 or any(ord(c) < 32 for c in name) or ":" in name
                or str(path) != name.removesuffix("/") or name != item.orig_filename
                or folded in names or item.flag_bits & 1
                or item.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED)
                or kind not in (0, stat.S_IFDIR if item.is_dir() else stat.S_IFREG)):
            raise ValueError("Invalid APK container")
        names.add(folded)
        if item.is_dir():
            if item.file_size:
                raise ValueError("Invalid APK container")
            continue
        if path.suffix.lower() == ".apk":
            apks.append(item)
            total += item.file_size
            if total > limit:
                raise ValueError("APK exceeds the temporary rootfs budget")
        elif path.suffix.lower() in (".json", ".png", ".webp", ".jpg", ".txt", ".pb", ".xml", ".idsig"):
            metadata += item.file_size
        else:
            raise ValueError("Unsupported APK container payload")
    if metadata > OVERHEAD or not apks:
        raise ValueError("Invalid APK container")
    if (len(apks) > MAX_SPLITS + 1
            or len({PurePosixPath(i.filename).parent for i in apks}) != 1):
        raise ValueError("Multiple APK variants")
    return apks


def choose_base(entries, tools):
    if len(entries) == 1:
        return next(iter(entries.values()))
    # Conventional names are hints only. The normal signed base and split
    # checks below reject a mislabeled file or a second base.
    base = [p for name, p in entries.items() if name in ("base.apk", "base-master.apk")]
    if len(base) == 1:
        return base[0]
    if base:
        raise ValueError("Multiple APK variants")
    # XAPK commonly uses a package name for the base. With no trusted name,
    # read binary manifests rather than trusting the container's JSON.
    candidates = []
    for path in entries.values():
        result = subprocess.run([tools / "aapt2", "dump", "xmltree", "--file", "AndroidManifest.xml", path],
                                check=True, capture_output=True, text=True, timeout=30)
        attrs, _ = manifest_root(result.stdout)
        if not attrs.get("split"):
            candidates.append(path)
    if len(candidates) != 1:
        raise ValueError("Multiple APK variants")
    return candidates[0]


def verify_container(source, tools, discover, limit, unpacked, verify_folder, check_archive):
    """Use the same signer, split graph, native ABI and install limits as a folder."""
    invalid = "Invalid APK container"
    data = snapshot(source, limit + OVERHEAD, invalid)
    with tempfile.TemporaryDirectory(prefix="bndroid-apk-set-") as temp:
        folder = Path(temp)
        entries = {}
        try:
            with zipfile.ZipFile(io.BytesIO(data)) as outer:
                for index, item in enumerate(members(outer, limit)):
                    with outer.open(item) as stream:
                        payload = stream.read(item.file_size + 1)
                    if len(payload) != item.file_size:
                        raise ValueError(invalid)
                    # Check inner bounds before even an advisory aapt2 call.
                    with zipfile.ZipFile(io.BytesIO(payload)) as apk:
                        check_archive(apk)
                        unpacked -= sum(entry.file_size for entry in apk.infolist())
                        if unpacked < 0:
                            raise ValueError("Uncompressed APK exceeds the session budget")
                    path = folder / f"member_{index}.apk"
                    path.write_bytes(payload)
                    entries[PurePosixPath(item.filename).name.lower()] = path
        except (zipfile.BadZipFile, NotImplementedError, RuntimeError, EOFError, zlib.error) as error:
            raise ValueError(invalid) from error
        base = choose_base(entries, tools)
        base.rename(folder / "base.apk")
        return verify_folder(folder, tools, discover)
