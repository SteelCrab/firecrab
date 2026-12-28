#!/usr/bin/env python3
"""Check the guest executables before embedding them."""

import argparse
import hashlib
from pathlib import Path
import struct


def executable(path, arch, machine):
    data = path.read_bytes()
    if (len(data) < 64 or data[:6] != b"\x7fELF\x02\x01"
            or struct.unpack_from("<H", data, 18)[0] != machine):
        raise ValueError(f"Expected a 64-bit {arch} executable in {path}")
    start, = struct.unpack_from("<Q", data, 32)
    size, count = struct.unpack_from("<HH", data, 54)
    if not count or size < 56 or start + size * count > len(data):
        raise ValueError(f"Invalid ELF program headers in {path}")
    for offset in range(start, start + size * count, size):
        kind, = struct.unpack_from("<I", data, offset)
        if kind == 3:
            raise ValueError(f"Unexpected dynamic loader in {path}")
        if kind == 2:
            pos, = struct.unpack_from("<Q", data, offset + 8)
            length, = struct.unpack_from("<Q", data, offset + 32)
            if any(tag == 1 for tag, _ in struct.iter_unpack("<QQ", data[pos:pos + length])):
                raise ValueError(f"Unexpected shared library in {path}")
    return f"{hashlib.sha256(data).hexdigest()}  {path.name}\n"


def check(folder, write=False):
    sums = []
    for program in ("fc-screen", "fc-window"):
        for arch, machine in [("aarch64", 183), ("x86_64", 62)]:
            sums.append(executable(folder / f"{program}-{arch}", arch, machine))
    manifest = folder / "SHA256SUMS"
    if write:
        manifest.write_bytes("".join(sums).encode())
    elif manifest.read_text().splitlines() != "".join(sums).splitlines():
        raise ValueError(f"Guest executable checksums do not match {manifest}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    check(args.folder, args.write)
