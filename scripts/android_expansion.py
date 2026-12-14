"""Bounded, unsigned main/patch data accompanying a verified APK in an XAPK."""
from hashlib import sha256
import json
import re

BASE = "Android/obb/"
STAGED = "system/etc/bndroid-obb-"
PACKAGE = r"[a-zA-Z][a-zA-Z0-9_]*(?:\.[a-zA-Z][a-zA-Z0-9_]*)+"
NAME = re.compile(r"(main|patch)\.([1-9][0-9]{0,9})\.(" + PACKAGE + r")\.obb")
INVALID = "Invalid Android expansion file"


def parse(name):
    if not isinstance(name, str) or not (match := NAME.fullmatch(name)) or len(name) > 255:
        raise ValueError(INVALID)
    kind, version, package = match.groups()
    if int(version) > 2**31-1:
        raise ValueError(INVALID)
    return kind, int(version), package


def validate(records, package, version, limit):
    """A reused main file may carry the version when it was first published."""
    if not isinstance(records, list) or not 1 <= len(records) <= 2:
        raise ValueError(INVALID)
    seen = set()
    total = 0
    for record in records:
        if not isinstance(record, dict) or record.keys() != {"name", "size", "sha256"}:
            raise ValueError(INVALID)
        kind, number, owner = parse(record["name"])
        if (owner != package or number > int(version) or kind in seen
                or type(record["size"]) is not int or record["size"] <= 0
                or not isinstance(record["sha256"], str) or not re.fullmatch("[0-9a-f]{64}", record["sha256"])):
            raise ValueError(INVALID)
        seen.add(kind)
        total += record["size"]
    if total > limit:
        raise ValueError("APK and expansion files exceed the session budget")
    return total


def pin(records):
    return sha256(json.dumps(records, sort_keys=True, separators=(",", ":")).encode("ascii")).hexdigest()


def archive_key(record):
    return STAGED + parse(record["name"])[0]


def destination(record):
    _, _, owner = parse(record["name"])
    path = "storage/emulated/0/" + BASE + owner + "/" + record["name"]
    if len(path) > 255:
        raise ValueError(INVALID)
    return path.encode("ascii")


def encode(records, blobs):
    """The guest replaces each short USTAR key with its canonical path before publication."""
    result = {}
    for record in records:
        payload = blobs[record["name"]]
        if len(payload) != record["size"] or sha256(payload).hexdigest() != record["sha256"]:
            raise ValueError(INVALID)
        key = archive_key(record)
        result[key] = payload
        result[key + ".path"] = destination(record)
    return result


def check_receipt(package, limit, installed_limit):
    """Check the relation between expanded bytes, backing records and the approved set."""
    entries = {name: digest for name, digest in package["inputs"].items() if name.startswith(STAGED)}
    if not entries and "expansions" not in package:
        return 0
    records = package.get("expansions")
    total = validate(records, package["package"], package["version"],
                     min(limit - package["size"], installed_limit - package["installed_bytes"]))
    expected = {}
    for record in records:
        key = archive_key(record)
        expected[key] = record["sha256"]
        expected[key + ".path"] = sha256(destination(record)).hexdigest()
    if expected != entries or package.get("peer"):
        raise ValueError(INVALID)
    return total
