#!/usr/bin/env python3
"""Carve the attached container (a cabinet) out of a WiX Burn bundle.

usage: burn_extract.py BUNDLE.exe UX.cab ATTACHED.cab
"""
import struct, sys

def main(src, ux_out, att_out):
    with open(src, "rb") as f:
        data = f.read(4096)
        pe = struct.unpack_from("<I", data, 0x3C)[0]
        assert data[pe:pe + 4] == b"PE\0\0", "not a PE file"
        nsect = struct.unpack_from("<H", data, pe + 6)[0]
        opt = struct.unpack_from("<H", data, pe + 20)[0]
        sect = pe + 24 + opt
        burn = None
        for i in range(nsect):
            name, _vsz, _va, rsz, roff = struct.unpack_from("<8sIIII", data, sect + 40 * i)
            if name.rstrip(b"\0") == b".wixburn":
                burn = (roff, rsz)
        assert burn, "no .wixburn section: not a Burn bundle"
        f.seek(burn[0])
        b = f.read(burn[1])
        magic, version = struct.unpack_from("<II", b, 0)
        assert magic == 0x00F14300, hex(magic)
        assert version == 2, version
        # magic, version, guid[16], stub size, checksum, signature offset,
        # signature size, container format, container count, sizes...
        stub, _ck, sig_off, sig_size, fmt, count = struct.unpack_from("<IIIIII", b, 24)
        assert fmt == 1, "containers are not cabinets"
        assert count == 2, count
        ux, att = struct.unpack_from("<II", b, 48)
        # The engine is signed after the UX container is attached, so its
        # signature sits between the two containers.
        att_off = sig_off + sig_size if sig_off else stub + ux
        for off, size, out in ((stub, ux, ux_out), (att_off, att, att_out)):
            f.seek(off)
            assert f.read(4) == b"MSCF", "container is not a cabinet"
            f.seek(off)
            with open(out, "wb") as o:
                left = size
                while left:
                    chunk = f.read(min(left, 1 << 20))
                    assert chunk, "bundle is truncated"
                    o.write(chunk)
                    left -= len(chunk)

if __name__ == "__main__":
    main(*sys.argv[1:])
