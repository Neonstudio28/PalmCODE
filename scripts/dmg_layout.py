#!/usr/bin/env python3
"""Lay out the installer window: write the .DS_Store of a mounted disk image.

    python3 -I scripts/dmg_layout.py <mount point> <volume name>

Finder opens the volume as a 407 x 564 icon view with no toolbar, the
background picture from .background/background.tiff, 144-point icons, Palm.app
on top and Applications below. The positions match the background drawn by
assets/macos/dmg/make_background.py.

The file is a Finder "Bud1" store: a buddy-allocated file holding one B-tree
(DSDB) whose single leaf node carries the records. The background picture is
referenced by a classic alias record, which Finder resolves by volume name and
path. Standard library only, so packaging needs nothing installed.
"""

import ctypes
import os
import plistlib
import struct
import sys

WINDOW = (407, 564)
ICON_SIZE = 144
POSITIONS = {"Palm.app": (203, 148), "Applications": (203, 428)}
BACKGROUND = ".background/background.tiff"
# Seconds from the HFS epoch (1904) to the Unix epoch.
HFS_EPOCH = 2082844800


def volume_info(mount: str) -> tuple[int, str]:
    """The volume's creation date (HFS seconds) and name, as Finder sees them."""

    class AttrList(ctypes.Structure):
        _fields_ = [
            ("bitmapcount", ctypes.c_ushort),
            ("reserved", ctypes.c_uint16),
            ("commonattr", ctypes.c_uint32),
            ("volattr", ctypes.c_uint32),
            ("dirattr", ctypes.c_uint32),
            ("fileattr", ctypes.c_uint32),
            ("forkattr", ctypes.c_uint32),
        ]

    ATTR_CMN_CRTIME, ATTR_VOL_INFO, ATTR_VOL_NAME = 0x200, 0x80000000, 0x2000
    libc = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)
    request = AttrList(5, 0, ATTR_CMN_CRTIME, ATTR_VOL_INFO | ATTR_VOL_NAME, 0, 0, 0)
    buf = ctypes.create_string_buffer(1024)
    if libc.getattrlist(mount.encode(), ctypes.byref(request), buf, len(buf), 0) != 0:
        raise OSError(ctypes.get_errno(), "getattrlist", mount)
    raw = buf.raw
    seconds = struct.unpack("<q", raw[4:12])[0]
    offset, length = struct.unpack("<iI", raw[20:28])
    name = raw[20 + offset : 20 + offset + length].rstrip(b"\0").decode()
    return seconds + HFS_EPOCH, name


def pascal(text: bytes, size: int) -> bytes:
    text = text[: size - 1]
    return bytes([len(text)]) + text + b"\0" * (size - 1 - len(text))


def alias(mount: str, volume: str, relative: str) -> bytes:
    """A version 2 alias record for a file on the image."""
    vol_date, _ = volume_info(mount)
    path = os.path.join(mount, relative)
    folder = os.path.dirname(relative)
    name = os.path.basename(relative)
    parent_id = os.stat(os.path.join(mount, folder)).st_ino
    st = os.stat(path)
    file_date = int(st.st_birthtime) + HFS_EPOCH

    body = b"".join(
        [
            pascal(volume.encode(), 28),
            struct.pack(">I2sHI", vol_date, b"H+", 5, parent_id),  # 5: ejectable disk
            pascal(name.encode(), 64),
            struct.pack(">II4s4shhIH", st.st_ino, file_date, b"\0" * 4, b"\0" * 4, -1, -1, 0xD02, 0),
            b"\0" * 10,
        ]
    )

    def tag(code: int, data: bytes) -> bytes:
        return struct.pack(">hH", code, len(data)) + data + (b"\0" if len(data) % 2 else b"")

    def utf16(text: str) -> bytes:
        return struct.pack(">H", len(text)) + text.encode("utf-16-be")

    # The CNIDs of the folders between the volume root and the file.
    cnids, here = [], os.path.join(mount, folder)
    while os.path.realpath(here) != os.path.realpath(mount):
        cnids.insert(0, os.stat(here).st_ino)
        here = os.path.dirname(here)
    tags = b"".join(
        [
            tag(0, os.path.basename(folder).encode()),
            tag(1, b"".join(struct.pack(">I", c) for c in cnids)),
            tag(14, utf16(name)),
            tag(15, utf16(volume)),
            tag(18, ("/" + relative).encode()),
            tag(19, ("/Volumes/" + volume).encode()),
            struct.pack(">hH", -1, 0),
        ]
    )
    size = 4 + 2 + 2 + 2 + len(body) + len(tags)
    return b"\0" * 4 + struct.pack(">HHH", size, 2, 0) + body + tags


def record(name: str, code: bytes, kind: bytes, data: bytes) -> bytes:
    head = struct.pack(">I", len(name)) + name.encode("utf-16-be") + code + kind
    if kind == b"blob":
        return head + struct.pack(">I", len(data)) + data
    return head + data


def records(mount: str, volume: str) -> list[bytes]:
    width, height = WINDOW
    window = {
        "ContainerShowSidebar": True,
        "ShowPathbar": False,
        "ShowSidebar": True,
        "ShowStatusBar": False,
        "ShowTabView": False,
        "ShowToolbar": False,
        "SidebarWidth": 0,
        # The frame includes the 22-point title bar.
        "WindowBounds": f"{{{{100, 100}}, {{{width}, {height + 22}}}}}",
    }
    view = {
        "arrangeBy": "none",
        "backgroundColorBlue": 1.0,
        "backgroundColorGreen": 1.0,
        "backgroundColorRed": 1.0,
        "backgroundImageAlias": alias(mount, volume, BACKGROUND),
        "backgroundType": 2,
        "gridOffsetX": 0.0,
        "gridOffsetY": 0.0,
        "gridSpacing": 100.0,
        "iconSize": float(ICON_SIZE),
        "labelOnBottom": True,
        "showIconPreview": True,
        "showItemInfo": False,
        "textSize": 12.0,
        "viewOptionsVersion": 1,
    }
    out = [
        (".", b"bwsp", b"blob", plistlib.dumps(window, fmt=plistlib.FMT_BINARY)),
        (".", b"icvp", b"blob", plistlib.dumps(view, fmt=plistlib.FMT_BINARY)),
        (".", b"vSrn", b"long", struct.pack(">I", 1)),
        (".", b"vstl", b"type", b"icnv"),
    ]
    for name, (x, y) in POSITIONS.items():
        out.append((name, b"Iloc", b"blob", struct.pack(">II", x, y) + bytes.fromhex("ffffff0000000000")))
    # Finder searches the node in its own order: names without case, then codes.
    out.sort(key=lambda r: (r[0].lower(), r[1].decode().lower()))
    return [record(*r) for r in out]


def ds_store(entries: list[bytes]) -> bytes:
    """A Bud1 store with one DSDB tree of a single leaf node."""
    INFO, DSDB, NODE = 0x2000, 0x40, 0x1000  # block offsets in allocator space
    node = struct.pack(">II", 0, len(entries)) + b"".join(entries)
    if len(node) > 0x1000:
        raise ValueError("records do not fit one node")
    addresses = [INFO | 11, DSDB | 5, NODE | 12]  # offset | log2(size)
    info = struct.pack(">II", len(addresses), 0)
    info += struct.pack(">%dI" % 256, *(addresses + [0] * (256 - len(addresses))))
    info += struct.pack(">I", 1) + bytes([4]) + b"DSDB" + struct.pack(">I", 1)
    free = {5: [0x20, 0x60], 7: [0x80], 8: [0x100], 9: [0x200], 10: [0x400], 11: [0x800, 0x2800], 12: [0x3000]}
    free.update({k: [1 << k] for k in range(14, 31)})
    for k in range(32):
        offsets = free.get(k, [])
        info += struct.pack(">I", len(offsets)) + b"".join(struct.pack(">I", o) for o in offsets)
    assert len(info) <= 0x800

    space = bytearray(0x2800)
    space[0:32] = b"Bud1" + struct.pack(">III", INFO, 0x800, INFO) + struct.pack(">I", NODE | 12) + b"\0" * 12
    space[DSDB : DSDB + 20] = struct.pack(">IIIII", 2, 0, len(entries), 1, 0x1000)
    space[NODE : NODE + len(node)] = node
    space[INFO : INFO + len(info)] = info
    return struct.pack(">I", 1) + bytes(space)


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    mount, volume = sys.argv[1], sys.argv[2]
    if not os.path.isfile(os.path.join(mount, BACKGROUND)):
        sys.exit(f"No {BACKGROUND} on {mount}")
    with open(os.path.join(mount, ".DS_Store"), "wb") as f:
        f.write(ds_store(records(mount, volume)))


if __name__ == "__main__":
    main()
