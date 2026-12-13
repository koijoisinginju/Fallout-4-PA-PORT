# SPDX-License-Identifier: GPL-3.0-or-later
"""Emit the versioned source-only local weighted head envelope; never mount it."""
import argparse
import json
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode = True
import numpy as np
from mathutils import Matrix

SOURCE = b"F4PHSR2\0"
HEAD = "b48c4ad89a78ec4819983e80d833c13f4ffe9ded3a2b13887ee371b385a05d97"
SLOTS1 = ("rigid_face", "Bip01 Spine2", "Bip01 L Clavicle", "Bip01 Neck1", "Bip01 Head", "Bip01 R Clavicle")
PAYLOAD = "weighted-head.f4ph.nvqa"
INDEX = "SOURCE-WEIGHTED-HEAD-WIRE.QA.json"


def check(g, msg):
    if not g:
        raise ValueError(msg)


def run(a):
    r=a.cohort.resolve(strict=True)
    work=(r/"final-native-work").resolve(strict=True)
    out=a.out.resolve()
    check(out.parent==r and out.name.startswith("inhibited-") and not out.exists() and
          not out.is_relative_to(a.fnv.resolve(strict=True).parent) and
          not any(k.name.casefold() in {"profiles","mods","saves",".git"} or (k/".git").exists()
                  for k in (out,*out.parents)), "Use a new isolated QA output only")
    from head_corridor_probe import (
        Common,StockSurfaces,SLOTS,span,transform,loops,source_head,
        read_owned_head_basis,read_owned_eye_centers,canonical,digest)
    import head_proxy_checks as qa
    from source_startup_pair_job import grab
    from owned_head_collar_clearance_qa import LAST_ENTRY,LAST_WORN

    def get(p): return json.loads(p.read_bytes())
    trans,skin,face=r/"frozen-carrier-work/transition",r/"reviewed-fit-witness",r/"frozen-carrier-work/worn-face"
    b=StockSurfaces(trans,skin,face)
    te=get(trans/"frozen-transition-wire.qa.json")
    sk=get(skin/"reviewed-clock-fitted-skin.qa.json")
    w=get(face/"reviewed-owned-worn-face-qa.json")
    E,e,eh=grab(r/"frozen-carrier-work/normalized-entry","entry")
    X,x,xh=grab(r/"frozen-carrier-work/normalized-exit","exit")
    check(E["basis_rows"]==X["basis_rows"]==b.basis and X["fresh_entry_carrier_receipt_sha256"]==eh and
          E["stock_joint_order"]==X["stock_joint_order"] and
          te["entry_carrier"]["sha256"]==eh and te["exit_carrier"]["sha256"]==xh and
          w["entry_a"]["receipt_sha256"]==E["source_conversion_stage_sha256"] and
          w["original_fo4_animations"]==sk["original_fo4_motion_members"] and
          w.get("qualification_clock_sha256")==sk.get("frozen_review_numerical_proof",{}).get("qualified_clock_sha256")=="2dee8b1aca9552c5ca44a8db044b0807afd2049416bca83654719db651ff8dab" and
          "first_step_swing" in w and w["first_step_swing"] is False,
          "Different source-owned installed-game cohort")
    names=E["stock_joint_order"]
    with TemporaryDirectory(prefix="owned-weighted-head-",dir=work) as p:
        d=Path(p)
        v,_,uv,tri,weights,asset=source_head(d,a.fnv,a.fnvtool,a.addon)
        stock,_=read_owned_head_basis(a.fnv,a.fnvtool,d,include_source_document=True)
        eyes=np.asarray(read_owned_eye_centers(a.fnv,a.fnvtool,d),float)
        # Preserve the stock original actor model's registered shape/bone offset;
        # this is calculated from the installed NIF, not after viewing a bake.
    check(asset["source_sha256"]==HEAD and len(v)==1211 and
          tuple(name for name,_,_,_ in weights)==SLOTS1[1:],
          "Unrecognized original weighted HeadMale identity")
    s0=np.asarray(Matrix(stock.bone).inverted()@Matrix(stock.shape),float)
    local=transform(s0,v)
    wk=np.zeros(len(v))
    for name,_,ids,p in weights:
        if name!="Bip01 Head":
            wk[ids]+=p
    _,first,_,__,rings=loops(local,tri)
    ring,=(first[i] for i in rings if len(i)==24 and np.max(local[first[i],0])<0.)
    check(np.all(wk[ring]>0.) and b.tri[2]==b.tri[11]==tuple(tuple(map(int,t)) for t in tri),
          "Skin or the locked source neck topology differs")
    c=Common(b,local,eyes,wk>0.,ring,.5)

    def node_basis(f):
        h=c.source_pose(f)
        if qa.native(f):
            return {n:s0 for n,_,_,_ in weights}
        q=qa.row(e,(f-1.)*2.) if f<253. else qa.row(x,(f-460.)*2.)
        return {n:np.linalg.inv(h)@q[names.index(n)]@ib for n,ib,_,_ in weights}

    blend=[]
    for i,(f0,_) in enumerate(c.edge):
        lam=c.info[i]["same_stock_skin_mix"]
        blend.append({n:(1.-lam)*s0+lam*m for n,m in node_basis(f0).items()})

    def encoded_row(f):
        p=c.result_pose(f)
        small,amount=span(f)
        n=node_basis(f)
        r=[p]
        for key,ib,_,_ in weights:
            o=n[key] if small is None else (1.-amount)*n[key]+amount*blend[small][key]
            r.append(p@o@np.linalg.inv(ib))
        check(np.max(abs(p[:3,:3].T@p[:3,:3]-np.eye(3)))<.000015,
              "Nonrigid eye/oral target")
        for m in r:
            qa.weights_to_vel(m)
        return np.asarray(r,dtype="<f4")

    def check_pose(f,r):
        total=np.zeros_like(v,dtype="<f4")
        for i,(_,ib,ids,wt) in enumerate(weights,1):
            R=r[i]@np.asarray(ib,dtype="<f4")
            total[ids]+=(np.asarray(v[ids],dtype="<f4")@R[:3,:3].T+R[:3,3])*wt.astype("<f4")[:,None]
        target=c.sample(f,2 if qa.native(f) else SLOTS[2])[0]
        return float(np.max(np.linalg.norm(total-target,axis=-1)))

    frames=qa.frames()
    wire=bytearray(struct.pack("<8sHH",SOURCE,1,len(frames)))
    err=0.
    for f in frames:
        p=encoded_row(f)
        # Serialize directly from the newly generated transforms, never by replacing
        # a prefix in F4PHQA1 or by copying any original NIF/EGM bytes.
        block=p[:,:3,:].astype("<f4").tobytes()
        n=np.repeat(np.eye(4,dtype="<f4")[None,:,:],6,axis=0)
        n[:,:3,:]=np.frombuffer(block,"<f4").reshape(6,3,4)
        err=max(err,check_pose(f,n))
        wire.extend(struct.pack("<B3xf",qa.phase(f),f))
        wire.extend(block)
    check(len(frames)==104 and len(wire)==30796 and err<.0008, "Runtime-shaped source half/quarter pose error")
    # Original procedural mount, not a sampled/cached motion. Verify it
    # against the same fresh source clock outside the entry blend.
    recipe=w.get("live_head_recipe")
    check(isinstance(recipe,dict) and set(recipe)=={"local_rigid_3x4","world_z"}, "Missing original continuous source Head attachment")
    local=np.eye(4); local[:3,:]=np.asarray(recipe["local_rigid_3x4"],dtype=np.float64)
    zz=float(recipe["world_z"])
    L=local[:3,:3]
    check(np.isfinite(local).all() and abs(np.linalg.det(L)-1)<1e-5 and np.max(abs(L.T@L-np.eye(3)))<1e-5
          and np.linalg.norm(local[:3,3])<12 and -12<zz<12, "Invalid original continuous source Head attachment")
    native=(r/"final-native-work/startup/native-startup.f4bind.nvqa").read_bytes()
    check(len(native)==55448 and native[:8]==b"F4PBSR1\0","Missing exact source-native bank")
    slot=13; at=8+(6*110+slot)*28 # f259, first unblended witnessed worn sample
    from mathutils import Quaternion,Vector
    x,y,z,qx,qy,qz,qw=struct.unpack_from("<7f",native,at)
    want=np.asarray(Matrix.LocRotScale(Vector((x,y,z)),Quaternion((qw,qx,qy,qz)).normalized(),None),float)@local
    want[2,3]+=zz
    e0=float(np.max(abs(want-encoded_row(259.)[0])))
    check(e0<.00012, "Continuous source Head attachment disagrees with authored f259")
    wire.extend(local[:3,:].astype("<f4").tobytes())
    wire.extend(struct.pack("<f",zz))
    check(len(wire)==30848,"Wrong typed continuous head length")
    links=[]
    for f,g in ((LAST_ENTRY,253.),(LAST_WORN,460.)):
        p0,p1=({i:c.sample(k,i if qa.native(k) else SLOTS[i])[0] for i in SLOTS} for k in (f,g))
        cuts={str(i):float(np.max(np.linalg.norm(p0[i]-p1[i],axis=1))) for i in p0}
        check(max(cuts.values())<.001,"Discrete source proxy owners do not match")
        links.append({"frame":g,"max_component_surface_jump_u":max(cuts.values()),
                      "per_face_role_u":cuts,"kind":"source-only stock independently generated actor envelopes"})
    report={
        "schema":"f4paport.owned-weighted-source-head-wire-qa/1","mount_allowed":False,"installable":False,
        "production_approved":False,"runtime_draw_bound":False,"legacy_receipt_present":False,
        "frame_count":len(frames),"stock_head_nif_sha256":HEAD,"joint_slot_order":list(SLOTS1),
        "paired_frozen_carriers":{"entry":eh,"exit":xh},"source_cohort_sha256":b.meta,
        "source_member_receipts":{"fo4_count":len(w["original_fo4_animations"]),
                                  "stock_fnv_member":"meshes/characters/head/headhuman.nif"},
        "original_recipe_sha256":{"source_producer":digest(Path(__file__).read_bytes()),
                                  "paired_phase_math":digest(Path(qa.__file__).read_bytes())},
        "same_source_startup_skin_match_sha256":b.meta["worn_skin"],
        "wire":{"bytes":len(wire),"file":PAYLOAD,"sha256":digest(wire)},
        "continuous_native_attachment_error_f259":e0,
        "stock_skin_readback_max_u":err,"source_stock_both_owner_cuts":links,
        "not_live":"Requires genuine spawned FaceGen mesh identity and complete active WornNative owner, no freeze at prior f459 fixture",
    }
    out.mkdir()
    with (out/"DO-NOT-MOUNT.txt").open("x",encoding="ascii") as f:
        print("Incomplete local weighted-head QA. Not a launcher package.",file=f)
    with (out/PAYLOAD).open("xb") as f:f.write(wire)
    check((out/PAYLOAD).read_bytes()==wire,"Written head source wire changed")
    with (out/INDEX).open("xb") as f:f.write(canonical(report))
    print("FRESH_WEIGHTED_SOURCE_HEAD_WIRE",digest(wire),err,links,digest(canonical(report)),flush=True)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("cohort","fnv","fnvtool","addon","out"):
        p.add_argument("--"+n,required=True,type=Path)
    p.add_argument("--import-dir",type=Path,action="append",required=True)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    sys.path[:0]=[str(x.resolve(strict=True)) for x in a.import_dir]
    run(a)
