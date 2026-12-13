
# SPDX-License-Identifier: GPL-3.0-or-later
"""Source-only frozen transition skin and complete two-bank audit, never install."""
from argparse import ArgumentParser
from hashlib import sha256
import json,sys
from pathlib import Path
import numpy as np
sys.dont_write_bytecode=True

T = tuple(f"mesh-{i:02}" for i in range(7,18))
W = tuple(f"mesh-{i:02}" for i in (*range(7),18,19,20))
COUNTS = dict(zip((*T,*W),(602,650,49,49,1211,780,27,780,14,14,27,49,49,1211,27,14,14,27,2237,1529,106),strict=True))
MARK="F4PAPORT-incomplete.json"
CARRIER="frozen-carrier-conversion.qa.json"
POSE="stock-fnv-cache-world-local.nvqa"
TDOC="frozen-transition-wire.qa.json"
ABIDOC="frozen-complete-boundaries.qa.json"

def need(x,what):
    if not x:raise ValueError(what)

def value(raw):
    return {"bytes":len(raw),"sha256":sha256(raw).hexdigest()}

def info(rec):
    return {"bytes":rec.get("bytes",rec.get("size")),"sha256":rec["sha256"]}

def canonical(doc):
    return (json.dumps(doc,sort_keys=True,separators=(",",":"),allow_nan=False)+"\n").encode("ascii")

def read(path):
    need(path.is_file() and path==path.resolve() and path.stat().st_nlink==1,"Unsafe local evidence path")
    return path.read_bytes()

def save(path,raw):
    with path.open("xb") as f:f.write(raw)

def checked_file(path,rec):
    raw=read(path)
    need(value(raw)==info(rec),"Wrong size/digest: "+path.name)
    return raw

def passive(path):
    obj=json.loads(read(path/MARK))
    need(obj.get("installable",obj.get("installation_allowed")) is False and obj.get("mount_allowed") is False,
         "Missing or false no-install/no-mount marker")

def store_pending(path):
    path.mkdir()
    save(path/MARK,canonical({"schema":"f4paport.source-boundary-assembly-inhibited/1",
                              "mount_allowed":False,"installable":False}))

def unique_roots(args):
    protected=(args.fnv.parent,args.fo4.parent)
    for p in (args.out,args.scratch):
        need(p.absolute()==p.resolve() and not any(p.is_relative_to(c) for c in protected) and
             not any(c.name.casefold() in {"saves","mods","profiles"} or (c/".git").exists() for c in p.parents),
             "Only private scratch, never installed game or profile")

def matrix_receipt(root,role):
    passive(root)
    raw=read(root/CARRIER)
    d=json.loads(raw)
    need(d["schema"]=="f4paport.stock-runtime-carrier-qa/1" and d["frozen_role"]==role
         and d["mount_allowed"] is False and d["installable"] is False,"Wrong carrier receipt")
    for k,r in d["payloads"].items():
        need(Path(k).name==k,"Unexpected nonleaf position evidence")
        checked_file(root/k,r)
    seq=np.frombuffer(checked_file(root/POSE,d["payloads"][POSE]),"<f4").reshape(d["count"],62,4,4)
    need(len(set(d["stock_joint_order"]))==62 and np.isfinite(seq).all(),"Missing named source pose")
    return d,seq,value(raw)

def decode(b,k,rows):
    a=np.frombuffer(b,"<f4").reshape(rows,COUNTS[k],6)
    need(np.isfinite(a).all() and np.max(abs(a[...,:3]))<10000. and
         np.min(np.linalg.norm(a[...,3:],axis=-1))>.97 and np.max(np.linalg.norm(a[...,3:],axis=-1))<1.03,
         "Incomplete positions/normals: "+k)
    return a

def transition(a):
    from owned_frozen_transition_face_wire import serialize_face
    from owned_transition_skin_wire import load_stock_transition_shapes,serialize_transition_meshes
    en,E,he=matrix_receipt(a.entry,"entry"); xx,X,hx=matrix_receipt(a.exit,"exit")
    need(en["start_tick"]==0 and xx["start_tick"]==918 and len(E)==504 and len(X)==241 and
         en["stock_joint_order"]==xx["stock_joint_order"] and en["basis_rows"]==xx["basis_rows"] and
         xx["fresh_entry_carrier_receipt_sha256"]==he["sha256"] and np.array_equal(E[502],E[503]),
         "Entry/exit basis, ownership or source linkage changed")
    M=np.concatenate((E,X),axis=0)
    names=en["stock_joint_order"]
    face,proof=serialize_face(a.fnv,a.tool,a.addon,a.scratch,M,names)
    shapes=load_stock_transition_shapes(a.fnv,a.tool,a.addon,a.scratch)
    skin,stat=serialize_transition_meshes(shapes,(dict(zip(names,row,strict=True)) for row in M))
    primary={**face,**skin}
    need(set(primary)=={k+"."+e for k in T for e in ("tri","uv","p6")},"11 exact FNV roles missing")
    edges={}
    for k in T:
        c=decode(primary[k+".p6"],k,745)
        need(np.array_equal(c[502],c[503]),"Entry terminal source row is not held")
        # At original source time 252 until the ownership switch, the actual
        # last reviewed entry key is the entire 129-probe interval.
        high=np.repeat(c[502][None,...],129,axis=0)
        b=high[::2].tobytes()
        need(np.array_equal(decode(b,k,65),high[::2]),
             "Held dense entry differs from source")
        edges[f"f252-{k}.p6"]=b
    store_pending(a.out)
    wire=a.out/"qa-wire";wire.mkdir()
    bound=a.out/"qa-edges";bound.mkdir()
    for d,group in ((wire,primary),(bound,edges)):
        for name,b in group.items():
            path=d/(name+".nvqa");save(path,b);checked_file(path,value(b))
    reference={"schema":"f4paport.frozen-transition-wire-qa/1","installable":False,"mount_allowed":False,
               "entry_carrier":he,"exit_carrier":hx,"model_basis":en["basis_rows"],"source_actor":"exact reviewed KF readback stock space",
               "held_ticks":[502,503],"actual_face_sources":proof,"installed_skin_sources":stat,
               "payload":{k:value(v) for k,v in primary.items()},"edges":{k:value(v) for k,v in edges.items()},
               "materials_visual_not_proven":True}
    data=canonical(reference);save(a.out/TDOC,data)
    print("SOURCE_FROZEN_TRANSITION_WIRE",len(primary),len(edges),value(data),flush=True)


def bank_replay(root,desc,wire,names,records=None):
    passive(root)
    manifest=json.loads(read(root/desc))
    need(manifest.get("installable") is False and manifest.get("mount_allowed") is False,
         "Component is not a private no-mount fixture")
    if records is None:
        tables=[table for label in ("edges","payload","files") if isinstance(table:=manifest.get(label),dict)
                and all(k in table and "sha256" in table[k] for k in names)]
        need(len(tables)==1,"Missing or ambiguous digested ABI3 edge roster")
        records=tables[0]
    else:records=records(manifest)
    found={}
    for key in names:
        p=(root/wire if wire else root)/(key+".nvqa")
        b=checked_file(p,records[key])
        decode(b,key[5:-3],65)
        found[key]=b
    return manifest,found,value(read(root/desc))


def complete(a):
    face_path=a.worn_face
    face_doc=a.worn_face_descriptor
    passive(face_path)
    # Files from earlier accepted runs are not generation inputs: both fresh
    # components are checked against the exact current entry/closed source run.
    f252=[f"f252-{x}.p6" for x in T]
    f459face=[f"f459-mesh-{i:02}.p6" for i in range(7)]
    f459skin=[f"f459-mesh-{i:02}.p6" for i in (18,19,20)]
    wskin=["f252-mesh-18.p6",*f459skin]
    tr,A,trsha=bank_replay(a.transition,TDOC,"qa-edges",f252)
    sk,B,sksha=bank_replay(a.worn_skin,"reviewed-clock-fitted-skin.qa.json","qa-wire",wskin)
    face,C,facsha=bank_replay(face_path,face_doc,a.worn_face_edge_dir,f459face)
    E,_,en=matrix_receipt(a.entry,"entry")
    X,_,ex=matrix_receipt(a.exit,"exit")
    need(tr["entry_carrier"]==en and tr["exit_carrier"]==ex and
         sk["frozen_review_numerical_proof"]["verified_integer_frames"]==62 and
         len(B)==4 and len(C)==7,"Cross-role source link incomplete")

    eh=E["payloads"]["entry-a-f252-head.qa.json"]["sha256"]
    need(face["entry_a"]["head_witness_sha256"]==eh and
         face["entry_a"]["receipt_sha256"]==E["source_conversion_stage_sha256"] and
         face["entry_a"]["frozen_stage_id"]==E["frozen_stage_id"] and
         face["first_step_swing"] is False and face["native_main_rows"]==414 and face["f459_native_rows"]==65,
         "Head input does not share that exact freshly generated Entry A and worn clock")
    for name,component,doc,base in ((f459face,C,face,face_path),(f459skin,B,sk,a.worn_skin/"qa-wire")):
        for path in name:
            slot=path[5:-3]
            records=doc.get("files",doc.get("payload"))
            main=decode(checked_file(base/(slot+".p6.nvqa"),records[slot+".p6"]),slot,415 if slot=="mesh-18" else 414)
            edge=decode(component[path],slot,65)
            need(np.array_equal(edge[0],main[-2]) and np.array_equal(edge[32],main[-1]),
                 "Late edge loses same-clock half-frame correspondence: "+slot)
    for n in ("f252-mesh-18.p6",):
        edge=decode(B[n],"mesh-18",65)
        h=decode(checked_file(a.worn_skin/"qa-wire/mesh-18.p6.nvqa",sk["payload"]["mesh-18.p6"]),"mesh-18",415)
        need(np.all(edge==edge[0]) and np.array_equal(edge[0],h[0]) and np.array_equal(edge[-1],h[1]),"Exact early hand hold changed")
    all={**A,**B,**C}
    need(set(all)=={*f252,"f252-mesh-18.p6",*(f"f459-{i}.p6" for i in W)} and len(all)==22,
         "ABI3 must have exactly 12 early and 10 late edge roles")
    # Typed structural no-mount output. It intentionally holds no converted
    # bundle copies and no approved scene markers or production manifests.
    store_pending(a.out)
    out={"schema":"f4paport.frozen-complete-boundary-audit-qa/1","installable":False,
         "mount_allowed":False,"production_approved":False,"transition":trsha,"worn_skin":sksha,"worn_face":facsha,
         "rows":{"252":12,"459":10,"rows_per_role":65},"boundary_roles":{k:value(v) for k,v in all.items()},
         "exact_face_attachment_or_visual_passing_not_claimed":True}
    save(a.out/ABIDOC,canonical(out))
    print("SOURCE_BOUNDARY_COMPLETE_STRUCTURAL_ONLY",len(all),value(canonical(out)),flush=True)


if __name__=="__main__":
    p=ArgumentParser(description=__doc__)
    p.add_argument("mode",choices=("transition","complete"))
    p.add_argument("--import-dir",type=Path,action="append",default=[])
    for k in ("entry","exit","fnv","fo4","tool","addon","scratch","out","oracle"):
        p.add_argument("--"+k,type=Path,required=True)
    for k in ("transition","worn-skin","worn-face"):
        p.add_argument("--"+k,type=Path)
    p.add_argument("--worn-face-edge-dir",default="qa-edges")
    p.add_argument("--worn-face-descriptor",default="reviewed-owned-worn-face-qa.json")
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    sys.path[:0]=[str(Path(__file__).resolve().parent),*(str(x) for x in a.import_dir)]
    unique_roots(a)
    (transition if a.mode=="transition" else complete)(a)
