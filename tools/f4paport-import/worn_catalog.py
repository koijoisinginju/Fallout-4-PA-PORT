"""Produce the stock-key worn catalog during Prepare, from the local FNV install.

The tracked recipe contains selections, not game timelines or WEAP values.
This module reads the official archives in the project's default VFS order,
checks the resolved winner against its per-member pin, and writes only to the
new Prepare package. It does not extract or redistribute any KF/NIF.
"""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
import math
import mmap
from pathlib import Path, PurePosixPath
import re
import struct
import zlib

BASE = "4bd77cb84e87e6590bf94deb78dd7b93629221d70d6023f53f20d76455d1fa31"
CATALOG_SHA256 = "c231cc3448e1dd249d752e4f057679d19d61190cbb9feea265b2c49a8aca98d9"
RECIPES = {"S": 940, "R": 5133, "G": 92}
DEFAULT_BSAS = (
    "Fallout - Textures.bsa",
    "Fallout - Textures2.bsa",
    "Fallout - Meshes.bsa",
    "Fallout - Voices1.bsa",
    "Fallout - Sound.bsa",
    "Fallout - Misc.bsa",
)
# Stock load order from fnv-vfs, pinned audited 1.4.0.525 masters.
STOCK_ESMS = (
    ("FalloutNV.esm", 245650747, "50991d36804b7d1e70df1afd7471b72f0e29d1b456ee2516a9717c002564e7c1"),
    ("DeadMoney.esm", 6274851, "31ede9c21ae6960ec868bf60879c602bf7a13879b2f47e7cfd1ac30b4d4de329"),
    ("HonestHearts.esm", 17308500, "4341d1a35eaac7d9e7097ebac8f31a13264ca6dcb33443408bd97e5ddd5d8368"),
    ("OldWorldBlues.esm", 16202800, "fd6cc6e582582ec035277150e106d12b6d78c7c60cbb506545e06d1fa7212295"),
    ("LonesomeRoad.esm", 25676818, "41bf457c1ed313834407840d2b60447f74264e33b372590454ead8ac663b0516"),
    ("GunRunnersArsenal.esm", 252445, "aee27930699494f0626d24a3a8ae947fe447e33edc0ed46762e54faab4c05a1e"),
    ("ClassicPack.esm", 6554, "04cf2db0705cdcc0e2d9af2c8f804afb0f346cc3f7cb9399a0d1eeec9142908c"),
    ("MercenaryPack.esm", 3084, "cdb9914f50446efc3a68a179e7ed69b3fa9323d828d6ecd1dc15579b76769d6c"),
    ("TribalPack.esm", 2349, "26f5cf4f82e7b58d3e379ea861da6999d1f5b879305e0a920158205aaaf4c0c4"),
    ("CaravanPack.esm", 3032, "aaee81238769ec01913d81843e70d9be21f84cd015a12c76e03b3793e24b98cf"),
)
# Set by source schema, not the individual game records. See WeaponDNAM.
RELOAD_NAMES = tuple("reload" + s for s in "abcdefghijklmnopqrswxyz")
ATTACK_NAMES = {
    26: "attackleft", 32: "attackright", 38: "attack3", 44: "attack4", 50: "attack5",
    56: "attack6", 62: "attack7", 68: "attack8", 74: "attackloop", 80: "attackspin",
    86: "attackspin2", 102: "placemine", 108: "placemine2", 114: "attackthrow",
    120: "attackthrow2", 126: "attackthrow3", 132: "attackthrow4",
    138: "attackthrow5", 144: "attack9", 150: "attackthrow6", 156: "attackthrow7",
    162: "attackthrow8", 255: "default",
}
DISPATCH = frozenset(("hit", "fire", "hold", "release", "attach", "detach", "eject", "loop", "start", "end"))
VIEWS = {"1P": "meshes/characters/_1stperson/", "3P": "meshes/characters/_male/"}
PIN = re.compile(r"[0-9a-f]{64}\Z")
FORM_MASK = re.compile(r"[0-9A-F]{8}:[0-7]\Z")
ROUTE = re.compile(r"(?:ALT-)?R[0-9]{5}\Z")
PROFILE = re.compile(r"P[0-9]{3}\Z")
NIL = 0xFFFFFFFF
MAX_MEMBER = 64 * 1024 * 1024


def require(ok, problem):
    if not ok:
        raise ValueError(problem)


def text(raw):
    return raw.rstrip(b"\x00").decode("cp1252", "replace")


def member_name(path):
    return path.strip().lower().replace("\\", "/").strip("/")


def exact(f, n):
    raw = f.read(n)
    require(len(raw) == n, "truncated archive")
    return raw


def decompress(raw):
    require(len(raw) >= 4, "truncated compressed data")
    limit, = struct.unpack_from("<I", raw)
    require(0 < limit <= MAX_MEMBER, "compressed member size outside limit")
    dec = zlib.decompressobj()
    result = dec.decompress(raw[4:], limit + 1)
    require(len(result) == limit and dec.eof and not dec.unconsumed_tail,
            "compressed member does not match declared size")
    return result


class StockVfs:
    """Only stock-mounted BSA members; matching loose files override all of them."""

    def __init__(self, data, wanted):
        self.data = data.resolve(strict=True)
        self.cache = {}
        self.archives = {}
        root = self.directory(self.data)
        names = [self.named(self.data, n) for n in DEFAULT_BSAS]
        # Update mounts after base, before the active DLC archive families.
        update = root.get("update.bsa")
        if update is not None:
            names.append(update)
        pool = sorted((p for name, p in root.items() if name.endswith(".bsa")),
                      key=lambda p: p.name.lower())
        for plugin, _, _ in STOCK_ESMS:
            stem = Path(plugin).stem.lower()
            names.extend(p for p in pool if
                         p.stem.lower() == stem or p.stem.lower().startswith(stem + " - "))
        require(len(set(names)) == len(names), "duplicate stock archive mount")
        for archive in names:
            self.index_archive(self.confined(archive), wanted)

    def directory(self, path):
        if path not in self.cache:
            folded = {}
            for child in path.iterdir():
                key = child.name.lower()
                require(key not in folded, "ambiguous native asset case: " + child.name)
                folded[key] = child
            self.cache[path] = folded
        return self.cache[path]

    def confined(self, path):
        require(path.resolve(strict=True).is_relative_to(self.data),
                "native input resolves outside Data: " + path.name)
        return path

    def named(self, folder, name):
        path = self.directory(folder).get(name.lower())
        require(path is not None, "native input missing: " + name)
        return self.confined(path)

    def loose(self, name):
        path = self.data
        for part in name.split("/"):
            match = self.directory(path).get(part)
            if match is None:
                return None
            path = self.confined(match)
        require(path.is_file(), "loose asset is not a file: " + name)
        return path

    def index_archive(self, archive, wanted):
        size = archive.stat().st_size
        with archive.open("rb") as f:
            magic, version, offset, flags, nf, nn, _, string_bytes, _ = struct.unpack(
                "<4s8I", exact(f, 36))
            require(magic == b"BSA\x00" and version in (103, 104) and flags & 3 == 3
                    and 36 <= offset < size and nf < 1000000 and nn < 1000000
                    and string_bytes <= MAX_MEMBER
                    and offset + 16 * nf <= size, "unsupported BSA index: " + archive.name)
            f.seek(offset)
            counts = [i[1] for i in struct.iter_unpack("<QII", exact(f, 16 * nf))]
            require(sum(counts) == nn, "BSA directory count: " + archive.name)
            entries = []
            for n in counts:
                folder = member_name(text(exact(f, exact(f, 1)[0])))
                entries.extend((folder, nbytes, at) for _, nbytes, at in
                               struct.iter_unpack("<QII", exact(f, 16 * n)))
            names = exact(f, string_bytes).split(b"\x00")
            require(len(names) > nn and not any(names[nn:]), "BSA name table: " + archive.name)
            local = set()
            for (folder, nbytes, at), raw in zip(entries, names):
                name = folder + "/" + member_name(text(raw))
                if name not in wanted:
                    continue
                length = nbytes & 0x3FFFFFFF
                require(name not in local and 0 < length <= MAX_MEMBER and at + length <= size,
                        "invalid or duplicate BSA member: " + name)
                local.add(name)
                self.archives[name] = (archive, at, length, bool(flags & 4) ^ bool(nbytes & 0x40000000),
                                       version == 104 and bool(flags & 256))

    def read(self, name, pin):
        path = self.loose(name)
        if path is not None:
            require(0 < path.stat().st_size <= MAX_MEMBER, "invalid loose asset size: " + name)
            raw = path.read_bytes()
        else:
            require(name in self.archives, "native asset missing: " + name)
            path, at, nbytes, zipped, embedded = self.archives[name]
            with path.open("rb") as f:
                f.seek(at)
                raw = exact(f, nbytes)
            if embedded:
                require(raw and 1 + raw[0] < len(raw), "invalid embedded name: " + name)
                raw = raw[1 + raw[0]:]
            if zipped:
                raw = decompress(raw)
        require(hashlib.sha256(raw).hexdigest() == pin,
                "native VFS winner differs from its pin: " + name)
        return raw


class Reader:
    def __init__(self, data):
        self.data = data
        self.cursor = 0

    def take(self, n):
        start = self.cursor
        self.cursor += n
        require(0 <= n and self.cursor <= len(self.data), "truncated binary block")
        return self.data[start:self.cursor]

    def unpack(self, fmt):
        fmt = "<" + fmt
        return struct.unpack(fmt, self.take(struct.calcsize(fmt)))

    def one(self, fmt="I"):
        return self.unpack(fmt)[0]

    def string(self, fmt="I"):
        return text(self.take(self.one(fmt)))


def legacy_kf_blocks(r, kinds):
    """Read old 20.0.0.4 blocks (no size table); match exact known layouts."""
    def keys(width):
        n = r.one()
        if n:
            mode = r.one()
            require(mode in (1, 2, 3), "unsupported legacy interpolation")
            r.take(n * (4 + width * (3 if mode == 2 else 1) + (12 if mode == 3 else 0)))

    blocks = []
    for kind in kinds:
        start = r.cursor
        if kind == "NiControllerSequence":
            r.string()
            r.take(4 + 33 * r.one())
            r.take(28)
            r.string()
            r.take(4)
        elif kind == "NiTransformInterpolator":
            r.take(36)
        elif kind == "NiBSplineCompTransformInterpolator":
            r.take(84)
        elif kind == "NiBSplineData":
            r.take(4 * r.one())
            r.take(2 * r.one())
        elif kind == "NiBSplineBasisData":
            r.take(4)
        elif kind == "NiStringPalette":
            r.take(r.one() + 4)
        elif kind == "NiTransformData":
            n = r.one()
            if n:
                mode = r.one()
                if mode == 4:
                    for _ in range(3):
                        keys(4)
                else:
                    require(mode in (1, 2, 3), "unsupported legacy rotation interpolation")
                    r.take(n * (32 if mode == 3 else 20))
            keys(12)
            keys(4)
        elif kind == "NiTextKeyExtraData":
            r.string()
            for _ in range(r.one()):
                r.take(4)
                r.string()
        else:
            raise ValueError("unsupported legacy KF block: " + kind)
        blocks.append(r.data[start:r.cursor])
    require(r.unpack("II") == (1, 0) and r.cursor == len(r.data), "invalid legacy KF footer")
    return blocks


def kf_fields(raw):
    """Return duration, priorities, last PRN parent and ordered native text keys."""
    r = Reader(raw)
    end = raw.find(b"\n", 0, 128)
    require(end != -1 and raw.startswith((b"Gamebryo File Format", b"NetImmerse File Format")),
            "unsupported KF banner")
    r.take(end + 1)
    version, endian, user, n, bs = r.unpack("IBIII")
    require(version in (0x14020007, 0x14000004) and endian == 1 and user in (10, 11, 12)
            and 0 < n <= 102400 and bs <= 100, "unsupported KF header")
    for _ in range(3):
        r.string("B")
    types = [r.string() for _ in range(r.one("H"))]
    ids = r.unpack(f"{n}H")
    require(all(i < len(types) for i in ids), "invalid KF block type index")
    kinds = [types[i] for i in ids]
    label = None
    if version == 0x14000004:
        r.take(4 * r.one())
        blocks = legacy_kf_blocks(r, kinds)
    else:
        sizes = r.unpack(f"{n}I")
        count, _ = r.unpack("II")
        require(count <= len(raw) // 4, "invalid KF string table")
        strings = [r.string() for _ in range(count)]
        r.take(4 * r.one())
        blocks = [r.take(sz) for sz in sizes]

        def label(index):
            require(index == NIL or index < len(strings), "invalid KF label")
            return "" if index == NIL else strings[index]

    seq = [i for i, kind in enumerate(kinds) if kind == "NiControllerSequence"]
    require(len(seq) == 1, "ambiguous native KF controller sequence")
    q = Reader(blocks[seq[0]])
    if label:
        label(q.one())
    else:
        q.string()
    track_count, _ = q.unpack("II")
    require(track_count <= len(q.data) // (29 if label else 33), "invalid KF track count")
    priorities = set()
    for _ in range(track_count):
        _, _, priority = q.unpack("IIB")
        priorities.add(priority)
        if not label:
            palette = q.one()
            require(palette < len(blocks) and kinds[palette] == "NiStringPalette",
                    "invalid legacy KF string palette")
        q.take(20)
    _, ref, _, frequency, start, stop, _ = q.unpack("fIIfffI")
    require(math.isfinite(frequency) and frequency > 0 and math.isfinite(start)
            and math.isfinite(stop) and stop > start, "invalid native KF timing")
    duration = stop - start
    parent = ""
    events = []
    if ref != NIL:
        require(ref < len(blocks) and kinds[ref] == "NiTextKeyExtraData", "invalid KF text keys")
        e = Reader(blocks[ref])
        if label:
            label(e.one())
        else:
            e.string()
        for _ in range(e.one()):
            native_time = e.one("f")
            raw_name = label(e.one()) if label else e.string()
            name = raw_name.strip()
            if any(separator in name for separator in "\t|\r\n"):
                continue
            low = name.lower()
            if low.startswith("prn:"):
                parent = name.split(":", 1)[1].strip()
            if low in DISPATCH or low.startswith("a:"):
                require(math.isfinite(native_time), "nonfinite dispatch key")
                # Historical D-actions catalog used .9g before subtracting the
                # native f32 start. Preserve textual/parsed f32 parity exactly.
                elapsed = float(format(native_time, ".9g")) - start
                if -.00001 <= elapsed <= duration + .00001:
                    events.append((max(0.0, min(elapsed, duration)), name))
        require(e.cursor == len(e.data), "invalid KF text-key block length")
    events.sort(key=lambda e: e[0])
    return str(duration), ";".join(map(str, sorted(priorities))), parent, "|".join(
        f"{when}:{name}" for when, name in events
    )


def records(blob, start, end, depth=0):
    """Only TES4/WEAP, using the 24-byte FNV record/group layout."""
    require(depth < 12, "unexpected nested WEAP groups")
    pos = start
    while pos < end:
        require(pos + 24 <= end, "truncated ESM record header")
        tag, length, flags, fid = struct.unpack_from("<4sIII", blob, pos)
        if tag == b"GRUP":
            require(length >= 24 and pos + length <= end, "invalid ESM group")
            if blob[pos + 8:pos + 12] == b"WEAP" or depth:
                yield from records(blob, pos + 24, pos + length, depth + 1)
        else:
            length += 24
            require(pos + length <= end, "truncated ESM record")
            if tag in (b"TES4", b"WEAP"):
                data = blob[pos + 24:pos + length]
                yield tag, fid, flags, decompress(data) if flags & 0x40000 else data
        pos += length


def subrecords(data):
    r = Reader(data)
    extended = 0
    while r.cursor < len(data):
        tag, size = r.unpack("4sH")
        if tag == b"XXXX":
            require(not extended and size == 4, "invalid extended ESM subrecord")
            extended = r.one()
        else:
            yield tag, r.take(extended or size)
            extended = 0
    require(not extended, "dangling ESM extended length")


def weapon_fields(data, installed_slots):
    """Read the WEAP DNAM enum/values used by the runtime catalog."""
    require(len(data) >= 64, "short WEAP DNAM")
    attack = ATTACK_NAMES.get(data[41])
    reload_id = data[15]
    require(attack is not None and reload_id < len(RELOAD_NAMES), "unrecognized WEAP animation enum")
    rate = struct.unpack_from("<f", data, 4)[0]
    speed = struct.unpack_from("<f", data, 60)[0]
    require(math.isfinite(rate) and rate > 0 and math.isfinite(speed) and speed > 0,
            "invalid WEAP animation rate")
    mod_reload = data[173] if len(data) > 173 else NIL
    capacity_slots = 0
    for slot, offset in enumerate((140, 144, 148)):
        if (installed_slots & (1 << slot) and len(data) >= offset + 4
                and struct.unpack_from("<I", data, offset)[0] == 2):
            capacity_slots |= 1 << slot
    # An actual installed capacity modification selects the stock alternate
    # reload. Magazine-state admission itself is retained as a recipe policy.
    alternate = RELOAD_NAMES[mod_reload] if mod_reload < len(RELOAD_NAMES) else ""
    return attack, RELOAD_NAMES[reload_id], str(rate), str(speed), alternate, capacity_slots, installed_slots


def installed_weapons(vfs, wanted):
    winners = {}
    indices = {n.lower(): i for i, (n, _, _) in enumerate(STOCK_ESMS)}
    for i, (name, size, pin) in enumerate(STOCK_ESMS):
        path = vfs.named(vfs.data, name)
        with path.open("rb") as f:
            require(path.stat().st_size == size and hashlib.file_digest(f, "sha256").hexdigest() == pin,
                    "native master differs from its pin: " + name)
            with mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as blob:
                all_records = records(blob, 0, len(blob))
                header = next(all_records)
                require(header[0] == b"TES4", "native master missing TES4 header: " + name)
                masters = [text(x).lower() for tag, x in subrecords(header[3]) if tag == b"MAST"]
                require(all(m in indices and indices[m] < i for m in masters),
                        "unexpected master dependency: " + name)
                remap = [indices[m] for m in masters] + [i]
                for tag, fid, flags, payload in all_records:
                    require(tag == b"WEAP" and fid >> 24 < len(remap), "invalid WEAP form owner")
                    form = f"{remap[fid >> 24]:02X}{fid & 0xffffff:06X}"
                    if form not in wanted:
                        continue
                    if flags & 0x20:
                        winners.pop(form, None)
                        continue
                    fields = list(subrecords(payload))
                    vals = [b for k, b in fields if k == b"DNAM"]
                    require(len(vals) == 1, "WEAP lacks a unique DNAM: " + form)
                    slots = 0
                    for slot, label in enumerate((b"WMI1", b"WMI2", b"WMI3")):
                        mods = [v for k, v in fields if k == label]
                        require(len(mods) <= 1 and all(len(v) == 4 for v in mods),
                                "invalid native weapon modification slot: " + form)
                        if mods and struct.unpack("<I", mods[0])[0]:
                            slots |= 1 << slot
                    winners[form] = (vals[0], slots)
    require(set(winners) == wanted, "one or more pinned stock WEAP forms are absent")
    return {form: weapon_fields(*b) for form, b in winners.items()}


def pin_asset(assets, path, digest, ext):
    p = PurePosixPath(path)
    require(path.startswith("meshes/") and path.endswith(ext) and p.as_posix() == path
            and ".." not in p.parts and "\\" not in path and path == path.lower()
            and not any(x in path for x in ("|", ":", "\x00")) and PIN.fullmatch(digest),
            "invalid recipe asset path or digest")
    require(assets.setdefault(path, digest) == digest, "conflicting recipe asset pins: " + path)


def read_recipe(recipe):
    rows = [line.split("\t") for line in recipe.read_text("utf-8").splitlines()]
    require(rows and rows[0] == ["WORN_RECIPE_V1", BASE], "invalid worn catalog recipe ABI")
    counts = Counter()
    tracked = set()
    assets = {}
    forms = set()
    route_kfs = set()
    for row in rows[1:]:
        tag = row[0]
        counts[tag] += 1
        if tag in ("S", "G"):
            require(len(row) == (11 if tag == "S" else 6) and FORM_MASK.fullmatch(row[1])
                    and row[2] in VIEWS, "invalid recipe selector")
            key = (tag, row[1], row[2])
            if tag == "S":
                require(PROFILE.fullmatch(row[3]) and row[6] == row[8] == row[9] == ""
                        and row[7] in ("0", "1") and row[10].isdecimal(),
                        "recipe S row must not carry native WEAP data")
                forms.add(row[1].split(":", 1)[0])
            else:
                require(row[3] in ("skin", "dual"), "invalid wearable projection policy")
            require(bool(row[4]) == bool(row[5]), "invalid recipe model pin")
            if row[4]:
                for path, digest in zip(row[4].split(";"), row[5].split(";"), strict=True):
                    pin_asset(assets, path, digest, ".nif")
        elif tag == "R":
            require(len(row) == 9 and PROFILE.fullmatch(row[1]) and ROUTE.fullmatch(row[2])
                    and row[3] in VIEWS and row[7].startswith(VIEWS[row[3]])
                    and row[4] in ("stand", "sneak", "all", "toddler"), "invalid recipe KF route")
            key = tuple(row[:7])
            pin_asset(assets, row[7], row[8], ".kf")
            route_kfs.add(row[7])
        else:
            raise ValueError("unknown worn catalog recipe row: " + tag)
        require(key not in tracked, "duplicate worn catalog recipe key")
        tracked.add(key)
    require(counts == RECIPES, "incomplete worn catalog recipe inventory")
    return rows[1:], assets, forms, route_kfs


def generate_catalog(fnv_data: Path, recipe: Path, destination: Path) -> dict:
    """Generate into an empty package output, preserving exact current catalog semantics."""
    fnv_data, recipe, destination = map(Path, (fnv_data, recipe, destination))
    require(not destination.exists() and destination.parent.is_dir(),
            "worn catalog requires a fresh output file in the staged package")
    rows, assets, forms, route_kfs = read_recipe(recipe)
    vfs = StockVfs(fnv_data, set(assets))
    weapon = installed_weapons(vfs, forms)
    clips = {}
    for name, digest in sorted(assets.items()):
        blob = vfs.read(name, digest)
        if name in route_kfs:
            clips[name] = kf_fields(blob)

    marker_count = 0
    for row in rows:
        if row[0] == "S":
            form, mask_text = row[1].split(":", 1)
            attack, reload, duration_rate, attack_rate, alternate, cap, slots = weapon[form]
            mask = int(mask_text)
            require(mask & ~slots == 0, "unavailable native weapon modification mask: " + row[1])
            if alternate and mask & cap:
                reload = alternate
            row[6:10] = attack, reload if row[7] == "1" else "", duration_rate, attack_rate
        elif row[0] == "R":
            native = clips[row[7]]
            marker_count += native[3].count("|") + bool(native[3])
            row.extend(native)

    body = ("WORN_V1\t" + BASE + "\n" + "".join("\t".join(r) + "\n" for r in rows)).encode("utf-8")
    sha256 = hashlib.sha256(body).hexdigest()
    require(sha256 == CATALOG_SHA256,
            "generated worn catalog differs from the supported runtime manifest")
    with destination.open("xb") as f:
        f.write(body)
    return {"sha256": sha256, "bytes": len(body), "rows": len(rows), "unique_kfs": len(clips),
            "unique_nifs": len(assets) - len(clips), "forms": len(forms),
            "dispatch_keys": marker_count}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fnv", type=Path, required=True, help="local Fallout New Vegas Data directory")
    parser.add_argument("--recipe", type=Path, default=Path(__file__).with_name("worn_catalog_recipe.tsv"))
    parser.add_argument("--out", type=Path, required=True, help="fresh local output in an existing directory")
    args = parser.parse_args()
    print(json.dumps(generate_catalog(args.fnv, args.recipe, args.out), sort_keys=True))


if __name__ == "__main__":
    main()

