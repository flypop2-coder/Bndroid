"""Read Android 16 factory flag tables for the frozen APK boot class path."""
import hashlib
from pathlib import Path
from android_rust import boot
import re
import struct
from typing import NamedTuple


_MANIFEST = Path(__file__).resolve().parents[1] / "tools/bndroid/src/boot/android16-flags.tsv"
_INVENTORY = [line.split("\t") for line in _MANIFEST.read_text(encoding="ascii").splitlines()]
PLATFORM = tuple(value for kind, value in _INVENTORY if kind == "platform")
MODULES = tuple(value for kind, value in _INVENTORY if kind == "module")
REQUIRED = {value for kind, value in _INVENTORY if kind == "required"}
CONTAINERS = PLATFORM + MODULES
MEMBERS = ("package.map", "flag.map", "flag.val", "flag.info")
PROBE = "system/etc/bndroid-aconfig.tsv"


def source(container, member):
    root = "/" + container + "/etc/aconfig" if container in PLATFORM else "/apex/" + container + "/etc"
    return root + "/" + member


def guest(container, member):
    if member.endswith(".map"):
        return f"metadata/aconfig/maps/{container}.{member}"
    return f"metadata/aconfig/boot/{container}.{member.split('.')[1]}"


DESTINATIONS = {source(c, m): guest(c, m) for c in CONTAINERS for m in MEMBERS}


def require(ok):
    if not ok:
        raise ValueError("Invalid Android 16 Aconfig storage")


def _wire(blobs):
    out = bytearray()
    for data in blobs:
        require(len(data) <= 2**20)
        out += struct.pack("<I", len(data))
        out += data
    return out


def entries(container, blobs):
    values = boot("members", container=container, data=_wire(blobs))
    return {(owner, name): value for owner, name, value in values}


def input_digest(files):
    digest = hashlib.sha256()
    for path, dest in sorted(DESTINATIONS.items()):
        value = files[path]["sha256"]
        require(isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value))
        digest.update(f"{dest} {value}\n".encode("ascii"))
    return digest.hexdigest()


class FactoryFlags(NamedTuple):
    defaults: dict
    probe: bytes
    facts: dict


def prepare(inputs):
    data = _wire(inputs[guest(c, m)] for c in CONTAINERS for m in MEMBERS)
    result = boot("flags", data=data)
    return FactoryFlags(result["defaults"], result["probe"].encode("ascii"), result["facts"])


def install(inputs, package, provenance, factory):
    """Attach the check to the verified system assembly, independently of APK admission."""
    properties = "system/etc/bndroid-package.properties"
    probe, facts = factory.probe, factory.facts
    require(facts == provenance["apk"].get("aconfig"))
    require(PROBE not in inputs and "aconfig" not in package)
    require(package["inputs"][properties] == hashlib.sha256(inputs[properties]).hexdigest())
    require(inputs[properties].endswith(b"\n"))
    inputs[properties] += (f"aconfig_sha256={facts['sample_sha256']}\n"
                           f"aconfig_count={facts['samples']}\n").encode("ascii")
    package["inputs"][properties] = hashlib.sha256(inputs[properties]).hexdigest()
    inputs[PROBE] = probe
    package["inputs"][PROBE] = facts["sample_sha256"]
    package["aconfig"] = facts


def check_source(provenance, package):
    """Keep older captures readable but reject stripped or mixed new tables."""
    config = provenance.get("apk", {}).get("aconfig")
    files = provenance["files"]
    if (config is None and "aconfig" not in package and PROBE not in package.get("inputs", {})
            and not DESTINATIONS.keys() & files.keys()):
        return
    require(valid_facts(config) and config == package.get("aconfig"))
    image = provenance.get("services", {}).get("source_image_sha256")
    require(isinstance(image, str) and re.fullmatch("[0-9a-f]{64}", image))
    for path in DESTINATIONS:
        record = files.get(path, {})
        require(record.get("source_path") == path and record.get("source_image_sha256") == image)
    require(input_digest(files) == config.get("files_sha256"))
    require(config.get("sample_sha256") == package["inputs"].get(PROBE))


def valid_facts(record):
    return (isinstance(record, dict) and set(record) == {"containers", "flags", "samples", "files_sha256", "sample_sha256"}
            and all(type(record.get(k)) is int for k in ("containers", "flags", "samples"))
            and record["containers"] == len(CONTAINERS)
            and 0 < record["samples"] <= record["flags"] <= 32768 * len(CONTAINERS)
            and all(isinstance(record.get(key), str) and re.fullmatch(r"[a-f0-9]{64}", record[key])
                    for key in ("files_sha256", "sample_sha256")))


def loaded_packages(text, stage_pid, app_pid):
    """Compare the Framework's two APEX maps before application code can run."""
    front = f"ANDROID_LOG pid={stage_pid} buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry PackageStage"
    main = f"ANDROID_LOG pid={app_pid} buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry android.app.ActivityThread"
    before, separator, _ = text.partition("\nACTIVITY_THREAD_ATTACHED ")
    if not separator or stage_pid == app_pid:
        return False
    boundaries = [before.find(front), before.find("\nAPK_REGISTERED "), before.find(main), len(before)]
    if not 0 <= boundaries[0] < boundaries[1] < boundaries[2]:
        return False
    maps = []
    for pid, start, end in ((stage_pid, *boundaries[:2]), (app_pid, *boundaries[2:])):
        window = before[start:end]
        if ("tag=PlatformAconfigPackage message=android.os.flagging.AconfigStorageReadException" in window
                or "tag=AconfigPackage message=failed to map" in window):
            return False
        rows = re.findall(rf"^ANDROID_LOG pid={pid} buffer=0 priority=4 tag=AconfigPackage "
                          r"message=([A-Za-z0-9_.]+) is mapped to ([A-Za-z0-9_.]+)$", window, re.M)
        packages = dict(rows)
        if (len(packages) != len(rows) or set(packages.values()) != set(MODULES)
                or not REQUIRED <= packages.keys()):
            return False
        maps.append(packages)
    return maps[0] == maps[1]


def verified(stage, package):
    if "aconfig" not in package:
        return "aconfig" not in stage and PROBE not in package.get("inputs", {})
    record = package["aconfig"]
    return (valid_facts(record)
            and record["sample_sha256"] == package.get("inputs", {}).get(PROBE)
            and stage.get("aconfig") == str(record["samples"]) + "/" + record["sample_sha256"])
