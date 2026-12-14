"""Compile one launch policy per profile and bind its app from a host-only boot record."""
import hashlib
import re

from android_rust import boot

SLOT = "@bndroid-apk-v1"
KEYS = ("package", "launcher", "sha256", "target", "version")
HEX = r"[0-9a-f]{64}"


def identity(package):
    if package is None:
        return None
    return {key: package[key] for key in (*KEYS, "activity", "screen") if key in package}


def record(package):
    return boot("record", package=identity(package)).encode("ascii")


def grants(profiles):
    for profile in profiles:
        profile["service_grants"] = [tuple(item) for item in profile["service_grants"]]
    return profiles


def template(profiles, package):
    return grants(boot("template", profiles=profiles, package=identity(package)))


def service_profiles(mode, package=None):
    return grants(boot("profiles", mode=mode.removeprefix("framework-"), package=identity(package)))


def public_libraries(inputs, bind_apk):
    available = [name for name in inputs if name.startswith("system/lib64/")] if bind_apk else []
    return boot("libraries", available=available, apk=bind_apk).encode("ascii")


def compile_launch(mode, package, vm, environment, heap, reusable):
    output = boot("launch", mode=mode.removeprefix("framework-"), package=identity(package), vm=vm,
                  environment=environment, heap=heap, reusable=reusable)
    return output["profiles"], output["manifest"].encode("utf-8")


def digest(payload):
    return hashlib.sha256(payload).hexdigest()


def verify_files(folder, package):
    def bounded(name, limit):
        path = folder / name
        if path.is_symlink() or not path.is_file():
            raise ValueError("Missing boot evidence")
        with path.open("rb") as src:
            data = src.read(limit + 1)
        if not 0 < len(data) <= limit:
            raise ValueError("Invalid boot evidence length")
        return data

    wire = bounded("rootfs.identity", 512)
    manifest = bounded("rootfs.launch", 65536)
    if wire != record(package) or digest(wire) != package["boot_identity_sha256"]:
        raise ValueError("Unexpected APK boot record")
    if (digest(manifest) != package["launch_policy_sha256"] or manifest.splitlines().count(b"arg=" + SLOT.encode()) != 1
            or any(line.startswith(b"data_package=") for line in manifest.splitlines())):
        raise ValueError("Unexpected APK launch policy")


def identity_proof(text, package):
    rows = [line for line in text.splitlines() if line.startswith("LINUX_APK_IDENTITY ")]
    if "boot_identity_sha256" not in package:
        return not rows and "launch_policy_sha256" not in package
    if not isinstance(package.get("launch_policy_sha256"), str):
        return False
    want = f"LINUX_APK_IDENTITY package={package['package']} sha256={package['sha256']} manager=1 profile=2"
    return (rows == [want] and package["boot_identity_sha256"] == digest(record(package))
            and re.fullmatch(HEX, package.get("launch_policy_sha256", "")) is not None
            and 0 <= text.find(want) < text.find("LINUX_ROOTFS_OK ") < text.find("APK_REGISTERED "))
