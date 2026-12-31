# SPDX-License-Identifier: GPL-3.0-only
"""Check the Windows GUI subsystem and the icon images the shell will load."""

import ctypes
import struct
import sys
from pathlib import Path


def check(executable: Path, icon: Path) -> None:
    with executable.open("rb") as binary:
        binary.seek(0x3C)
        pe_offset, = struct.unpack("<I", binary.read(4))
        # The subsystem is 68 bytes into the PE optional header.
        binary.seek(pe_offset + 24 + 68)
        if binary.read(2) != b"\x02\x00":
            raise SystemExit(f"{executable} is not a Windows GUI application")

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    for fn in (kernel.LoadLibraryExW, kernel.FindResourceW, kernel.LoadResource, kernel.LockResource):
        fn.restype = ctypes.c_void_p
    module = ctypes.c_void_p(kernel.LoadLibraryExW(str(executable.resolve()), None, 2))  # LOAD_LIBRARY_AS_DATAFILE
    if not module:
        raise ctypes.WinError(ctypes.get_last_error())

    def resource(kind: int, number: int) -> bytes:
        entry = ctypes.c_void_p(kernel.FindResourceW(module, number, kind))
        data = ctypes.c_void_p(kernel.LoadResource(module, entry))
        pointer = kernel.LockResource(data)
        if not pointer:
            raise ctypes.WinError(ctypes.get_last_error())
        return ctypes.string_at(pointer, kernel.SizeofResource(module, entry))

    try:
        expected = icon.read_bytes()
        group = resource(14, 1)  # RT_GROUP_ICON
        if group[:6] != expected[:6]:
            raise SystemExit(f"Unexpected icon group in {executable}")
        count, = struct.unpack_from("<H", expected, 4)
        for i in range(count):
            size, offset = struct.unpack_from("<II", expected, 6 + 16 * i + 8)
            image_id, = struct.unpack_from("<H", group, 6 + 14 * i + 12)
            if resource(3, image_id) != expected[offset:offset + size]:  # RT_ICON
                raise SystemExit(f"Image {i} in {executable} differs from {icon}")
    finally:
        kernel.FreeLibrary(module)
    print(f"{executable} is a GUI application with all {count} images from {icon}")


if __name__ == "__main__":
    check(Path(sys.argv[1]), Path(sys.argv[2]))
