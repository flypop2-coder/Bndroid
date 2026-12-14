"""Read one bounded device APK set. Archive names never become filesystem paths."""
import hashlib
import io
import os
from pathlib import Path, PurePosixPath
import stat
import subprocess
import tempfile
import zipfile
import zlib

if __package__:
    from .android_device_apks import MAX_TOC, select
    from .android_expansion import member as expansion_member
    from .android_splits import MAX_SPLITS, manifest_root
else:
    from android_device_apks import MAX_TOC, select
    from android_expansion import member as expansion_member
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


def members(outer, limit, indexed, locale, *, expansions=None):
    if not 1 <= len(outer.infolist()) <= MAX_ENTRIES:
        raise ValueError("Invalid APK container")
    names = set()
    apks = []
    toc = None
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
        if indexed and folded == "toc.pb":
            if name != "toc.pb" or item.file_size > MAX_TOC:
                raise ValueError("Invalid APK device index")
            toc = item
        if path.suffix.lower() == ".apk":
            apks.append(item)
            total += item.file_size
            if total > limit:
                raise ValueError("APK exceeds the temporary rootfs budget")
        elif path.suffix == ".obb" and not indexed and expansions is not None:
            expansion_member(item, expansions)
            total += item.file_size
            if total > limit:
                raise ValueError("APK and expansion files exceed the session budget")
        elif path.suffix.lower() in (".json", ".png", ".webp", ".jpg", ".txt", ".pb", ".xml", ".idsig"):
            metadata += item.file_size
        else:
            raise ValueError("Unsupported APK container payload")
    if metadata > OVERHEAD or not apks:
        raise ValueError("Invalid APK container")
    selection = None
    if toc is not None:
        selection = select(outer.read(toc), {item.filename for item in apks}, locale)
        apks = [item for item in apks if item.filename in selection.paths]
    if (len(apks) > MAX_SPLITS + 1
            or len({PurePosixPath(i.filename).parent for i in apks}) != 1):
        raise ValueError("Multiple APK variants")
    return apks, selection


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


def verify_container(source, tools, limit, unpacked, verify_folder, check_archive, locale, *, expansion_data=None):
    """Use the same signer, split graph, native ABI and install limits as a folder."""
    invalid = "Invalid APK container"
    data = snapshot(source, limit + OVERHEAD, invalid)
    with tempfile.TemporaryDirectory(prefix="bndroid-apk-set-") as temp:
        folder = Path(temp)
        entries, digests = {}, {}
        try:
            with zipfile.ZipFile(io.BytesIO(data)) as outer:
                extra = [] if expansion_data is not None and source.suffix.lower() == ".xapk" else None
                apks, selection = members(outer, limit, source.suffix.lower() == ".apks", locale, expansions=extra)
                for item in extra or ():
                    with outer.open(item) as stream:
                        payload = stream.read(item.file_size + 1)
                    if len(payload) != item.file_size:
                        raise ValueError(invalid)
                    expansion_data[PurePosixPath(item.filename).name] = payload
                for index, item in enumerate(apks):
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
                    entries[item.filename] = path
                    if selection:
                        digests[item.filename] = hashlib.sha256(payload).hexdigest()
        except (zipfile.BadZipFile, NotImplementedError, RuntimeError, EOFError, zlib.error) as error:
            raise ValueError(invalid) from error
        if selection:
            base = next(entries[name] for name, split in selection.paths.items() if not split)
        else:
            base = choose_base({PurePosixPath(k).name.lower(): v for k, v in entries.items()}, tools)
        base.rename(folder / "base.apk")
        return verify_folder(folder, tools), selection, digests
