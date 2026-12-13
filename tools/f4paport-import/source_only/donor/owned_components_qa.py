"""Serialize selected owned assets in scratch. No install or promotion path."""
from argparse import ArgumentParser
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
import re
import stat
import struct
import sys
from tempfile import TemporaryDirectory


MARKER = "F4PAPORT-incomplete.json"
RECEIPT = "owned-components-qa.json"
HAND = "F4PAPORT-v2/worn-skin/hand-color.png"
HAND_FAMILY = "worn-neutral-hand-color"
CUFF_FAMILY = "worn-native-cuff-layout-only"
TRI = "F4PAPORT-v2/mesh-cache/mesh-20.tri"
UV = "F4PAPORT-v2/mesh-cache/mesh-20.uv"
FRAME_FAMILY = "native-mechanical-frame-textures"
FRAME_FILES = {
    "textures/T45StockProbe/frame_d.dds": ("textures/actors/powerarmor/paframe01_d.dds",2048),
    "textures/T45StockProbe/frame_n.dds": ("textures/actors/powerarmor/paframe01_n.dds",1024),
}
H = re.compile(r"[0-9a-f]{64}\Z")
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
PENDING = {
    "schema": "F4PAPORT.incomplete-scratch/v1",
    "installation_allowed": False,
    "mount_allowed": False,
    "reason": "Not a complete source-derived gameplay package",
}
# The neutral hand image is only one channel; it isn't a completed material
# family. Pending state can never be changed by this scratch writer.
MISSING = (
    "entry-and-exit-proxy-motion-with-pipboy-clearance",
    "both-complete-phase-handoffs-and-head-continuity",
    "complete-native-worn-skin-bind-and-dynamic-tints",
    "complete-native-worn-geometry-and-metal-clearance",
    "full-source-derived-frame-loose-assets-and-plugin",
    "complete-production-package-receipt-and-runtime-tests",
)


def digest(blob):
    return sha256(blob).hexdigest()


def canonical(obj):
    # Match the UTF-8 BTreeMap/serde receipt manifest encoding for file tables.
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False,
                      allow_nan=False).encode("utf-8")


def _pairs(rows):
    result = {}
    for key, value in rows:
        if key in result:
            raise ValueError(f"Duplicate manifest key: {key}")
        result[key] = value
    return result


def _reject_constant(value):
    raise ValueError(f"Nonfinite JSON value: {value}")


def _read_json(path):
    if path.stat().st_size > 65536:
        raise ValueError(f"Overlong scratch document: {path.name}")
    return json.loads(path.read_bytes(), object_pairs_hook=_pairs, parse_constant=_reject_constant)


def _ordinary(path, *, directory):
    m = path.lstat()
    flags = getattr(m, "st_file_attributes", 0)
    if (stat.S_ISLNK(m.st_mode)
            or flags & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x400)
            or not (stat.S_ISDIR(m.st_mode) if directory else stat.S_ISREG(m.st_mode))
            or path.resolve(strict=True) != path):
        raise ValueError(f"Redirected or non-ordinary scratch item: {path.name}")


def _location(root, protected):
    if (not root.is_absolute()
            or any(p.name.casefold() in ("mods", "profiles", "data", "f4paport", ".git")
                   or (p / ".git").exists() for p in (root, *root.parents))
            or any(root.is_relative_to(p) or p.is_relative_to(root) for p in protected)):
        raise ValueError("Use a dedicated scratch output outside games, profiles and source trees")
    _ordinary(root if root.exists() else root.parent, directory=True)


def _write_once(path, blob):
    with path.open("xb") as output:
        output.write(blob)


def _png(raw):
    from PIL import Image
    if (not 33 < len(raw) <= 32 << 20 or raw[:8] != PNG_MAGIC or raw[12:16] != b"IHDR"
            or raw[16:24] != b"\x00\x00\x08\x00\x00\x00\x08\x00"):
        raise ValueError("Worn hand color must be a 2048x2048 PNG")
    with Image.open(BytesIO(raw)) as image:
        if image.format != "PNG" or image.mode != "RGBA" or getattr(image,"is_animated",False):
            raise ValueError("Unsupported neutral worn-hand PNG encoding")
        image.verify()


def _serialize_hand(result):
    s, n, c = (result[k] for k in ("stock", "normal", "color"))
    m = result["metrics"]
    if ((c.size, n.size, s.size) != ((2048,2048),)*3
            or m["clipping_inside_uv_islands"] != 0
            or not (1 <= m["covered_stock_texels"] <= 2048 * 2048)
            or not H.fullmatch(m["source_dds_sha256"])
            or s.getchannel("A").tobytes() != c.getchannel("A").tobytes()):
        raise ValueError("Unverified worn-hand color source")
    enclosed = [float(q) for q in m["calibrated_median_srgb"]]
    donor = [float(q) for q in m["fnv_median_srgb"]]
    if (len(enclosed) != 3 or len(donor) != 3 or not all(0. <= v <= 255. for v in enclosed + donor)
            or any(abs(a-b) >= 1.5 for a,b in zip(enclosed,donor,strict=True))):
        raise ValueError("Neutral hand color proof failed")
    temp = BytesIO()
    c.save(temp,format="PNG",optimize=True)
    raw = temp.getvalue()
    _png(raw)
    return raw, {
        "asset_id": "BaseMaleHands_reduced:0",
        "slot": "mesh-18",
        "dimensions": [2048,2048],
        "space": "sRGB",
        "method": "neutral-fnv-uv-island-linear-median/v1",
        "source_member": "textures/characters/male/handmale.dds",
        "source_dds_sha256": m["source_dds_sha256"],
        "runtime_facegen": False,
    }


def _hand_proof(proof):
    if not isinstance(proof, dict) or not isinstance(proof.get("source_dds_sha256"),str):
        raise ValueError("Missing owned-hand provenance")
    reference = {
        "asset_id": "BaseMaleHands_reduced:0",
        "slot": "mesh-18",
        "dimensions": [2048,2048],
        "space": "sRGB",
        "method": "neutral-fnv-uv-island-linear-median/v1",
        "source_member": "textures/characters/male/handmale.dds",
        "source_dds_sha256": proof["source_dds_sha256"],
        "runtime_facegen": False,
    }
    if canonical(proof) != canonical(reference) or not H.fullmatch(proof["source_dds_sha256"]):
        raise ValueError("Unexpected owned-hand provenance")


def _cuff_proof(source_sha256):
    if not isinstance(source_sha256,str) or not H.fullmatch(source_sha256):
        raise ValueError("Invalid FO4 source mesh digest")
    return {
        "asset_id":"native cuff strips from frame.nif",
        "slot":"mesh-20",
        "source_archive":"Fallout4 - Meshes.ba2",
        "source_member":"meshes/actors/powerarmor/characterassets/frame.nif",
        "source_sha256":source_sha256,
        "vertices":106,"triangles":144,"uv_loops":400,
        "material_slots":[0],
        "posed_samples_emitted":False,
        "material_images_emitted":False,
        "runtime_visual_parity":False,
    }


def _serialize_cuff(cuff):
    from owned_cuff_wire_preview import encode_owned_cuff_wire
    mesh, source = cuff
    proof = _cuff_proof(source["sha256"])
    if tuple(source[k] for k in ("archive","member","source_shape")) != (
            proof["source_archive"],proof["source_member"],"basesuit_reduced:0"):
        raise ValueError("Unexpected original FO4 cuff source")
    tri,uv=encode_owned_cuff_wire(mesh)
    return {TRI:tri,UV:uv},proof


def _frame_dds(name, raw):
    size=FRAME_FILES[name][1]
    if (len(raw)!=128+3*size*size
            or struct.unpack_from("<4s7I",raw,0)!=(b"DDS ",124,0x100f,size,size,size*3,0,0)
            or struct.unpack_from("<8I",raw,76)!=(32,64,0,24,0xff0000,0xff00,0xff,0)):
        raise ValueError(f"Invalid native RGB frame DDS wire format: {name}")


def _frame_proof(members):
    paths={entry for entry,_ in FRAME_FILES.values()}
    if (not isinstance(members,dict) or set(members)!=paths
            or not all(isinstance(value,str) and H.fullmatch(value) for value in members.values())):
        raise ValueError("Invalid original frame texture members or digests")
    return {"source_archive":"Fallout4 - Startup.ba2","source_members_sha256":members,
            "method":"native-frame-rgb24-dds/v1","includes_frame_geometry":False}


def _load_frame_textures(fo4):
    from PIL import Image
    from prepare_inputs import read_gnrl
    members={entry:name for name,(entry,size) in FRAME_FILES.items()}
    payload,hashes={},{}
    for entry,raw in read_gnrl(fo4/"Fallout4 - Startup.ba2",members):
        name=members[entry]
        size=FRAME_FILES[name][1]
        buffer=BytesIO()
        with Image.open(BytesIO(raw)) as image:
            if image.format!="DDS" or image.size!=(size,size):
                raise ValueError(f"Invalid stock frame texture: {entry}")
            image.convert("RGB").save(buffer,format="DDS")
        payload[name]=buffer.getvalue()
        _frame_dds(name,payload[name])
        hashes[entry]=digest(raw)
    return payload, _frame_proof(hashes)


def write_hand(root, result, *, protected=(), cuff=None, frame=None):
    """Record the verified neutral albedo and optional QA cuff layout only."""
    root=Path(root).absolute()
    _location(root, tuple(p.resolve(strict=True) for p in protected))
    if root.exists():
        raise ValueError("Output scratch directory must not exist")
    raw, proof=_serialize_hand(result)
    assets={HAND:raw}
    families={HAND_FAMILY:proof}
    if cuff is not None:
        wire, cuff_proof = _serialize_cuff(cuff)
        assets.update(wire)
        families[CUFF_FAMILY]=cuff_proof
    if frame is not None:
        maps,proof=frame
        if (not isinstance(proof,dict)
                or canonical(proof)!=canonical(_frame_proof(proof.get("source_members_sha256")))
                or set(maps)!=set(FRAME_FILES)):
            raise ValueError("Unexpected frame artifact roster")
        for name,raw in maps.items():
            _frame_dds(name,raw)
        assets.update(maps)
        families[FRAME_FAMILY]=proof
    root.mkdir()
    # If execution stops on a partial write, the install deny marker has
    # already been written before any potentially game-readable component.
    _write_once(root/MARKER, canonical(PENDING)+b"\n")
    table={}
    for key,data in assets.items():
        payload=root/"payload"/key
        payload.parent.mkdir(parents=True,exist_ok=True)
        _write_once(payload,data)
        table[key]={"bytes":len(data),"sha256":digest(data)}
    receipt={
        "schema": "F4PAPORT.owned-component-qa/v1",
        "state": "partial-qa-only",
        "mount_allowed": False,
        "families": families,
        "missing":list(MISSING),
        "files":table,
        "payload_id":digest(canonical(table)),
    }
    _write_once(root/RECEIPT,canonical(receipt)+b"\n")
    return verify(root)


def verify(root):
    """Strict offline component validation; a valid result remains incomplete."""
    root=Path(root).absolute()
    _location(root,())
    if not all((root/n).exists() for n in (MARKER,RECEIPT)):
        raise ValueError("Incomplete scratch record; a marker or manifest is missing")
    for n in MARKER,RECEIPT:
        _ordinary(root/n,directory=False)
    if canonical(_read_json(root/MARKER))!=canonical(PENDING):
        raise ValueError("Invalid incomplete package marker")
    doc=_read_json(root/RECEIPT)
    if not isinstance(doc,dict) or set(doc)!={"schema","state","mount_allowed","families","missing","files","payload_id"}:
        raise ValueError("Unexpected scratch manifest structure")
    if (doc["schema"]!="F4PAPORT.owned-component-qa/v1" or doc["state"]!="partial-qa-only"
            or doc["mount_allowed"] is not False or doc["missing"]!=list(MISSING)):
        raise ValueError("Invalid non-installable scratch manifest state")
    families=doc["families"]
    if not isinstance(families,dict) or not {HAND_FAMILY}<=set(families)<={HAND_FAMILY,CUFF_FAMILY,FRAME_FAMILY}:
        raise ValueError("Unexpected owned scratch family roster")
    _hand_proof(families[HAND_FAMILY])
    has_cuff=CUFF_FAMILY in families
    if has_cuff:
        proof=families[CUFF_FAMILY]
        if not isinstance(proof,dict) or canonical(proof)!=canonical(_cuff_proof(proof.get("source_sha256"))):
            raise ValueError("Unexpected owned cuff provenance")
    paths={HAND,TRI,UV} if has_cuff else {HAND}
    has_frame=FRAME_FAMILY in families
    if has_frame:
        proof=families[FRAME_FAMILY]
        if not isinstance(proof,dict) or canonical(proof)!=canonical(_frame_proof(proof.get("source_members_sha256"))):
            raise ValueError("Unexpected frame texture provenance")
        paths.update(FRAME_FILES)
    fixed={TRI:4032,UV:3200,
           **{name:128+3*size*size for name,(_,size) in FRAME_FILES.items()}}
    allow_files={MARKER,RECEIPT} | {"payload/"+k for k in paths}
    allow_dirs={p.as_posix() for k in paths for p in Path("payload/"+k).parents if p!=Path(".")}
    seen_files=set()
    seen_dirs=set()
    pending=[root]
    while pending:
        directory=pending.pop()
        _ordinary(directory,directory=True)
        for path in directory.iterdir():
            key=path.relative_to(root).as_posix()
            if key in allow_dirs:
                _ordinary(path,directory=True)
                seen_dirs.add(key);pending.append(path)
            elif key in allow_files:
                _ordinary(path,directory=False)
                seen_files.add(key)
            else:
                raise ValueError(f"Unexpected scratch file or directory: {key}")
    if seen_files!=allow_files or seen_dirs!=allow_dirs:
        raise ValueError("Incomplete scratch record; a marker, manifest, or artifact is missing")
    table=doc["files"]
    if (not isinstance(table,dict) or set(table)!=paths
            or doc["payload_id"]!=digest(canonical(table))):
        raise ValueError("Unexpected scratch artifact roster or identity")
    loaded={}
    for name,item in table.items():
        if (not isinstance(item,dict) or set(item)!={"bytes","sha256"}
                or type(item["bytes"]) is not int or item["bytes"]<1
                or not isinstance(item["sha256"], str) or not H.fullmatch(item["sha256"])
                or (name==HAND and not 33 < item["bytes"] <= 32 << 20)
                or (name!=HAND and item["bytes"]!=fixed[name])):
            raise ValueError("Invalid scratch file length or hash")
        path=root/"payload"/name
        if path.stat().st_size!=item["bytes"]:
            raise ValueError("Scratch artifact has wrong length")
        raw=path.read_bytes()
        if digest(raw)!=item["sha256"]:
            raise ValueError("Scratch artifact digest mismatch")
        loaded[name]=raw
    _png(loaded[HAND])
    if has_frame:
        for name in FRAME_FILES:
            _frame_dds(name,loaded[name])
    if has_cuff:
        from owned_cuff_wire_preview import inspect_cuff_wire
        inspect_cuff_wire(loaded[TRI],loaded[UV])
    return doc


def main(argv=None):
    ap=ArgumentParser(description=__doc__)
    ops=ap.add_subparsers(dest="operation",required=True)
    write=ops.add_parser("hand",help="Generate native neutral hand color; no approval receipt")
    write.add_argument("--include-cuff-layout",action="store_true",
                       help="Include only original rig's partial .tri/.uv cuff records, never samples")
    write.add_argument("--include-frame-textures",action="store_true",
                       help="Include only the two original mechanical frame DDS textures")
    for key in ("out","fnv","fo4","tool","addon"):
        write.add_argument("--"+key,required=True,type=Path)
    check=ops.add_parser("verify",help="Validate an incomplete QA component bundle")
    check.add_argument("--out",required=True,type=Path)
    cfg=ap.parse_args(argv)
    if cfg.operation=="verify":
        doc=verify(cfg.out)
    else:
        from neutral_worn_hands import regenerate
        target=cfg.out.absolute()
        protected=(cfg.fnv.resolve(strict=True).parent,cfg.fo4.resolve(strict=True).parent)
        _location(target,protected)
        if target.exists():
            raise ValueError("Output scratch directory must not exist")
        cuffs=None
        with TemporaryDirectory(prefix="f4paport-owned-src-",dir=target.parent) as temp:
            source=Path(temp)
            assets=regenerate(cfg.fo4,cfg.fnv,cfg.tool,cfg.addon,source)
            if cfg.include_cuff_layout:
                from native_worn_cuffs import load_native_cuff_inputs
                cuffs=load_native_cuff_inputs(cfg.fo4,cfg.addon,source,elbow_extension=True)
        maps=_load_frame_textures(cfg.fo4) if cfg.include_frame_textures else None
        doc=write_hand(target,assets,protected=protected,cuff=cuffs,frame=maps)
    print(json.dumps(doc,sort_keys=True),flush=True)


if __name__=="__main__":
    sys.dont_write_bytecode=True
    try:
        main()
    except (ValueError,OSError) as error:
        sys.exit(f"F4PAPORT scratch validation failed: {error}")

