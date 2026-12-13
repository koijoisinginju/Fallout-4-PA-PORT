
# SPDX-License-Identifier: GPL-3.0-or-later
"""Regenerate inhibited ABI3 body/hand/cuff streams on the reviewed source clock."""
from argparse import ArgumentParser
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import ast
import json
import sys

sys.dont_write_bytecode = True
from mathutils import Matrix, Quaternion, Vector
import numpy as np

CLOCK_SHA = "109715ac8a42a93cd44f4d0e282eab08d163beea1a089b51e504f77b2aef32f8"
REVIEW_SHA = "58462796b94987e03034211014deabe95a07cbe5c6aa53df6141808b70c110da"
EDGE = {"f252-mesh-18.p6": (18, None), "f459-mesh-18.p6": (18, 459),
        "f459-mesh-19.p6": (19, 459), "f459-mesh-20.p6": (20, 459)}
NV = {18:2237, 19:1529, 20:106}
DESCRIPTOR = "reviewed-clock-fitted-skin.qa.json"


def sig(raw):
    return sha256(raw).hexdigest()


def review_matches(clock, path):
    # The saved output of the frozen *source* generator is used only as an
    # independent check, never as the producer or as a motion-input file.
    raw = path.read_bytes()
    if sig(raw) != REVIEW_SHA:
        raise ValueError("Wrong reviewed startup source witness")
    doc = json.loads(raw)
    names, parents = doc["bones"], doc["parents"]
    if tuple(names) != clock.names or tuple(parents) != clock.parents or len(doc["rows"]) != 62:
        raise ValueError("Reviewed startup native hierarchy no longer matches")
    worst_p = worst_angle = 0.
    for idx, row in enumerate(doc["rows"]):
        poses = clock.sample(253. + idx)
        w = []
        for n, parent, (t,xyzw) in zip(names, parents,row,strict=True):
            x,y,z,r = xyzw
            m = Matrix.LocRotScale(Vector(t),Quaternion((r,x,y,z)),None)
            w.append(w[parent]@m if parent>=0 else m)
            a,b = poses[n],w[-1]
            worst_p = max(worst_p, (a.translation-b.translation).length)
            qa,qb = (p.to_quaternion() for p in (a,b))
            qe = qa.rotation_difference(qb)
            ang = min(qe.angle, abs(6.283185307179586-qe.angle))
            worst_angle = max(worst_angle, ang)
    if worst_p > .00025 or worst_angle > .00015:
        raise ValueError(f"Reviewed owner/clock differs: {worst_p}, {worst_angle}")
    return {"exact_frozen_witness_sha256": REVIEW_SHA, "verified_integer_frames":62,
            "max_world_position_u": worst_p, "max_world_rotation_rad":worst_angle}


def p6(b, n, rows):
    a = np.frombuffer(b,dtype="<f4").reshape(rows,n,6)
    if not np.isfinite(a).all() or np.max(abs(a[...,:3]))>10000.:
        raise ValueError("Invalid evaluated geometry")
    lengths = np.linalg.norm(a[...,3:],axis=-1)
    if np.min(lengths)<.974 or np.max(lengths)>1.025:
        raise ValueError("Invalid evaluated surface normal")
    return a


def edge_check(blob, skin_edges):
    report={}
    for path,(id,phase) in EDGE.items():
        p = p6(skin_edges[path],NV[id],65)
        land = p6(blob[f"mesh-{id}.p6"],NV[id],415 if id==18 else 414)
        if phase is None:
            if not np.all(p==p[0]) or not np.array_equal(p[0],land[0]) or not np.array_equal(p[-1],land[1]):
                raise ValueError("Early hand row does not connect to real closed native ForeArm1")
            idx=(0,1)
        else:
            if not np.array_equal(p[0],land[-2]) or not np.array_equal(p[32],land[-1]):
                raise ValueError(f"Boundary and main visible row differ: {path}")
            idx=(63,64)
        report[path]={"exact_half_frame_pairs":2, "retained_interval":"(252,253)" if phase is None else "[459,460)",
                      "main_row_indexes":list(idx)}
    return report


def main(opts):
    root=opts.source_root.resolve(strict=True)
    opts.source=root/"fit"
    opts.frozen=root/"worn"
    sys.path[:0]=[str(opts.source),str(opts.frozen),str(root/"donor")]
    import owned_components_qa as safe
    import owned_three_slot_wire_qa as previous
    import owned_matched_arm_carrier_qa as arm
    import owned_family_aggregate_qa as aggregate
    import owned_dynamic_body_provider as body
    import owned_f459_body_edge_qa as edge
    from owned_cuff_pose_preview import cuff_polygon_normals
    from owned_worn_clock import OwnedWornClock
    import raider_clock as raider_qual
    from owned_worn_hand_pose_preview import generate_handoffs
    from prepare_inputs import FURN,PA,worn_entries,read_gnrl

    orig=opts.frozen/"owned_worn_clock.py"
    stage=orig
    if (sig(orig.read_bytes())!=CLOCK_SHA or
        ast.dump(ast.parse(orig.read_text(encoding="utf8")))!=ast.dump(ast.parse(stage.read_text(encoding="utf8")))):
        raise ValueError("Producer does not use the same clock implementation as frozen source")
    control=OwnedWornClock(opts.fo4,opts.addon,first_step_swing=False)
    proof=review_matches(control,opts.review)
    candidate_file=Path(raider_qual.__file__)
    proof["role"]="legacy independent baseline, never new clock authorization"
    proof["qualified_clock_sha256"]=sig(candidate_file.read_bytes())
    if proof["qualified_clock_sha256"]!="2dee8b1aca9552c5ca44a8db044b0807afd2049416bca83654719db651ff8dab":
        raise ValueError("Wrong pinned Raider offline qualification rule")
    clock=raider_qual.RaiderClockQualification(opts.fo4,opts.addon)
    clock_source=[f"{b}/characterassets/skeleton.hkx" for b in (PA,FURN)]
    clock_source.extend(f"{FURN}/animations/{s}.hkx" for s in ("enterfromstand","exittostand"))
    clock_source.extend(worn_entries()[name] for name in clock.motion)
    clock_source.append(f"{PA}/animations/mt/idle.hkx")
    donors={name:sig(raw) for name,raw in read_gnrl(opts.fo4/"Fallout4 - Animations.ba2",clock_source)}
    if set(donors)!=set(clock_source):
        raise ValueError("Incomplete authoritative stock clock inputs")
    contract={"version":"f4paport.source-runtime/1"}
    edge_contract={}
    protected=(opts.fo4.parent,opts.fnv.parent,opts.source,opts.frozen)
    safe._location(opts.scratch,protected)
    safe._ordinary(opts.scratch,directory=True)
    safe._location(opts.out,protected)
    if opts.out.exists():
        raise ValueError("Use a new QA output folder")

    values={"p":[],"b":[]}
    captured={}
    def setup(part,names,w,ib):
        values.update(part=part,names=tuple(names),wire=previous.body_wires(part),
                      w=w.astype("<f4").tobytes(), ib=ib.astype("<f4").tobytes())
    def emit(t,bind_world,p,n):
        if t!=504+len(values["b"]):
            raise ValueError("Body visible timeline has a gap")
        values["b"].append(bind_world.astype("<f4").tobytes())
        p=p.astype("<f4")
        values["p"].append(np.column_stack((p,cuff_polygon_normals(p,values["part"]["faces"]))).astype("<f4").tobytes())

    with TemporaryDirectory(prefix="reviewed-source-",dir=opts.scratch) as t:
        tmp=Path(t)
        _,arms,arm_payload,donor_pose,basis=arm.create(tmp/"arms",tmp,opts.fo4,opts.fnv,opts.tool,opts.addon,
                                 None,clock=clock,emit_carriers=lambda **v:captured.update(v))
        print("REVIEWED_WORN_ARMS_COMPLETE",flush=True)
        sim=body.run(opts.source,opts.fo4,opts.fnv,opts.tool,opts.addon,tmp,
                     None,emit=emit,setup=setup,clock=clock)
        print("REVIEWED_WORN_BODY_414_COMPLETE",flush=True)
        high,tick_grid,_,edge_layout=edge.body_eval(opts.source,opts.fo4,opts.fnv,opts.tool,opts.addon,tmp,clock=clock)
        if edge_layout!=values["wire"]:
            raise ValueError("Body boundary and main row topology/UV do not share original source")
        controls={"f459-mesh-19.p6":{"independent_midpoints":edge.probed(high,tick_grid),
                                     "runtime_f32_sampling":edge.render_check(high,tick_grid)}}
        first,last,hand_proof=generate_handoffs(clock,captured["hands"])
        controls["f459-mesh-18.p6"]=hand_proof
        controls["f459-mesh-20.p6"]=captured["cuff_proof"]
        if hand_proof["f459_midpoint_normal_max"]>.005 or hand_proof["f459_midpoint_position_max"]>.002:
            raise ValueError("Right source handoff sampling too coarse")
        edge_wire={"f252-mesh-18.p6":first,"f459-mesh-18.p6":last,"f459-mesh-19.p6":high[::2].tobytes(),
                   "f459-mesh-20.p6":captured["cuff_edge"]}

    item=previous.body_track(body,values["names"])
    blobs={**arm_payload,**values["wire"],"mesh-19.w32":values["w"],"mesh-19.ib32":values["ib"],
           "mesh-19.bp32":b"".join(values["b"]),"mesh-19.p6":b"".join(values["p"])}
    tracks={**arms["tracks"],"mesh-19":item}
    anchor,compat=arm._check_native_anchor_table(arms["closed_frame_rig"],donor_pose)
    out_checks={p:arm._read_slot(p,tracks[p],blobs,anchor) for p in ("mesh-18","mesh-20")}
    out_checks["mesh-19"],_=previous.read_body(item,blobs,body,aggregate,clock,anchor)
    boundary=edge_check(blobs,edge_wire)

    negative={}
    def rejects(tag,fn):
        try:fn()
        except (ValueError,KeyError) as e:negative[tag]=str(e)
        else:raise ValueError("Bad candidate admitted: "+tag)
    mutated={**edge_wire,"f459-mesh-19.p6":edge_wire["f459-mesh-19.p6"][1:]}
    rejects("truncated-edge",lambda:edge_check(blobs,mutated))
    mutated={**edge_wire,"f459-mesh-18.p6":edge_wire["f252-mesh-18.p6"]}
    rejects("wrong-ownership-edge",lambda:edge_check(blobs,mutated))
    corrupted=bytearray(blobs["mesh-19.bp32"])
    bcut=NV[19]*12
    corrupted[20*bcut:21*bcut]=corrupted[21*bcut:22*bcut]
    rejects("wrong-f263-bind",lambda:previous.read_body(item,{**blobs,"mesh-19.bp32":bytes(corrupted)},
                body,aggregate,clock,anchor))
    refuses=lambda:clock.sample(460.)
    rejects("worn-owns-f460",refuses)

    modules=(Path(__file__),Path(arm.__file__),Path(body.__file__),Path(edge.__file__),stage,candidate_file)
    doc={"schema":"f4paport.reviewed-clock-fitted-skin-qa/1","installable":False,"mount_allowed":False,
         "frozen_review_numerical_proof":proof,"original_fo4_motion_members":donors,
         "source_recipe_hashes":{x.name:sig(x.read_bytes()) for x in modules},
         "body_source":sim["source_proof"],"arm_sources":arms["source"],
         "contract_hashes":{**contract,**edge_contract},"authoring_use_only":True,"known_geometry_parity":False,
         "tracks":tracks,"closed_frame_rig":arms["closed_frame_rig"],"model_basis":basis,
         "native_walk_controls":compat,"slots":out_checks,"edges":boundary,"sampling":controls,
         "negative_checks":negative,
         "required_but_absent":["f252 transition slots mesh-07..17",
             "seven worn face/f459 streams","coherent material/face and approved runtime-compatibility gate"],
         "payload":previous.table({**blobs,**edge_wire},safe)}
    opts.out.mkdir()
    safe._write_once(opts.out/safe.MARKER,safe.canonical(safe.PENDING))
    p=opts.out/"qa-wire"
    p.mkdir()
    for k,v in {**blobs,**edge_wire}.items():
        safe._write_once(p/(k+".nvqa"),v)
        if sig((p/(k+".nvqa")).read_bytes())!=doc["payload"][k]["sha256"]:
            raise ValueError("Wire digest changed after serialization")
    safe._write_once(opts.out/DESCRIPTOR,safe.canonical(doc))
    print("REVIEWED_SKIN_WIRE_QUARANTINED",len(doc["payload"]),out_checks,flush=True)

    print("REVIEWED_SKIN_OFFLINE_COMPLETE",sig(safe.canonical(doc)),flush=True)


if __name__ == "__main__":
    p=ArgumentParser(description=__doc__)
    for key in ("source_root","review","fo4","fnv","tool","addon","scratch","out"):
        p.add_argument("--"+key.replace("_","-"),required=True,type=Path)
    main(p.parse_args(sys.argv[sys.argv.index("--")+1:]))
