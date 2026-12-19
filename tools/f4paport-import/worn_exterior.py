"""Same-job producer for F4PAPORT's exterior motion and action roles.

The launcher runs this script under its checked installed Blender. The only
native inputs are the explicit installed FNV Data and three fresh local
stock-role products already verified by the Rust source-job checker.
"""
from argparse import ArgumentParser
import hashlib
import os
from pathlib import Path
import re
import sys

sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve(strict=True).parent))

from armor_wire import MANIFEST
from worn_catalog import generate_catalog
import worn_exterior_native as native
import worn_exterior_recipes as recipes

CATALOG="worn-catalog-v1.tsv"
EXTERIOR="worn-exterior-guide-v1.tsv"
BYTES=292_717
DIGEST="48ae7b36096b412cd54022a5fe006ba5c9b4b19a64081c480558b44d9948d2d1"
SHAPES={
    "R01542":"1a7fec2434720830c0ccf5fc1a2df858c521f97123602cddc7843f292e5a6064",
    "R01560":"1a7fec2434720830c0ccf5fc1a2df858c521f97123602cddc7843f292e5a6064",
    "R00616":"f875f10b8a7dd5a4229de1515d56ecf4c996f51d68bcf05b4c52bb8117bcf88c",
    "R00651":"f875f10b8a7dd5a4229de1515d56ecf4c996f51d68bcf05b4c52bb8117bcf88c",
}
INPUTS={
    "inner-worn-skin.json":(11_091_607,"f132c3f2e484718add81ffb3ed05a90e0ee2e4e28ff784ab17f85586cbe17813"),
    "paired-poses.json":(127_896_936,"6ea84a4daf0a5a69b0533ffd7de3af64de7f7ea949add4af783ce4dc7768fc29"),
    "source-v1/native-startup.f4bind":(55_448,"af2f90f4563097d355bb90faf9e1b4cd1611ed8abca65f1fb3ecf3c557d957d3"),
}

def need(ok,message):
    if not ok:
        raise ValueError(message)

def sha(value):return hashlib.sha256(value).hexdigest()

def ordinary(path,directory=False):
    """The role must be an ordinary local file from this job, no redirected path."""
    p=Path(path)
    win=chr(92)*2+"?"+chr(92)
    if os.name=="nt":
        raw=str(p)
        raw=raw[len(win):] if raw.startswith(win) else raw
        need(re.match(r"^[A-Za-z]:[\\/]",raw),"Only an explicit local drive path is supported")
        p=Path(win+raw)
    q=p.resolve(strict=True)
    if os.name=="nt" and not str(q).startswith(win):
        q=Path(win+str(q))
    need(p.is_absolute() and q==p,"Expected an explicit local path")
    for q in (p,*p.parents):
        need(not q.is_symlink() and not (getattr(q.lstat(),"st_file_attributes",0)&0x400),
             "Redirected native motion source is not supported")
    need(p.is_dir() if directory else (p.is_file() and p.stat().st_nlink==1),
         "Unexpected native motion path type")
    return p

def checked(p,name,size,digest):
    f=ordinary(p/name)
    need(f.stat().st_size==size,"Exterior motion length mismatch: "+name)
    with f.open("rb") as file:
        need(hashlib.file_digest(file,"sha256").hexdigest()==digest,"Exterior motion input digest mismatch: "+name)
    return f

def wire(fnv,catalog,files,check_current=lambda:None):
    raw=catalog.read_bytes()
    rows={}
    forms={}
    names=recipes.known_recipes()
    authored={name.partition("@")[0] for name in names}
    for line in raw.decode("ascii").splitlines():
        a=line.split("\t")
        if a[0]=="R" and a[3]=="3P" and a[2] in authored:
            value=(a[5],a[7],a[8],a[9])
            need(rows.setdefault(a[2],value)==value,f"Conflicting exterior selector: {a[2]}")
        elif a[0]=="S" and a[2]=="3P" and a[1].endswith(":0"):
            forms.setdefault(a[5],set()).add(a[1])
    need(forms.get(SHAPES["R01542"])=={"00162019:0"} and
         forms.get(SHAPES["R00616"])=={"01000FBE:0","01012208:0"},
         "Exterior shape selection differs from validated installed stock")
    native.configure(fnv,catalog,files["inner-worn-skin.json"],files["paired-poses.json"],files["source-v1/native-startup.f4bind"])
    need(len(names)==82 and {r.partition("@")[0]for r in names if r.endswith("@clear")}==set(SHAPES),
         "Incomplete authored exterior recipe coverage")
    text=["F4PAPORT-WORN-EXTERIOR/1"]
    count=0
    for name in sorted(names):
        check_current()
        route,split,suffix=name.partition("@")
        need(not split or suffix=="clear","Unexpected exterior variant "+name)
        role,_,digest,duration=rows[route]
        kind,keys=recipes.sample(name)
        need(len(keys)==round(60*float(duration))+1 and not keys[0][3] and not keys[-1][3],
             "Exterior key timing differs: "+name)
        text.append("\t".join(("T",route,digest,SHAPES[route] if split else "",role,duration,kind,str(len(keys)))))
        text.extend("K\t"+"\t".join(f"{v:.7f}" for v in k) for k in keys)
        count+=len(keys)
    data=("\n".join(text)+"\n").encode("ascii")
    need(count==6538 and len(data)==BYTES and sha(data)==DIGEST,
         f"Exact local exterior motion not reproduced: {count} keys, {len(data)} bytes, SHA-256 {sha(data)}")
    return data

def generate(job,fnv,nonce,stock_digest):
    job,fnv=ordinary(job,True),ordinary(fnv,True)
    need(re.fullmatch(r"[0-9a-f]{32}",nonce) and re.fullmatch(r"[0-9a-f]{64}",stock_digest)
         and job.name.startswith("qa-source-f4paport-") and job.name.endswith(".pending")
         and not job.is_relative_to(fnv) and not fnv.is_relative_to(job),
         "Expected this explicit Prepare scratch/input")
    def check_current():
        need(not os.path.lexists(job/"cancel"),"Native motion Prepare cancelled")
    check_current()
    stock=ordinary(job/("inhibited-runtime-"+nonce),True)
    manifest=ordinary(stock/MANIFEST).read_bytes()
    need(sha(manifest)==stock_digest,"Fresh source motion job manifest changed")
    l=manifest.decode("ascii").splitlines()
    need(l[0]=="F4PAPORT-source-runtime/2" and l[2]=="nonce\t"+nonce,"Expected this fresh stock motion job")
    declared={}
    for line in l:
        t=line.split("\t")
        if len(t)==4 and t[0]=="file" and t[1] in INPUTS:
            need(t[1] not in declared,"Repeated exterior motion input role")
            declared[t[1]]=int(t[2]),t[3]
    need(declared==INPUTS,"Fresh source core does not match accepted exterior motion inputs")
    files={name:checked(stock,name,*pin)for name,pin in INPUTS.items()}
    out=job/("native-motion-"+nonce+".pending")
    dest=job/("native-motion-"+nonce)
    need(not os.path.lexists(out) and not os.path.lexists(dest),"Refusing to reuse a native motion job")
    out.mkdir()
    catalog=out/CATALOG
    generate_catalog(fnv,Path(__file__).with_name("worn_catalog_recipe.tsv"),catalog)
    data=wire(fnv,ordinary(catalog),files,check_current)
    check_current()
    for name,pin in INPUTS.items():checked(stock,name,*pin)
    need(sha(ordinary(stock/MANIFEST).read_bytes())==stock_digest,"Fresh stock manifest changed during motion generation")
    with (out/EXTERIOR).open("xb") as f:f.write(data)
    check_current()
    out.rename(dest)
    print(f"F4PAPORT local motion verified: 82 exterior tracks, 6538 keys, SHA-256 {DIGEST}",flush=True)

if __name__=="__main__":
    p=ArgumentParser(description=__doc__)
    p.add_argument("--job",type=Path,required=True)
    p.add_argument("--fnv",type=Path,required=True)
    p.add_argument("--nonce",required=True)
    p.add_argument("--stock-digest",required=True)
    x=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    generate(x.job,x.fnv,x.nonce,x.stock_digest)
