#!/usr/bin/env python3
"""Check every ELF in a Linux prefix and the packaged Type 2 AppImage runtime."""

import argparse
from pathlib import Path
import struct


def verify(path, machine, image=False, required=False):
    with path.open("rb") as file:
        header = file.read(20)
    if not header.startswith(b"\x7fELF"):
        if image or required:
            raise ValueError(f"Missing ELF runtime: {path}")
        return
    if len(header) != 20 or header[4:7] != b"\x02\x01\x01" or struct.unpack_from("<H", header, 18)[0] != machine:
        raise ValueError(f"Wrong ELF architecture: {path}")
    if image and (header[8:11] != b"AI\x02" or not path.stat().st_mode & 0o100):
        raise ValueError(f"Expected an executable Type 2 AppImage: {path}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["x86_64", "aarch64"])
    parser.add_argument("prefix", type=Path)
    parser.add_argument("image", nargs="?", type=Path)
    args = parser.parse_args()
    machine = {"x86_64": 62, "aarch64": 183}[args.arch]
    for file in args.prefix.rglob("*"):
        if file.is_file() and not file.is_symlink():
            verify(file, machine)
    verify(args.prefix / "bin/elaris", machine, required=True)
    if args.image:
        verify(args.image, machine, image=True)
