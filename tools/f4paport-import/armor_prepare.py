"""Ordinary armor wire from this same verified source job, never a profile installer."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys

sys.dont_write_bytecode = True
# Isolated Python intentionally excludes the script directory. The launcher
# hash-verifies all sibling modules before starting this entrypoint.
sys.path.insert(0, str(Path(__file__).resolve(strict=True).parent))
from armor_assets import scan_assets
from armor_convert import convert_locally
from armor_roster import read_roster
from armor_slots import compile_slots
from armor_supplements import generate
import armor_park_bind
import armor_wire
import armor_materials
import prepare_inputs
from verify_donors import load_decoder


def ordinary(path, directory=False):
    p=Path(path)
    # Rust canonicalize() supplies the local Windows extended-length prefix.
    raw=str(p)
    local_prefix=chr(92)*2+"?"+chr(92)
    if os.name=="nt" and raw.startswith(local_prefix):
        raw=raw[len(local_prefix):]
        if not re.match(r"^[A-Za-z]:[\\/]",raw):
            raise ValueError("Only an ordinary local drive path is supported")
        p=Path(raw)
    if not p.is_absolute() or p.resolve(strict=True)!=p:
        raise ValueError("Expected an explicit ordinary path")
    for q in (p,*p.parents):
        if getattr(q.lstat(),"st_file_attributes",0)&0x400 or q.is_symlink():
            raise ValueError("A redirected armor input is not supported")
    if directory != p.is_dir() or (not directory and (not p.is_file() or p.stat().st_nlink!=1)):
        raise ValueError("Unexpected source path type")
    return p

def hash_path(file):
    with file.open("rb") as stream:
        return hashlib.file_digest(stream,"sha256").hexdigest()


def require_armor_space(job):
    # A full run was measured at 1.56 GiB of final roles. Keep scratch
    # headroom for generation and installation copies, not an unrelated
    # machine-specific disk-maintenance threshold.
    if shutil.disk_usage(job).free < 6 << 30:
        raise ValueError("F4PAPORT armor requires at least 6 GiB free on its temporary drive")

def generate_armor_job(job, fnv, fo4, addon, nonce, stock_digest, *, neutral_fx=False, no_payload=False):
    """Return metadata; a separate Rust verifier decides whether to publish any files."""
    job, fnv, fo4, addon = map(lambda p:ordinary(p, True),(job,fnv,fo4,addon))
    if (not re.fullmatch(r"[0-9a-f]{32}",nonce) or nonce=="0"*32
            or not re.fullmatch(r"[0-9a-f]{64}",stock_digest) or stock_digest=="0"*64
            or not job.name.startswith("qa-source-f4paport-") or not job.name.endswith(".pending")
            or any(p==job or p in job.parents or job in p.parents for p in (fnv,fo4,addon))):
        raise ValueError("Expected a new independent Prepare job and its explicit source roots")
    cancel=job/"cancel"
    def check_current():
        if os.path.lexists(cancel):
            raise ValueError("Source Prepare cancelled; armor wire not accepted")
    check_current()
    stock=ordinary(job/("inhibited-runtime-"+nonce),True)
    manifest=ordinary(stock/armor_wire.MANIFEST).read_bytes()
    if armor_wire.sha(manifest)!=stock_digest:
        raise ValueError("Same-job stock manifest changed")
    first,_,n,_,ids,*_ = manifest.decode("ascii").splitlines()
    if first!="F4PAPORT-source-runtime/2" or n!="nonce\t"+nonce:
        raise ValueError("Expected this job's generated /2 baseline")
    nv=ordinary(fnv/"FalloutNV.esm")
    four=ordinary(fo4/"Fallout4.esm")
    _, nv_hash, fo4_hash, _=ids.split("\t")
    if hash_path(nv)!=nv_hash or hash_path(four)!=fo4_hash:
        raise ValueError("Installed base masters refute this job")
    require_armor_space(job)
    old=ordinary(stock/armor_wire.ESP).read_bytes()
    roles={}
    for line in manifest.decode("ascii").splitlines():
        t=line.split("\t")
        if len(t)!=4 or t[0]!="file": continue
        name,size,digest=t[1:]
        p=Path(name)
        if p.is_absolute() or not p.parts or p.as_posix()!=name or ".." in p.parts or "\\" in name or name in roles:
            raise ValueError("Invalid source role")
        f=ordinary(stock/p)
        if f.stat().st_size!=int(size) or hash_path(f)!=digest:
            raise ValueError("A fresh stock source role changed: "+name)
        roles[name]=f
    if not roles or armor_wire.ESP not in roles:
        raise ValueError("Incomplete same-job stock core")
    check_current()
    decoder=load_decoder(addon)
    from importlib import import_module
    pkg="_t45_local_decoder.pyn."
    nif=import_module(pkg+"pynifly")
    structs=import_module(pkg+"structs")
    bgsmaterial=import_module(pkg+"bgsmaterial")
    from PIL import Image
    nif.NifFile.Load(str(ordinary(addon/"NiflyDLL.dll")))
    scratch=job/("armor-work-"+nonce)
    scratch.mkdir()
    # The launcher's supervised Blender worker emitted both from the same
    # stock baseline in this job. Never load these roles from a profile.
    local_motion=ordinary(job/("native-motion-"+nonce),True)
    worn_catalog=ordinary(local_motion/"worn-catalog-v1.tsv").read_bytes()
    worn_exterior=ordinary(local_motion/"worn-exterior-guide-v1.tsv").read_bytes()
    armor_wire.check_native_motion(worn_catalog,worn_exterior)
    check_current()
    scan=scratch/"scan"; scan.mkdir()
    conv=scratch/"convert"; conv.mkdir()
    pending=job/("armor-wire-"+nonce+".pending")
    if pending.exists() or pending.is_symlink():
        raise ValueError("Refusing a pre-existing armor wire")
    payload=scratch/"wire"
    if not no_payload:
        payload.mkdir()
    wrote=set()
    def receive(key,buf):
        check_current()
        if no_payload:
            return
        q=Path(key)
        if q.is_absolute() or q.as_posix()!=key or ".." in q.parts or key in wrote:
            raise ValueError("Unexpected or repeated armor output")
        p=payload/q
        p.parent.mkdir(parents=True,exist_ok=True)
        if p.parent.resolve()!=p.parent:
            raise ValueError("Redirected armor output")
        with p.open("xb") as dest:
            dest.write(buf)
        wrote.add(key)
    r,db=read_roster(fo4)
    a=scan_assets(fo4,r,nif,bgsmaterial,prepare_inputs.read_gnrl,scan)
    typed=compile_slots(r,a)
    supp=generate(fo4,addon,
                  ordinary(stock/"paired-poses.json"),
                  ordinary(stock/"meshes/T45StockProbe/T45StockFrame.nif"),
                  prepare_inputs,decoder,armor_park_bind)
    frame,defs,inventory,_,omitted=convert_locally(fo4,conv,r,db,a,typed,prepare_inputs,nif,structs,bgsmaterial,
                                        Image,armor_materials,output=receive,allow_neutral_fx=neutral_fx)
    sources={x["plugin"]for d in defs.values()for x in d["key"].values()if x}
    for k in defs:
        row=next(v for v in r["parts"]if v["key"]==k)
        sources.update(r["omods"][m]["source"].lower()for m in row["templates"][0]["mods"])
    pins={p.lower():v["sha256"]for p,v in r["plugins"].items()if p.lower() in sources}
    if len(pins)!=len(sources):
        raise ValueError("Unresolved dependency master for a checked armor role")
    selected={n:(r["bytes"],r["sha256"])for n,r in inventory.items()}
    ext,catalog,outer=armor_wire.encode(manifest,old,list(defs.values()),[frame],pins,selected,
                                       supp[armor_wire.WORN],supp[armor_wire.PARK],
                                       worn_catalog=worn_catalog,worn_exterior=worn_exterior)
    if not no_payload:
        for name,file in roles.items():
            if name!=armor_wire.ESP:
                receive(name,file.read_bytes())
        for name,buf in ((armor_wire.ESP,ext),(armor_wire.CATALOG,catalog),
                         (armor_wire.WORN,supp[armor_wire.WORN]),(armor_wire.PARK,supp[armor_wire.PARK]),
                         (armor_wire.WORN_CATALOG,worn_catalog),(armor_wire.WORN_EXTERIOR,worn_exterior),
                         (armor_wire.MANIFEST,outer)):
            receive(name,buf)
        check_current()
        for line in outer.decode("ascii").splitlines():
            t=line.split("\t")
            if len(t)==4 and t[0]=="file":
                _,name,n,h=t
                p=ordinary(payload/name)
                if p.stat().st_size!=int(n) or hash_path(p)!=h:
                    raise ValueError("Armor output changed before publication: "+name)
        if hash_path(nv)!=nv_hash or hash_path(four)!=fo4_hash:
            raise ValueError("An installed master changed during armor Prepare")
        check_current()
        payload.rename(pending)
    return {"schema":"f4paport.armor-wire-generated/1","staged":not no_payload,
            "published":False,"manifest_sha256":armor_wire.sha(outer),"definitions":len(defs),
            "armor_geometry_roles":len(inventory),"declared_missing":typed["unavailable"],
            "explicit_neutral_fx":sorted(omitted)}


if __name__=="__main__":
    cli=argparse.ArgumentParser(description=__doc__)
    for p in ("job","fnv","fo4","addon"):
        cli.add_argument("--"+p,required=True,type=Path)
    cli.add_argument("--nonce",required=True)
    cli.add_argument("--stock-digest",required=True)
    cli.add_argument("--neutral-static-fx",action="store_true")
    cli.add_argument("--check-only",action="store_true")
    x=cli.parse_args()
    try:
        result=generate_armor_job(x.job,x.fnv,x.fo4,x.addon,x.nonce,x.stock_digest,
                            neutral_fx=x.neutral_static_fx,no_payload=x.check_only)
    except (OSError,ValueError) as exc:
        print("F4PAPORT Prepare armor: "+str(exc),file=sys.stderr)
        raise SystemExit(2)
    print(json.dumps(result,sort_keys=True,ensure_ascii=True),flush=True)
