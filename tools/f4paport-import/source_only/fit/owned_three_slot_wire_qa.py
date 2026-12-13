# SPDX-License-Identifier: GPL-3.0-or-later
"""Matched three-slot owned ABI3 wire proof. Explicitly noninstallable."""
from argparse import ArgumentParser
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import sys

sys.dont_write_bytecode=True
import numpy as np

HERE=Path(__file__).resolve().parent
NAME="owned-matched-body-and-arm-wire-qa.json"
SCHEMA="F4PAPORT.owned-three-slot-wire-qa/v1"
EXTS={"weight_file":"w32","inverse_bind_file":"ib32","position_file":"bp32",
      "samples":"p6","topology":"tri","uv":"uv"}
ORDER=("mesh-18","mesh-19","mesh-20")
BODY_LOOPS=8012
BODY_TRIS=2688
LIMIT=6e-5
PRODUCTION_BLOCKERS=("21-linked-body/transition/whole-face-families","entry-f252/exit-f459-full-handoffs",
 "body-normal-clearance-and-collar","complete-material-slot/skin-tone-provenance",
 "real-release-receipt/runtime-basis","validated-clean-Prepare/Play")

def boot(input):
    sys.path[:0]=[str(HERE),str(input.arms),str(input.static),str(input.source)]
    import owned_components_qa as safety
    import owned_matched_arm_carrier_qa as arm
    import owned_family_aggregate_qa as aggregate
    import run_owned_body_partial_qa as oldbody
    import owned_dynamic_body_provider as body
    from owned_worn_clock import OwnedWornClock
    return safety,arm,aggregate,oldbody,body,OwnedWornClock

def known_decoder(runtime,safety,arm):
    # Source-only oracle. Do not accept production scene metadata or emit it.
    found=arm._runtime_contract(runtime)
    mesh=runtime/"player_body/f4paport_v2_mesh.rs"
    text=mesh.read_text(encoding="utf8")
    required=('m.topology != format!("{key}.tri")','m.uv != format!("{key}.uv")',
      'm.samples != format!("{key}.p6")','m.materials.len()>8',
      'a.meshes.len()!=21','(transitions,worn,early_hands)!=(11,10,1)',
      'doc.triangle_count*28','doc.uv_count*8','checked_mul(24)','128*1024*1024',
      '0.95..=1.05','v.abs()>10000.','if dt>1','closed_hands_begin_tick != 503')
    if not all(x in text for x in required):raise ValueError("Original accepted mesh decoder changed")
    return {**found,"mesh":safety.digest(mesh.read_bytes())}

def body_wires(part):
    polys,uvs=part["faces"],part["uv"]
    if len(polys)!=2662 or len(polys)!=len(uvs):raise ValueError("Wrong installed native body layout")
    loops=[];rows=[]
    for face,coordinates in zip(polys,uvs,strict=True):
        if len(face) not in (3,4) or len(face)!=len(coordinates) or len(set(face))!=len(face):
            raise ValueError("Invalid original body face/UV")
        p=len(loops);loops.extend(coordinates)
        for k in range(1,len(face)-1):
            rows.append((int(face[0]),int(face[k]),int(face[k+1]),p,p+k,p+k+1,0))
    if len(rows)!=BODY_TRIS or len(loops)!=BODY_LOOPS:raise ValueError("Installed layout does not fit ABI3 slot")
    return {"mesh-19.tri":np.asarray(rows,dtype="<u4").tobytes(),
            "mesh-19.uv":np.asarray(loops,dtype="<f4").tobytes()}

def body_track(body,names):
    return {"asset_id":"Courier underwear","role":"courier-worn","nvert":body.V,"nbone":body.J,
            "stored_rows":414,"ticks":list(body.TICKS),"bones":list(names),
            **{k:f"mesh-19.{ext}" for k,ext in EXTS.items()}}

def table(blobs,safety):
    return {k:{"size":len(v),"sha256":safety.digest(v)} for k,v in sorted(blobs.items())}

def read_body(t,blobs,body,aggregate,clock,anchor):
    # Exact byte layout: asymmetric hand/body bind counts are not inferable
    # from file sizes alone; validate tick-504 anchor indices and all body pairs.
    if set(t)!=set(("asset_id","role","nvert","nbone","stored_rows","ticks","bones",*EXTS)):
        raise ValueError("Wrong QA-owned mesh-19 descriptor")
    if t!=body_track(body,t["bones"]):
        raise ValueError("Wrong ABI3 body path, row identity or role")
    v,j=body.V,body.J
    buffers={}
    for field,shape in (("weight_file",(v,j)),("inverse_bind_file",(j,4,4)),
                       ("position_file",(414,v,3)),("samples",(414,v,6))):
        raw=blobs[t[field]]
        if len(raw)!=np.prod(shape)*4:raise ValueError("Wrong source ABI3 body blob length")
        q=np.frombuffer(raw,dtype="<f4").reshape(shape)
        if not np.isfinite(q).all():raise ValueError("Nonfinite ABI3 body blob")
        buffers[field]=q
    W,I,B,P=[buffers[k] for k in ("weight_file","inverse_bind_file","position_file","samples")]
    aggregate._check_triangle_wire(blobs[t["topology"]],blobs[t["uv"]],BODY_TRIS,v,BODY_LOOPS)
    ns=(P[...,3:]**2).sum(axis=2,dtype=np.float32)
    if np.max(abs(P[...,:3]))>10000 or np.any((ns<.95)|(ns>1.05)):
        raise ValueError("Body pose is not a valid F4PAPORT six-float stream")
    body.checked_source(B[0],t["bones"],W,I)
    # Same canonical f253 closed rig as the verified two incumbent arm slots.
    da={n:h for n,h in anchor.items()}
    if any(n.casefold() not in da for n in t["bones"]):raise ValueError("Combined f253 map lacks native body joint")
    H=np.asarray([da[n.casefold()] for n in t["bones"]],dtype=np.float32)@I
    A,T=body.blend_serial(W,H)
    anchor_row=t["ticks"].index(504)
    e0=body.require_body_position(A,T,B[anchor_row],P[anchor_row,:,:3])
    n=P[anchor_row,:,3:]
    bind_n=body.normalized((A.transpose(0,2,1)@n[...,None])[...,0])
    restore=body.normalized(np.linalg.solve(A.transpose(0,2,1),bind_n[...,None])[...,0])
    en=float(np.max(np.linalg.norm(restore-n,axis=1)))
    if en>3e-6:raise ValueError("Body anchor inverse-transposed normal failed")
    worst=(0.,504,0)
    f263=None
    for tick in body.TICKS:
        i=tick-504
        S,T=body.blend_serial(W,body.native_maps(t["bones"],clock.sample(1.+tick*.5),I,runtime=True))
        e,k=body.error(S,T,B[i],P[i,:,:3])
        if e>LIMIT:raise ValueError(f"Body cache/bind tick {tick} mismatched {e:.9f}: not the paired source")
        worst=max(worst,(e,tick,k))
        if tick==524:f263=e
    # Validate Shape::sample behavior across the closed boundary; this is a
    # decoder replay, not an active body draw. Hands alone start at tick 503.
    inbetween=sample(t["ticks"],P,504.5)
    interp=(P[0,:,:3]+(P[1,:,:3]-P[0,:,:3])*np.float32(.5))
    if not np.array_equal(inbetween[:,:3],interp):
        raise ValueError("Wrong isolated subframe blend")
    for q in (503.,917.5,918.):
        try:sample(t["ticks"],P,q)
        except ValueError:continue
        raise ValueError("The body crossed the hidden tick gap")
    return {"anchor_cache_row":anchor_row,"position_error":e0,"normal_roundtrip":en,
            "paired_rows":414,"f263_error_u":f263,"max_position_error_tick_vertex":worst,"visible_domain_only":True},P

def sample(ticks,p,t):
    if not np.isfinite(t):raise ValueError("Invalid wire tick")
    k=int(np.searchsorted(ticks,t,side="left"))
    if k==len(ticks):raise ValueError("Pose outside visibility")
    if ticks[k]==t:return p[k]
    if k==0 or ticks[k]-ticks[k-1]>1:raise ValueError("Pose crossed hidden gap")
    u=np.float32((t-ticks[k-1])/(ticks[k]-ticks[k-1]))
    out=p[k-1]+(p[k]-p[k-1])*u
    normals=out[:,3:]
    n=np.sqrt((normals**2).sum(1))
    good=n>.001
    normals[good]/=n[good,None]
    normals[~good]=(p[k-1 if u<.5 else k][~good,3:])
    return out

def expected_index(controls,basis,tracks,wire,link,origin,safety):
    return {"schema":SCHEMA,"complete":False,"mount_allowed":False,"installable":False,
            "runtime_visual_parity":False,"qualified_body_material_slots":False,
            "no_old_package_or_scene_input":True,"source":origin,"known_abi3_loader_source":link,
            "geometry_scope":"source native body plus checked elbow operators only; no collision claim",
            "blockers":list(PRODUCTION_BLOCKERS),"sparse_56_is_not_full_body":True,
            "closed_frame_rig":controls,"model_basis":basis,"tracks":tracks,"payload":table(wire,safety)}

def receipt_check(index,wire,reference,safety):
    if set(wire)!={f"{s}.{x}" for s in ORDER for x in EXTS.values()}:
        raise ValueError("Foreign asset, missing shape, or unsupported production payload")
    if index!=expected_index(reference["closed_frame_rig"],reference["model_basis"],reference["tracks"],
        wire,reference["known_abi3_loader_source"],reference["source"],safety):
        raise ValueError("False mount, unsupported manifest/ABI identity, or rehashed descriptor mismatch")

def limited(path,safety):
    with path.open("rb") as f:
        raw=f.read((512<<10)+1)
    if not raw or len(raw)>512<<10:
        raise ValueError("Oversized native anchor descriptor")
    return json.loads(raw,object_pairs_hook=safety._pairs,parse_constant=safety._reject_constant)

def validate_physical_56(root,P,sparse,aggregate):
    families=aggregate.BODY_FILES
    originals={k:(root/k).read_bytes() for k in families}
    if set(originals)!=set(families):raise ValueError("wrong distinct patch-56 body role")
    aggregate._check_triangle_wire(originals["source-body-preview.tri"],originals["source-body-preview.uv"],
                                   BODY_TRIS,1529,BODY_LOOPS)
    source=originals["source-body-selected-poses.p6"]
    aggregate._check_pose_wire(source,13,1529)
    if originals["source-body-preview.tri"]!=sparse["mesh-19.tri"] or originals["source-body-preview.uv"]!=sparse["mesh-19.uv"]:
        raise ValueError("Existing patch-56 sparse body must share source topology and UV")
    sparse_map=[round(2*(f-1.))-504 for f in aggregate.BODY_FRAME_SET]
    Q=np.frombuffer(source,dtype="<f4").reshape(13,1529,6)
    e=float(np.max(np.linalg.norm(Q[:,:,:3]-P[sparse_map,:,:3],axis=2)))
    n=float(np.max(np.linalg.norm(Q[:,:,3:]-P[sparse_map,:,3:],axis=2)))
    if e>3e-5 or n>3e-6:
        rr,iv=np.unravel_index(np.argmax(np.linalg.norm(Q[:,:,3:]-P[sparse_map,:,3:],axis=2)),(13,1529))
        raise ValueError(f"Independent sparse pose/normal guard: {e}, {n}, frame={aggregate.BODY_FRAME_SET[rr]}, vertex={iv}")
    return source,{"mapped_independent_sparse_controls":len(sparse_map),"pos_max":e,"normal_max":n,
                     "original_sparse_not_full":True,"topology_uv_byte_identical":True}

def replay(args):
    safety,arm,aggregate,oldbody,body,clock_class=boot(args)
    protected=(args.fo4.parent,args.fnv.parent,args.source)
    safety._location(args.scratch,protected);safety._ordinary(args.scratch,directory=True)
    safety._location(args.out,protected)
    runtime=args.runtime
    link=known_decoder(runtime,safety,arm)
    from owned_cuff_pose_preview import cuff_polygon_normals
    stamp={}
    def emit_setup(b,names,w,ib):
        stamp.update(names=tuple(names),wire=body_wires(b),parts={"mesh-19.w32":w.astype("<f4").tobytes(),"mesh-19.ib32":ib.astype("<f4").tobytes()},
                bind=[],geometry=[],faces=b["faces"])
    def emit(t,b,p,n):
        if t!=504+len(stamp["bind"]):raise ValueError("Source tick order lost before serialization")
        stamp["bind"].append(b.astype("<f4",copy=False).tobytes())
        p=p.astype("<f4")
        render_normals=cuff_polygon_normals(p,stamp["faces"])
        stamp["geometry"].append(np.column_stack((p,render_normals)).astype("<f4").tobytes())
    with TemporaryDirectory(prefix=".regenerated-two-arm-one-body-",dir=args.scratch) as tmp:
        tmp=Path(tmp)
        # No earlier staged QA artifacts are read, including the existing 58 proof;
        # regenerate directly from actual owned data with its unchanged code.
        _,arms,ab,donors,basis=arm.create(tmp/"arms",tmp,args.fo4,args.fnv,args.tool,args.addon,runtime)
        bsim=body.run(args.source,args.fo4,args.fnv,args.tool,args.addon,tmp,
            runtime/"player_body/f4paport_v2_worn_skin.rs",emit=emit,setup=emit_setup)
        if len(stamp["bind"])!=414 or len(stamp["geometry"])!=414:
            raise ValueError("Missing body source rows")
        bfiles={**stamp["wire"],**stamp["parts"],"mesh-19.bp32":b"".join(stamp["bind"]),
                 "mesh-19.p6":b"".join(stamp["geometry"])}
        # Old sparse checks use 56's original code independently, not carved from
        # the new body data. All temporary game bits are private and removed by scope.
        oldbody.generate(args.fo4,args.fnv,args.tool,args.addon,tmp,tmp/"sparse")
        witness=np.frombuffer(bfiles["mesh-19.p6"],dtype="<f4").reshape(414,1529,6)
        short,aggregation=validate_physical_56(tmp/"sparse",witness,bfiles,aggregate)
    source_proof={"arms":arms["source"],"body_source_primary":bsim["source_proof"],"sparse_cross_check":aggregation}
    bodydoc=body_track(body,stamp["names"])
    tracks={**arms["tracks"],"mesh-19":bodydoc}
    blob={**ab,**bfiles}
    index=expected_index(arms["closed_frame_rig"],basis,tracks,blob,link,source_proof,safety)
    anchor,ds=arm._check_native_anchor_table(arms["closed_frame_rig"],donors)
    clock=clock_class(args.fo4,args.addon,first_step_swing=True)
    def read_numeric(receipt,data,anchor_=anchor):
        receipt_check(receipt,data,index,safety)
        kk={s:arm._read_slot(s,receipt["tracks"][s],data,anchor_) for s in ("mesh-18","mesh-20")}
        item,P=read_body(receipt["tracks"]["mesh-19"],data,body,aggregate,clock,anchor_)
        return {**kk,"mesh-19":item}
    if args.mode=="create":
        read_numeric(index,blob)
        if args.out.exists():raise ValueError("Diagnostic output must be fresh")
        args.out.mkdir()
        safety._write_once(args.out/safety.MARKER,safety.canonical(safety.PENDING))
        p=args.out/"qa-wire"
        p.mkdir()
        for file,raw in blob.items():safety._write_once(p/file,raw)
        safety._write_once(args.out/NAME,safety.canonical(index))
    def read_files(root=args.out):
        safety._ordinary(root,directory=True)
        if {p.name for p in root.iterdir()}!={safety.MARKER,NAME,"qa-wire"}:
            raise ValueError("Production or unknown path in inhibited QA root")
        for base in (root/safety.MARKER,root/NAME):safety._ordinary(base,directory=False)
        if safety._read_json(root/safety.MARKER)!=safety.PENDING:raise ValueError("QA must refuse a mount")
        manifest=limited(root/NAME,safety)
        if manifest!=index:raise ValueError("Disk descriptor differs from fresh owned source")
        child=root/"qa-wire"
        safety._ordinary(child,directory=True)
        if {p.name for p in child.iterdir()}!=set(blob):raise ValueError("Unrecognized or missing wire blob")
        actual={}
        for p in child.iterdir():
            safety._ordinary(p,directory=False)
            if p.stat().st_size!=len(blob[p.name]):raise ValueError("Wrong on-disk source wire byte count")
            sample=p.read_bytes()
            if sample!=blob[p.name]:raise ValueError("On-disk blob not freshly reproduced from owned inputs")
            actual[p.name]=sample
        return read_numeric(manifest,actual)
    proof=read_files()

    disk_negatives={}
    with TemporaryDirectory(prefix=".own-mount-negative-",dir=args.scratch) as directory:
        test=Path(directory)
        (test/"qa-wire").mkdir()
        (test/NAME).write_bytes(safety.canonical(index))
        (test/safety.MARKER).write_bytes(safety.canonical({**safety.PENDING,"mount_allowed":True}))
        try:read_files(test)
        except ValueError as e:disk_negatives["false-disk-marker"]=str(e)
        else:raise ValueError("False marker accepted on disk")
        (test/safety.MARKER).write_bytes(safety.canonical(safety.PENDING))
        (test/"approved-v2-cache.json").write_bytes(b"{}")
        try:read_files(test)
        except ValueError as e:disk_negatives["foreign-production-file"]=str(e)
        else:raise ValueError("Production file accepted by QA disk read")

    def mutation(name):
        ind=deepcopy(index);changed=dict(blob);aa=anchor
        if name=="old-13-body-cache":
            changed["mesh-19.p6"]=short
        elif name=="transposed-native-body-inverse":
            M=np.frombuffer(changed["mesh-19.ib32"],dtype="<f4").reshape(body.J,4,4)
            changed["mesh-19.ib32"]=M.transpose(0,2,1).copy().tobytes()
        elif name=="wrong-closed-body-row":
            B=changed["mesh-19.bp32"];L=body.V*12
            changed["mesh-19.bp32"]=B[24*L:25*L]+B[L:]
        elif name=="repeated-f253-body-in-place-of-full":
            changed["mesh-19.bp32"]=changed["mesh-19.bp32"][:body.V*12]*414
        elif name=="later-body-bind-row-swapped":
            B=bytearray(changed["mesh-19.bp32"]);L=body.V*12
            B[24*L:25*L],B[25*L:26*L]=B[25*L:26*L],B[24*L:25*L]
            changed["mesh-19.bp32"]=bytes(B)
        elif name=="different-native-f253-chest":
            aa=dict(anchor);k="chest"
            aa[k]=aa[k].copy();aa[k][0,3]+=.1
        elif name=="nan-in-rehashed-body-position":
            B=bytearray(changed["mesh-19.p6"]);B[4:8]=np.float32(np.nan).tobytes()
            changed["mesh-19.p6"]=bytes(B)
        elif name=="wrong-topology-material-index":
            B=bytearray(changed["mesh-19.tri"]);B[24:28]=(1).to_bytes(4,"little")
            changed["mesh-19.tri"]=bytes(B)
        elif name=="shared-arm-body-blob-name":
            ind["tracks"]["mesh-19"]["weight_file"]="mesh-18.w32"
        elif name=="wrong-body-first-visible-tick":
            ind["tracks"]["mesh-19"]["ticks"][0]=503
        elif name=="forged-installable":
            ind["installable"]=True
        elif name=="forged-outer-production-index":
            changed["approved-v2-cache.json"]=b"{}"
        else:raise AssertionError(name)
        ind["payload"]=table(changed,safety)
        return read_numeric(ind,changed,aa)

    failed={}
    for name in ("old-13-body-cache","transposed-native-body-inverse","wrong-closed-body-row",
                 "repeated-f253-body-in-place-of-full","later-body-bind-row-swapped","different-native-f253-chest",
                 "nan-in-rehashed-body-position","wrong-topology-material-index","shared-arm-body-blob-name",
                 "wrong-body-first-visible-tick","forged-installable","forged-outer-production-index"):
        try:mutation(name)
        except (ValueError,KeyError) as e:
            failed[name]=str(e)
        else:raise ValueError(f"Unsafe forged product was accepted: {name}")
    return {"schema":SCHEMA,"runtime_convention_not_executed":True,"no_mount":True,
          "legacy_matched_slots":proof,"matched_56_sparse_controls":aggregation,
          "three_native_donor_controls":ds,"numeric_failures_rejected":failed,"disk_failures_rejected":disk_negatives,
          "release_blockers":PRODUCTION_BLOCKERS,
          "receipt_sha256":safety.digest(safety.canonical(index)),
          "private_qa_blob_bytes":sum(map(len,blob.values())),"private_blob_count":len(blob)}

if __name__=="__main__":
    p=ArgumentParser(description=__doc__)
    p.add_argument("mode",choices=("create","verify"))
    for x in ("source","arms","static","fo4","fnv","tool","addon","scratch","runtime","out"):
        p.add_argument("--"+x,type=Path,required=True)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    print("OWNED_THREE_SLOT_WIRE_QA "+json.dumps(replay(a),sort_keys=True),flush=True)
