# SPDX-License-Identifier: GPL-3.0-or-later
"""Owned-only mesh-19 full worn tick numerical simulation. Writes JSON proof, no geometry or assets."""
from argparse import ArgumentParser
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import json,re,sys
sys.dont_write_bytecode=True
import numpy as np
from mathutils import Matrix

V,J=1529,29
FIRST,LAST=504,917
TICKS=tuple(range(FIRST,LAST+1))
LIMIT=6e-5
LEGACY_LIMIT=2e-5
NAME="owned-dynamic-body-bind-simulation.json"
SCHEMA="F4PAPORT.owned-dynamic-body-bind-simulation/v1"
BLOCKED=("SOURCE-BODY-METAL-CLEARANCE-AND-NECK",
         "COMPLETE-PAIRED-HANDOFFS-AND-TRANSITION-FACE",
         "LIVE-HEAD-MATERIAL-TINT-AND-ATTACHMENT",
         "LIVE-AND-CACHED-MOTION-PARITY",
         "INDEPENDENT-PRODUCTION-RECEIPT-AND-PREPARE")

def imports(source):
    sys.path.insert(0,str(source))
    from owned_worn_body import build_owned_body
    from owned_worn_clock import OwnedWornClock
    from owned_dynamic_elbow_preview import OwnedDynamicElbow,ease
    from procedural_worn_elbow import compute_elbow
    from owned_cuff_pose_preview import cuff_polygon_normals
    from owned_components_qa import MARKER,PENDING,_ordinary,_location,_read_json,_write_once,canonical
    from prepare_inputs import PA,read_gnrl
    return locals()

def checked_source(x,ids,weight,inv):
    if x.shape!=(V,3) or weight.shape!=(V,J) or inv.shape!=(J,4,4) or len(ids)!=J:
        raise ValueError("Incorrect original-body mesh/weight/inverse-bind dimensions")
    if len(set(n.lower() for n in ids))!=J or any(not re.fullmatch(r"[A-Za-z0-9_]+",n) for n in ids):
        raise ValueError("Wrong or ambiguous original weighted native name")
    if (not all(np.isfinite(a).all() for a in (x,weight,inv)) or
          np.any(weight<0.) or np.any(weight>1.) or
          np.max(abs(weight.sum(axis=1,dtype=np.float32)-1.))>1.e-6):
        raise ValueError("Malformed original normalized weights, vertices, or inverse bind")
    if not np.allclose(inv[:,3,:],(0,0,0,1),rtol=0,atol=1.e-6) or np.any(np.linalg.det(inv[:,:3,:3])<=1.e-8):
        raise ValueError("Reflected, singular or non-affine inverse bind")

def native_maps(ids,pose,inv,*,runtime):
    p={name.lower():m for name,m in pose.items()}
    if len(p)!=len(pose) or any(n.lower() not in p for n in ids):
        raise ValueError("Missing/ambiguous exact weighted joint in native pose")
    base=[p[n.lower()] for n in ids]
    if runtime:
        h=[]
        for w in base:
            t,q,_=w.decompose()
            h.append(Matrix.LocRotScale(t,q.normalized(),None))
        a=np.asarray(h,dtype=np.float32)@inv.astype(np.float32,copy=False)
    else:
        a=np.asarray(base,dtype=float)@inv.astype(float,copy=False)
    if not np.isfinite(a).all() or np.any(np.linalg.det(a[:,:3,:3])<=1.e-8):
        raise ValueError("Invalid affine weighted-pose map")
    return a

def blend_serial(weight,maps):
    # Runtime accumulates original finite positive weights in bone order.
    # Do not infer an all-hardware exact FMA result from this numerical replay.
    d=maps.dtype
    A=np.zeros((V,3,3),dtype=d)
    t=np.zeros((V,3),dtype=d)
    for i,m in enumerate(maps):
        w=weight[:,i].astype(d,copy=False)
        A+=w[:,None,None]*m[:3,:3]
        t+=w[:,None]*m[:3,3]
    if not np.isfinite(A).all() or not np.isfinite(t).all() or np.any(np.linalg.det(A)<=1.e-8):
        raise ValueError("Singular/reflected blended native deformation")
    return A,t

def pos(A,t,x):
    return (A@x[...,None])[...,0]+t

def normalized(n):
    l=np.linalg.norm(n,axis=1)
    if not np.all(np.isfinite(l)&(l>1.e-8)):
        raise ValueError("A reference or posed normal is not usable")
    return n/l[:,None]

def bvec(A,t,world):
    return np.linalg.solve(A.astype(float),(world-t.astype(float))[...,None])[...,0].astype("<f4")

def error(A,t,bind,target):
    d=np.linalg.norm(pos(A,t,bind)-target,axis=1)
    i=int(np.argmax(d))
    if not np.isfinite(d[i]):raise ValueError("Nonfinite replay")
    return float(d[i]),i

def require_body_position(A,t,bind,target,limit=LIMIT):
    e,i=error(A,t,bind,target)
    if e>limit:
        raise ValueError(f"Position replay failed at vertex {i}: {e:.9f}")
    return e

def proof_persist(result,src,out,protected,replay):
    from owned_components_qa import MARKER,PENDING,_ordinary,_location,_read_json,_write_once,canonical
    _location(out,protected)
    if not replay:
        if out.exists():raise ValueError("Use a fresh local destination")
        out.mkdir()
        _write_once(out/MARKER,canonical(PENDING))
        _write_once(out/NAME,canonical(result))
    def read_check(folder,expected):
        _ordinary(folder,directory=True)
        entries={p.name:p for p in folder.iterdir()}
        if set(entries)!={MARKER,NAME}:raise ValueError("Unrecognized file or missing inhibit marker")
        for path in entries.values():_ordinary(path,directory=False)
        if canonical(_read_json(entries[MARKER]))!=canonical(PENDING):
            raise ValueError("Diagnostic marker is not fail-closed")
        raw=_read_json(entries[NAME])
        if canonical(raw)!=canonical(expected):
            raise ValueError("Numerical proof does not match owned inputs or attempts promotion")
    read_check(out,result)
    with TemporaryDirectory(prefix="body-bind-negative-",dir=src) as tmp:
        d=Path(tmp)
        (d/MARKER).write_bytes(canonical(PENDING));(d/NAME).write_bytes(canonical(result))
        for kind in ("marker-missing","mount-true","receipt-installable","foreign-asset"):
            for p in (d/MARKER,d/NAME,d/"candidate.cache"):
                if p.exists():p.unlink() # paths are fixed files in this owned private temp dir only
            if kind!="marker-missing":
                (d/MARKER).write_bytes(canonical({**PENDING,"mount_allowed":True} if kind=="mount-true" else PENDING))
            (d/NAME).write_bytes(canonical({**result,"installable":True} if kind=="receipt-installable" else result))
            if kind=="foreign-asset":(d/"candidate.cache").write_bytes(b"not acceptable")
            try:read_check(d,result)
            except ValueError:continue
            raise ValueError(f"Unsafe diagnostic input was not rejected: {kind}")
    print("SIM_ROSTER_GUARDS 4/4 <mount always prohibited>",flush=True)

def run(source,fo4,fnv,tool,addon,scratch,runtime,*,emit=None,setup=None,clock=None):
    h=imports(source)
    for p in (fo4,fnv,tool,addon,source):p.resolve(strict=True)
    h["_location"](scratch,(fo4.parent,fnv.parent));h["_ordinary"](scratch,directory=True)
    # Read the accepted consumer as source schema oracle only, never its output.
    auth={"source_runtime_contract":"f4paport.source-runtime/1"}
    with TemporaryDirectory(prefix="owned-dynamic-body-sim-",dir=scratch) as place:
        tmp=Path(place)
        b=h["build_owned_body"](fo4,fnv,tool,addon,tmp)
        if clock is None:clock=h["OwnedWornClock"](fo4,addon,first_step_swing=True)
        static,ep=h["compute_elbow"](b,clock,fo4,addon,tmp)
        if ep["vertices"]!=364 or ep["max_bind_delta"]>1.2:raise ValueError("Existing static elbow scope drifted")
        names=tuple(b["joints"])
        weights=np.asarray(b["weights"],dtype=np.float32)
        wt64=np.asarray(b["weights"],dtype=float)
        inv=np.asarray([b["armor_rest"][n].inverted() for n in names])
        original=np.asarray(b["vertices"],dtype=float)
        checked_source(original,names,weights,inv)
        if setup is not None:setup(b,names,weights,inv)
        native_elbow=h["OwnedDynamicElbow"](b)
        owns=np.asarray(native_elbow.active)|(np.linalg.norm(static,axis=1)>0.)
        digest_rows=sha256();digest_pose=sha256()
        stats={"position":(0.,None,None),"normal":(0.,None,None),"condition":(0.,None,None),
               "legacy_position_from_quantized_pose":(0.,None,None),"one_anchor_visible_shape_residual":(0.,None,None),
               "owned_qa_bind_departure":(0.,None,None)}
        exact=[]
        def stat(k,x,t,i):
            if x>stats[k][0]:stats[k]=(float(x),t,i)
        summary={}
        anchor_row=None
        tests={}
        try:
            for tick in TICKS:
                f=1.+tick*.5
                pose=clock.sample(f)
                M=native_maps(names,pose,inv,runtime=False)
                A64,t64=blend_serial(wt64,M)
                S,T=blend_serial(weights,native_maps(names,pose,inv,runtime=True))
                settle=h["ease"]((f-252.5)/6.5)*h["ease"]((459.5-f)/6.5)
                # Match 56 source f64 order before float32 cache/normal generation.
                native_source=np.asarray([pose[n.casefold()] for n in names])@inv
                linear=np.einsum("vj,jkl->vkl",wt64,native_source[:,:3,:3],optimize=True)
                trans=wt64@native_source[:,:3,3]
                straight=np.einsum("vij,vj->vi",linear,original+static*settle)+trans
                world,_=native_elbow.propose(straight,f)
                if not np.array_equal(world[~owns],straight[~owns]):
                    raise ValueError("Source elbow solver unexpectedly moves non-elbow skin")
                if tick in (504,916,917) and not np.array_equal(world,straight):
                    raise ValueError("Existing dynamic elbow changed a fixed handoff control")
                cond=np.linalg.cond(A64)
                ci=int(np.argmax(cond))
                stat("condition",cond[ci],tick,ci)
                if cond[ci]>8: raise ValueError("Existing exporter condition number guard failed")
                raw_legacy=bvec(A64,t64,world)
                e0,_=error(A64,t64,raw_legacy,world)
                if e0>LEGACY_LIMIT:
                    raise ValueError(f"Legacy-format quantization failed {tick}: {e0}")
                aligned=bvec(S,T,world)
                e,i=error(S,T,aligned,world)
                if e>LIMIT:
                    raise ValueError(f"Runtime-centered f32 proof failed at {tick}: {e}")
                stat("position",e,tick,i)
                if anchor_row is None:
                    anchor_row=aligned.copy()
                    ae=e
                    tests["first"]=(S.copy(),T.copy(),anchor_row.copy(),world.copy(),dict(pose))
                el,li=error(S,T,raw_legacy,world)
                stat("legacy_position_from_quantized_pose",el,tick,li)
                es,si=error(S,T,anchor_row,world)
                stat("one_anchor_visible_shape_residual",es,tick,si)
                delta=np.linalg.norm(aligned-anchor_row,axis=1)
                di=int(np.argmax(delta))
                stat("owned_qa_bind_departure",delta[di],tick,di)
                nn=np.asarray(h["cuff_polygon_normals"](world,b["faces"]),dtype=np.float32)
                bindnormal=normalized((S.transpose(0,2,1)@nn[...,None])[...,0])
                restored=normalized(np.linalg.solve(S.transpose(0,2,1),bindnormal[...,None])[...,0])
                normals=np.linalg.norm(restored-nn,axis=1)
                ni=int(np.argmax(normals));stat("normal",normals[ni],tick,ni)
                if normals[ni]>1.e-5:raise ValueError(f"Normal inverse/transposed proof failed: {tick}")
                if emit is not None:emit(tick,aligned,world,nn)
                digest_rows.update(aligned.tobytes())
                digest_pose.update(np.column_stack((world,nn)).astype("<f4").tobytes())
                exact.append(tick)
                if f in (253.,256.,265.,265.5,315.,335.,336.,383.,384.,459.,459.5):
                    summary[str(f)]=[e,es,float(delta[di])]
                if f in (265.,265.5):tests[str(f)]=(S,T,aligned,world,dict(pose))
        finally:
            native_elbow.close()
        if tuple(exact)!=TICKS or anchor_row is None:
            raise ValueError("Partial or reordered dynamic sample stream")
        A,T,Q,U,pose=tests["first"]
        bad_w=weights.copy();bad_w[0,0]=1.5
        bad_ib=inv.copy();bad_ib[0,0,:3]*=-1.
        redundant=names[0].upper() if names[0] in pose else names[0].lower().upper()
        Sx,Tx,Qx,Ux,px=tests["265.0"]
        Sy,Ty,Qy,Uy,py=tests["265.5"]
        alter=np.array(Q,copy=True);alter[-1,0]+=.005
        anchors={
            "wrong-dimensions":lambda:checked_source(original[:-1],names,weights,inv),
            "invalid-weights":lambda:checked_source(original,names,bad_w,inv),
            "singular-axes":lambda:checked_source(original,names,weights,bad_ib),
            "missing-driver":lambda:native_maps(names,{n:p for n,p in pose.items() if n.lower()!=names[0].lower()},inv,runtime=True),
            "ambiguous-driver":lambda:native_maps(names,{**pose,redundant:next(p for n,p in pose.items() if n.lower()==names[0].lower())},inv,runtime=True),
            "wrong-f253-row":lambda:require_body_position(A,T,alter,U),
            "wrong-phase-bind-row":lambda:require_body_position(Sx,Tx,Qy,Ux),
            "wrong-phase-pose":lambda:require_body_position(Sy,Ty,Qx,Ux),
        }
        rejected=[]
        for k,fn in anchors.items():
            try:fn()
            except ValueError:rejected.append(k)
            else:raise ValueError(f"Numerical false-proof guard did not reject {k}")
        # Track exactly the raw primary source members used by the main body-motion family.
        pathbody="meshes/actors/character/characterassets/malebody.nif"
        _,raw=next(h["read_gnrl"](fo4/"Fallout4 - Meshes.ba2",[pathbody]))
        auth["body_member_sha256"]=sha256(raw).hexdigest()
        names_arch=[f"{h['PA']}/characterassets/skeleton.hkx",f"{h['PA']}/animations/mt/stand_to_walk.hkx"]
        for k,v in h["read_gnrl"](fo4/"Fallout4 - Animations.ba2",names_arch):
            auth[k.rsplit('/',1)[1]+"_sha256"]=sha256(v).hexdigest()
    return {"schema":SCHEMA,"installable":False,"runtime_visual_parity":False,
            "release_geom_clearance":False,"contains_asset_bytes":False,
            "runtime_normal_behavior":"anchor-only fallback; paired cache needed for actual authored walk",
            "f32_runtime_note":"NumPy ordered f32 numerical simulation, not executed Rust/game",
            "input_runtime_contract":"1529x29, ticks 504..917; consumer loads 504 only for fallback",
            "blockers":list(BLOCKED),"source_proof":auth,"rows":len(exact),"first_tick":FIRST,"last_tick":LAST,
            "vertices":V,"bones":J,"private_witness_sha256":digest_rows.hexdigest(),
            "private_forward_positions_and_normals_sha256":digest_pose.hexdigest(),
            "worst_value_tick_index":stats,"f253_anchor_f32_max":ae,"protected_controls":summary,
            "numeric_rejection_tests":rejected,"guarded_geometry":"native plus previously qualified local elbow only"}

if __name__=="__main__":
    ap=ArgumentParser(description=__doc__)
    ap.add_argument("mode",choices=("create-proof","replay-proof"))
    for arg in ("source","fo4","fnv","tool","addon","scratch","runtime","out"):ap.add_argument("--"+arg,type=Path,required=True)
    args=ap.parse_args(sys.argv[sys.argv.index("--")+1:])
    result=run(args.source,args.fo4,args.fnv,args.tool,args.addon,args.scratch,args.runtime)
    proof_persist(result,args.scratch,args.out,(args.fo4.parent,args.fnv.parent,args.source),args.mode=="replay-proof")
    print("OWNED_DYNAMIC_BODY_BIND_SIM "+json.dumps(result,sort_keys=True),flush=True)
