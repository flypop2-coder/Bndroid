"""Compile one launch policy per profile and bind its app from a host-only boot record."""
import hashlib
import re

from android_apk_input import component_name

SLOT = "@bndroid-apk-v1"
KEYS = ("package", "launcher", "sha256", "target", "version")
HEX = r"[0-9a-f]{64}"


def fields(package):
    name, launcher, digest, target, version = (package[k] for k in KEYS)
    if (not isinstance(name, str) or len(name) > 64
            or not re.fullmatch(r"[A-Za-z]\w*(?:\.[A-Za-z]\w*)+", name, re.ASCII)
            or not isinstance(launcher, str) or not component_name(launcher)
            or not isinstance(digest, str) or not re.fullmatch(HEX, digest)
            or type(target) is not int or not 1 <= target <= 36
            or type(version) is not int or not 0 <= version < 2**63):
        raise ValueError("Invalid APK boot identity")
    return [name, launcher, digest, str(target), str(version)]


def record(package):
    data = ("\n".join(["BNDROID-APK-1", *fields(package), ""])).encode("ascii")
    if len(data) > 512:
        raise ValueError("APK boot record exceeds 512 bytes")
    return data


def template(profiles, package):
    """Retain all grants, executable names, credentials, roles and class paths."""
    manager, app, broker = profiles[1:4]
    suffix = (["--screen"] if package.get("screen") else
              ["--activity"] if package.get("activity") else [])
    prefix = ["10000", "2", "1", "--exit-on-death"]
    if (len(profiles) != 5 or [p["uid"] for p in profiles] != [1000, 1001, 10000, 1002, 1003]
            or manager["executable"] != "/system/bin/bndroid-app-manager"
            or manager["args"] != prefix + fields(package) + suffix
            or app["data_package"] != package["package"]
            or app["executable"] != "/system/bin/app_process64"
            or app.get("device_grants") or app["binder_managers"]
            or any(p.get("data_package") for p in profiles if p is not app)):
        raise ValueError("Unexpected APK session profiles")
    result = [dict(p) for p in profiles]
    result[1]["args"] = prefix + [SLOT] + suffix
    del result[2]["data_package"]
    # Input injection is a host-side QMP choice. Broker capabilities match.
    if package.get("screen"):
        if (package["screen"] not in ("capture", "window") or broker["args"] != ["--" + package["screen"]]
                or broker["executable"] != "/system/bin/activitythread-client"):
            raise ValueError("Unexpected screen controller")
        result[3]["args"] = ["--screen"]
    return result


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
