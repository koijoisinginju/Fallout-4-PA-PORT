# SPDX-License-Identifier: GPL-3.0-or-later
"""Matched arm cache/bind/f253 anchor experiment, not a package.

No approved scene, old package, existing QA output, or runtime activation is
an input. Includes only mesh-18/20 and does not stand in for the fitted body.
"""
from argparse import ArgumentParser
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import re
import sys

sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parent))
from mathutils import Matrix, Quaternion, Vector
import numpy as np
from owned_components_qa import MARKER, PENDING, _location, _ordinary, _pairs, _read_json, _reject_constant, _write_once, canonical, digest
from owned_static_native_bind_qa import SLOTS, anchor, mesh_rows
from owned_worn_hand_pose_preview import read_owned_hands, generate_hands, validate_hands_rows
from owned_cuff_pose_preview import NativeCuffSkin, generate, validate_rows
from owned_cuff_wire_preview import encode_owned_cuff_wire, inspect_cuff_wire
from native_worn_cuffs import load_native_cuff_inputs
from owned_cuff_pose_qa import _model_basis, _basis
from owned_worn_clock import OwnedWornClock

RECEIPT="owned-matched-arm-carrier-qa.json"
ASSETS={"mesh-18":"BaseMaleHands_reduced:0","mesh-20":"native cuff strips from frame.nif"}
ACTUAL_SLOTS={"mesh-18":(ASSETS["mesh-18"],2237,2,1,503),
              "mesh-19":("Courier underwear",1529,29,414,504),
              "mesh-20":(ASSETS["mesh-20"],106,4,1,504)}
ANCHOR_TICK=504
FRAMES=tuple(range(253,268))+(315,330,363)
MISSING=["mesh-19 full canonical body/bind", "mesh-00..17 and complete handoffs",
         "runtime activation and linked material/face/neck assets"]


def _runtime_contract(src):
    """Check actual accepted source, not copied constants or a package hash."""
    paths={
      "reader":src/"player_body/f4paport_v2_worn_skin.rs",
      "cache":src/"player_body/f4paport_v2_cache.rs",
      "anchor":src/"t45_wear/inner_skin.rs",
    }
    text={k:p.read_text(encoding="utf-8") for k,p in paths.items()}
    r=text["reader"]
    found={s:(asset,int(nv),int(nb),int(nr),int(tick)) for s,asset,nv,nb,nr,tick in
           re.findall(r'\("(mesh-\d+)",\s*"([^"]+)",\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+)\)',r)}
    if found!=ACTUAL_SLOTS:
        raise ValueError("Runtime ABI3 skin slots changed; inspect them, don't adapt blindly")
    limits={name:float(val) for name,val in
            re.findall(r'const (HAND_ANCHOR_ERROR|ANCHOR_ERROR): f32 = ([^;]+);',r)}
    fields=re.search(r'struct Track\s*\{([^}]+)\}',r)
    expected_fields={"nvert","nbone","stored_rows","ticks","bones",
                     "weight_file","inverse_bind_file","position_file"}
    end="first_tick..=917"
    if (not fields or set(re.findall(r'(\w+):',fields.group(1)))!=expected_fields
            or limits!={"ANCHOR_ERROR":6e-5,"HAND_ANCHOR_ERROR":1e-4}
            or "const ANCHOR_TICK: u32 = 504;" not in r or end not in r):
        raise ValueError("Runtime ABI3 descriptor, tick or anchor bound changed")
    required={
       "reader":('approved_scene_sha256 != SCENE','index.tracks.len() != SLOTS.len()',
                 'Mat4::from_cols_array(row.try_into().ok()?).transpose()',
                 "shape.geo.sample(f64::from(ANCHOR_TICK), &mut p6).ok()?",
                 'weights.iter().sum::<f32>() - 1.).abs() > 1e-6',
                 "anchor.transpose() * evaluated","current.inverse().transpose() * bind"),
       "cache":('F4PAPORT-local-v2.json','approved-f4paport-scene.json',
                'h.handoffs.get("252")?.len()!=12','h.handoffs.get("459")?.len()!=10'),
       "anchor":('frames.len() != 18','r.len() != 110','for f in 253..=267',
                 'walk.native_frame[15]','walk.native_frame[48]',' > 0.04',
                 ' < 0.9999976','Mat4::from_rotation_translation(Quat::from_array(p.1).normalize()',
                 'f4paport_v2_worn_skin::ready(&bind)?')
    }
    if any(not all(q in text[k] for q in must) for k,must in required.items()):
        raise ValueError("The runtime path or trust checks changed")
    return {k:digest(p.read_bytes()) for k,p in paths.items()}


def wire_anchor(m):
    t,q,_=m.decompose()
    v=np.asarray(t,dtype="<f4");r=np.asarray((q.x,q.y,q.z,q.w),dtype="<f4")
    if not np.isfinite(v).all() or abs(v).max()>256 or not .999<np.linalg.norm(r)<1.001:
        raise ValueError("Invalid canonical native control")
    return [v.tolist(),r.tolist()]


def _decode_pose(sequence):
    result={}
    for name,(t,q) in sequence.items():
        if not (name and name==name.casefold()):
            raise ValueError("Malformed canonical native pose key")
        v=np.asarray(t,dtype="<f4");r=np.asarray(q,dtype="<f4")
        if v.shape!=(3,) or r.shape!=(4,) or not np.isfinite(v).all() or abs(v).max()>256 or not .999<np.linalg.norm(r)<1.001:
            raise ValueError("Malformed canonical native control")
        x,y,z,w=map(float,r)
        quat=Quaternion((w,x,y,z)).normalized()
        result[name]=(Vector(v),quat)
    return result


def _check_native_anchor_table(controls,donors):
    if set(controls)!={str(i) for i in FRAMES}:
        raise ValueError("Expected the exact 18 closed-anchor controls")
    values={f:_decode_pose(r) for f,r in controls.items()}
    common=set(values["253"])
    if len(common)!=110 or any(set(r)!=common for r in values.values()) or not all(set(d)==common for d in donors.values()):
        raise ValueError("Expected the same 110 native nodes at every control")
    minimum=1.;distance=0.
    for name in common:
        correction=values["315"][name][1].inverted()@donors[315][name][1]
        for f in (315,330,363):
            p,r=values[str(f)][name]
            donor_t,donor_r=donors[f][name]
            distance=max(distance,(p-donor_t).length)
            minimum=min(minimum,abs((r@correction).dot(donor_r)))
    if distance>.04 or minimum<.9999976:
        raise ValueError("Native three-reference rotation/translation calibration failed")
    matrices={k:np.asarray(Matrix.LocRotScale(v,q,None),dtype="<f4") for k,(v,q) in values["253"].items()}
    return matrices,{"donor_position_max":distance,"donor_rotation_abs_dot_min":minimum}


def _normal_anchor(bones,weights,bind,joints,rendered_normal):
    # Same rule as the Rust anchor path: transpose, then inverse transpose.
    matrices=np.stack([joints[b.casefold()]@ib for b,ib in zip(bones,bind,strict=True)])
    blend=np.zeros((len(weights),3,3),dtype="<f4")
    for m,w in zip(matrices,weights.T,strict=True):
        blend+=m[:3,:3][None,:,:]*w[:,None,None]
    ns=(blend.transpose(0,2,1)@rendered_normal[...,None])[...,0]
    norm=np.linalg.norm(ns,axis=1,keepdims=True)
    if not np.isfinite(ns).all() or np.any(norm<1e-8):
        raise ValueError("Invalid trailed normal at native anchor")
    ns/=norm
    forwards=(np.linalg.inv(blend).transpose(0,2,1)@ns[...,None])[...,0]
    forwards/=np.linalg.norm(forwards,axis=1,keepdims=True)
    err=float(np.max(np.linalg.norm(forwards-rendered_normal,axis=1)))
    if not np.isfinite(err) or err>3e-6:
        raise ValueError("Fitted normal disagrees with the actual source cache")
    return err


def _track(slot):
    n,b,start,limit=SLOTS[slot]
    return {"asset_id":ASSETS[slot],"role":"courier-worn","nvert":n,"nbone":len(b),
            "stored_rows":1,"ticks":list(range(start,918)),"bones":list(b),
            "weight_file":f"{slot}.w32","inverse_bind_file":f"{slot}.ib32","position_file":f"{slot}.bp32",
            "samples":f"{slot}.p6","topology":f"{slot}.tri","uv":f"{slot}.uv"}


def _read_slot(slot,track,blob,matrices):
    if track!=_track(slot):
        raise ValueError("Invalid ABI3 diagnostic slot/count/name/ticks")
    n,b,start,limit=SLOTS[slot]
    w,ib,bp=(np.frombuffer(blob[track[key]],dtype="<f4").reshape(shape)
             for key,shape in (("weight_file",(n,len(b))),("inverse_bind_file",(len(b),4,4)),("position_file",(n,3))))
    geom=blob[track["samples"]]
    if slot=="mesh-18":
        rows=validate_hands_rows(geom,918-start)
        tri=np.frombuffer(blob[track["topology"]],dtype="<u4").reshape(1326,7)
        uv=np.frombuffer(blob[track["uv"]],dtype="<f4").reshape(3978,2)
        if (tri[:,:3].max()>=n or not np.array_equal(tri[:,3:6],np.arange(3978).reshape(-1,3))
                or not np.all(tri[:,6]==0) or not np.isfinite(uv).all()
                or np.any(np.abs(uv)>50)):
            raise ValueError("Invalid native hand geometry packet")
    else:
        rows=validate_rows(geom,918-start)
        inspect_cuff_wire(blob[track["topology"]],blob[track["uv"]])
    sample=rows[ANCHOR_TICK-start]
    return {"position_error":anchor(slot,b,w,ib,bp,matrices,sample[:,:3]),
            "normal_round_trip_error":_normal_anchor(b,w,ib,matrices,sample[:,3:]),
            "posed_rows":len(rows),"anchor_cache_row":ANCHOR_TICK-start,"anchor_limit":limit}


def _verify_product(index,blob,donors,basis):
    # Receipt has its own QA namespace, so no incomplete tree can be loaded as
    # the current ABI3 scene. Both explicit QA acceptance and real loader blockers are kept.
    if (index["installable"] is not False or index["tracks"].keys()!=SLOTS.keys()
            or index["missing"]!=MISSING or index["model_basis"]!=basis
            or index["schema"]!="F4PAPORT.owned-matched-arm-carrier-qa/v1"):
        raise ValueError("Not a non-mountable source-derived two-slot QA receipt")
    _basis(basis)
    matrices,dproof=_check_native_anchor_table(index["closed_frame_rig"],donors)
    if index["payload"]!={k:{"size":len(v),"sha256":digest(v)} for k,v in blob.items()}:
        raise ValueError("Arm paths/hash/bytes differ from linked receipt")
    expected={t[n] for t in index["tracks"].values() for n in
              ("weight_file","inverse_bind_file","position_file","samples","topology","uv")}
    if set(blob)!=expected or len(expected)!=12:
        raise ValueError("Unexpected linked file names or omitted slot records")
    return {"donor_fit":dproof,"slots":{s:_read_slot(s,t,blob,matrices) for s,t in index["tracks"].items()},
            "runtime_required_slots":list(ACTUAL_SLOTS),"mounting_test":"not-run-intentionally-incomplete"}


def create(root,scratch,fo4,fnv,tool,addon,runtime,*,clock=None,emit_carriers=None):
    _location(root,(fo4.parent,fnv.parent))
    _location(scratch,(fo4.parent,fnv.parent))
    _ordinary(scratch,directory=True)
    if root.exists():
        raise ValueError("Use an unused private QA destination")
    runtime_proof={"source_runtime_contract":"f4paport.source-runtime/1"}
    with TemporaryDirectory(prefix="matched-native-carrier-",dir=scratch) as work:
        work=Path(work)
        hands,hsrc=read_owned_hands(fo4,addon,work)
        cuff_doc,csrc=load_native_cuff_inputs(fo4,addon,work,elbow_extension=True)
        cuff=NativeCuffSkin(cuff_doc)
        if clock is None:clock=OwnedWornClock(fo4,addon,first_step_swing=True)
        controls={str(f):{k:wire_anchor(m) for k,m in clock.sample(f).items()} for f in FRAMES}
        donors={f:{k:m.decompose()[:2] for k,m in zip(
                    clock.names,clock._world(clock.motion["armor_walk"][f-315]),strict=True)}
                for f in (315,330,363)}
        basis=_model_basis(fo4,fnv,tool,addon,work)
        static=mesh_rows(hands,cuff)
        cuff_main,cuff_edge,cuff_proof=generate(clock,cuff_doc)
        if emit_carriers is not None:emit_carriers(hands=hands,cuff_edge=cuff_edge,cuff_proof=cuff_proof)
        pose={
            "mesh-18":(*hands.wire(),generate_hands(clock,hands)),
            "mesh-20":(*encode_owned_cuff_wire(cuff_doc),cuff_main),
        }
    blob={}
    for s in SLOTS:
        for ext,a in zip(("w32","ib32","bp32"),static[s],strict=True):
            blob[f"{s}.{ext}"]=np.asarray(a,dtype="<f4").tobytes()
        for ext,res in zip(("tri","uv","p6"),pose[s],strict=True):
            blob[f"{s}.{ext}"]=res
    index={"schema":"F4PAPORT.owned-matched-arm-carrier-qa/v1","installable":False,
           "closed_frame_rig":controls,"tracks":{s:_track(s) for s in SLOTS},
           "source":{"mesh-18":hsrc,"mesh-20":csrc},"model_basis":basis,"runtime_source_sha256":runtime_proof,
           "missing":MISSING,"payload":{k:{"size":len(v),"sha256":digest(v)} for k,v in blob.items()}}
    _verify_product(index,blob,donors,basis)
    root.mkdir()
    _write_once(root/MARKER,canonical(PENDING))
    sub=root/"qa-payload"
    sub.mkdir()
    for name,data in blob.items():
        _write_once(sub/name,data)
    _write_once(root/RECEIPT,canonical(index))
    for f in sub.iterdir():
        _ordinary(f,directory=False)
    disk_blob={f.name:f.read_bytes() for f in sub.iterdir()}
    path=root/RECEIPT
    _ordinary(path,directory=False)
    # 18*110 two-vector records exceed the mini-manifest's 64 KiB bound.
    # Use the actual ABI3 worn bind descriptor's separate 512 KiB cap.
    with path.open("rb") as f:
        raw=f.read((512<<10)+1)
    if not raw or len(raw)>(512<<10):
        raise ValueError("Native anchor descriptor exceeds the ABI3 limit")
    disk_index=json.loads(raw,object_pairs_hook=_pairs,parse_constant=_reject_constant)
    if (len(tuple(root.iterdir()))!=3 or canonical(_read_json(root/MARKER))!=canonical(PENDING)
            or canonical(disk_index)!=canonical(index)):
        raise ValueError("Unexpected on-disk receipt or inhibit marker")
    proof=_verify_product(disk_index,disk_blob,donors,basis)
    proof["receipt_sha256"]=digest(canonical(index))
    proof["bytes"]=sum(map(len,blob.values()))
    return proof,index,blob,donors,basis


def main(argv):
    import json
    parser=ArgumentParser(description=__doc__)
    for n in ("out","fo4","fnv","tool","addon","scratch","runtime"):
        parser.add_argument("--"+n,type=Path,required=True)
    a=parser.parse_args(argv)
    proof,*_=create(a.out,a.scratch,a.fo4,a.fnv,a.tool,a.addon,a.runtime)
    print("OWNED_MATCHED_ARM_CARRIER_QA",json.dumps(proof,sort_keys=True),flush=True)

if __name__=="__main__":
    main(sys.argv[sys.argv.index("--")+1:])
