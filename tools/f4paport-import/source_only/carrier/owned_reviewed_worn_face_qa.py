# SPDX-License-Identifier: GPL-3.0-or-later
"""Noninstallable source-only adapter for worn FNV face and native f459."""
from argparse import ArgumentParser
from hashlib import sha256
from importlib import import_module
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import ast
import json
import struct
import subprocess
import sys

sys.dont_write_bytecode = True
import numpy as np
from mathutils import Matrix

SCHEMA="F4PAPORT.reviewed-owned-worn-face-qa/v1"
CLOCK_SHA="109715ac8a42a93cd44f4d0e282eab08d163beea1a089b51e504f77b2aef32f8"
CLOCK_AST="24c6ff9442682c839e927798933b25cfd44eca4d44651af0ac0cce08a310df92"
STAGE_SHA="d91671733868769bc0af3ff4df5ba71bb31f2083f753fd252c261f88b90a4d2f"
ENTRY_KF_SHA="cba9974dfc1259d67a01a06b6b1e5310ed8fc345ead2dac85237aeaab3563a38"
FOOTING="source stock actor-world, ground removed exactly once; before ABI3 carrier"
EPS_POS,EPS_NORMAL=.002,.005
FUNCTIONS={"decoder_functions","checked_pose","encode","axes","validate","build","rejection_suite",
           "synthesize","guard_rows","linear_check","dense"}
CONSTANTS={"TICKS","FRAMES","B0","B1","PRIMARY","ROWS","EXTRA","_ALL","PAIR","EXPECTED"}
def h(b): return sha256(b).hexdigest()
def canonical(x):
    return (json.dumps(x,sort_keys=True,ensure_ascii=True,separators=(",",":"),allow_nan=False)+"\n").encode()
def _packed(m): return np.asarray(m,dtype="<f8").tobytes()
def _clock_ast(src):
    return h(ast.dump(ast.parse(Path(src).read_text(encoding="utf-8-sig"))).encode())
def _sha(raw,expected,label):
    if h(raw)!=expected: raise ValueError("Changed "+label)
def _ordinary_path(p):
    p=Path(p)
    if p.resolve(strict=True)!=p or p.is_symlink() or not p.is_file():
        raise ValueError("Require a canonical regular file")
    return p
def _validate_matrix(m):
    M=np.asarray(m,dtype=np.float64)
    if M.shape!=(4,4) or not np.isfinite(M).all() or not np.array_equal(M[3],[0.,0.,0.,1.]):
        raise ValueError("Non-affine source head")
    R=M[:3,:3]
    if (np.max(abs(R.T@R-np.eye(3)))>2e-5 or abs(np.linalg.det(R)-1.)>2e-5
            or np.linalg.norm(M[:3,3])>256.):
        raise ValueError("Source head must be proper (no scale/shear/reflection)")
    return M

def same_invocation_entry_a(grounded, *, frame, frozen_stage_id, basis):
    """Small in-process API: hand over exact Entry A in reviewed actor basis."""
    if (frame,frozen_stage_id,basis)!=(252,STAGE_SHA,FOOTING):
        raise ValueError("Require frozen Entry A f252 head in original grounded actor basis")
    return Matrix(_validate_matrix(grounded))

def read_new_entry_witness(path, expected_receipt_sha):
    """Private QA transport only. Bind the fresh source-run witness to its receipt."""
    path=_ordinary_path(path)
    receipt=_ordinary_path(path.with_name("frozen-carrier-conversion.qa.json"))
    data=receipt.read_bytes()
    _sha(data,expected_receipt_sha,"frozen-source Entry A receipt")
    doc=json.loads(data); data=path.read_bytes()
    meta=doc["payloads"][path.name]
    if meta!={"sha256":h(data),"bytes":len(data)}:
        raise ValueError("Receipt does not bind exact fresh Entry A")
    w=json.loads(data)
    if (w["schema"]!="f4paport.frozen-entry-a-head-witness/1" or w["frame"]!=252
        or doc["frozen_role"]!="entry" or doc["source_yaw_deg"] is None
        or w["frozen_stage_id"]!=doc["frozen_stage_id"] or doc["frozen_stage_id"]!=STAGE_SHA
        or w["frozen_kf_sha256"]!=doc["frozen_kf_sha256"] or doc["frozen_kf_sha256"]!=ENTRY_KF_SHA
        or w["code_roster_sha256"]!=doc["verified_source_code_roster_sha256"]
        or w["basis_rows"]!=doc["basis_rows"] or w["ground"]!=doc["ground"]
        or doc["installable"] is not False or w["installable"] is not False):
        raise ValueError("Wrong Entry A provenance, owner, or phase")
    m=_validate_matrix(w["authored_stock_world"])
    g=_validate_matrix(w["authored_stock_world_ground_removed"])
    b=_validate_matrix(w["basis_rows"])
    c=_validate_matrix(w["abi3_cache_world"])
    want=m.copy(); want[2,3]-=w["ground"]
    if np.max(np.abs(want-g))>1.5e-5 or np.max(np.abs(b@c-g))>2e-5:
        raise ValueError("Stock, ground-removed and cache bases disagree")
    head=same_invocation_entry_a(g,frame=252,frozen_stage_id=STAGE_SHA,basis=FOOTING)
    return head, {"authority":"fresh source witness, not scene/accepted bake",
                  "receipt_sha256":expected_receipt_sha,"head_witness_sha256":h(data),
                  "frozen_stage_id":STAGE_SHA,"frozen_kf_sha256":ENTRY_KF_SHA,
                  "entry_code_roster_sha256":w["code_roster_sha256"],"ground_basis":FOOTING,
                  "grounded_matrix_sha256":h(_packed(g)),"ground_removed_once":w["ground"]}

def _pure_producer(path,env):
    # Reuse only named authored source functions, never the historical
    # CLI main, saved payload, old oracle, or old absolute paths.
    path=_ordinary_path(path)
    tree=ast.parse(path.read_text(encoding="utf-8-sig"),filename=str(path))
    body=[]; funcs=set(); constants=set(); replacements=0
    for node in tree.body:
        if isinstance(node,ast.FunctionDef) and node.name in FUNCTIONS:
            if node.decorator_list: raise ValueError("Unexpected source decorator")
            funcs.add(node.name);body.append(node)
            if node.name=="build":
                for q in ast.walk(node):
                    if isinstance(q,ast.Call) and isinstance(q.func,ast.Name) and q.func.id=="OwnedWornClock":
                        if [(v.arg,getattr(v.value,"value",None)) for v in q.keywords]!=[("first_step_swing",True)]:
                            raise ValueError("Unexpected historic clock call")
                        q.keywords[0].value=ast.Constant(False);replacements+=1
        elif isinstance(node,ast.Assign):
            seen={x.id for x in node.targets if isinstance(x,ast.Name)}&CONSTANTS
            if seen:
                constants|=seen;body.append(node)
    if (funcs,constants,replacements)!=(FUNCTIONS,CONSTANTS,1):
        raise ValueError("Unrecognized audited face source roster")
    exec(compile(ast.fix_missing_locations(ast.Module(body=body,type_ignores=[])),str(path),"exec"),env)
    return env

def build_reviewed_worn_face(fo4,fnv,tool,addon,scratch,*,entry_a_f252_head,
        entry_provenance,frozen_clock_source,face_producer_code,face_reader_code):
    """All pose/shape bytes rebuilt anew; all authored head fit is a QA preview."""
    from owned_components_qa import _location,_ordinary
    from owned_worn_head import _nif_matrix,read_owned_head_basis
    from owned_worn_body import _read_shapes,build_owned_body
    from verify_donors import load_decoder
    from owned_worn_eye_line import read_owned_eye_centers
    from owned_transition_eye_qa import SLOTS,read_owned
    import owned_worn_clock as imported
    import raider_clock as raider_qual
    from owned_neck_preview import prepare_neck_preview
    from prepare_inputs import PA,FURN,worn_entries,read_gnrl
    fo4,fnv,tool,addon=(Path(p).resolve(strict=True) for p in (fo4,fnv,tool,addon))
    scratch=Path(scratch).absolute()
    _location(scratch,(fo4.parent,fnv.parent,addon))
    _ordinary(scratch,directory=True)
    if not (fo4/"Fallout4.esm").is_file() or not (fnv/"FalloutNV.esm").is_file():
        raise ValueError("Use installed original game Data directories")
    raw=_ordinary_path(frozen_clock_source).read_bytes()
    _sha(raw,CLOCK_SHA,"reviewed unswung clock source")
    if _clock_ast(imported.__file__)!=_clock_ast(frozen_clock_source):
        raise ValueError("Different loaded source clock implementation")
    selected_clock_sha=h(Path(raider_qual.__file__).read_bytes())
    if selected_clock_sha!="2dee8b1aca9552c5ca44a8db044b0807afd2049416bca83654719db651ff8dab":
        raise ValueError("Wrong pinned Raider offline face clock")
    clock=raider_qual.RaiderClockQualification(fo4,addon)
    def same_clock(a,b,first_step_swing=False):
        if (a,b,first_step_swing)!=(fo4,addon,False): raise ValueError("Clock callback changed source")
        return clock
    e=same_invocation_entry_a(entry_a_f252_head,frame=252,
       frozen_stage_id=entry_provenance["frozen_stage_id"],basis=entry_provenance["ground_basis"])
    def exact_entry(a,b,c,d,w,frames,**ignored):
        if (a,b,c,d,tuple(frames))!=(fnv,fo4,tool,addon,(252.,)): raise ValueError("Entry anchor callback scope")
        return {252.:{"head_pose":e}},None
    captured={}
    def neck(stock,head_doc,eyes,body,faces,entry,native):
        fit=prepare_neck_preview(stock,head_doc,eyes,body,faces,entry,native)
        captured["preview"]=fit
        return fit
    env=_pure_producer(face_producer_code, {**globals(),**locals(),"A":SimpleNamespace(scratch=scratch),
       "OwnedWornClock":same_clock,"evaluate":exact_entry,"prepare_neck_preview":neck,
       "digest":h})
    f=env["build"]; dense=env["dense"]; face_reader_code=_ordinary_path(face_reader_code)
    main,q,src,local,pose,raw_check=f(face_reader_code)
    edge,check,negative=dense(main,local,pose)
    m2,q2,s2,l2,p2,r2=f(face_reader_code)
    edge2,check2,negative2=dense(m2,l2,p2)
    if main!=m2 or edge!=edge2 or not np.array_equal(pose,p2) or src!=s2 or check!=check2 or negative!=negative2:
        raise ValueError("Source-only deterministic repeat failed")
    common=pose[:414]
    full_neg=env["rejection_suite"](main,local,common)
    bl={f"{slot}.{ext}":blob for slot,t in main.items() for ext,blob in zip(("tri","uv","p6"),t,strict=True)}
    bl.update({"f459-"+slot+".p6":blob for slot,blob in edge.items()})
    if len(bl)!=28 or len(negative)!=42:
        raise ValueError("Incomplete native face streams/rejections")
    donors=[f"{k}/characterassets/skeleton.hkx" for k in (PA,FURN)]
    donors += [f"{FURN}/animations/{p}.hkx" for p in ("enterfromstand","exittostand")]
    donors += [worn_entries()[k] for k in sorted(clock.motion)]
    donors.append(f"{PA}/animations/mt/idle.hkx")
    stock={p:h(v) for p,v in read_gnrl(fo4/"Fallout4 - Animations.ba2",donors)}
    if set(stock)!=set(donors) or len(stock)!=8: raise ValueError("Incomplete installed source provenances")
    fit=captured["preview"]
    local_attachment=np.asarray(fit.local_attachment,dtype=np.float64)
    _validate_matrix(local_attachment)
    if np.linalg.norm(local_attachment[:3,3])>=12. or not -12.<fit.z_shift<12.:
        raise ValueError("Unrepresentable continuous source face attachment")
    face=dict(schema=SCHEMA,installable=False,mount_allowed=False,entry_a=entry_provenance,
        live_head_recipe={"local_rigid_3x4":local_attachment[:3,:].tolist(),"world_z":fit.z_shift},
        frozen_clock_sha256=CLOCK_SHA,qualification_clock_sha256=selected_clock_sha,first_step_swing=False,original_fo4_animations=stock,
        source_faces=src,head_floor_basis=FOOTING,
        original_recipe_sha256={"worn_face":h(Path(face_producer_code).read_bytes()),
             "face_reader":h(face_reader_code.read_bytes()),"neck_preview":h(Path(import_module("owned_neck_preview").__file__).read_bytes())},
        native_main_first_tick=504,native_main_rows=414,f459_native_rows=65,f459_last_native=env["ROWS"][-1],
        source_head_main_sha256=h(_packed(common)),source_head_dense_sha256=h(_packed(pose[414:543:2])),
        interpolation=check,ordinary_numeric=q,dense_negative=negative,ordinary_negative=full_neg,
        approximate_fit_scope="rigid stock HeadMale, original owned torso preview; not newly joined mesh-19 art",
        placement_parity_to_065136="unproved",live_runtime_head_descriptor="not emitted; source attachment fit/ownership not approved",
        accepted_scene_or_cache_used_as_input=False,
        files={k:{"file":k+".nvqa","bytes":len(x),"sha256":h(x)} for k,x in bl.items()})
    return bl,face

def write_qa(out,bl,face,protected):
    from owned_components_qa import _location,_write_once
    out=Path(out).absolute()
    _location(out,protected)
    if out.exists() or face["schema"]!=SCHEMA or face["installable"] or face["mount_allowed"] or len(bl)!=28:
        raise ValueError("New noninstallable output only")
    if set(face["files"])!=set(bl):
        raise ValueError("False/partial payload roster")
    out.mkdir()
    _write_once(out/"F4PAPORT-incomplete.json",canonical(dict(schema=SCHEMA,installable=False,mount_allowed=False)))
    for k,v in sorted(bl.items()):
        if Path(k).name!=k or face["files"][k]!={"file":k+".nvqa","bytes":len(v),"sha256":h(v)}:
            raise ValueError("False/path-mismatched payload")
        dst=out/(k+".nvqa")
        _write_once(dst,v)
        if h(dst.read_bytes())!=h(v):raise ValueError("QA write readback failed")
    _write_once(out/"reviewed-owned-worn-face-qa.json",canonical(face))

def main():
    p=ArgumentParser()
    for k in ("fo4","fnv","tool","addon","source","qa_support","eye_code","frozen","face_code",
              "reader_code","entry","scratch","out"):
        p.add_argument(k,type=Path)
    p.add_argument("receipt_sha")
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    sys.path[:0]=list(map(str,(a.source,a.qa_support,a.eye_code)))
    entry,anchor=read_new_entry_witness(a.entry,a.receipt_sha)
    # Confirm authentic source witness is not silently accepted with a
    # mismatched code/data owner or a different 4x4 basis.
    try:
        same_invocation_entry_a(entry,frame=252,frozen_stage_id=STAGE_SHA,basis="adapted KF local")
        raise AssertionError("Wrong basis accepted")
    except ValueError:
        pass
    bl,face=build_reviewed_worn_face(a.fo4,a.fnv,a.tool,a.addon,a.scratch,entry_a_f252_head=entry,
          entry_provenance=anchor,frozen_clock_source=a.frozen,face_producer_code=a.face_code,
          face_reader_code=a.reader_code)
    write_qa(a.out,bl,face,(a.fo4.parent,a.fnv.parent,a.source,a.frozen,a.entry.parent,a.addon))
    print("REVIEWED_FACE_PRIVATE_WIRE",json.dumps({"ordinary_rows":414,"f459_native_rows":65,
          "files":len(bl),"wire_bytes":sum(map(len,bl.values())),
          "ordinary_negative_count":len(face["ordinary_negative"]),"dense_negative_count":len(face["dense_negative"]),
          "descriptor_sha256":h(canonical(face)), "mount_allowed":False},sort_keys=True),flush=True)

if __name__=="__main__":
    main()

