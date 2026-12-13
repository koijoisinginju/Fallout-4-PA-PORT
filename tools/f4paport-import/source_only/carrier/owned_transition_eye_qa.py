# SPDX-License-Identifier: GPL-3.0-or-later
"""Source-native rigid FNV transition eye buffers. Scratch QA only."""
from argparse import ArgumentParser
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import subprocess
import sys

sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parent))
import numpy as np
from owned_components_qa import MARKER,PENDING,_location,_ordinary,_read_json,_write_once,canonical,digest
from owned_cuff_pose_preview import cuff_polygon_normals
from owned_worn_head import _nif_matrix
from owned_worn_eye_line import _EYES,_eye_local_center
from courier_transition_driver import evaluate

TICKS=tuple(range(504))+tuple(range(918,1159))
N=49
F=81
LOOPS=3*F
B=len(TICKS)*N*24
SLOTS={"mesh-09":_EYES[0],"mesh-10":_EYES[1]}
QA="owned-transition-eye-qa.json"


def triangles(data):
    out=[]
    strips=data["points"]
    lens=data["strip_lengths"]
    if (data["num_strips"]!=len(lens) or len(strips)!=len(lens) or
            not all(len(s)==l and type(l) is int and l>=3 for s,l in zip(strips,lens,strict=True))
            or sum(len(s)-2 for s in strips)!=data["num_triangles"]):
        raise ValueError("Malformed old FNV eye strip clock")
    for s in strips:
        if any(type(p) is not int or not 0<=p<N for p in s):
            raise ValueError("Eye strip index outside original topology")
        for i,(a,b,c) in enumerate(zip(s,s[1:],s[2:])):
            if len({a,b,c})==3:
                out.append((a,c,b) if i&1 else (a,b,c))
    if len(out)!=F or len({p for f in out for p in f})!=N:
        raise ValueError("Unexpected original eye mesh")
    return tuple(out)


def read_owned(fnv,tool,scratch,name,hash_):
    archive=fnv/"Fallout - Meshes.bsa"
    if not (fnv/"FalloutNV.esm").is_file():
        raise ValueError("Select the installed base FNV")
    member=f"meshes/characters/head/{name.lower()}.nif"
    with TemporaryDirectory(prefix="owned-native-eye-shape-",dir=scratch) as tmp:
        f=Path(tmp)/"eye.nif"
        subprocess.run([tool,"bsa","extract",archive,member,f],capture_output=True,timeout=60,check=True)
        if not 0<f.stat().st_size<=32768 or digest(f.read_bytes())!=hash_:
            raise ValueError("Not the validated supported FNV eye donor")
        doc=json.loads(subprocess.check_output(
            [tool,"nif","decode","--schema",tool.parent/"schemas/nif",f],timeout=60))
    c=_eye_local_center(doc,name)
    b=doc["blocks"]; root=b[0]["fields"]
    shape=b[next(i for i in root["children"] if i>=0)]["fields"]
    d=b[shape["data"]]["fields"]
    tri=triangles(d)
    uv,=d["uv_sets"]
    uv=np.asarray(uv,dtype="<f4")
    raw=np.asarray(d["vertices"],dtype="<f4")
    M=np.asarray(_nif_matrix(root),dtype=float)@np.asarray(_nif_matrix(dict(shape,scale=1.)),dtype=float)
    geom=raw@(M[:3,:3]*float(shape["scale"])).T+M[:3,3]
    if (geom.shape!=(N,3) or uv.shape!=(N,2) or not np.isfinite(geom).all()
            or not np.isfinite(uv).all() or np.linalg.norm(geom.mean(0)-c)>2e-6):
        raise ValueError("Eye vertex/UV or its original head attachment differs")
    normals=cuff_polygon_normals(geom,tri)
    return geom,normals,uv,tri,{"archive":archive.name,"member":member,"nif_sha256":hash_,"rigid_bone":"Bip01 Head"}


def validate(tri,uv,poses):
    faces=np.frombuffer(tri,dtype="<u4").reshape(F,7)
    tex=np.frombuffer(uv,dtype="<f4").reshape(LOOPS,2)
    arr=np.frombuffer(poses,dtype="<f4").reshape(len(TICKS),N,6)
    if (len(poses)!=B or faces[:,:3].max()>=N
            or np.any(faces[:,:3]==np.roll(faces[:,:3],1,axis=1))
            or not np.array_equal(faces[:,3:6],np.arange(LOOPS).reshape(F,3))
            or np.any(faces[:,6]!=0) or not np.isfinite(tex).all()
            or np.any(abs(tex)>32.) or not np.isfinite(arr).all()
            or np.any(abs(arr[...,:3])>256.)
            or np.max(abs(np.linalg.norm(arr[...,3:],axis=-1)-1.))>2e-5):
        raise ValueError("Invalid native eye wire buffers")
    return faces,tex,arr


def build(fnv,fo4,tool,addon,scratch):
    frames=tuple(1+t*.5 for t in TICKS)
    # The existing source transition clock holds the final furniture transform
    # through 252.5 while the face is still owned by the entry actor. In the
    # preview include_torso is needed to retain this actual head control.
    p,_=evaluate(fnv,fo4,tool,addon,scratch,frames,include_torso=True,include_head=True,guide_exit=True)
    mat=np.asarray([p[f]["head_pose"] for f in frames],dtype=np.float64)
    if np.max(abs(np.linalg.det(mat[:,:3,:3])-1.))>1e-5 or mat.shape!=(len(TICKS),4,4):
        raise ValueError("Unexpected native head pose orientation")
    room=mat[:,:3,:3]; shift=mat[:,:3,3]
    out={};sources={};stats={}
    for slot,(name,sha) in SLOTS.items():
        xyz,n,uv,tri,where=read_owned(fnv,tool,scratch,name,sha)
        f=np.asarray(tri,dtype="<u4")
        loops=np.arange(LOOPS,dtype="<u4").reshape(F,3)
        layout=np.column_stack((f,loops,np.zeros(F,dtype="<u4"))).astype("<u4")
        projected=uv[f].reshape(LOOPS,2)
        pos=np.einsum("tij,nj->tni",room,xyz,optimize=True)+shift[:,None,:]
        nr=np.einsum("tij,nj->tni",room,n,optimize=True)
        rows=np.concatenate((pos,nr),axis=-1).astype("<f4")
        data=(layout.tobytes(),projected.tobytes(),rows.tobytes())
        _,_,rt=validate(*data)
        local=np.einsum("tij,tni->tnj",room,rt[...,:3]-shift[:,None,:],optimize=True)
        err=float(np.linalg.norm(local-xyz[None,:,:],axis=-1).max())
        if err>1e-4 or not np.array_equal(rt[502],rt[503]):
            raise ValueError("A source eye detached or eye ownership drifted at 252.5")
        stats[slot]={"anchor_local_error":err,"vertices":N,"polygons":F,"pose_rows":len(TICKS)}
        out.update({f"{slot}.{ext}":v for ext,v in zip(("tri","uv","p6"),data,strict=True)})
        sources[slot]=where
    return out,sources,stats


def create(root,fnv,fo4,tool,addon,scratch):
    _location(root,(fnv.parent,fo4.parent))
    _location(scratch,(fnv.parent,fo4.parent))
    _ordinary(scratch,directory=True)
    if root.exists():
        raise ValueError("Use an unused private QA output")
    blob,src,stats=build(fnv,fo4,tool,addon,scratch)
    info={"schema":"F4PAPORT.owned-transition-eyes-qa/v1","installable":False,
          "legacy_handoff_complete":False,"head_attached_to_authored_reference":False,
          "donor":src,"tracks":stats,"ticks":list(TICKS),
          "files":{k:{"sha256":digest(v),"size":len(v)} for k,v in blob.items()}}
    root.mkdir()
    _write_once(root/MARKER,canonical(PENDING))
    stage=root/"qa-payload"
    stage.mkdir()
    for k,v in blob.items():
        _write_once(stage/k,v)
    _write_once(root/QA,canonical(info))
    if canonical(_read_json(root/MARKER))!=canonical(PENDING) or canonical(_read_json(root/QA))!=canonical(info):
        raise ValueError("On-disk diagnostic eye documentation changed")
    for slot in SLOTS:
        rows=tuple((stage/f"{slot}.{ext}").read_bytes() for ext in ("tri","uv","p6"))
        if rows!=tuple(blob[f"{slot}.{ext}"] for ext in ("tri","uv","p6")):
            raise ValueError("On-disk eye wire differs from installed-source output")
        validate(*rows)
    return {"receipt":digest(canonical(info)),"payload":sum(map(len,blob.values())),"tracks":stats}


def main(argv):
    p=ArgumentParser(description=__doc__)
    for n in ("out","fnv","fo4","tool","addon","scratch"):
        p.add_argument("--"+n,type=Path,required=True)
    a=p.parse_args(argv)
    print("OWNED_TRANSITION_EYE_QA",json.dumps(create(a.out,a.fnv,a.fo4,a.tool,a.addon,a.scratch),
                                               sort_keys=True),flush=True)
if __name__=="__main__":
    main(sys.argv[sys.argv.index("--")+1:])
