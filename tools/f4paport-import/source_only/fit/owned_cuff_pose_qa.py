# SPDX-License-Identifier: GPL-3.0-or-later
"""Installed-input-only cuff wire preview. Cannot create an installable package."""
from argparse import ArgumentParser
from math import isfinite, radians
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import subprocess
import sys

sys.dont_write_bytecode = True
if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))

from mathutils import Matrix, Vector
import numpy as np

from owned_components_qa import (
    MARKER, PENDING, TRI, UV, _cuff_proof, _location, _ordinary,
    _read_json, _write_once, canonical, digest,
)
from owned_cuff_pose_preview import BOUNDARY_FRAMES, ROW_BYTES, TICKS, generate, validate_rows
from owned_cuff_wire_preview import encode_owned_cuff_wire, inspect_cuff_wire

RECEIPT = "owned-cuff-p6-qa.json"
COHORT = "F4PAPORT-v2/mesh-cache/mesh-20.p6"
EDGE = "F4PAPORT-v2/handoffs/f459-mesh-20.p6"
LENGTHS = {TRI: 144 * 28, UV: 400 * 8, COHORT: len(TICKS) * ROW_BYTES, EDGE: 65 * ROW_BYTES}
CLOCK = {
    "first_tick": TICKS[0], "last_tick": TICKS[-1], "tick_scale": 2,
    "cloth_mesh": "mesh-20", "cohort_rows": len(TICKS), "exit_rows": 65,
    "exit_frame_first": float(BOUNDARY_FRAMES[0]), "exit_frame_last": float(BOUNDARY_FRAMES[-1]),
    "basis_convention": "native carrier positions; frame basis applied only after posing",
}
FILES = {MARKER, RECEIPT, *(f"payload/{p}" for p in LENGTHS)}
DIRS = {str(d).replace("\\", "/") for p in FILES for d in Path(p).parents if d != Path(".")}


def _basis(value):
    if (not isinstance(value,list) or len(value)!=4
            or any(not isinstance(row,list) or len(row)!=4 or
                   any(type(x) not in (int,float) or not isfinite(x) for x in row)
                   for row in value)):
        raise ValueError("Invalid cuff model basis")
    basis=np.asarray(value,dtype=float)
    rotation=basis[:3,:3]
    if (not np.allclose(basis[3],[0,0,0,1],rtol=0,atol=1e-7)
            or not np.allclose(rotation.T@rotation,np.eye(3),rtol=0,atol=1e-6)
            or abs(np.linalg.det(rotation)-1)>1e-6):
        raise ValueError("Non-affine or improper cuff model basis")


def _receipt(cuff_source_hash, basis, files):
    _basis(basis)
    source = _cuff_proof(cuff_source_hash)
    return {
        "schema": "F4PAPORT.owned-cuff-p6-qa/v1",
        "complete": False, "installable": False, "runtime_visual_parity": False,
        "material_images_emitted": False,
        "cuff_source": {k:source[k] for k in ("source_archive","source_member","source_sha256")},
        "clock": CLOCK, "model_basis": basis,
        "normal_method": "posed-polygon-newell-corner-angle/v1",
        "position_parity": "not-asserted",
        "files": files, "manifest_sha256": digest(canonical(files)),
    }


def verify(root):
    _location(root, ())
    _ordinary(root, directory=True)
    remaining_dirs,remaining_files = DIRS.copy(),FILES.copy()

    def scan(directory):
        for entry in directory.iterdir():
            local=entry.relative_to(root).as_posix()
            if local in remaining_dirs:
                _ordinary(entry, directory=True)
                remaining_dirs.remove(local)
                scan(entry)
            elif local in remaining_files:
                _ordinary(entry, directory=False)
                remaining_files.remove(local)
            else:
                raise ValueError(f"Unexpected cuff QA file or directory: {local}")

    scan(root)
    if remaining_dirs or remaining_files:
        raise ValueError("Incomplete cuff QA tree or missing inhibit marker")
    if canonical(_read_json(root/MARKER)) != canonical(PENDING):
        raise ValueError("Invalid cuff QA inhibit marker")
    receipt=_read_json(root/RECEIPT)
    if not isinstance(receipt,dict):
        raise ValueError("Expected an object for cuff QA receipt")
    provenance=receipt.get("cuff_source")
    basis=receipt.get("model_basis")
    if not isinstance(provenance,dict):
        raise ValueError("Missing original cuff provenance")
    paths={p:root/"payload"/p for p in LENGTHS}
    if any(paths[p].stat().st_size != length for p,length in LENGTHS.items()):
        raise ValueError("Cuff binary length differs from its wire schema")
    raw={p:f.read_bytes() for p,f in paths.items()}
    files={name:{"size":len(blob),"sha256":digest(blob)} for name,blob in raw.items()}
    expected=_receipt(provenance.get("source_sha256"),basis,files)
    if canonical(receipt) != canonical(expected):
        raise ValueError("Cuff QA receipt differs from the expected schema or actual bytes")
    inspect_cuff_wire(raw[TRI],raw[UV])
    validate_rows(raw[COHORT],len(TICKS))
    validate_rows(raw[EDGE],65)
    return expected


def _model_basis(fo4, fnv, tool, addon, scratch):
    from transition_motion import recover
    from armor_donors import exterior_surfaces, furniture_mounts
    from export_frame_donor import export
    inputs=scratch/"inputs"
    inputs.mkdir()
    subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                    "meshes/furniture/stool01.nif",inputs/"template.nif"],check=True)
    entry,_,info=recover(fo4,fnv,tool,addon,scratch)
    mounts=furniture_mounts(fo4,addon,exterior_surfaces(fo4,addon,scratch))
    p=entry[0]["Bip01"].translation
    yaw=radians(info["yaw_deg"])
    ground=export(fo4,addon,scratch,tool,include_inset=False,
                  extra_bones={a for a,_ in mounts.values()},
                  unit_scale=1.,basis_yaw=yaw,entry_marker=(p.x,p.y,0.))
    basis=Matrix.Translation(Vector((0.,0.,-ground)))@Matrix.Rotation(yaw,4,"Z")
    return [list(row) for row in basis]


def create(root, scratch, fo4, fnv, tool, addon):
    from native_worn_cuffs import load_native_cuff_inputs
    from owned_worn_clock import OwnedWornClock

    # No reference scene, old gameplay package or receipt in the argument model.
    fo4,fnv,tool,addon=(p.resolve(strict=True) for p in (fo4,fnv,tool,addon))
    _location(root,(fo4.parent,fnv.parent))
    _location(scratch,(fo4.parent,fnv.parent))
    _ordinary(scratch,directory=True)
    if root.exists():
        raise ValueError("Use an unused private QA destination")
    with TemporaryDirectory(prefix="owned-cuff-p6-",dir=scratch) as work:
        work=Path(work)
        cuff,source=load_native_cuff_inputs(fo4,addon,work,elbow_extension=True)
        tri,uv=encode_owned_cuff_wire(cuff)
        poses,edge,proof=generate(OwnedWornClock(fo4,addon,first_step_swing=True),cuff)
        basis=_model_basis(fo4,fnv,tool,addon,work)
    raw={TRI:tri,UV:uv,COHORT:poses,EDGE:edge}
    if any(len(raw[p]) != length for p,length in LENGTHS.items()):
        raise ValueError(f"Original cuff serializer produced an unexpected size: {[(p,len(b)) for p,b in raw.items()]}")
    files={name:{"size":len(blob),"sha256":digest(blob)} for name,blob in raw.items()}
    receipt=_receipt(source["sha256"],basis,files)
    root.mkdir()
    _write_once(root/MARKER,canonical(PENDING))
    for name,blob in raw.items():
        dest=root/"payload"/name
        dest.parent.mkdir(parents=True,exist_ok=True)
        _write_once(dest,blob)
    _write_once(root/RECEIPT,canonical(receipt))
    return verify(root), proof


def main(argv):
    parser=ArgumentParser(description=__doc__)
    mode=parser.add_subparsers(dest="mode",required=True)
    make=mode.add_parser("create")
    for name in ("out","scratch","fo4","fnv","tool","addon"):
        make.add_argument("--"+name,type=Path,required=True)
    mode.add_parser("verify").add_argument("--out",type=Path,required=True)
    args=parser.parse_args(argv)
    if args.mode=="create":
        receipt,proof=create(args.out,args.scratch,args.fo4,args.fnv,args.tool,args.addon)
        print("CUFF_QA_GENERATED",json.dumps(proof,sort_keys=True),flush=True)
    else:
        receipt=verify(args.out)
    print("CUFF_QA_VALID",receipt["manifest_sha256"],"NOT_INSTALLABLE",flush=True)


if __name__=="__main__":
    main(sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else sys.argv[1:])
