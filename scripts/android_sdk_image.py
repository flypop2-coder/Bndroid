"""Read selected logical partitions from a local raw GPT Android SDK image.

No mounts, adb privileges or writes to the source image. GPT CRCs and both
liblp geometry/slot-zero metadata copies must agree before any extraction.
Only bounded, single-device linear extents are supported.
"""
import hashlib
from pathlib import Path
import re
import json
import subprocess
import xml.etree.ElementTree as ET
import zipfile
from android_rust import tool

from android_aconfig import DESTINATIONS


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


class Image:
    """Keep one source descriptor. The Rust reader owns all image offsets."""
    def __init__(self, path):
        self.path = path
        self.stream = path.open("rb")
        try:
            rows = json.loads(self._run("list"))
            self.partitions = {key: list(map(tuple, values)) for key, values in rows.items()}
        except BaseException:
            self.stream.close()
            raise

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stream.close()

    def _run(self, *args):
        result = subprocess.run([tool("sdk-image"), *args], stdin=self.stream, capture_output=True, timeout=240)
        if result.returncode:
            raise ValueError(result.stderr.decode("utf-8", errors="replace").strip() or "Invalid SDK image")
        return result.stdout

    def extract(self, name, destination):
        if destination.exists() or destination.is_symlink():
            raise FileExistsError(str(destination))
        self._run("extract", "--", name, destination)


class OfflineFiles:
    """Read bounded platform/APEX files from temporary partition copies.

    The caller verifies the SDK image hash and the apex-info-list receipt.
    No filesystem mounts or write-enabled debugfs operations are used. Android
    compressed APEX packages are unwrapped only at named, bounded ZIP members.
    """

    MAX_FILE = 64 * 1024**2
    MAX_APEX = 256 * 1024**2

    def __init__(self, image, temporary, apex_list, dump_erofs, debugfs):
        self.image, self.temporary = image, Path(temporary)
        self.dump_erofs, self.debugfs = str(dump_erofs), str(debugfs)
        self.partitions, self.apexes = {}, {}
        self.modules = {}
        for node in ET.parse(apex_list).getroot():
            info = node.attrib
            if info.get("isActive") != "true":
                continue
            name = info.get("moduleName", "")
            require(name not in self.modules, "duplicate active APEX module")
            self.modules[name] = info

    @staticmethod
    def member(archive, name, limit):
        matches = [entry for entry in archive.infolist() if entry.filename == name]
        require(len(matches) == 1, f"missing or duplicate APEX member: {name}")
        entry = matches[0]
        require(not entry.is_dir() and 0 < entry.file_size <= limit
                and entry.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED),
                f"unsupported or oversized APEX member: {name}")
        return archive.read(entry)

    def _platform(self, path):
        partition = path.split("/")[1]
        require(partition in ("system", "system_ext") or path in DESTINATIONS, "unsupported SDK partition")
        if partition not in self.partitions:
            target = self.temporary / (partition + ".img")
            self.image.extract(partition, target)
            self.partitions[partition] = target
        target = str(self.partitions[partition])
        candidates = [path[len('/' + partition):]]
        if partition == "system":
            candidates.append(path)
        for inside in candidates:
            stat = subprocess.run([self.dump_erofs, "--path=" + inside, target],
                                  check=True, capture_output=True, text=True, timeout=30)
            size = re.search(r"\bSize:\s+(\d+)", stat.stdout)
            if size is not None and "regular file" in stat.stdout:
                break
        else:
            raise ValueError(f"not a readable regular platform file: {path}")
        size = int(size[1])
        require(0 <= size <= self.MAX_FILE, f"platform file exceeds extraction bound: {path}")
        data = subprocess.run([self.dump_erofs, "--cat", "--path=" + inside, target],
                              check=True, capture_output=True, timeout=30).stdout
        require(len(data) == size, f"incomplete platform extraction: {path}")
        return data

    def _apex(self, module):
        if module in self.apexes:
            return self.apexes[module]
        require(re.fullmatch(r"com\.android\.[a-z0-9.]+", module) and module in self.modules,
                "APEX is absent from verified active-module metadata")
        info = self.modules[module]
        path = info.get("preinstalledModulePath", "")
        require(info.get("isFactory") == "true" and
                re.fullmatch(r"/(system|system_ext)/apex/[A-Za-z0-9_.+-]+\.(?:capex|apex)", path),
                "only factory platform APEX inputs are supported")
        outer = self.temporary / (module + ".apex")
        outer.write_bytes(self._platform(path))
        with zipfile.ZipFile(outer) as archive:
            if "original_apex" in archive.namelist():
                inner = self.temporary / (module + ".original.apex")
                inner.write_bytes(self.member(archive, "original_apex", self.MAX_APEX))
            else:
                inner = outer
        payload = self.temporary / (module + ".payload.img")
        with zipfile.ZipFile(inner) as archive:
            payload.write_bytes(self.member(archive, "apex_payload.img", self.MAX_APEX))
        with payload.open("rb") as stream:
            stream.seek(1080)
            require(stream.read(2) == b"\x53\xef", "only ext4 APEX payloads are supported")
        self.apexes[module] = payload
        return payload

    def read(self, path):
        require((path in DESTINATIONS or re.fullmatch(r"/(system|system_ext|apex)/[A-Za-z0-9_./@+-]+", path))
                and not any(p in ("", ".", "..") for p in path.split("/")[1:]),
                "noncanonical offline input path")
        if not path.startswith("/apex/"):
            return self._platform(path)
        _, _, module, inside = path.split("/", 3)
        target = str(self._apex(module))
        inside = "/" + inside
        stat = subprocess.run([self.debugfs, "-R", "stat " + inside, target],
                              check=True, capture_output=True, text=True, timeout=30)
        size = re.search(r"\bSize:\s+(\d+)", stat.stdout)
        require(size is not None and re.search(r"Type:\s+regular\b", stat.stdout),
                f"not a readable regular APEX file: {path}")
        size = int(size[1])
        require(0 <= size <= self.MAX_FILE, f"APEX file exceeds extraction bound: {path}")
        data = subprocess.run([self.debugfs, "-R", "cat " + inside, target],
                              check=True, capture_output=True, timeout=30).stdout
        require(len(data) == size, f"incomplete APEX extraction: {path}")
        return data
