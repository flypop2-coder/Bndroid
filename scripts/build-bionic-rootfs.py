#!/usr/bin/env python3
"""Compatibility entry point for the Rust guest image builder."""
import os
import sys
from android_rust import tool

if __name__ == "__main__":
    binary = tool("rootfs")
    os.execv(binary, [str(binary), "bionic", *sys.argv[1:]])
