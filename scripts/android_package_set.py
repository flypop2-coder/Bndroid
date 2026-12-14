"""Host adapter shared by the AndroidBox builder and the SDK launcher.

The Rust packager owns selection, canonical paths, streaming copies, ABI
checks, module dependencies, SDK tool calls and signer verification.
"""
import hashlib
import json
from pathlib import Path
import subprocess

if __package__:
    from .android_rust import tool
else:
    from android_rust import tool

EXTENSIONS = (".apks", ".xapk", ".apkm")
MAX_ITEMS = 128


def invoke(operation, *, data=b"", **fields):
    wire = json.dumps(dict(operation=operation, **fields), ensure_ascii=False).encode() + b"\n" + data
    command = [tool("package-host")]
    result = subprocess.run(command, input=wire, capture_output=True, timeout=600)
    if result.returncode:
        raise ValueError(result.stderr.decode("utf-8", "replace").strip()[:256] or "Invalid APK member")
    return json.loads(result.stdout)


def stage(source, folder, tools, locale, profile, remaining, expansions):
    return invoke("stage", source=str(Path(source).absolute()), folder=str(Path(folder).absolute()),
                  tools=str(Path(tools).absolute()), locale=locale, profile=profile,
                  remaining=remaining, expansions=expansions)


def read(snapshot):
    """Bind the bytes handed to the rootfs writer to the verified Rust receipt."""
    data = Path(snapshot["path"]).read_bytes()
    if len(data) != snapshot["size"] or hashlib.sha256(data).hexdigest() != snapshot["sha256"]:
        raise ValueError("Input changed during staging")
    return data
