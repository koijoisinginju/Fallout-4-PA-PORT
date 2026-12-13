# SPDX-License-Identifier: GPL-3.0-or-later
"""Isolated candidate serialization for the two static native skin binds.

Uses installed inputs only. Never emits activation index, scene receipt, ESP,
dynamic body bind or a mounted package. The accepted package is not an input.
"""
from argparse import ArgumentParser
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import sys
import numpy as np
from mathutils import Matrix, Vector

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
from owned_components_qa import MARKER,PENDING,_location,_ordinary,_read_json,_write_once,canonical,digest
from owned_cuff_pose_preview import CUFF_BONES,NativeCuffSkin,cuff_polygon_normals
from owned_worn_hand_pose_preview import HAND_BONES,read_owned_hands
from native_worn_cuffs import load_native_cuff_inputs
from owned_worn_clock import OwnedWornClock

RECEIPT="owned-static-native-bind-qa.json"
SLOTS={"mesh-18":(2237,HAND_BONES,503,1e-4),"mesh-20":(106,CUFF_BONES,504,6e-5)}
END=917


def mesh_rows(hands,cuffs):
    wh=np.zeros((len(hands.xyz),len(HAND_BONES)),dtype="<f4")
    for i,(n,vertices,m) in enumerate(hands.skin):
        assert n==HAND_BONES[i]
        wh[vertices,i]=1.
    return {
        "mesh-18":(wh,np.asarray([m for _,_,m in hands.skin],dtype="<f4"),hands.xyz),
        "mesh-20":(cuffs.weights[...,0].T,np.asarray([cuffs.bind[n] for n in CUFF_BONES],dtype="<f4"),cuffs.xyz),
    }


def _validate(slot,bones,weights,bind,positions):
    count,roster,_,_=SLOTS[slot]
    if list(bones)!=list(roster):
        raise ValueError(f"{slot}: wrong native bone roster or order")
    if ((weights.shape,bind.shape,positions.shape)!=((count,len(roster)),(len(roster),4,4),(count,3))
            or not all(np.isfinite(x).all() for x in (weights,bind,positions))
            or np.any(weights<0.) or np.any(weights>1.)
            or np.max(abs(weights.sum(axis=1,dtype=np.float32)-1.))>1e-6):
        raise ValueError(f"{slot}: invalid size, vertex or native skin weights")
    if (not np.allclose(bind[:,3,:],(0.,0.,0.,1.),atol=1e-6,rtol=0.)
            or np.any(np.linalg.det(bind[:,:3,:3])<=1e-8)):
        raise ValueError(f"{slot}: invalid inverse bind affine matrix")


def mount_matrices(pose):
    # Runtime builds the closed anchor from independent f32 translation and
    # quaternion, rather than retaining Blender's chain of matrix products.
    q={}
    for name,m in pose.items():
        t,r,_=m.decompose()
        q[name.casefold()]=np.asarray(Matrix.LocRotScale(t,r.normalized(),None),dtype="<f4")
    return q


def anchor(slot,bones,weights,bind,bp,pose,expected):
    _validate(slot,bones,weights,bind,bp)
    full={n.casefold():m for n,m in pose.items()}
    if len(full)!=len(pose) or any(n.casefold() not in full for n in bones):
        raise ValueError(f"{slot}: missing or ambiguous f253 control")
    a=np.zeros((len(bp),3,3),dtype="<f4")
    t=np.zeros_like(bp,dtype="<f4")
    for n,ib,w in zip(bones,bind,weights.T,strict=True):
        m=full[n.casefold()]@ib
        if not np.isfinite(m).all() or np.linalg.det(m[:3,:3])<=1e-8:
            raise ValueError(f"{slot}: invalid f253 skin map")
        a+=m[None,:3,:3]*w[:,None,None]
        t+=m[None,:3,3]*w[:,None]
    if np.min(np.linalg.det(a))<=1e-8:
        raise ValueError(f"{slot}: singular f253 blended skin")
    diff=np.linalg.norm((a@bp[...,None])[...,0]+t-expected,axis=1)
    at=int(np.argmax(diff)); maximum=float(diff[at])
    if not np.isfinite(maximum) or maximum>SLOTS[slot][3]:
        raise ValueError(f"{slot}: f253 position error {maximum:.9f} at vertex {at}")
    return maximum


def source_artifacts(fo4,addon,scratch):
    hands,hsrc=read_owned_hands(fo4,addon,scratch)
    cuff_data,csrc=load_native_cuff_inputs(fo4,addon,scratch,elbow_extension=True)
    cuffs=NativeCuffSkin(cuff_data)
    pose=OwnedWornClock(fo4,addon,first_step_swing=True).sample(253.)
    expected={"mesh-18":hands.sample(pose)[:,:3],
              "mesh-20":cuffs.sample(pose,cuff_polygon_normals)[:,:3]}
    f32=mount_matrices(pose)
    records=mesh_rows(hands,cuffs)
    assets={}
    proof={}
    for slot,(w,ib,bp) in records.items():
        v,roster,start,limit=SLOTS[slot]
        maximum=anchor(slot,roster,w,ib,bp,f32,expected[slot])
        files={}
        for suffix,table in (("w32",w),("ib32",ib),("bp32",bp)):
            name=f"{slot}.{suffix}"
            data=np.asarray(table,dtype="<f4").tobytes()
            assets[name]=data
            files[name]={"bytes":len(data),"sha256":digest(data)}
        proof[slot]={"nvert":v,"nbone":len(roster),"store_rows":1,
                     "joints":list(roster),"first_tick":start,"last_tick":END,
                     "files":files,"source_f32_anchor_error":maximum,"limit":limit}
    return assets,proof,records,(f32,expected),{"mesh-18":hsrc,"mesh-20":csrc}


def read_arrays(root,slot):
    n,bones,_,_=SLOTS[slot]
    return tuple(np.frombuffer((root/f"{slot}.{ext}").read_bytes(),dtype="<f4").reshape(shape)
                 for ext,shape in (("w32",(n,len(bones))),("ib32",(len(bones),4,4)),("bp32",(n,3))))


def verify(root,fo4,addon,scratch):
    for p in (root,scratch):
        _ordinary(p,directory=True)
    if canonical(_read_json(root/MARKER))!=canonical(PENDING):
        raise ValueError("Missing inhibit marker")
    with TemporaryDirectory(prefix="owned-static-bind-verify-",dir=scratch) as w:
        assets,proof,_,(f32,expected),src=source_artifacts(fo4,addon,Path(w))
    if {p.name for p in root.iterdir()}!={MARKER,RECEIPT,*assets}:
        raise ValueError("Non-ABI diagnostic directory or unexpected production files")
    for name,blob in assets.items():
        f=root/name
        _ordinary(f,directory=False)
        if f.stat().st_size!=len(blob) or f.read_bytes()!=blob:
            raise ValueError(f"{name}: bytes not reproducible from owned inputs")
    meta={"schema":"F4PAPORT.owned-static-native-bind-qa/v1","installable":False,
          "dynamic_body_bind_included":False,"runtime_parity_proven":False,"source":src,"tracks":proof}
    if canonical(_read_json(root/RECEIPT))!=canonical(meta):
        raise ValueError("Wrong source-input-only static bind receipt")
    for slot in SLOTS:
        anchor(slot,SLOTS[slot][1],*read_arrays(root,slot),f32,expected[slot])
    return proof


def create(root,fo4,addon,scratch):
    _location(root,(fo4.parent,))
    _location(scratch,(fo4.parent,))
    _ordinary(scratch,directory=True)
    if root.exists():
        raise ValueError("Use an unused private QA destination")
    with TemporaryDirectory(prefix="owned-static-bind-created-",dir=scratch) as w:
        assets,proof,_,_,src=source_artifacts(fo4,addon,Path(w))
    root.mkdir()
    _write_once(root/MARKER,canonical(PENDING))
    for name,data in assets.items():
        _write_once(root/name,data)
    meta={"schema":"F4PAPORT.owned-static-native-bind-qa/v1","installable":False,
          "dynamic_body_bind_included":False,"runtime_parity_proven":False,"source":src,"tracks":proof}
    _write_once(root/RECEIPT,canonical(meta))
    return verify(root,fo4,addon,scratch)


def main(argv):
    parser=ArgumentParser(description=__doc__)
    parser.add_argument("mode",choices=("create","verify"))
    for n in ("out","fo4","addon","scratch"):
        parser.add_argument("--"+n,type=Path,required=True)
    a=parser.parse_args(argv)
    report=(create if a.mode=="create" else verify)(a.out,a.fo4,a.addon,a.scratch)
    print("OWNED_STATIC_BINDS_QA",json.dumps(report,sort_keys=True),flush=True)

if __name__=="__main__":
    main(sys.argv[sys.argv.index("--")+1:])
