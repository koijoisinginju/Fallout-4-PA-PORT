
# SPDX-License-Identifier: GPL-3.0-or-later
"""Normalized stock KF sampling; rebuild scratch matrix wires, never keyframes."""
from argparse import ArgumentParser
from bisect import bisect_right
from hashlib import sha256
from pathlib import Path
import json,subprocess,sys
from tempfile import TemporaryDirectory
import numpy as np
from mathutils import Matrix,Quaternion,Vector
sys.dont_write_bytecode=True

P="frozen-carrier-conversion.qa.json"
M="F4PAPORT-incomplete.json"
WORLD="stock-fnv-cache-world-local.nvqa"

def record(raw):return {"bytes":len(raw),"sha256":sha256(raw).hexdigest()}
def json_bytes(d):return (json.dumps(d,sort_keys=True,separators=(",",":"),allow_nan=False)+"\n").encode("ascii")
def check(good,description):
    if not good:raise ValueError(description)

def runtime_readback(layout,channels,t):
    """Match fnv-nif short-arc + runtime normalization of each transform."""
    t=np.float32(t)
    def channel(item,quat):
        times,values,default=item
        k=bisect_right(times,float(t))
        if k<=0 or k>=len(times):
            return (values[0 if k<=0 else -1] if times else default)
        lo,hi=map(np.float32,(times[k-1],times[k]))
        u=np.float32((t-lo)/(hi-lo))
        a,b=(np.asarray(v,dtype=np.float32) for v in (values[k-1],values[k]))
        if not quat:return Vector(a+(b-a)*u)
        dot=np.float32(a@b)
        if dot<0.:dot=-dot;b=-b
        if dot>np.float32(.9995):
            q=a+(b-a)*u
        else:
            th=np.arccos(np.clip(dot,np.float32(-1.),np.float32(1.)))
            s=np.sin(th)
            q=np.sin((np.float32(1.)-u)*th)/s*a+np.sin(u*th)/s*b
        return Quaternion(q.tolist()).normalized()
    out={}
    for name,(parent,rest) in layout.items():
        t0,q0=(channel(channels[name][0],False),channel(channels[name][1],True)) if name in channels else rest
        pp,pq=out.get(parent,(Vector((0.,0.,0.)),Quaternion()))
        out[name]=(pp+pq@t0,(pq@q0.normalized()).normalized())
    return out

def run(a):
    from paired_v35 import hierarchy
    from stock_pose_audit import curves,decode
    for p in (a.input,a.out,a.scratch):
        check(p==p.resolve(strict=True) and p.is_dir() and not any(p.is_relative_to(g.parent) for g in (a.fnv,)),
              "Runtime resampling can use only named private scratch")
    check(not any(a.out.iterdir()),"Need fresh resampling output")
    stop=json.loads((a.input/M).read_bytes())
    oldraw=(a.input/P).read_bytes()
    d=json.loads(oldraw)
    role=d["frozen_role"]
    check(d["schema"]=="f4paport.stock-runtime-carrier-qa/1" and d["mount_allowed"] is False and
          d["installable"] is False and stop["mount_allowed"] is False and stop["installable"] is False,
          "Not a fresh inhibited generated stock KF")
    f=("NVFT45Enter01" if role=="entry" else "NVFT45Exit01")
    original=(a.input/(f+".kf.nvqa")).read_bytes()
    check(record(original)==d["payloads"][f+".kf.nvqa"],"Stock KF provenance changed before correct runtime sampling")
    with TemporaryDirectory(prefix="actual-stock-kf-source-",dir=a.scratch) as q:
        raw=Path(q)/"stock.nif"
        subprocess.run([a.tool,"bsa","extract",a.fnv/"Fallout - Meshes.bsa",
                    "meshes/characters/_male/skeleton.nif",raw],check=True,capture_output=True)
        check(record(raw.read_bytes())["sha256"]==next(x["sha256"] for x in d["direct_installed_sources"]
                    if x["member"]=="meshes/characters/_male/skeleton.nif"),"Original stock NIF inventory differs")
        original_layout=hierarchy(decode(a.tool,raw),"Bip01")
    n=252 if role=="entry" else 121
    depth=(n-1)*2+1
    dur,ch=curves(decode(a.tool,a.input/(f+".kf.nvqa")),f)
    check(list(original_layout)==d["stock_joint_order"] and set(ch)==set(original_layout)
          and abs(dur-(n-1)/30.)<1e-5,"Wrong stock KF name/clock/joints")
    B=Matrix(d["basis_rows"]).inverted()
    rows=[]
    for i in range(depth):
        poses=runtime_readback(original_layout,ch,i*dur/(depth-1))
        rows.append([np.asarray(B@Matrix.LocRotScale(*p,None),dtype="<f4") for p in poses.values()])
    if role=="entry":rows.append(rows[-1])
    m=np.asarray(rows,dtype="<f4")
    lim=float(np.max(abs(np.linalg.det(m[:,:,:3,:3])-1)))
    check(np.isfinite(m).all() and lim<1.5e-5,"Rigid f32 sample failed normalization")
    kf_record=d["payloads"][f+".kf.nvqa"]
    d["source_conversion_stage_sha256"]=record(oldraw)["sha256"]
    d["source_unchanged_stock_kf"]=kf_record
    d["runtime_sample_contract"]={"schema":"f4paport.source-runtime/1","interpolation":"f32 short-arc normalized fnv-nif"}
    d["samples"]="linear translation and normalized fnv-nif short-arc rotation; f32 times; half-frame pose readback"
    d["max_absolute_determinant_error_after_normalization"]=lim
    if role=="exit":
        e=(a.entry/P).read_bytes(); ee=json.loads(e)
        check(ee["mount_allowed"] is False and ee["frozen_role"]=="entry" and
              ee["source_conversion_stage_sha256"]==d["fresh_entry_carrier_receipt_sha256"],
              "Normalized exit does not share exact original entry carrier")
        d["fresh_entry_carrier_receipt_sha256"]=record(e)["sha256"]
    payload={f+".kf.nvqa":original,WORLD:m.tobytes()}
    if role=="entry":
        extra="entry-a-f252-head.qa.json"
        payload[extra]=(a.input/extra).read_bytes()
        check(record(payload[extra])==d["payloads"][extra],"Entry head source changed")
    d["payloads"]={k:record(b) for k,b in payload.items()}
    (a.out/M).write_bytes(json_bytes(stop))
    for k,b in payload.items():
        (a.out/k).write_bytes(b)
    (a.out/P).write_bytes(json_bytes(d))
    print("NORMALIZED_RUNTIME_SAMPLE_REPLAY",role,len(m),lim,kf_record,record(json_bytes(d)),flush=True)

if __name__=="__main__":
    p=ArgumentParser(description=__doc__)
    p.add_argument("--entry",type=Path)
    for k in ("input","out","scratch","fnv","tool","dependencies","runtime"):
        p.add_argument("--"+k,type=Path,required=True)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    sys.path.insert(0,str(a.dependencies))
    run(a)
