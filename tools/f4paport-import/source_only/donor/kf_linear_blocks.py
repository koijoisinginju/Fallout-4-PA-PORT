"""Read and write the little-endian linear KF channel blocks."""
import struct


def _header(raw, sizes):
    """Exact little-endian FO3/FO NV KF header, plus location of its size table."""
    p = raw.index(b"\n", 0, 128) + 1
    if struct.unpack_from("<IBIII", raw, p) != (0x14020007, 1, 11, len(sizes), 34):
        raise ValueError("Unexpected transition KF stream version")
    p += struct.calcsize("<IBIII")
    for _ in range(3):
        p += 1 + raw[p]
    count, = struct.unpack_from("<H", raw, p)
    p += 2
    for _ in range(count):
        length, = struct.unpack_from("<I", raw, p)
        p += 4 + length
    p += 2 * len(sizes)
    size_table = p
    if list(struct.unpack_from(f"<{len(sizes)}I", raw, p)) != sizes:
        raise ValueError("Transition KF block size table differs from decoded sizes")
    p += 4 * len(sizes)
    nstrings, _ = struct.unpack_from("<II", raw, p)
    p += 8
    for _ in range(nstrings):
        length, = struct.unpack_from("<I", raw, p)
        p += 4 + length
    groups, = struct.unpack_from("<I", raw, p)
    p += 4 + 4 * groups
    if p + sum(sizes) + 4 > len(raw):
        raise ValueError("Truncated transition KF")
    return size_table, p


def _read_linear(raw):
    p = 0
    channels = {}
    for label, width in (("rotation", 4), ("translation", 3), ("scale", 1)):
        length, = struct.unpack_from("<I", raw, p)
        p += 4
        if length:
            interp, = struct.unpack_from("<I", raw, p)
            if interp != 1:
                raise ValueError(f"Unexpected interpolation in {label}: {interp}")
            p += 4
        row = struct.Struct(f"<{width+1}f")
        channels[label] = [row.unpack_from(raw, p+i*row.size) for i in range(length)]
        p += length * row.size
    if p != len(raw):
        raise ValueError("Unexpected trailing data in transform block")
    return channels


def _write_linear(channels):
    raw = bytearray()
    for label, width in (("rotation", 4), ("translation", 3), ("scale", 1)):
        rows = channels[label]
        raw.extend(struct.pack("<I", len(rows)))
        if rows:
            raw.extend(struct.pack("<I", 1))
            for row in rows:
                raw.extend(struct.pack(f"<{width+1}f", *row))
    return raw
