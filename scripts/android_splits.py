"""Offline receipt checks and display metadata for previously verified Android modules."""
from dataclasses import dataclass
from functools import cached_property
import hashlib
import re

ANDROID = "http://schemas.android.com/apk/res/android:"
MAX_SPLITS = 16
FEATURE = r"[A-Za-z][A-Za-z0-9_]{0,63}"
CONFIG = r"config\.[A-Za-z0-9_]{1,96}"
DEX = r"classes(?:[2-9]|[1-9][0-9]+)?\.dex"


@dataclass(frozen=True)
class Split:
    name: str
    data: bytes
    kind: str = "config"
    parent: str = ""
    manifest: str = ""

    @cached_property
    def sha256(self):
        return hashlib.sha256(self.data).hexdigest()


def tree(dump):
    """Read the element structure from the pinned aapt2 xmltree format.

    The guest PackageParser rechecks module identities and admits launches.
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


def manifest_root(xml):
    roots = tree(xml)
    if len(roots) != 1 or roots[0][1] != "manifest":
        raise ValueError("Invalid split manifest")
    return roots[0][2:]


def isolated_base(xml):
    attrs, children = manifest_root(xml)
    value = attrs.get("isolatedSplits", "false")
    if (value not in ("true", "false") or attrs.get("split") or attrs.get("configForSplit")
            or attrs.get("isFeatureSplit", "false") != "false" or any(n[1] == "uses-split" for n in children)):
        raise ValueError("Invalid split manifest")
    return value == "true"


def valid_name(name, kind, parent):
    if not isinstance(name, str) or not isinstance(parent, str):
        return False
    if parent and not re.fullmatch(FEATURE, parent):
        return False
    if kind == "config":
        return bool(re.fullmatch((re.escape(parent) + r"\." if parent else "") + CONFIG, name))
    return kind in ("code", "resources") and name not in ("base", "config") and bool(re.fullmatch(FEATURE, name))


def check_graph(records):
    """A dependency must terminate at the base, never at a configuration or cycle."""
    parents = {}
    for record in records:
        name, kind, parent = record["name"], record["kind"], record["parent"]
        if not valid_name(name, kind, parent):
            raise ValueError("Invalid split manifest")
        if kind != "config":
            parents[name] = parent
    for item in records:
        visited = set()
        current = item["parent"]
        while current:
            if current in visited or current not in parents:
                raise ValueError("Invalid split dependency")
            visited.add(current)
            current = parents[current]


def split_records(splits):
    records = [dict(name=s.name, sha256=s.sha256, kind=s.kind, parent=s.parent)
               for s in splits]
    check_graph(records)
    if all(item["kind"] == "config" for item in records):
        # Historical config-only receipts and existing user flow hashes stay valid.
        return [dict(name=item["name"], sha256=item["sha256"]) for item in records]
    return records


def install_digest(base_digest, records, isolated=None):
    if not records:
        return base_digest
    manifest = base_digest + "\n"
    if isolated is not None:
        manifest += f"modules-v1={int(isolated)}\n"
    for item in records:
        manifest += f"{item['name']}={item['sha256']}"
        if isolated is not None:
            manifest += f":{item['kind']}:{item['parent']}"
        manifest += "\n"
    return hashlib.sha256(manifest.encode("ascii")).hexdigest()


def split_metadata(base_digest, xml, splits):
    if not splits:
        return {}
    records = split_records(splits)
    isolated = isolated_base(xml)
    if "kind" in records[0]:
        return dict(split_apks=records, isolated_splits=isolated, split_count=len(records),
                    install_sha256=install_digest(base_digest, records, isolated))
    return dict(configuration_splits=records, split_count=len(records),
                install_sha256=install_digest(base_digest, records))
