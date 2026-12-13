"""Side-effect-free FNV worn-on-arm Pip-Boy preview from owned game assets.

Both original glove meshes use the procedural FNV actor's native skin matrices.
The 3-D device is a separate rigid stock NIF hanging from its Prn helper. The
caller owns visibility/materials; this cannot create a prop in the native FO4
worn phase or touch the input lock.
"""
from dataclasses import dataclass
from importlib import import_module
import json
from math import isfinite
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from mathutils import Matrix
import numpy as np

from owned_worn_body import _read_shapes
from transition_glove_fixture import _skin
from verify_donors import load_decoder


GLOVE_PATH = "meshes/characters/_male/lefthandpipboyglove.nif"
PROP_PATH = "meshes/pipboy3000/pipboyarm.nif"
ATTACH = "Bip01 L ForeTwist"
_NAMES = ("LeftHandPipBoyGlove:0", "LeftHandPipBoyGlove:1")


@dataclass(frozen=True)
class Part:
    vertices: np.ndarray
    triangles: np.ndarray
    uv: np.ndarray
    skin: tuple = ()


def _part(p, f, u, skin=()):
    p, f, u = np.asarray(p, dtype=np.float64), np.asarray(f), np.asarray(u, dtype=np.float64)
    n = len(p)
    if (p.shape != (n,3) or u.shape != (n,2) or not n or f.ndim != 2 or f.shape[1] != 3
            or not len(f) or f.dtype.kind not in "iu" or f.min() < 0 or f.max() >= n
            or not np.isfinite(p).all() or not np.isfinite(u).all()):
        raise ValueError("Malformed native Pip-Boy part geometry or chart")
    return Part(p, f.astype(np.intp), u, skin)


def _load_gloves(fnv, tool, addon, stage):
    load_decoder(addon)
    nif = import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon/"NiflyDLL.dll"))
    path = stage/"fnv-pipboy-glove.nif"
    subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",GLOVE_PATH,path],
                   check=True,capture_output=True,timeout=60)
    out = {}
    for g,count in zip(_read_shapes(nif,path,_NAMES,needs_bind=True),(508,524),strict=True):
        if g["v"].shape != (count,3):
            raise ValueError(f"Unsupported original glove shape {g['name']}")
        influences = []
        coverage = np.zeros(count)
        for joint,weights in g["w"].items():
            ids, w = zip(*weights)
            ids, w = np.array(ids,dtype=np.intp), np.array(w,dtype=np.float64)
            ib = np.asarray(g["ib"][joint],dtype=np.float64)
            if (not joint.startswith(("Bip01 L ", "Bip01 LUpArm")) or ib.shape != (4,4)
                    or not np.isfinite(ib).all() or not np.isfinite(w).all()
                    or w.min() < 0 or ids.min() < 0 or ids.max() >= count
                    or len(set(ids)) != len(ids)):
                raise ValueError(f"Invalid Pip-Boy glove bind {joint}")
            coverage[ids] += w
            influences.append((joint, ib, ids, w))
        if not np.allclose(coverage,1.,atol=.002,rtol=0.):
            raise ValueError("Malformed original Pip-Boy glove skin weights")
        out[g["name"]] = _part(g["v"],g["f"],g["uv"],tuple(influences))
    return out


def _local(obj):
    rot = np.asarray(obj["rotation"], dtype=np.float64).reshape(3,3)
    t = np.asarray(obj["translation"], dtype=np.float64)
    s = obj["scale"]
    if (not .9999 < s < 1.0001 or t.shape != (3,) or not np.isfinite(t).all()
            or not np.allclose(rot.T@rot,np.eye(3),rtol=0.,atol=1e-5)
            or not abs(np.linalg.det(rot)-1) < 1e-5):
        raise ValueError("Unsafe stock Pip-Boy NIF node basis")
    out = np.eye(4)
    out[:3,:3] = rot*s
    out[:3,3] = t
    return out


def _triangulate(strips, lengths):
    out = []
    for strip,n in zip(strips,lengths,strict=True):
        if len(strip) != n:
            raise ValueError("Malformed native prop triangle strip")
        for i,(a,b,c) in enumerate(zip(strip,strip[1:],strip[2:])):
            # The parity of degenerate connector triangles still changes winding.
            if len({a,b,c}) == 3:
                out.append((b,a,c) if i%2 else (a,b,c))
    return out


def _read_props(doc):
    blocks = doc["blocks"]
    if doc.get("schema") != "fnv.nif.decode/1" or doc.get("roots") != [0]:
        raise ValueError("Unexpected native Pip-Boy NIF document")
    root = blocks[0]["fields"]
    tags = [blocks[i]["fields"]["string_data"] for i in root["extra_data"]
            if blocks[i]["type"]=="NiStringExtraData" and blocks[i]["fields"].get("name")=="Prn"]
    if root["name"] != "PipBoyArm" or tags != [ATTACH]:
        raise ValueError("Unsupported original Pip-Boy attachment")
    out, visit = {}, set()

    def walk(i,parent):
        if type(i) is not int or not 0 <= i < len(blocks) or i in visit:
            raise ValueError("Malformed Pip-Boy assembly hierarchy")
        visit.add(i)
        b = blocks[i]
        f = b["fields"]
        pose = parent@_local(f)
        if b["type"] == "NiNode":
            for child in f["children"]:
                if child != -1:
                    walk(child,pose)
        elif b["type"] == "NiTriStrips":
            g = blocks[f["data"]]
            if f["name"] in out or f["skin_instance"] != -1 or g["type"] != "NiTriStripsData":
                raise ValueError("Unsupported native Pip-Boy prop submesh")
            d = g["fields"]
            vertices = np.asarray(d["vertices"], dtype=np.float64)
            if vertices.shape != (d["num_vertices"],3):
                raise ValueError("Wrong original prop vertex count")
            out[f["name"]] = _part(vertices@pose[:3,:3].T+pose[:3,3],
                                   _triangulate(d["points"],d["strip_lengths"]),d["uv_sets"][0])
        else:
            raise ValueError(f"Unsupported stock prop node type {b['type']}")

    walk(0,np.eye(4))
    if len(out)!=19 or "PipBoyArm:0" not in out or len(out["PipBoyArm:0"].vertices)!=2218:
        raise ValueError("Unexpected native Pip-Boy device mesh roster")
    return out


def load_owned(fnv,tool,addon,scratch):
    fnv,tool,addon=(Path(x).resolve(strict=True) for x in (fnv,tool,addon))
    scratch=Path(scratch).absolute()
    archive=fnv/"Fallout - Meshes.bsa"
    if (not (fnv/"FalloutNV.esm").is_file() or not archive.is_file()
            or not scratch.is_dir() or scratch.resolve()!=scratch
            or scratch.is_relative_to(fnv.parent)
            or any((p/".git").exists() for p in (scratch,*scratch.parents))):
        raise ValueError("Use original New Vegas input and isolated scratch")
    with TemporaryDirectory(prefix="f4pa-native-pipboy-",dir=scratch) as d:
        glove=_load_gloves(fnv,tool,addon,Path(d))
    doc=json.loads(subprocess.check_output([tool,"nif","decode","--schema",
                   tool.parent/"schemas/nif",archive,"--path",PROP_PATH],
                   timeout=60))
    return glove,_read_props(doc)


def _mount(first,last,fraction,ground):
    a,q,s=first.decompose()
    b,r,t=last.decompose()
    if (not all(isfinite(x) for x in (*a,*b,*q,*r,*s,*t,fraction,ground))
            or not 0. <= fraction <= 1.
            or max(abs(x-1.) for x in (*s,*t))>1e-5):
        raise ValueError("Expected a rigid native ForeTwist pose")
    p=a.lerp(b,fraction)
    p.z-=ground
    return np.array(Matrix.LocRotScale(p,q.slerp(r,fraction).normalized(),None),dtype=np.float64)


def pose_assembly(parts,first,last,fraction,ground,*,palm_delta=None):
    """Apply the same world pose as the procedural hand, preserving the splits.

    Pass only FNV-owned transition poses. Never use this preview alongside the
    bare left-hand draw, and do not reparent the device under the palm.
    The optional existing skin correction is for both glove halves only;
    it is not a bone offset and must not move the rigid armband.
    """
    glove,prop=parts
    mount=_mount(first[ATTACH],last[ATTACH],fraction,ground)
    delta=np.zeros(3) if palm_delta is None else np.asarray(palm_delta,dtype=np.float64)
    if delta.shape!=(3,) or not np.isfinite(delta).all() or np.linalg.norm(delta)>2.:
        raise ValueError("Invalid local Pip-Boy glove seam translation")
    hands={}
    for n,p in glove.items():
        points,_=_skin(p.vertices,p.skin,[first,last])
        v=points[0]+(points[1]-points[0])*fraction
        v[:,2]-=ground
        hands[n]=v+delta
    body={n:p.vertices@mount[:3,:3].T+mount[:3,3] for n,p in prop.items()}
    return {"glove":hands,"device":body,"attachment":mount}
