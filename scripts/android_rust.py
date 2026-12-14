"""Launch workspace-owned Rust tools on the host, outside the bare-metal target."""
from functools import cache
import json
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "tools/bndroid/Cargo.toml"
TARGET = ROOT / "target/bndroid-tools"


@cache
def host_target():
    version = subprocess.check_output(["rustc", "-vV"], cwd=ROOT, text=True, timeout=30)
    return next(line.removeprefix("host: ") for line in version.splitlines() if line.startswith("host: "))


@cache
def tool(name):
    """Cargo checks source and lockfile freshness once per host process."""
    host = host_target()
    subprocess.run(["cargo", "build", "--release", "--quiet", "--locked", "--manifest-path", MANIFEST,
                    "--target", host, "--bin", name], cwd=ROOT, timeout=240, check=True,
                   env=dict(os.environ, CARGO_TARGET_DIR=str(TARGET)))
    return TARGET / host / "release" / name


def boot_bytes(operation, *, data=b"", **options):
    """The host compiler accepts no filesystem paths, only values and paired table bytes."""
    header = json.dumps(dict(operation=operation, **options), separators=(",", ":")).encode("ascii")
    result = subprocess.run([tool("boot-host")], input=header+b"\n"+data, capture_output=True, timeout=30)
    if result.returncode:
        raise ValueError(result.stderr.decode("utf-8", errors="replace").strip() or "Invalid boot input")
    return result.stdout


def boot(operation, *, data=b"", **options):
    return json.loads(boot_bytes(operation, data=data, **options))
