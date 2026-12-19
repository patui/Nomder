#!/usr/bin/env python3
"""Check the GUI subsystem and icon resources in a linked Windows Nomder executable."""
import argparse
from pathlib import Path
from struct import unpack_from


def pe_resources(exe):
    def u16(offset):
        return unpack_from("<H", exe, offset)[0]

    def u32(offset):
        return unpack_from("<I", exe, offset)[0]

    pe = u32(0x3C)
    assert exe[:2] == b"MZ" and exe[pe:pe + 4] == b"PE\0\0", "not a PE executable"
    header = pe + 24
    magic = u16(header)
    assert magic in (0x10B, 0x20B), "unsupported optional header"
    subsystem = u16(header + 68)
    assert subsystem == 2, f"expected Windows GUI subsystem (2); got {subsystem}"
    data = header + (112 if magic == 0x20B else 96)
    resource_rva = u32(data + 2 * 8)
    assert resource_rva, "executable has no resource directory"
    sections = header + u16(pe + 20)

    def file_offset(rva):
        for i in range(u16(pe + 6)):
            section = sections + i * 40
            start, size, raw = unpack_from("<III", exe, section + 12)
            if start <= rva < start + size:
                return raw + rva - start
        raise AssertionError(f"no file-backed section for RVA {rva:#x}")

    base = file_offset(resource_rva)

    def entries(relative):
        table = base + relative
        count = u16(table + 12) + u16(table + 14)
        return dict(unpack_from("<II", exe, table + 16 + index * 8) for index in range(count))

    def descend(entry):
        assert entry & 0x80000000, "resource directory expected"
        return entries(entry & 0x7FFFFFFF)

    def read_resource(kind, name):
        types = entries(0)
        assert kind in types, f"missing PE resource type {kind}"
        names = descend(types[kind])
        assert name in names, f"missing resource {kind}:{name}"
        langs = descend(names[name])
        assert len(langs) == 1, f"expected one language for resource {kind}:{name}"
        leaf = next(iter(langs.values()))
        assert not leaf & 0x80000000, "resource data entry expected"
        offset = file_offset(u32(base + leaf))
        size = u32(base + leaf + 4)
        return exe[offset:offset + size]

    return u16(pe + 4), read_resource


def verify(path, ico_path, arch=None):
    machine, read_resource = pe_resources(path.read_bytes())
    if arch:
        expected = {"arm64": 0xAA64, "x64": 0x8664}[arch]
        assert machine == expected, f"expected {arch}; got PE machine {machine:#06x}"
    ico = ico_path.read_bytes()
    count = unpack_from("<H", ico, 4)[0]
    group = read_resource(14, 1)  # RT_GROUP_ICON
    assert group[:6] == ico[:6] and len(group) == 6 + count * 14, "icon group differs from ICO"
    image_ids = set()
    for i in range(count):
        offset = 6 + i * 16
        group_offset = 6 + i * 14
        assert group[group_offset:group_offset + 12] == ico[offset:offset + 12]
        image_id = unpack_from("<H", group, group_offset + 12)[0]
        assert image_id not in image_ids, "duplicate icon image ID"
        image_ids.add(image_id)
        size, start = unpack_from("<II", ico, offset + 8)
        assert read_resource(3, image_id) == ico[start:start + size], f"icon image {i} differs"
    print(f"{path.name}: PE machine {machine:#06x}; GUI subsystem; all {count} embedded icon images match")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--ico", type=Path, default=Path(__file__).resolve().parents[1] / "assets/nomder.ico")
    parser.add_argument("--arch", choices=("arm64", "x64"))
    args = parser.parse_args()
    verify(args.exe, args.ico, args.arch)
