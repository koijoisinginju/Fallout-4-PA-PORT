"""Narrow local preflight/texture conversion for the v173 T-45 importer.

This is not a complete T-45 package. It never reads the old test home.
Pillow converts the frame's two stock texture maps to the loose DDS format.
The existing fnvtool extracts the unmodified New Vegas skeleton from its BSA.
"""
from argparse import ArgumentParser
from collections import defaultdict
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
import struct
import subprocess
import zlib



PA = "meshes/actors/powerarmor"
FURN = "meshes/furniture/powerarmor"
HUMAN = "meshes/actors/character"
TEX = "textures/actors/powerarmor"
SFX = "sound/fx/npc/human/powerarmor"
CAP = 32 * 1024 * 1024

# Raw donor clips. No curves or sampled transforms are stored here.
GAIT = {
    "armor_idle": "idle", "armor_walk": "walkforward", "armor_run": "runforward",
    "armor_sprint": "sprintforward", "armor_start": "stand_to_walk", "armor_stop": "walk_to_stand",
    "crouch_idle": "sneak/sneakidle", "crouch_walk": "sneak/sneakwalkforward",
    "crouch_in": "sneak/idletosneaktrans", "crouch_out": "sneak/sneaktoidletrans",
    "jump_up": "jumpinplace", "fall_loop": "jumpinplacefall", "land": "jumpinplaceland",
    "hard_land": "jumpimpactland",
}
DIRECTIONS = ("backward", "left", "right", "forwardleft", "forwardright", "backwardleft", "backwardright")
# Paths relative to the PowerArmor animation directory, not to MT.
DIRECTIONAL = {
    # Keep the 14-clip calibration bank independent. These belong only to
    # the expanded paired playhead generated from installed native inputs.
    "crouch_run": "mt/sneak/sneakrunforward",
    **{f"crouch_run_{d}": f"mt/sneak/sneakrun{d}" for d in DIRECTIONS},
    **{key + "_" + speed: "mt/jump" + speed + suffix
       for speed in ("walk", "run")
       for key, suffix in (("jump", ""), ("fall", "fall"), ("land", "land"))},
    **{f"armor_walk_{d}": f"h2h/walk{d}relaxed" for d in DIRECTIONS},
    **{f"crouch_walk_{d}": f"mt/sneak/sneakwalk{d}" for d in DIRECTIONS},
    **{f"armor_turn_{side}{angle}": f"mt/turninplace{side}{angle}"
       for side in ("left", "right") for angle in (45, 90, 180)},
    **{f"crouch_turn_{side}{angle}": f"mt/sneak/sneakturninplace{side}{angle}"
       for side in ("left", "right") for angle in (90, 180)},
}
UNARMED = {
    "fists_draw": "equip", "fists_holster": "unequip", "fists_idle": "idle", "fists_block": "block",
    "fists_sprint": "sprintforward",
    **{f"fists_{gait}_{d}": f"{gait}{d}" for gait in ("walk", "run") for d in ("forward", *DIRECTIONS)},
    **{f"fists_attack_{d}_{v}": f"attack{d}{v}"
       for d in ("standing", "forward", "backward", "left", "right") for v in ("a", "b")},
    **{f"fists_attack_power_{d}": f"attack{d}power" + ("" if d in ("standing", "forward") else "fromrunning")
       for d in ("standing", "forward", "backward", "left", "right")},
    "fists_attack_sprint": "attacksprinting",
}
def worn_entries(include_directional=False, include_unarmed=False):
    paths = {key: f"{PA}/animations/mt/{file}.hkx" for key, file in GAIT.items()}
    if include_directional:
        paths.update({key: f"{PA}/animations/{file}.hkx" for key, file in DIRECTIONAL.items()})
    if include_unarmed:
        paths.update({key: f"{PA}/animations/h2h/{file}.hkx" for key, file in UNARMED.items()})
    return paths

FILES = {
    "Fallout4 - Meshes.ba2": (f"{FURN}/characterassets/powerarmorfurniture.nif",
                             f"{PA}/characterassets/frame.nif"),
    "Fallout4 - Materials.ba2": ("materials/actors/powerarmor/paframe01.bgsm",),
    "Fallout4 - Animations.ba2": (
        *(f"{base}/characterassets/skeleton.hkx" for base in (FURN, HUMAN, PA)),
        *(f"{FURN}/animations/{clip}.hkx" for clip in ("enterfromstand", "exittostand")),
        *(f"{HUMAN}/animations/furniture/powerarmor/neutral/{clip}.hkx"
          for clip in ("enterfromstand", "exittostand")),
        *(f"{PA}/animations/mt/{clip}.hkx" for clip in GAIT.values()),
    ),
    "Fallout4 - Sounds.ba2": tuple(f"{SFX}/npc_human_powerarmor_{k}_01.xwm" for k in ("enter", "exit")),
    "Fallout4 - Startup.ba2": (f"{TEX}/paframe01_d.dds", f"{TEX}/paframe01_n.dds"),
}

def exact(f, n):
    data = f.read(n)
    if len(data) != n:
        raise ValueError("truncated archive")
    return data

def read_gnrl(path, entries):
    """Read only named GNRL records on FO4's 24-byte header variants."""
    wanted = set(entries)
    with path.open("rb") as f:
        size = path.stat().st_size
        magic, version, kind, count, names = struct.unpack("<4sI4sIQ", exact(f, 24))
        if magic != b"BTDX" or kind != b"GNRL" or version not in (1, 7, 8):
            raise ValueError(f"{path.name}: unsupported archive kind or version")
        records_end = 24 + 36 * count
        if count > 1_000_000 or not records_end <= names < size:
            raise ValueError(f"{path.name}: invalid name table")
        hits = {}
        f.seek(names)
        for i in range(count):
            n, = struct.unpack("<H", exact(f, 2))
            key = exact(f, n).decode("utf8", "replace").replace("\\", "/").lower()
            if key in wanted:
                if key in hits:
                    raise ValueError(f"{path.name}: duplicate {key}")
                hits[key] = i
        missing = sorted(wanted - hits.keys())
        if missing:
            raise ValueError(f"{path.name}: missing {', '.join(missing)}")
        for key, i in hits.items():
            f.seek(24 + 36 * i + 16)
            off, packed, length, sentinel = struct.unpack("<QIII", exact(f, 20))
            stored = packed or length
            if not (0 < length <= CAP and 0 < stored <= CAP
                    and records_end <= off <= names - stored and sentinel == 0xBAADF00D):
                raise ValueError(f"{path.name}: invalid extent for {key}")
            f.seek(off)
            data = exact(f, stored)
            if packed:
                d = zlib.decompressobj()
                data = d.decompress(data, length + 1)
                if not d.eof or d.unconsumed_tail or len(data) != length:
                    raise ValueError(f"{path.name}: invalid compressed payload for {key}")
            yield key, data

def fingerprint(blob):
    return {"bytes": len(blob), "sha256": sha256(blob).hexdigest()}

def prepare(fo4, fnv, fnvtool, out):
    from PIL import Image
    for folder, master in ((fo4, "Fallout4.esm"), (fnv, "FalloutNV.esm")):
        with (folder / master).open("rb") as f:
            if exact(f, 4) != b"TES4":
                raise ValueError(f"{master}: invalid TES4 header")
    inputs, textures = {}, {}
    for archive, names in FILES.items():
        for name, blob in read_gnrl(fo4 / archive, names):
            inputs[name] = {"archive": archive, **fingerprint(blob)}
            if archive == "Fallout4 - Startup.ba2":
                with Image.open(BytesIO(blob)) as image:
                    if image.format != "DDS" or image.size != ((2048, 2048) if name.endswith("_d.dds") else (1024, 1024)):
                        raise ValueError(f"{name}: unexpected texture format or size")
                    target = name.replace("paframe01", "frame").rsplit("/", 1)[-1]
                    dds = BytesIO()
                    image.convert("RGB").save(dds, format="DDS")
                    textures[target] = dds.getvalue()
    # This is a neutral donor, not the scaled worn-only adaptation.
    bsa = fnv / "Fallout - Meshes.bsa"
    (out / "inputs").mkdir()
    outputs = {}
    for name, source in {
        "skeleton.nif": "meshes/characters/_male/skeleton.nif",
        "template.nif": "meshes/furniture/stool01.nif",
    }.items():
        target = out / "inputs" / name
        subprocess.run([str(fnvtool), "bsa", "extract", str(bsa), source, str(target)], check=True)
        digest = fingerprint(target.read_bytes())
        inputs[source] = {"archive": bsa.name, **digest}
        outputs[f"inputs/{name}"] = digest
    assets = out / "textures" / "T45StockProbe"
    assets.mkdir(parents=True)
    for name, blob in textures.items():
        (assets / name).write_bytes(blob)
        outputs[f"textures/T45StockProbe/{name}"] = fingerprint(blob)
    report = {
        "complete_package": False, "inputs": inputs, "fo4_gait_entries": GAIT,
        "outputs": outputs,
    }
    (out / "inputs-report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf8")

def main():
    p = ArgumentParser(description=__doc__)
    for name in ("fo4_data", "fnv_data", "fnvtool", "empty_output"):
        p.add_argument(name, type=Path)
    a = p.parse_args()
    fo4, fnv, tool, out = (p.resolve(strict=True) for p in (a.fo4_data,a.fnv_data,a.fnvtool,a.empty_output))
    if not out.is_dir() or any(out.iterdir()) or any(out.is_relative_to(data.parent) for data in (fo4,fnv)):
        p.error("output must be an empty directory outside both game installations")
    prepare(fo4, fnv, tool, out)

if __name__ == "__main__":
    main()
