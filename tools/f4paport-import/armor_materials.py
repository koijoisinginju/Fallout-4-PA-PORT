"""Stock exterior materials for F4PAPORT; no extracted-asset cache."""
from io import BytesIO
import struct
import zlib

from prepare_inputs import exact

PREFIX = "textures/actors/powerarmor/"
ARMOR_TEXTURES = {"body": "t45body01", "arm": "t45arm01",
                  "leg": "t45leg01", "helmet": "t45helmet01"}
PALETTE = PREFIX + "pa_palette_d.dds"

# Supported BC top-level sizes. Unrecognized texture layouts must not silently
# substitute a blank material.
BLOCK = {71: 8, 72: 8, 74: 16, 75: 16, 77: 16, 78: 16,
         80: 8, 81: 8, 83: 16, 84: 16, 98: 16, 99: 16}
MAX_CHUNK = 32 * 1024 * 1024


def _dds(width, height, fmt, payload):
    if fmt == 87:  # BGRA8, write ordinary DDS masks for Pillow.
        header = bytearray(128)
        struct.pack_into("<4s7I", header, 0, b"DDS ", 124, 0x100f, height,
                         width, width*4, 0, 1)
        struct.pack_into("<8I", header, 76, 32, 0x41, 0, 32,
                         0xff0000, 0xff00, 0xff, 0xff000000)
        struct.pack_into("<I", header, 108, 0x1000)
        return header + payload
    header = bytearray(148)
    struct.pack_into("<4s7I", header, 0, b"DDS ", 124, 0x81007, height,
                     width, len(payload), 0, 1)
    struct.pack_into("<2I4s", header, 76, 32, 4, b"DX10")
    struct.pack_into("<I", header, 108, 0x1000)
    struct.pack_into("<5I", header, 128, fmt, 3, 0, 1, 0)
    return header + payload


def read_dx10_top(path, entries):
    """Read only the named flat BC textures from a 24-byte Fallout 4 DX10 BA2."""
    with path.open("rb") as f:
        size = f.seek(0, 2)
        f.seek(0)
        magic, version, kind, count, names = struct.unpack("<4sI4sIQ", exact(f, 24))
        if (magic, kind) != (b"BTDX", b"DX10") or version not in (1, 7, 8):
            raise ValueError(f"{path.name}: unsupported texture archive")
        if count > 300000 or not 24 + count * 24 < names < size:
            raise ValueError(f"{path.name}: invalid DX10 index")
        wanted = set(entries)
        indices = {}
        f.seek(names)
        for i in range(count):
            length, = struct.unpack("<H", exact(f, 2))
            key = exact(f, length).decode("utf8", "replace").replace(chr(92), "/").casefold()
            if key in wanted:
                if i in indices or key in indices.values():
                    raise ValueError(f"{path.name}: duplicate {key}")
                indices[i] = key
        missing = wanted - set(indices.values())
        if missing:
            raise ValueError(f"{path.name}: missing {', '.join(sorted(missing))}")
        f.seek(24)
        records = {}
        for i in range(count):
            _, chunks, header_len, height, width, mips, fmt, flags, tile = struct.unpack(
                "<12xBBHHHBBBB", exact(f, 24))
            if not chunks or header_len != 24 or f.tell() + chunks * 24 > names:
                raise ValueError(f"{path.name}: invalid texture record")
            if i not in indices:
                f.seek(chunks * 24, 1)
                continue
            key = indices[i]
            if flags or tile not in (0, 8) or fmt not in (*BLOCK, 87) or not (
                    1 <= width <= 4096 and 1 <= height <= 4096 and 1 <= mips <= 13):
                raise ValueError(f"{key}: unsupported BC texture layout: {fmt}, {flags}, {tile}")
            first = None
            for _ in range(chunks):
                offset, packed, raw, start, stop, sentinel = struct.unpack("<QIIHHI", exact(f, 24))
                if start == 0:
                    if first is not None or stop >= mips or sentinel != 0xbaadf00d:
                        raise ValueError(f"{key}: invalid top mip range")
                    first = offset, packed, raw, stop
            if first is None:
                raise ValueError(f"{key}: top mip not found")
            records[key] = (width, height, fmt, first)
        records_end = f.tell()
        for key, (width, height, fmt, (off, packed, raw, last)) in records.items():
            stored = packed or raw
            if not 0 < stored <= MAX_CHUNK or not records_end <= off <= names - stored:
                raise ValueError(f"{key}: texture data lies outside archive")
            def mip_len(i):
                w, h = max(1, width >> i), max(1, height >> i)
                return w*h*4 if fmt == 87 else ((w+3)//4)*((h+3)//4)*BLOCK[fmt]
            if raw != sum(mip_len(i) for i in range(last+1)) or raw > MAX_CHUNK:
                raise ValueError(f"{key}: unexpected texture data length")
            f.seek(off)
            data = exact(f, stored)
            if packed:
                decoder = zlib.decompressobj()
                data = decoder.decompress(data, raw+1)
                if len(data) != raw or not decoder.eof or decoder.unused_data:
                    raise ValueError(f"{key}: invalid compressed texture chunk")
            yield key, _dds(width, height, fmt, data[:mip_len(0)])


def stock_exterior_textures(fo4_data, output):
    """Render the accepted stock palette rows and convert the matching normals."""
    from PIL import Image

    files = {f"{PREFIX}{stem}_{kind}.dds" for stem in ARMOR_TEXTURES.values()
             for kind in ("d", "n")}
    originals = dict(read_dx10_top(fo4_data / "Fallout4 - Textures2.ba2", files))
    palette_dds = dict(read_dx10_top(fo4_data / "Fallout4 - Textures1.ba2", [PALETTE]))[PALETTE]
    with Image.open(BytesIO(palette_dds)) as file:
        palette = file.convert("RGB")
    output.mkdir(parents=True, exist_ok=False)
    for role, stem in ARMOR_TEXTURES.items():
        with Image.open(BytesIO(originals[f"{PREFIX}{stem}_d.dds"])) as image:
            diffuse = image.convert("RGBA")
        scale = 0.0 if role == "body" else 1.0
        row = round(0.99*scale*(palette.height-1))
        table = [palette.getpixel((round(i*(palette.width-1)/255), row)) for i in range(256)]
        green = diffuse.getchannel("G")
        rgb = [green.point([color[channel] for color in table]) for channel in range(3)]
        Image.merge("RGBA", (*rgb, diffuse.getchannel("A"))).save(output / f"{role}_d.dds")
        with Image.open(BytesIO(originals[f"{PREFIX}{stem}_n.dds"])) as image:
            image.convert("RGB").save(output / f"{role}_n.dds")
