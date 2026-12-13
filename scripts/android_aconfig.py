"""Read Android 16 factory flag tables for the frozen APK boot class path."""
import hashlib
import re
import struct
from typing import NamedTuple


PLATFORM = ("system", "system_ext", "vendor", "product")
# SDK 36.1 scheduling and sdkext have boot jars but no flag storage files.
MODULES = tuple("com.android." + name for name in (
    "adservices", "appsearch", "art", "bt", "configinfrastructure", "conscrypt",
    "crashrecovery", "devicelock", "healthfitness", "i18n", "ipsec", "media",
    "mediaprovider", "nfcservices", "ondevicepersonalization", "os.statsd", "permission",
    "profiling", "telephonycore", "tethering", "uwb", "virt", "wifi"))
CONTAINERS = PLATFORM + MODULES
MEMBERS = ("package.map", "flag.map", "flag.val", "flag.info")
PROBE = "system/etc/bndroid-aconfig.tsv"
# android.xr has no table in this phone image. Keep its framework fallback.
REQUIRED = {"android.os.profiling.anomaly.flags", "com.android.org.conscrypt.net.flags"}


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


def header(data, container, kind):
    prefix = container.encode("ascii")
    size = 8 + len(prefix)
    require(len(data) >= size + (17 if kind < 2 else 13) and len(data) <= 2**20)
    require(data[:size] == struct.pack("<II", 2, len(prefix)) + prefix)
    tag, length, count, offset = struct.unpack_from("<BIII", data, size)
    require((tag, length) == (kind, len(data)) and count <= 32768)
    if kind >= 2:
        require(offset == size + 13 and offset + count == length)
        if kind == 2:
            require(all(b in (0, 1) for b in data[offset:]))
        return count, data[offset:]
    nodes, = struct.unpack_from("<I", data, size + 13)
    require(offset == size + 17 and offset < nodes <= length and (nodes - offset) % 4 == 0)
    return count, (offset, nodes)


def records(data, container, kind):
    count, (buckets, start) = header(data, container, kind)
    pos = start
    links = {}
    result = []
    for _ in range(count):
        addr = pos
        require(pos + 8 <= len(data))
        if kind == 1:
            package, = struct.unpack_from("<I", data, pos)
            pos += 4
        size, = struct.unpack_from("<I", data, pos)
        pos += 4
        require(0 < size <= 512 and pos + size + (8 if kind else 20) <= len(data))
        name = data[pos:pos + size].decode("ascii")
        require(re.fullmatch(r"[A-Za-z0-9_.]+", name))
        pos += size
        if kind == 0:
            package, _, index, link = struct.unpack_from("<IQII", data, pos)
            pos += 20
        else:
            variant, index, link = struct.unpack_from("<HHI", data, pos)
            require(variant <= 2)
            pos += 8
        links[addr] = link
        result.append((package, name, index))
    require(pos == len(data))
    # Android walks links from the bucket table. Reject cycles, duplicate
    # references and pointers into the middle of a record before boot.
    visited = set()
    for (link,) in struct.iter_unpack("<I", data[buckets:start]):
        while link:
            require(link in links and link not in visited)
            visited.add(link)
            link = links[link]
    require(len(visited) == count)
    return result


def entries(container, blobs):
    packages, flags, values, info = blobs
    count, data = header(values, container, 2)
    require(header(info, container, 3)[0] == count)
    names = {}
    for package, name, first in records(packages, container, 0):
        require(package not in names and first <= count)
        names[package] = (name, first)
    require(len(set(name for name, _ in names.values())) == len(names))
    seen = set()
    result = {}
    for package, flag, index in records(flags, container, 1):
        require(package in names)
        name, first = names[package]
        key = (name, flag)
        require(first + index < count and first + index not in seen and key not in result)
        result[key] = data[first + index]
        seen.add(first + index)
    require(len(result) == count)
    return result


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
    """Decode once for system policy and independent Android API samples."""
    samples = {}
    defaults = {}
    for container in CONTAINERS:
        values = entries(container, [inputs[guest(container, m)] for m in MEMBERS])
        # Probe enabled and disabled values where present, plus packages
        # previously reported missing by the Framework during app startup.
        covered = set()
        for key, value in sorted(values.items()):
            name = ".".join(key)
            require(name not in defaults)
            defaults[name] = bool(value)
            if value not in covered or key[0] in REQUIRED:
                require(key not in samples)
                samples[key] = value
                covered.add(value)
    require(REQUIRED <= {package for package, _ in samples})
    probe = "".join(f"{pkg}\t{flag}\t{v}\n" for (pkg, flag), v in sorted(samples.items())).encode("ascii")
    require(0 < len(probe) <= 65536)
    files = {p: {"sha256": hashlib.sha256(inputs[d]).hexdigest()} for p, d in DESTINATIONS.items()}
    facts = dict(files_sha256=input_digest(files), sample_sha256=hashlib.sha256(probe).hexdigest(),
                 containers=len(CONTAINERS), flags=len(defaults), samples=len(samples))
    return FactoryFlags(defaults, probe, facts)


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
