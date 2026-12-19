"""Bring independently stable native64/core roles into one fresh, inhibited job."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct

# Installed, not redistributed. The paired stock poses, fallback entry/exit
# KFs and glove offsets are deliberately NOT joined here: later integration
# must produce the exact reviewed owner, clock and startup, not mix banks.
CORE = (
    "F4PAPORT.esp",
    "inner-worn-skin.json",
    "meshes/T45StockProbe/T45StockFrame.nif",
    "meshes/characters/_male/idleanims/t45stock/T45StockStand.kf",
    "meshes/t45worn/f4paport-transition.nif",
    "meshes/t45worn/f4paport-worn-native.nif",
    "meshes/t45worn/t45pilotskeleton.nif",
    "textures/T45StockProbe/frame_d.dds",
    "textures/T45StockProbe/frame_n.dds",
)
TRUSTED_BUNDLE = {
    "armor_donors.py": "710f32663795a6c7f1b5361b7a17c44448f1015e0a2bbfcfed4166750d7bca8b",
    "armor_inner_skin.py": "13567ef08e97e7b8aab161a8c3a6c79277fdec0a1477b9c2e55f67b369ae5790",
    "armor_materials.py": "4adbbf62b1a1291d6f336c0d404b43e6ebc7ba4de57d575b2707f0fd55a7f84e",
    "armor_outer_skin.py": "57f9a1e71d829cce7c8e0fa4a91a3ea68a11fbaac074d4df4ade74f089a129f7",
    "armor_seated_geometry.py": "455b47083829bf631ee618cab2b67bb72d5b29fd96097fb3e72cb58cb40a6495",
    "export_frame_donor.py": "1fcc5f340a0112ea037f96826f8f1576b718b17fd99cb33d0ef99573cda16cca",
    "glove_webbing.py": "bd399c95f56ab6c2b1f5a193e02c8e387de0cb6a2b86025b461d69c9cc95e3db",
    "kf_linear_blocks.py": "95c18d86f4e872df8024b39a1541d51e0f77bd3f2921a5a960c241240584916d",
    "native_wear_tracks.py": "b184ff600d5bac2e06c71b638e4d057b69b501f4f82ecd9408b7868fd87140ca",
    "native_wearer_rig.py": "c0b74e04de511ed0d16a5a912d832052cc997827f1842a83c6e7f7f42a990865",
    "native_wearer_tracks.py": "094d803f0a42b1565cd3570f58372b853d65dc50175e80c388be19bf854e5fa6",
    "paired_v35.py": "91682ba1f01a1cc7f618ac3372561ac2a866175574940100fd1f1b954b10c860",
    "paired_v42.py": "5179c28d72f8b977d270a257d1513b7042875c3b960d2a8aaa0fd5719cea769d",
    "prepare_inputs.py": "b30ace0075869382fa3ee80afc48ae7c32e64749c67a4680ee2dafe1eda2f170",
    "prepare_runtime.py": "287b7e51e23e6376e495a7412ece5b8d3008f05478904ad3ca09cd1490b7f76e",
    "stage_next_worn.py": "e7835bb77ce733dce0991a23415daf7377ece5adf3208a1a76096e0bb6694ccd",
    "stock_pose_audit.py": "42931b7119667c223db67b9b1614dfe6c74b6cd8b31c63e7250f9f0083756752",
    "transition_arms.py": "9836fce52be32a7dd0665a0ce8697de1e8f8f216decbd71d3a9635796bb798b1",
    "transition_donors.py": "5068a06e77b20b37bf0c40dadd6f88b0474eaf1bf30170185c328f255858f497",
    "transition_glove_fixture.py": "fa9cfbe058f44ecf0388520fb56ad39bbc565845f1ad0cffe964e4faf2fcbbc4",
    "transition_kf_fixture.py": "13e7e0ce69616c453666d7aba33784b904cd3036321ffb0849c8d5ef55477d2a",
    "transition_motion.py": "96d2ce05a0730c2f7e8976b63e6116d967d82fc7246c90db7374364aee535227",
    "transition_rig.py": "10ffd54c572a48a6934de0be39c6eec83422498b512177abc1c77d05bc1c9bf7",
    "verify_donors.py": "551f9639fc55e74dacdf2d8a91e8a3d3bd2802d9f8a3b229b810f66cf90fd862",
    "worn_air_pass.py": "f4f3d2b03702ffb72e561ac4002be5e7a39d6733b4b000b6a9a17f2d1f0fb594",
    "worn_boot_fit.py": "3c93687325cb92dda6142c5f7720a6830950245246015939a1fda2374ca8275c",
    "worn_chain_v70.py": "27b20eea1019affb9e59f5faa57a9a537703f89990f54c96d40f10da08cc351e",
    "worn_chain_v87.py": "659ef2923432335201291fd7a1d6da4b5d8bfce6f5724a17bf77a294970f4515",
    "worn_fit_v87.py": "9f6bd76654eee8441b552eff0d6ca9e4e7ccc115bef73e61298c9415dd912070",
    "worn_source.py": "d3118e4f069c5cb62b122bd1f04de66edf88186118394b545b5718d2fc51cfe2"
}
CELL, WORLD = 0x000DAC3B, 0x000DA726
FRAME, FURN, USE, ENTER, STAND, EXIT, SCRIPT = range(0x01000800, 0x01000807)
FRAME_POSITION = (-14336.0, 71776.0, 4320.0, 0.0, 0.0, 0.0)
EXPECTED_RECORDS = {(b"TES4", 0), (b"CELL", CELL), (b"REFR", FRAME), (b"FURN", FURN),
                    (b"IDLE", USE), (b"IDLE", ENTER), (b"IDLE", STAND),
                    (b"IDLE", EXIT), (b"SCPT", SCRIPT)}


def inspect_plugin(path):
    """Independent bounded dry parse of our one-frame FNV extension."""
    if not 500 <= path.stat().st_size <= 32768:
        raise ValueError("F4PAPORT.esp is not our expected bounded FNV plugin")
    buf = path.read_bytes()
    rows = {}

    def walk(begin, end, parents=()):
        if len(parents) > 8:
            raise ValueError("F4PAPORT.esp has invalid nested groups")
        while begin < end:
            if begin + 24 > end:
                raise ValueError("Truncated F4PAPORT plugin record")
            tag, size, a, b = struct.unpack_from("<4sIII", buf, begin)
            start = begin + 24
            stop = begin + size if tag == b"GRUP" else start + size
            if not start <= stop <= end:
                raise ValueError("F4PAPORT plugin length out of bounds")
            if tag == b"GRUP":
                walk(start, stop, (*parents, (a, b)))
            else:
                key = (tag, b)
                if key not in EXPECTED_RECORDS or key in rows:
                    raise ValueError(f"Unexpected or duplicate F4PAPORT form: {key}")
                rows[key] = (buf[start:stop], parents)
            begin = stop

    def fields(tag, fid):
        buf, _ = rows[tag, fid]
        found = {}
        i = 0
        while i < len(buf):
            if i + 6 > len(buf):
                raise ValueError("Truncated F4PAPORT field")
            name, n = struct.unpack_from("<4sH", buf, i)
            i += 6
            if i + n > len(buf) or name == b"XXXX":
                raise ValueError("Unexpected F4PAPORT field length")
            found.setdefault(name, []).append(buf[i:i+n])
            i += n
        return found

    walk(0, len(buf))
    if set(rows) != EXPECTED_RECORDS or not buf.startswith(b"TES4"):
        raise ValueError("F4PAPORT plugin is missing its original forms")
    master = fields(b"TES4", 0)
    if master.get(b"MAST") != [b"FalloutNV.esm\0"] or master.get(b"CNAM") != [b"NVForever F4PAPORT\0"]:
        raise ValueError("Unexpected F4PAPORT master or project identity")
    refpath = rows[b"REFR", FRAME][1]
    if ((WORLD, 1) not in refpath or refpath[-2:] != ((CELL, 6), (CELL, 9))):
        raise ValueError("F4PAPORT placement left the original exterior cell")
    ref = fields(b"REFR", FRAME)
    furn = fields(b"FURN", FURN)
    if (ref.get(b"NAME") != [struct.pack("<I", FURN)]
            or ref.get(b"DATA") != [struct.pack("<6f", *FRAME_POSITION)]
            or furn.get(b"SCRI") != [struct.pack("<I", SCRIPT)]
            or not any(fields(b"SCPT", SCRIPT).get(b"SCDA", []))):
        raise ValueError("F4PAPORT base form, position or controller changed")
    return {"masters": ["FalloutNV.esm"], "world": "%08X" % WORLD, "cell": "%08X" % CELL,
            "frame": "%08X" % FRAME, "furniture": "%08X" % FURN, "controller": "%08X" % SCRIPT,
            "position": list(FRAME_POSITION[:3]), "form_ids": sorted("%08X" % i for _, i in EXPECTED_RECORDS)}


def native_code(importer, ordinary, hash_file):
    actual = {name: hashlib.sha256(ordinary(importer / name, False).read_bytes().replace(b"\r\n", b"\n")).hexdigest() for name in TRUSTED_BUNDLE}
    if actual != TRUSTED_BUNDLE:
        raise ValueError("Native64 support bundle is missing or changed; no other importer will be used")
    return actual


def emit(out, cancel, importer, fnv, fo4, tool, blender, addon,
         ordinary, hash_file, write_once, stop, run, python, *, publish=True):
    job = ordinary(out.parent, True)
    if (out.name != "qa-source-cohort"
            or not re.fullmatch(r"qa-source-f4paport-[A-Za-z0-9-]+\.pending", job.name)
            or cancel != job / "cancel"):
        raise ValueError("Native64 generation requires a fresh launcher-owned scratch job")
    seed = job / "runtime-source-seed"
    pending = job / ".runtime-source-seed.pending"
    if any(os.path.lexists(p) for p in (seed, pending)):
        raise ValueError("The source role seed already exists; no existing payload can be reused")
    src = native_code(importer, ordinary, hash_file)
    masters = {name: hash_file(ordinary(data / name, False)) for data, name in
               ((fnv, "FalloutNV.esm"), (fo4, "Fallout4.esm"))}
    stop(cancel)
    home, native = out / "native64-work", out / "native64-witness"
    home.mkdir()
    native.mkdir()
    with (out / "native64.log").open("xb") as log:
        run([python, "-B", importer / "prepare_runtime.py", "--offline-owned-native64", "--frame-only",
             "--offline-next", native, "--home", home, "--cancel", cancel, "--fnv", fnv, "--fo4", fo4,
             "--fnvtool", tool, "--blender", blender, "--addon", addon], cancel, out, log)
    leaf = ordinary(native / "candidate", True)
    verified = json.loads(ordinary(leaf / "F4PAPORT-offline.json", False).read_text(encoding="utf8"))
    inhibit = json.loads(ordinary(leaf / "F4PAPORT-incomplete.json", False).read_text(encoding="utf8"))
    if (verified.get("asset_level") != "offline-owned-native64-unapproved"
            or inhibit.get("schema") != "f4paport.source-owned-native64-witness/1"
            or inhibit.get("installable") is not False or inhibit.get("mount_allowed") is not False):
        raise ValueError("Native64 exporter did not meet its private-output contract")
    files = verified.get("files")
    if not isinstance(files, dict) or not set(CORE).issubset(files):
        raise ValueError("Native64 exporter did not emit all known stable core roles")
    compact = json.dumps(files, sort_keys=True, separators=(",", ":")).encode("ascii")
    if hashlib.sha256(compact).hexdigest() != verified.get("build_id"):
        raise ValueError("Native64 role inventory identity changed")
    plugin = inspect_plugin(ordinary(leaf / "F4PAPORT.esp.nvqa", False))
    pending.mkdir()
    for role in CORE:
        stop(cancel)
        part = ordinary(leaf / (role + ".nvqa"), False)
        digest = files[role]
        if hash_file(part) != digest:
            raise ValueError(f"Native64 role changed before copy: {role}")
        dest = pending / (role + ".nvqa")
        dest.parent.mkdir(parents=True, exist_ok=True)
        with part.open("rb") as f, dest.open("xb") as g:
            shutil.copyfileobj(f, g)
        if digest != hash_file(dest) or digest != hash_file(part):
            raise ValueError(f"Native64 role changed during copy: {role}")
    if (native_code(importer, ordinary, hash_file) != src or any(
            hash_file(ordinary(data / name, False)) != masters[name] for data, name in
            ((fnv, "FalloutNV.esm"), (fo4, "Fallout4.esm")))):
        raise ValueError("Original masters or native64 importer code changed during generation")
    write_once(out / "SOURCE-CORE-ROLE-PROOF.QA.json",
               {"schema": "f4paport.local-source-core/1", "installable": False, "mount_allowed": False,
                "master_sha256": masters, "source_script_sha256": src, "source_esp_dry_parse": plugin,
                "seed_roles_sha256": {role: files[role] for role in CORE},
                "excluded_stock_roles": ["paired-poses.json", "NVFT45Enter01.kf", "NVFT45Exit01.kf",
                                         "exit-glove-offsets.json"]})
    stop(cancel)
    if publish:pending.rename(seed)
    stop(cancel)
    print(f"SOURCE_PREFLIGHT_CORE_FINISHED {len(CORE)} inert roles", flush=True)
    return pending
