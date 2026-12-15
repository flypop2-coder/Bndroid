#!/usr/bin/env python3
"""Compatibility entry for callers of the original SDK demo script."""
import os
from pathlib import Path
import sys

if __name__ == "__main__":
    host = Path(__file__).resolve().parents[1] / "tools/bndroid/host.sh"
    os.execvp("bash", ["bash", str(host), "sdk-demo", *sys.argv[1:]])
