"""Select a bounded Android 16 device set from bundletool's BuildApksResult.

Only the fields in the local bundletool 1.18.1 commands.proto and targeting.proto
used by conventional installed packages are supported. The index is a hint.
Package identity, actual split names and signatures come from the APKs.
"""
from dataclasses import dataclass
import re

if __package__:
    from .android_properties import SUPPORTED_LOCALES
else:
    from android_properties import SUPPORTED_LOCALES

INVALID = "Invalid APK device index"
UNSUPPORTED = "Unsupported APK device targeting"
INCOMPATIBLE = "No APK variant for this device"
MAX_TOC = 512 * 1024
MAX_ITEMS = 128
API = 36
ABI = 3  # ARM64_V8A
DPI = 320
DENSITIES = {2: 120, 3: 160, 4: 213, 5: 240, 6: 320, 7: 480, 8: 640}


def varint(data, pos):
    # Only tags, lengths, positive int32 and uint32 appear in the accepted subset.
    value = 0
    for shift in range(0, 35, 7):
        if pos >= len(data):
            break
        byte = data[pos]
        pos += 1
        value |= (byte & 127) << shift
        if byte < 128:
            if (not byte and shift) or value > 0xffffffff:
                break
            return value, pos
    raise ValueError(INVALID)


def message(data, *, blobs=(), integers=(), repeated=()):
    """Small fixed schemas, no recursive traversal or user-supplied descriptors."""
    fields = {}
    pos = 0
    while pos < len(data):
        tag, pos = varint(data, pos)
        field, wire = divmod(tag, 8)
        if not field or (field in fields and field not in repeated):
            raise ValueError(INVALID)
        if field not in blobs and field not in integers:
            raise ValueError(UNSUPPORTED)
        value, pos = varint(data, pos)
        if field in blobs and wire == 2:
            if value > len(data) - pos:
                raise ValueError(INVALID)
            end = pos + value
            value, pos = data[pos:end], end
        elif field not in integers or wire != 0:
            raise ValueError(INVALID)
        if field in repeated:
            values = fields.setdefault(field, [])
            if len(values) >= MAX_ITEMS:
                raise ValueError(INVALID)
            values.append(value)
        else:
            fields[field] = value
    return fields


def word(raw, pattern, maximum=255):
    if not raw or len(raw) > maximum or not raw.isascii() or not re.fullmatch(pattern, raw):
        raise ValueError(INVALID)
    return raw.decode("ascii")


def target_value(kind, raw):
    if kind == "language":
        return word(raw, rb"[a-z]{2,3}")
    if kind == "sdk":
        wrapper = message(raw, blobs=(1,)).get(1, b"")
        sdk = message(wrapper, integers=(1,)).get(1, 0)
        if sdk > 0x7fffffff:
            raise ValueError(INVALID)
        return sdk
    if kind == "abi":
        alias = message(raw, integers=(1,)).get(1)
        if alias not in range(1, 9):
            raise ValueError(UNSUPPORTED)
        return alias
    density = message(raw, integers=(1, 2))
    dpi = DENSITIES.get(density.get(1), density.get(2, 0))
    if len(density) != 1 or not 1 <= dpi < 65534:
        raise ValueError(UNSUPPORTED)
    return dpi


def best_density(choices):
    """Prefer downscaling when the target lies between two resource densities."""
    low = max((x for x in choices if x <= DPI), default=None)
    high = min((x for x in choices if x >= DPI), default=None)
    if low is None:
        return high
    if high is None or (2 * low - DPI) * high > DPI * DPI:
        return low
    return high


def matches(kind, raw, locale):
    targets = message(raw, blobs=(1, 2), repeated=(1, 2))
    values, others = [[target_value(kind, x) for x in targets.get(i, [])] for i in (1, 2)]
    choices = values + others
    if not choices:
        return True
    if len(set(choices)) != len(choices):
        raise ValueError(INVALID)
    if kind == "sdk":
        if len(values) > 1:
            raise ValueError(INVALID)
        minimum = values[0] if values else 0
        return minimum <= API and not any(minimum < alternative <= API for alternative in others)
    if kind == "density":
        return best_density(choices) in values
    device = ABI if kind == "abi" else locale.split("-")[0]
    return device in values if values else device not in others


def compatible(raw, dimensions, locale):
    fields = message(raw, blobs=dimensions)
    return all(matches(dimensions[number], target, locale) for number, target in fields.items())


@dataclass(frozen=True)
class Selection:
    package: str
    variant: int
    # Map each path to its expected signed manifest split name. The base has no split.
    paths: dict
    skipped: int

    def verify(self, package, digests, splits):
        expected = {name: digests[path] for path, name in self.paths.items() if name}
        if ((self.package and self.package != package) or len(expected) != len(splits)
                or expected != {s.name: s.sha256 for s in splits}):
            raise ValueError("APK device index mismatch")


def module_info(raw, locale):
    info = message(raw, blobs=(1, 4, 5), integers=(2, 3, 6, 7), repeated=(4,))
    name = word(info.get(1), rb"[a-zA-Z][a-zA-Z0-9_]{0,63}")
    delivery = info.get(6, 0)
    if (delivery not in (0, 1, 2) or info.get(7, 0) not in (0, 1)
            or info.get(3, 0) or info.get(2, 0) not in (0, 1)):
        raise ValueError(UNSUPPORTED)
    enabled = compatible(info.get(5, b""), {1: "sdk"}, locale)
    dependencies = {word(dep, rb"[a-zA-Z][a-zA-Z0-9_]{0,63}") for dep in info.get(4, [])}
    return name, dependencies, enabled and delivery != 2 and not info.get(2)


def module_apks(raw, available, seen, locale):
    group = message(raw, blobs=(1, 2), repeated=(2,))
    module, dependencies, enabled = module_info(group.get(1, b""), locale)
    chosen = {}
    has_master = standalone = needs_abi = has_abi = False
    for raw_apk in group.get(2, []):
        apk = message(raw_apk, blobs=(1, 2, 3, 4, 10))
        path = word(apk.get(2), rb"[a-zA-Z0-9_./+-]+\.apk", 256)
        if path in seen or path not in available or (3 in apk) == (4 in apk):
            raise ValueError(INVALID)
        seen.add(path)
        if not enabled:
            continue
        target = apk.get(1, b"")
        dims = {1: "abi", 3: "language", 4: "density", 5: "sdk"}
        targets = message(target, blobs=dims)
        needs_abi |= 1 in targets
        if not all(matches(dims[number], rule, locale) for number, rule in targets.items()):
            continue
        has_abi |= 1 in targets
        if 4 in apk:
            if module != "base" or chosen:
                raise ValueError(INVALID)
            standalone = master = True
            split = ""
        else:
            metadata = message(apk[3], blobs=(1,), integers=(2,))
            if metadata.get(2, 0) not in (0, 1) or standalone:
                raise ValueError(INVALID)
            master = bool(metadata.get(2))
            split = word(metadata[1], rb"[a-zA-Z0-9_.]+") if metadata.get(1) else ""
            if master:
                if module == "base" and split == "base":
                    split = ""
                if has_master or split != ("" if module == "base" else module):
                    raise ValueError(INVALID)
            elif not split.startswith("config." if module == "base" else module + ".config."):
                raise ValueError(INVALID)
        has_master |= master
        chosen[path] = split
    if enabled and (not has_master or (needs_abi and not has_abi)):
        raise ValueError(INCOMPATIBLE)
    return module, dependencies, chosen, standalone


def select(data, available, locale):
    if not data or len(data) > MAX_TOC or locale not in SUPPORTED_LOCALES:
        raise ValueError(INVALID)
    root = message(data, blobs=(1, 2, 4, 5, 8), repeated=(1, 8))
    package = word(root[4], rb"[A-Za-z][A-Za-z0-9_.]+") if root.get(4) else ""
    candidates = {}
    for raw in root.get(1, []):
        variant = message(raw, blobs=(1, 2, 4), integers=(3,), repeated=(2,))
        if compatible(variant.get(1, b""), {1: "sdk", 2: "abi", 3: "density"}, locale):
            number = variant.get(3, 0)
            if number in candidates:
                raise ValueError(INVALID)
            candidates[number] = variant.get(2, [])
    if not candidates:
        raise ValueError(INCOMPATIBLE)
    number = max(candidates)
    groups = candidates[number]
    paths, modules = {}, {}
    seen, names = set(), set()
    for group in groups:
        name, dependencies, chosen, standalone = module_apks(group, available, seen, locale)
        if name in names or (standalone and len(groups) != 1):
            raise ValueError(INVALID)
        names.add(name)
        if chosen:
            paths.update(chosen)
            modules[name] = dependencies
    if "base" not in modules or any(not deps <= modules.keys() for deps in modules.values()):
        raise ValueError(INCOMPATIBLE)
    if len(set(paths.values())) != len(paths) or list(paths.values()).count("") != 1:
        raise ValueError(INVALID)
    return Selection(package, number, paths, len(available) - len(paths))
