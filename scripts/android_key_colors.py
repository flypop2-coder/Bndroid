"""Exact RGB values for reading both generations of captured keyboards."""
from typing import NamedTuple


class Keys(NamedTuple):
    key: bytes
    background: bytes
    action: bytes
    strip: bytes
    selected: bytes
    candidate: bytes
    selected_ink: bytes


def _palette(*colors):
    return Keys(*map(bytes.fromhex, colors))


GLASS = _palette("fcfcff", "d4d7de", "007aff", "e8eaf0", "007aff", "fcfcff", "ffffff")
MINT = _palette("fcfefd", "e0e9e4", "185c50", "123e39", "a3f0ce", "22554e", "123e39")
PALETTES = (GLASS, MINT)
