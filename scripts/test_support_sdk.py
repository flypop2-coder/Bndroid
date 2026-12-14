"""Test-only local SDK stand-ins for tiny unsigned ZIP fixtures.

No production switch, key or alternate verification path. Each test creates
a private tools directory. The full Rust staging pipeline launches these
programs in place of the external SDK command line tools.
"""
from contextlib import contextmanager
import json
from pathlib import Path
import sys
import tempfile
from unittest.mock import patch

import android_package_set

DEFAULT_SIGNER = "e"*64
DEFAULT_XML = "  E: manifest (line=2)\n      E: application (line=4)\n"
SCRIPT = r'''
import json, sys, zipfile
from pathlib import Path
root = Path(__file__).parent
data = json.loads((root / "input.json").read_text())
name = Path(__file__).name
with zipfile.ZipFile(sys.argv[-1]) as z:
    key = z.read("AndroidManifest.xml").decode()
with (root / "calls").open("a") as log:
    print(json.dumps([name, key, *sys.argv[1:]]), file=log)
if name == "apksigner":
    if data["replace"]:
        Path(data["replace"]).write_bytes(b"changed")
    print("Signer #1 certificate SHA-256 digest: " + data["signers"].get(key, data["default"]))
elif sys.argv[1:3] == ["dump", "badging"]:
    print(data["listing"])
else:
    print(data["xml"].get(key, data["fallback"]))
'''


@contextmanager
def fixture_sdk(listing, *, xml=None, signers=None, fallback=DEFAULT_XML, replace=None):
    original = android_package_set.stage
    with tempfile.TemporaryDirectory(prefix="bndroid-test-sdk-") as temp:
        folder = Path(temp)
        for name in ["apksigner", "aapt2"]:
            script = folder / name
            script.write_text("#!" + sys.executable + "\n" + SCRIPT)
            script.chmod(0o700)
        calls = folder / "calls"
        calls.touch()

        def stage(source, work, tools, locale, profile, remaining, expansions):
            (folder / "input.json").write_text(json.dumps(dict(listing=listing, xml=xml or {},
                signers=signers or {}, default=DEFAULT_SIGNER, fallback=fallback,
                replace=str(replace) if replace else None)))
            return original(source, work, folder, locale, profile, remaining, expansions)

        with patch("android_package_set.stage", stage):
            yield lambda: [json.loads(line) for line in calls.read_text().splitlines()]
