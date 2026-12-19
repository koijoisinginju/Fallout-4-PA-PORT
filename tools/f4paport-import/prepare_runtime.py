"""Generate assets from installed games, with an explicit local v2 QA path."""
import argparse
import json
import hashlib
import mmap
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from prepare_inputs import DIRECTIONAL, GAIT, UNARMED

HERE = Path(__file__).resolve().parent
MODULE = "F4PAPORT.esp"
PACKAGE = "F4PAPORT"
CELL, WORLD = 0x000DAC3B, 0x000DA726
# Flat Camp McCarran test pad: parked frame soles start at model Z=0/0.114.
# This is the drawn LAND datum, not the player capsule rest height.
FRAME_REST_POSITION = (-14336.0, 71776.0, 4320.0)
FRAME, FURN, USE, ENTER, STAND, EXIT, SCRIPT = range(0x01000800, 0x01000807)
CLIPS = r"Characters\_Male\IdleAnims"
SOURCE = """scn T45StockFrameControl
short phase
Begin GameMode
 if (player.IsCurrentFurnitureRef T45StockFrameRef == 1)
  if (player.GetSitting == 2)
   if phase != 2
    set phase to 2
    T45StockFrameRef.PlayGroup Forward 1
   endif
  elseif (player.GetSitting == 4)
   if phase != 4
    set phase to 4
    T45StockFrameRef.PlayGroup Backward 1
   endif
  endif
 else
  if phase != 0
   set phase to 0
  endif
 endif
End
"""
FILES = {
    "frame-donor.nif": "meshes/T45StockProbe/T45StockFrame.nif",
    "pilot-v87.local.nif": "meshes/t45worn/t45pilotskeleton.nif",
    "paired-v87.local.json": "paired-poses.json",
    "NVFT45Enter01.kf": "meshes/characters/_male/idleanims/nvft45pa/NVFT45Enter01.kf",
    "NVFT45Exit01.kf": "meshes/characters/_male/idleanims/nvft45pa/NVFT45Exit01.kf",
    "T45StockStand.kf": "meshes/characters/_male/idleanims/t45stock/T45StockStand.kf",
}


APPROVED_BLOCKER = (
    "Approved v2 is not available through Prepare yet. The runtime reconstruction "
    "of the Courier entry/exit deformations and worn body is missing. No package "
    "was installed and no old package was used. Turn off F4PAPORT for ordinary Play."
)


def check_mode(args):
    """Fail before touching the profile when no approved exporter is available."""
    if getattr(args, "offline_owned_native64", False):
        # This generates actual stock-derived ABI3-shaped native channels
        # only. No approved scene, profile activation or production receipt.
        if (args.commit or args.isolated_next or args.approved_blend is not None
                or args.offline_next is None or not args.frame_only or args.prepare_id):
            raise ValueError("Owned native-64 is an offline frame-only witness, not a Prepare installation.")
        return "owned-native64-qa"
    if getattr(args, "approved_blend", None) is not None:
        raise ValueError("Legacy approved scenes are unavailable in the source-only fork")
    if args.commit or args.isolated_next:
        if args.commit and not re.fullmatch(r"[A-Za-z0-9_-]{1,96}", args.prepare_id or ""):
            raise ValueError("Prepare needs a valid launcher request ID; use the launcher.")
        raise ValueError(APPROVED_BLOCKER)
    if args.offline_next is None:
        raise ValueError("No install was requested. For stock-donor validation only, "
                         "set --offline-next to a separate empty diagnostics folder.")


def candidate_manifest(package):
    files = {}
    for path in sorted(package.rglob("*")):
        if path.is_symlink() or path.resolve() != path:
            raise ValueError(f"Candidate contains a redirected path: {path.name}")
        if path.is_file():
            with path.open("rb") as stream:
                files[path.relative_to(package).as_posix()] = hashlib.file_digest(stream, "sha256").hexdigest()
    identity = hashlib.sha256(json.dumps(files, sort_keys=True, separators=(",", ":")).encode("ascii")).hexdigest()
    return {"asset_level": "offline-stock-donor-unapproved", "build_id": identity, "files": files}


def sub(tag, payload):
    return struct.pack("<4sH", tag.encode(), len(payload)) + payload


def string(tag, text):
    return sub(tag, text.encode("ascii") + b"\0")


def field(tag, fmt, *vals):
    return sub(tag, struct.pack("<" + fmt, *vals))


def rec(tag, fid, *fields):
    data = b"".join(fields)
    return struct.pack("<4sIIIIHH", tag.encode(), len(data), 0, fid, 0, 15, 0) + data


def group(label, ty, *children):
    body = b"".join(children)
    if isinstance(label, str):
        label = int.from_bytes(label.encode("ascii"), "little")
    return struct.pack("<4sIII8x", b"GRUP", 24 + len(body), label, ty) + body


def cell_record(master):
    """Read just the installed master cell and preserve its own metadata."""
    def walk(data, start, stop):
        off = start
        while off < stop:
            tag, size, a, b = struct.unpack_from("<4sIII", data, off)
            end = off + size + (0 if tag == b"GRUP" else 24)
            if end <= off or end > stop:
                raise ValueError("FalloutNV.esm: malformed record length")
            if tag == b"CELL" and b == CELL:
                return data[off:end]
            if tag == b"GRUP" and (b != 0 or a == int.from_bytes(b"WRLD", "little")) and (b != 1 or a == WORLD):
                match = walk(data, off+24, end)
                if match:
                    return match
            off = end
        return None
    with master.open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
        if data[:4] != b"TES4":
            raise ValueError("FalloutNV.esm: invalid header")
        cell = walk(data, 0, len(data))
    if not cell:
        raise ValueError("FalloutNV.esm: Camp McCarran exterior cell 000DAC3B missing")
    return cell


def plugin_bytes(cell, script):
    def condition(value, opcode, arg=0):
        return field("CTDA", "If5I", 0, value, opcode, arg, 0, 0, 0)
    def idle(fid, name, model, predicates, parent, previous, category, flags):
        return rec("IDLE", fid, string("EDID", name), string("MODL", model), *predicates,
                   field("ANAM", "II", parent, previous),
                   field("DATA", "BBHBBBB", category, 0, 0xCD00, 0, 0, 0, flags))
    furn = rec("FURN", FURN, string("EDID", "T45StockFrameProbe"),
               field("OBND", "6h", -25, -53, -24, 38, 55, 101),
               string("FULL", "Power Armor"), string("MODL", r"T45StockProbe\T45StockFrame.nif"),
               field("MNAM", "I", 0x40000001), field("SCRI", "I", SCRIPT))
    idles = (
        idle(USE, "T45StockUse", CLIPS, (condition(93, 160), condition(1, 163, FURN)), 0x3AEF, 0x2797E, 0x87, 12),
        idle(ENTER, "T45StockEnter", CLIPS+r"\nvft45pa\NVFT45Enter01.kf", (condition(2,159),), USE, 0, 0x14, 8),
        idle(STAND, "T45StockStand", CLIPS+r"\t45stock\T45StockStand.kf", (condition(1,159),), USE, ENTER, 0x14, 8),
        idle(EXIT, "T45StockExit", CLIPS+r"\nvft45pa\NVFT45Exit01.kf", (condition(4,159),), USE, STAND, 0x14, 8),
    )
    script_record = rec("SCPT", SCRIPT, string("EDID", "T45StockFrameControl"),
                        field("SCHR", "5I", 0, 2, len(script), 1, 0x10000),
                        sub("SCDA", script), string("SCTX", SOURCE),
                        field("SLSD", "6I", 1, 0, 0, 0, 1, 0), string("SCVR", "phase"),
                        field("SCRO", "I", 0x14), field("SCRO", "I", FRAME))
    ref = rec("REFR", FRAME, string("EDID", "T45StockFrameRef"), field("NAME", "I", FURN),
              field("DATA", "6f", *FRAME_REST_POSITION, 0, 0, 0))
    return (rec("TES4", 0, field("HEDR", "fII", 1.34, 17, 0x807),
                string("CNAM", "NVForever F4PAPORT"), string("MAST", "FalloutNV.esm"), field("DATA", "Q", 0))
            + group("FURN", 0, furn) + group("IDLE", 0, *idles) + group("SCPT", 0, script_record)
            + group("WRLD", 0, group(WORLD, 1, group(0xFFFF0000, 4, group(0xFFFF0002, 5,
                     cell, group(CELL, 6, group(CELL, 9, ref)))))))


def generate_plugin(fnv, tool, destination):
    cell = cell_record(fnv / "FalloutNV.esm")
    destination.write_bytes(plugin_bytes(cell, b""))
    cmd = [tool, "script", "compile", "--schema", tool.parent / "schemas/fnv",
           "--form", "01000806", fnv, "FalloutNV.esm", destination]
    run = subprocess.run(cmd, capture_output=True, check=False)
    if run.returncode:
        raise ValueError("Runtime plugin script: " + run.stderr.decode("utf-8", "replace").strip())
    detail = json.loads(run.stdout)["units"][0]["detail"]
    errors = [e for e in detail["diags"] if e["error"]]
    ours = detail["ours"]
    if errors or ours["refs"] != detail["shipped"]["refs"] or ours["variables"] != detail["shipped"]["variables"]:
        raise ValueError(f"Runtime plugin script failed or changed its reference table: {errors}")
    script = bytes.fromhex(ours["bytes"])
    if not script:
        raise ValueError("Runtime plugin: empty frame controller")
    destination.write_bytes(plugin_bytes(cell, script))
    world = subprocess.run(
        [tool, "world", "refs", "--schema", tool.parent / "schemas/fnv",
         "--cell", f"0x{CELL:08X}", fnv, "FalloutNV.esm", destination],
        capture_output=True, check=False)
    if world.returncode:
        raise ValueError("Runtime plugin placement: " + world.stderr.decode("utf-8", "replace").strip())
    refs = [r for r in json.loads(world.stdout)["refs"] if r["base"] == f"0x{FURN:08X}"]
    if len(refs) != 1 or refs[0]["formid"] != f"0x{FRAME:08X}" or refs[0]["position"] != list(FRAME_REST_POSITION):
        raise ValueError("Runtime plugin: expected exactly one original frame at Camp McCarran")


def copy_file(source, root, relative):
    target = root / relative
    if not source.is_file() or not source.stat().st_size:
        raise ValueError(f"missing importer output: {source.name}")
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)


def validate_sequence_files(tool, package, *, frame_only=False):
    """Reload the staged files before letting them replace a working package."""
    references = {
        "frame-donor.nif": (("Forward", 2), ("Backward", 2)),
        "NVFT45Enter01.kf": (("NVFT45Enter01", 2),),
        "NVFT45Exit01.kf": (("NVFT45Exit01", 2),),
        "T45StockStand.kf": (("T45StockStand", 0),),
    }
    for key, expected in references.items():
        path = package / FILES[key]
        run = subprocess.run(
            [tool, "nif", "decode", "--schema", tool.parent / "schemas/nif", path],
            capture_output=True, check=False,
        )
        if run.returncode:
            raise ValueError(f"{path.name}: " + run.stderr.decode("utf-8", "replace").strip())
        try:
            blocks = json.loads(run.stdout)["blocks"]
            if frame_only and key == "frame-donor.nif":
                geometry = [block["fields"] for block in blocks
                            if block["type"] in {"NiTriShape", "NiTriStrips", "BSTriShape", "BSDynamicTriShape"}]
                # The FNV furniture template carries two shrunken scaffold shapes.
                names = [shape.get("name") for shape in geometry
                         if not (shape.get("name") in {"EditorMarker:0", "Stool01:0"}
                                 and 0 <= shape.get("scale", 1) <= 0.00011)]
                if names != ["T45Frame"]:
                    raise ValueError(f"Expected only the original visible frame geometry, found {names}")
            all_seqs = [block["fields"] for block in blocks if block["type"] == "NiControllerSequence"]
            seqs = {seq["name"]: seq for seq in all_seqs}
            if set(seqs) != {name for name, _ in expected} or len(all_seqs) != len(expected):
                raise ValueError(f"expected {', '.join(name for name, _ in expected)}, found {', '.join(seqs)}")
            for name, cycle in expected:
                seq = seqs[name]
                if (seq["cycle_type"] != cycle or not
                    0 <= seq["start_time"] < seq["stop_time"] < float("inf")):
                    raise ValueError(f"{name}: invalid cycle or time range")
                tracks = seq["controlled_blocks"]
                names = {track["node_name"] for track in tracks}
                required = ({"T45_LLeg_Thigh", "T45_RLeg_Thigh", "T45_Wheel"}
                            if key == "frame-donor.nif" else
                            {"Bip01 NonAccum", "Bip01 L Hand", "Bip01 R Hand", "Bip01 L Foot", "Bip01 R Foot"})
                if not required <= names or len(names) != len(tracks):
                    raise ValueError(f"{name}: missing or duplicate animation targets")
        except (KeyError, TypeError, ValueError) as error:
            raise ValueError(f"Invalid staged animation {path.name}: {error}") from error


def cancelled(signal):
    if signal is not None and signal.exists():
        raise ValueError("cancelled before installing")


def run_stage(command, signal):
    cancelled(signal)
    with subprocess.Popen(command) as child:
        while True:
            try:
                code = child.wait(timeout=.25)
                break
            except subprocess.TimeoutExpired:
                if signal is not None and signal.exists():
                    child.terminate()
                    child.wait()
                    cancelled(signal)
    if code:
        raise subprocess.CalledProcessError(code, command)
    cancelled(signal)



def first_material(fo4, package):
    """Private viewmodel atlas stored in the same locally validated frame receipt."""
    from io import BytesIO
    from math import sqrt
    from hashlib import sha256
    from PIL import Image
    from prepare_inputs import read_gnrl
    from armor_materials import read_dx10_top
    file = package/"inner-worn-skin.json"
    doc = json.loads(file.read_bytes())
    view = doc["first"]
    sources = []
    for reader, archive, stem in ((read_dx10_top,"Textures5","pahandhd01"), (read_gnrl,"Startup","paframe01")):
        paths = ["textures/actors/powerarmor/"+stem+"_"+kind+".dds" for kind in "dn"]
        raw = dict(reader(fo4/("Fallout4 - "+archive+".ba2"),paths))
        view["native_sha256"].update({p:sha256(raw[p]).hexdigest() for p in paths})
        sources.append([raw[p] for p in paths])
    for j, (key, size) in enumerate((("diffuse",1024),("normal",512))):
        atlas = Image.new("RGB",(size*2,size))
        for slot, pair in enumerate(sources):
            with Image.open(BytesIO(pair[j])) as image:
                if max(image.size)>4096 or min(image.size)<128:
                    raise ValueError("F4PAPORT: unexpected first-person texture dimensions")
                tile = image.convert("RGB").resize((size,size), Image.Resampling.LANCZOS)
            atlas.paste(tile,(slot*size,0))
        if key=="normal":
            # Both source textures are BC5 tangent-space XY; reconstruct the missing blue channel.
            blue = bytes(round(127.5*(1+sqrt(max(0,1-((r-127.5)/127.5)**2-((g-127.5)/127.5)**2))))
                         for r in range(256) for g in range(256))
            raw = bytearray(atlas.tobytes())
            raw[2::3] = bytes(blue[r*256+g] for r,g in zip(raw[0::3],raw[1::3]))
            atlas = Image.frombytes("RGB",atlas.size,bytes(raw))
        sink = BytesIO()
        atlas.save(sink,format="PNG")
        view[key] = sink.getvalue().hex()
    encoded = json.dumps(doc,separators=(",",":"),allow_nan=False).encode("utf-8")
    if len(encoded) > (16<<20):
        raise ValueError("F4PAPORT: first-person data exceeds frame receipt budget")
    file.write_bytes(encoded)


def next_assets(fo4, fnv, tool, addon, blender, work, package, signal, *, frame_only=False,
                stock_kf_basis=False, owned_native64=False):
    from armor_materials import stock_exterior_textures
    textures = package/"textures/F4PAPORT/armor"
    if not frame_only:
        stock_exterior_textures(fo4,textures)
    frame_args = ["--frame-only"] if frame_only else ["--textures", textures]
    fixture=work/"next"
    fixture.mkdir()
    common=[str(blender),"--background","--factory-startup","--python-exit-code","2"]
    run_stage([*common,"--python",HERE/"transition_kf_fixture.py","--",fo4,fnv,tool,addon,fixture,
               "--pair-frame",*(["--stock-kf-basis"] if stock_kf_basis else []),*frame_args],signal)
    for name in ("NVFT45Enter01.kf","NVFT45Exit01.kf"):
        copy_file(fixture/name,package,FILES[name])
    copy_file(fixture/"frame-pair-coordinate.nif",package,FILES["frame-donor.nif"])
    copy_file(fixture/"f4paport-transition.nif",package,"meshes/t45worn/f4paport-transition.nif")
    if not stock_kf_basis:
        g=work/"glove"
        g.mkdir()
        run_stage([*common,"--python",HERE/"transition_glove_fixture.py","--",fo4,fnv,tool,addon,g],signal)
        copy_file(g/"exit-glove-offsets.json",package,"exit-glove-offsets.json")
    # Native joint channels and the inner bind share the reference NIF basis.
    run_stage([*common,"--python",HERE/"stage_next_worn.py","--",*(["--frame-only"] if frame_only else []),
               *(["--local-fitted-wearer"] if frame_only and (stock_kf_basis or owned_native64) else []),
               fo4,fnv,tool,addon,fixture,package],signal)


def publish_local_qa(home, package, scene_data, fo4, prepare_id, cancel):
    """Install only a verified new local vertical-test package, never a release."""
    import re
    from approved_blend import local_path
    from approved_scene_gate import validate_scene
    if not (home.name.startswith('qa-v2-') and local_path(home) and home.is_dir()):
        raise ValueError('Use a separate qa-v2- profile for this local v2 test')
    request = home / 'f4paport-requested-build.txt'
    if not local_path(request) or request.read_text(encoding='utf-8').strip()!=prepare_id:
        raise ValueError('Stale F4PAPORT Prepare request')
    if not re.fullmatch(r'[A-Za-z0-9_-]{1,96}',prepare_id):
        raise ValueError('Invalid F4PAPORT Prepare request')
    mods = home / 'mods'
    if not local_path(mods): raise ValueError('Unsafe QA mods directory')
    mods.mkdir(exist_ok=True)
    target=mods/'F4PAPORT'
    if target.exists() or not local_path(target):
        raise ValueError('Use a fresh qa-v2- profile; the existing package was not changed')
    validate_scene(scene_data)
    scene_dir=package/'F4PAPORT-v2'; shutil.copytree(scene_data,scene_dir); validate_scene(scene_dir)
    proof={'schema':'F4PAPORT.local-v2-vertical/v1','source_sha256':'private approved-scene migration disabled in the source-only fork'}
    (package/'F4PAPORT-local-v2.json').write_bytes(json.dumps(proof,sort_keys=True,separators=(',',':')).encode('ascii'))
    paths={}
    for f in sorted(package.rglob('*')):
        if not local_path(f): raise ValueError('Unexpected redirected QA package content')
        if f.is_file():
            with f.open('rb') as stream:
                paths[f.relative_to(package).as_posix()]={'bytes':f.stat().st_size,'sha256':hashlib.file_digest(stream,'sha256').hexdigest()}
    payload=json.dumps(paths,sort_keys=True,separators=(',',':')).encode('ascii')
    receipt={'package_abi':3,'asset_level':'local-v2-vertical','prepare_id':prepare_id,'fo4_data':str(fo4.resolve(strict=True)), 'files':paths,'build_id':hashlib.sha256(payload).hexdigest()}
    (package/'F4PAPORT-prepare.json').write_text(json.dumps(receipt,sort_keys=True,indent=2)+'\n',encoding='utf-8')
    cancelled(cancel)
    if request.read_text(encoding='utf-8').strip()!=prepare_id or target.exists() or not local_path(target):
        raise ValueError('F4PAPORT QA destination or Prepare request changed')
    package.rename(target)
    print(f'Prepared local F4PAPORT v2 test: {receipt["build_id"]}',flush=True)
    return target

def verify_owned_native64(paired):
    bones = paired.get("native_bones", [])
    if len(bones) != 64 or len(set(bones)) != 64:
        raise ValueError("Owned native-64 has incomplete native joint names")
    for name, clip in paired["clips"].items():
        rows = clip.get("native_frame", [])
        if len(rows) != len(clip["frames"]) or any(len(row) != 64 for row in rows):
            raise ValueError(f"Owned native-64 has incomplete poses for {name}")


def quarantine_owned_native64(package, manifest):
    """Preserve byte hashes by runtime-relative name, but don't make a loose mod."""
    manifest["asset_level"] = "offline-owned-native64-unapproved"
    (package / "F4PAPORT-incomplete.json").write_text(json.dumps({
        "schema": "f4paport.source-owned-native64-witness/1",
        "installable": False, "mount_allowed": False,
        "missing": ["bound closed-frame startup, mesh/handoff and material provenance",
                    "frozen visible Entry and Exit overlay, production readers and validation"],
    }, sort_keys=True) + "\n", encoding="ascii")
    for relative in manifest["files"]:
        p = package / relative
        p.rename(p.with_name(p.name + ".nvqa"))


def prepare(args):
    mode = check_mode(args)
    if sys.version_info[:2] != (3, 12) or struct.calcsize("P") != 8:
        raise ValueError("Prepare F4PAPORT requires 64-bit Python 3.12. Select its python.exe in the launcher.")
    try:
        from PIL import Image
    except ImportError as error:
        raise ValueError(f"Pillow is missing or incompatible. Run: \"{sys.executable}\" -m pip install Pillow") from error
    def required_path(path, label, directory=False):
        if not (path.is_dir() if directory else path.is_file()):
            raise ValueError(f"{label} not found: {path}")
        return path.resolve(strict=True)

    home = args.home.resolve()
    fnv = required_path(args.fnv, "Fallout New Vegas Data directory", directory=True)
    fo4 = required_path(args.fo4, "Fallout 4 Data directory", directory=True)
    tool = required_path(args.fnvtool, "fnvtool executable")
    blender = required_path(args.blender, "Blender executable (select blender.exe in the launcher)")
    addon = required_path(args.addon, "PyNifly directory", directory=True)
    for data, filenames in ((fnv, ("FalloutNV.esm", "Fallout - Meshes.bsa")),
                            (fo4, ("Fallout4.esm", "Fallout4 - Sounds.ba2"))):
        for name in filenames:
            if not (data / name).is_file():
                raise ValueError(f"{data}: missing {name}")
    with (fo4 / "Fallout4.esm").open("rb") as master:
        if master.read(4) != b"TES4":
            raise ValueError("Fallout4.esm: invalid TES4 header")
    with (fo4 / "Fallout4 - Sounds.ba2").open("rb") as archive:
        header = archive.read(12)
        if len(header) != 12 or header[:4] != b"BTDX" or header[8:] != b"GNRL" or int.from_bytes(header[4:8], "little") not in (1, 7, 8):
            raise ValueError("Fallout4 - Sounds.ba2: invalid or unsupported header")
    cache=None
    if mode == "approved-cache":
        if not home.name.startswith("qa-v2-"):
            raise ValueError("Choose a new qa-v2- profile for the local vertical test.")
        from approved_blend import local_path, prepare_cache
        if (not local_path(home) or home != args.home.absolute()
                or home.is_relative_to(fo4.parent) or home.is_relative_to(fnv.parent)
                or any((path / ".git").exists() for path in (home, *home.parents))):
            raise ValueError("Use an isolated profile outside the games and Git worktrees.")
        request_marker = home / "f4paport-requested-build.txt"
        if (not local_path(request_marker) or not request_marker.is_file()
                or request_marker.read_text(encoding="utf8").strip() != args.prepare_id):
            raise ValueError("Resolve the current launcher Prepare request before running the exporter.")
        cancelled(args.cancel)
        print("Exporting the selected local F4PAPORT v2 Blender scene", flush=True)
        cache = prepare_cache(scene=args.approved_blend.absolute(), profile=home,
                              blender=blender, exporter=HERE / "export_selected_runtime_data.py",
                              request=args.prepare_id, cancel=args.cancel, run_stage=run_stage)
        print(f"Local F4PAPORT v2 export validated: {cache}", flush=True)
    print("Checking installed Blender and its Python modules", flush=True)
    run_stage([blender, "--background", "--factory-startup", "--python-exit-code", "2",
               "--python-expr", "import struct, mathutils, numpy; assert struct.calcsize('P') == 8"], args.cancel)
    if home.is_relative_to(fnv.parent) or home.is_relative_to(fo4.parent):
        raise ValueError("Profile must be outside both game installations")
    next_output=None
    if cache is None:
        next_output = args.offline_next.resolve(strict=True)
        if not home.is_dir() or any(home.iterdir()) or home.resolve() != args.home.absolute():
            raise ValueError("Offline validation needs a new, empty, non-redirected scratch directory")
        if (not next_output.is_dir() or any(next_output.iterdir()) or
                next_output != args.offline_next.absolute() or next_output == home or
                next_output.is_relative_to(home) or home.is_relative_to(next_output) or
                any(next_output.is_relative_to(g.parent) for g in (fo4,fnv))):
            raise ValueError("Offline output must be separate, empty and outside both games")
    with tempfile.TemporaryDirectory(prefix="f4paport-prepare-", dir=home) as temp:
        work = Path(temp)
        package, motion, inputs = (work / k for k in ("package", "motion", "inputs"))
        for path in (package, motion, inputs):
            path.mkdir()
        print("Generating the F4PAPORT plugin and frame references", flush=True)
        cancelled(args.cancel)
        generate_plugin(fnv, tool, package / MODULE)
        cancelled(args.cancel)
        print("Reading Fallout archives and converting textures", flush=True)
        run_stage([sys.executable, "-B", HERE/"prepare_inputs.py", fo4, fnv, tool, inputs], args.cancel)
        print("Preparing frame, skeleton, entry, exit and worn motions", flush=True)
        run_stage([blender, "--background", "--factory-startup", "--python-exit-code", "2",
                   "--python", HERE/"paired_v35.py", "--", fo4, fnv, tool, addon, motion,
                   "--directional", "--unarmed"], args.cancel)
        for name, relative in FILES.items():
            if name not in ("NVFT45Enter01.kf", "NVFT45Exit01.kf"):
                copy_file(motion / name, package, relative)
        for name in ("frame_d.dds", "frame_n.dds"):
            relative = f"textures/T45StockProbe/{name}"
            copy_file(inputs / relative, package, relative)
        # Local v2 keeps the original FNV transition rig for live clothing,
        # face and Pip-Boy; the offline legacy adapted rig uses its own axes.
        next_assets(fo4, fnv, tool, addon, blender, work, package, args.cancel,
                    frame_only=args.frame_only, stock_kf_basis=cache is not None,
                    owned_native64=mode == "owned-native64-qa")
        first_material(fo4, package)
        validate_sequence_files(tool, package, frame_only=args.frame_only)
        paired = json.loads((package/"paired-poses.json").read_text(encoding="utf-8"))
        keys = set(paired["clips"])
        expected = set(GAIT) | set(DIRECTIONAL) | set(UNARMED)
        if paired.get("schema") != 1 or keys != expected:
            raise ValueError(f"paired-poses.json: missing {sorted(expected-keys)}; unexpected {sorted(keys-expected)}")
        if len(paired["bones"]) != 67 or len(paired["pilot_bones"]) != 59:
            raise ValueError("paired-poses.json: expected both approved frame and Courier bindings")
        for key, clip in paired["clips"].items():
            n = len(clip["frames"])
            if not (n >= 2 and len(clip["pilot_preview"]) == n == len(clip["root_motion_floor"])
                    and all(len(row) == 67 for row in clip["frames"])
                    and all(len(row) == 59 for row in clip["pilot_preview"])):
                raise ValueError(f"paired-poses.json: {key} has incomplete paired tracks")
            if key.startswith("fists_attack_") and not 0 < clip.get("visual_hit", 0) < clip["duration"]:
                raise ValueError(f"paired-poses.json: {key} is missing its visual hit marker")
            required_marker = {"land":"JumpDown", "hard_land":"PowerArmorHardLanding",
                               "fists_draw":"SoundPlay.WPNUnarmedDraw",
                               "fists_holster":"SoundPlay.WPNUnarmedSheathe"}.get(key)
            if key.startswith("fists_attack_"):
                required_marker = "weaponSwing"
            markers = clip.get("audio_keys", [])
            if any(not 0 <= at <= clip["duration"] for at, _ in markers):
                raise ValueError(f"paired-poses.json: {key} has an out-of-range sound marker")
            if required_marker and not any(label == required_marker for _, label in markers):
                raise ValueError(f"paired-poses.json: {key} lacks the {required_marker} marker")
        bones = paired.get("native_pilot_bones", [])
        if len(bones) != 62 or len(set(bones)) != 62:
            raise ValueError("Invalid native wearer joint names")
        for key, clip in paired["clips"].items():
            rows = clip.get("native_pilot", [])
            if len(rows) != len(clip["frames"]) or any(len(row) != len(bones) for row in rows):
                raise ValueError(f"Missing native wearer samples for {key}")
        for filename in ("meshes/t45worn/f4paport-transition.nif",
                         "meshes/t45worn/f4paport-worn-native.nif",
                         "inner-worn-skin.json",
                         *(("exit-glove-offsets.json",) if cache is None else ()),
                         *(() if args.frame_only else ("outer-worn-skins.json",))):
            if not (package/filename).is_file() or not (package/filename).stat().st_size:
                raise ValueError(f"Missing new runtime asset: {filename}")
        if mode == "owned-native64-qa":
            verify_owned_native64(paired)
        cancelled(args.cancel)
        if cache is not None:
            publish_local_qa(home, package, cache, fo4, args.prepare_id, args.cancel)
            return
        if any(next_output.iterdir()):
            raise ValueError("Offline validation destination changed during preparation")
        manifest = candidate_manifest(package)
        if mode == "owned-native64-qa":
            quarantine_owned_native64(package, manifest)
            cancelled(args.cancel)
        (package / "F4PAPORT-offline.json").write_text(
            json.dumps(manifest, sort_keys=True, indent=2) + "\n", encoding="utf-8")
        target = next_output / "candidate"
        package.rename(target)
        print(f"Offline stock-donor candidate: {target} (not approved and cannot be used by Play)", flush=True)
        print(f"Offline build ID: {manifest['build_id']}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("fnv", "fo4", "fnvtool", "blender", "addon", "home"):
        parser.add_argument("--"+key, required=True, type=Path)
    parser.add_argument("--cancel", type=Path)
    parser.add_argument("--commit", action="store_true")
    parser.add_argument("--isolated-next", action="store_true",
                        help="Generate experimental runtime bindings only in this build's dedicated profile")
    parser.add_argument("--approved-blend",type=Path,help="Local approved F4PAPORT v2 scene (.blend)")
    parser.add_argument("--prepare-id", help="Unique request identity supplied by the launcher")
    parser.add_argument("--offline-next", type=Path, help="Export stock-donor candidate to a separate empty QA folder")
    parser.add_argument("--frame-only", action="store_true", help="Omit outer armor plates during offline validation")
    parser.add_argument("--offline-owned-native64", action="store_true",
                        help="Diagnostic only: emit inert 64-channel source frame without an approved scene")
    try:
        prepare(parser.parse_args())
    except (ValueError, OSError, subprocess.CalledProcessError) as e:
        sys.exit(f"F4PAPORT preparation failed: {e}")
