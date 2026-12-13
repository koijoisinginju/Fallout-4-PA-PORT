
# SPDX-License-Identifier: GPL-3.0-or-later
"""Frozen authored poses to the exact stock FNV runtime carrier. QA only."""
from argparse import ArgumentParser
from hashlib import sha256
from math import acos, degrees, isfinite, radians
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import runpy
import subprocess
import sys
import numpy as np
from mathutils import Matrix, Vector

sys.dont_write_bytecode = True
PIN = {
    "entry": ("entry/Export-Entry-Source-Cohort.py", "local-entry-source-action-cohort-v1",
              "d91671733868769bc0af3ff4df5ba71bb31f2083f753fd252c261f88b90a4d2f",
              "NOT_INSTALLABLE-entry-Courier.nvqa", "cba9974dfc1259d67a01a06b6b1e5310ed8fc345ead2dac85237aeaab3563a38",
              "NVFT45Enter01", 252),
    "exit": ("exit/Source-Exit-Stage.py", "prepare-exit-stage",
             "0598224eccc0873f9adb686811889670bc344b0f62d0674cf04570795fa55217",
             "NOT_INSTALLABLE-exit.nvqa", "33ddea083d0931aa5974a7932649597863c1b9dde170983bc111d6b915319929",
             "NVFT45Exit01", 121),
}
MARK = "F4PAPORT-incomplete.json"
PROOF = "frozen-carrier-conversion.qa.json"
WORLD = "stock-fnv-cache-world-local.nvqa"
BODY = "Bip01"
NON = "Bip01 NonAccum"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def identifier(x):
    return {"sha256": sha256(x).hexdigest(), "bytes": len(x)}


def stock_tree(path):
    p = path/"source-roster.json"
    doc = json.loads(p.read_bytes())
    require(doc["schema"] == "f4paport.source-code-roster/1", "Incorrect frozen source roster")
    actual = {x.relative_to(path).as_posix():identifier(x.read_bytes())["sha256"]
              for x in path.rglob("*") if x.is_file() and x != p}
    require(actual == doc["files"], "Frozen generator tree changed or contains another file")
    return identifier(p.read_bytes())["sha256"]


def json_bytes(data):
    return (json.dumps(data,sort_keys=True,separators=(",",":"),allow_nan=False)+"\n").encode("ascii")


def close_angle(q1,q2):
    a=np.asarray(q1,dtype=float);b=np.asarray(q2,dtype=float)
    value=abs(float(a@b)/float(np.linalg.norm(a)*np.linalg.norm(b)))
    return degrees(2*acos(min(1.,value)))


def once(basis, m, ground):
    """Runtime Dactor^-1*F*B applies B; not a second ground shift/yaw."""
    return basis.inverted() @ (Matrix.Translation((0.,0.,-ground)) @ m)


def provenance(A):
    return {"schema":"f4paport.source-runtime/1","carrier":"stock-fnv-62-nonaccum"}

def physical(C, role, authored, sr, ground):
    if role=="entry":
        contacts={}
        for f in (125,150,219,252):
            p=authored[f-1]
            q=sr(float(f-1))
            a,b=(C["contact_f"](f,z) for z in (p,q))
            ds=[abs(k["min_u"]-b[s][key]["min_u"]) for s,rs in a.items() for key,k in rs.items()]
            require(max(ds)<.0012, f"Physical entry contact changed at {f}: {max(ds)}")
            contacts[str(f)]={"max_distance_delta_u":max(ds),
                               "nearest_skin_to_frame_and_plates_u":{s:a[s]["Hand"]["min_u"] for s in "LR"}}
        return contacts
    contacts={}
    for s,(j,face,bary) in C["contact"].items():
        _,m=C["metal"](float(j))
        target=bary@np.asarray(m["mechanical"][0])[list(face)]
        mesh=C["H"][s]
        ids=C["g0"][s][0]
        a,b=(C["sk"](mesh,z)[ids] for z in (authored[j],sr(float(j))))
        shift=float(np.linalg.norm(a-b,axis=1).max())
        require(shift<.0012,"A source hand surface shifts relative to its actual moving brace")
        contacts[s]={"frame":460+j,"physical_frame_face":list(face),"barycentric":bary.tolist(),
                     "author_palm_min_u":float(np.linalg.norm(a-target,axis=1).min()),
                     "re-read_palm_min_u":float(np.linalg.norm(b-target,axis=1).min()),
                     "surface_position_delta_u":shift}
    return contacts


def run(A):
    spec,outleaf,stage_id,kf_leaf,kf_id,seq,n=PIN[A.role]
    roster=stock_tree(A.frozen)
    for path in (A.out,A.scratch):
        require(path.is_dir() and path==path.resolve() and not any(path.is_relative_to(x)
                for x in (A.fnv.parent,A.fo4.parent,A.frozen)), "Expected a private local stage outside game/source")
        require(not any(x.name.casefold() in {"profiles","mods","saves"} or (x/".git").exists()
                        for x in (path,*path.parents)), "Refuse a live profile or repository directory")
    require(not any(A.out.iterdir()), "Need a fresh private role output")
    (A.out/MARK).write_bytes(json_bytes({"schema":"f4paport.runtime-carrier-qa/1","mount_allowed":False,"installable":False}))
    runtime=provenance(A)
    with TemporaryDirectory(prefix=".f4pa-frozen-",dir=A.scratch) as q:
        tmp=Path(q)
        if A.role=="entry":
            stage=tmp
            cli=[stage,A.frozen/"donor",A.frozen/"shared",A.fnv,A.fo4,A.tool,A.addon]
        else:
            stage=tmp/outleaf
            stage.mkdir()
            cli=[A.frozen/"donor",stage,A.fo4,A.fnv,A.tool,A.addon,A.frozen/"shared"]
        executable=A.frozen/spec
        sys.argv=[str(executable),"--",*map(str,cli)]
        C=runpy.run_path(str(executable),run_name="f4paport_frozen_role_capture")
        frozen=stage/outleaf if A.role=="entry" else stage
        desc=(frozen/"stage.json").read_bytes()
        require(identifier(desc)["sha256"]==stage_id and identifier((frozen/kf_leaf).read_bytes())["sha256"]==kf_id,
                "Regeneration was not the exact frozen reviewed action")
        orig=json.loads(desc)
        require(len(orig["sources"])==(22 if A.role=="entry" else 33), "Frozen source archive roster changed")
        if A.role=="entry":
            poses=C["A"]
            yaw=float(C["info"]["yaw_deg"])
            ground=float(C["ground"])
            marker=tuple(poses[0][BODY].translation[:2])
            layout=C["nlayout"]
        else:
            poses=tuple(C["dense"][float(i)] for i in range(n))
            yaw=float(C["meta"]["yaw_deg"])
            require(A.entry is not None and A.entry.is_dir(),"Exit must use the same fresh Entry carrier")
            entry=json.loads((A.entry/PROOF).read_bytes())
            stop=json.loads((A.entry/MARK).read_bytes())
            require(entry["schema"]=="f4paport.stock-runtime-carrier-qa/1" and entry["frozen_role"]=="entry"
                    and entry["frozen_stage_id"]==PIN["entry"][2] and entry["verified_source_code_roster_sha256"]==roster
                    and stop["installable"] is False and stop["mount_allowed"] is False and entry["mount_allowed"] is False
                    and identifier((A.entry/WORLD).read_bytes())==entry["payloads"][WORLD],
                    "Unverified or changed Entry carrier")
            ground=entry["ground"]
            marker=tuple(entry["entry_marker_xy"])
            require(abs(entry["source_yaw_deg"]-yaw)<1e-6, "Entry and Exit raw furniture bases differ")
            layout=C["rest"]
        from paired_v35 import glob
        from stock_pose_audit import curves, decode, at
        from transition_kf_fixture import _carried_rows,_verify_roundtrip
        from transition_donors import generate
        duration=(n-1)/30.
        require(len(poses)==n and len(layout)==62 and list(layout)[:2]==[BODY,NON] and layout[NON][0]==BODY
                and isfinite(ground) and isfinite(yaw) and all(set(p)==set(layout) for p in poses),
                "Malformed frozen stock pose hierarchy")
        basis=Matrix.Translation((0.,0.,-ground))@Matrix.Rotation(radians(yaw),4,"Z")
        no_axis={key:Matrix.Identity(4) for key in layout}
        rows=list(_carried_rows(poses,layout,no_axis,ground))
        writer=generate(A.fo4,A.fnv,A.tool,A.addon,tmp)
        writer["order"][:]=list(layout)
        writer["save"](seq,rows,duration)
        output=tmp/(seq+".kf")
        _verify_roundtrip(A.tool,output,seq,duration,rows,layout,carried=True)
        stopwatch,channels=curves(decode(A.tool,output),seq)

        def re_read(i,*,lift=False):
            g=glob(layout,at(channels,i*stopwatch/(n-1)))
            lift_z=Matrix.Translation((0.,0.,ground if lift else 0.))
            return {a:lift_z@Matrix.LocRotScale(t,q,None) for a,(t,q) in g.items()}
        delta_u=delta_deg=delta_space=0.
        for i,p in enumerate(poses):
            g=re_read(i,lift=True)
            require(g[BODY].to_quaternion().angle<1e-6 and abs(g[BODY].translation.z-ground)<1e-5
                    and (g[BODY].translation.xy-p[BODY].translation.xy).length<.0003,
                    "Root violates stock furniture carrier")
            for name in tuple(layout)[1:]:
                gg,pp=g[name],p[name]
                delta_u=max(delta_u,(gg.translation-pp.translation).length)
                delta_deg=max(delta_deg,close_angle(gg.to_quaternion(),pp.to_quaternion()))
                s=basis@once(basis,pp,ground)
                delta_space=max(delta_space,(s.translation-(pp.translation-Vector((0.,0.,ground)))).length)
        require(delta_u<.0012 and delta_deg<.012 and delta_space<.00015,
                f"Once-only stock/carrier conversion failed: {delta_u}, {delta_deg}, {delta_space}")
        items=physical(C,A.role,poses,lambda i:re_read(i,lift=True),ground)
        cache_rows=[]
        basis_inverse=basis.inverted()
        for i in range((n-1)*2+1):
            g=re_read(i*.5)
            cache_rows.append([np.asarray(basis_inverse@g[k]) for k in layout])
        if A.role=="entry":
            cache_rows.append(cache_rows[-1])
        wire=np.asarray(cache_rows,dtype="<f4")
        require(wire.shape==((504 if A.role=="entry" else 241),62,4,4)
                and np.isfinite(wire).all(),"Wrong half-frame resampling")
        body_bytes=output.read_bytes()
        payload={seq+".kf.nvqa":body_bytes,WORLD:wire.tobytes()}
        start_tick=0 if A.role=="entry" else 918
        proof={"schema":"f4paport.stock-runtime-carrier-qa/1","mount_allowed":False,"installable":False,
               "frozen_role":A.role,"frozen_stage_id":stage_id,"frozen_kf_sha256":kf_id,"verified_source_code_roster_sha256":roster,
               "direct_installed_sources":orig["sources"],"runtime_consumer_sha256":runtime,
               "stock_joint_order":list(layout),"start_tick":start_tick,"count":len(wire),
               "ground":ground,"source_yaw_deg":yaw,"entry_marker_xy":marker,"basis_rows":[list(r) for r in basis],
               "max_roundtrip_world_position_u":delta_u,"max_roundtrip_world_angle_deg":delta_deg,
               "max_single_basis_roundtrip_u":delta_space,"physical_contact_reference":items,
               "no_visual_acceptance_claim":True,"samples":"stock runtime KF linear translations and quaternion slerp, not Blender Bezier",
               "payloads":{k:identifier(v) for k,v in payload.items()}}
        for name,blob in payload.items():
            (A.out/name).write_bytes(blob)
        if A.role=="entry":
            # Direct source world in both explicit spaces; diagnostic handoff to
            # independent original head/collar producer, not accepted pose data.
            pp=poses[-1]["Bip01 Head"]
            head={"schema":"f4paport.frozen-entry-a-head-witness/1","frame":252,"installable":False,
                  "ground":ground,"frozen_stage_id":stage_id,"frozen_kf_sha256":kf_id,"code_roster_sha256":roster,
                  "authored_stock_world":[list(r) for r in pp],
                  "authored_stock_world_ground_removed":[list(r) for r in Matrix.Translation((0.,0.,-ground))@pp],
                  "abi3_cache_world":[list(r) for r in once(basis,pp,ground)],"basis_rows":[list(r) for r in basis]}
            hpath="entry-a-f252-head.qa.json"
            data=json_bytes(head)
            (A.out/hpath).write_bytes(data)
            proof["payloads"][hpath]=identifier(data)
        else:
            proof["fresh_entry_carrier_receipt_sha256"]=identifier((A.entry/PROOF).read_bytes())["sha256"]
        (A.out/PROOF).write_bytes(json_bytes(proof))
        for k,record in proof["payloads"].items():
            require(identifier((A.out/k).read_bytes())==record,"Written derived evidence changed")
        print("FROZEN_STOCK_KF_CARRIER "+json.dumps({"role":A.role,"axis_joint_pose_max_u":delta_u,
              "pose_angle_max_deg":delta_deg,"ground":ground,"yaw":yaw,"count":len(wire),
              "receipt_sha256":identifier((A.out/PROOF).read_bytes())["sha256"]},sort_keys=True),flush=True)


if __name__=="__main__":
    p=ArgumentParser(description=__doc__)
    p.add_argument("--role",choices=tuple(PIN),required=True)
    p.add_argument("--entry",type=Path)
    for k in ("frozen","runtime","fnv","fo4","tool","addon","out","scratch"):
        p.add_argument("--"+k,type=Path,required=True)
    run(p.parse_args(sys.argv[sys.argv.index("--")+1:]))
