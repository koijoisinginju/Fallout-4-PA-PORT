"""Canonical, inert /3 armor package wire assembler for a single private build job.

Consumes generated roles in memory or verified metadata supplied by caller.
Does not stage, publish, select or grant. The Rust activation must independently
check the same files and installed masters before any production publish.
"""
from hashlib import sha256
import json
import re
import struct

ESP = "F4PAPORT.esp"
MANIFEST = "F4PAPORT-source-manifest-v1.txt"
CATALOG = "F4PAPORT-armor-catalog-v1.json"
WORN = "source-v1/armor-worn-local13.f4wo"
PARK = "source-v1/armor-park-bind-v1.json"
WORN_CATALOG = "source-v1/worn-catalog-v1.tsv"
WORN_CATALOG_SHA = "c231cc3448e1dd249d752e4f057679d19d61190cbb9feea265b2c49a8aca98d9"
WORN_EXTERIOR = "source-v1/worn-exterior-guide-v1.tsv"
WORN_EXTERIOR_SHA = "48ae7b36096b412cd54022a5fe006ba5c9b4b19a64081c480558b44d9948d2d1"
CORE_ESP = "e1c9a45e0462a4e221e13703f8c1aef499eff76fe2a06052c37e639c4513f9cc"
DIGEST = re.compile(r"[0-9a-f]{64}\Z")
TOKEN = re.compile(r"[a-z][a-z0-9_]*\Z")
ATOMIC = re.compile(r"[a-z0-9_.-]+\Z")
SLOTS = ("head","torso","arm_left","arm_right","leg_left","leg_right")


def need(ok, reason):
    if not ok:
        raise ValueError(reason)


def sha(b):
    return sha256(b).hexdigest()


def wire(obj):
    return (json.dumps(obj, sort_keys=True, ensure_ascii=True, separators=(",",":"), allow_nan=False)+"\n").encode("ascii")


def sub(tag, payload):
    return struct.pack("<4sH", tag, len(payload))+payload


def stock_extension(original, rows):
    """Preserves the verified 2151-byte stock extension; appends non-playable ARMO definitions."""
    need(len(original)==2151 and sha(original)==CORE_ESP and original[:4]==b"TES4"
         and original[24:28]==b"HEDR" and struct.unpack_from("<I",original,34)[0]==17,
         "Must extend the exact source-built stock ESP")
    values=[r["output_local"] for r in rows]
    need(values and values==sorted(set(values)) and all(type(v) is int and 0x2000<=v<0xffffff for v in values),
         "Invalid or duplicate local records")
    body=bytearray()
    for d in rows:
        name=d["label"]
        need(d["slot"] in SLOTS and TOKEN.fullmatch(d["edid"]) and TOKEN.fullmatch(d["set_id"])
             and 0<len(name)<=120 and name.isascii() and all(not(ord(c)<32 or ord(c)==127) for c in name),
             "Invalid inert ARMO name or side")
        block=sub(b"EDID", d["edid"].encode("ascii")+b"\0")+sub(b"FULL",name.encode("ascii")+b"\0")
        block+=sub(b"BMDT",bytes([0,0,0,0,0x60,0,0,0]))+sub(b"DATA",bytes(12))
        body.extend(struct.pack("<4sIIIIHH",b"ARMO",len(block),0,0x01000000|d["output_local"],0,15,0))
        body.extend(block)
    b=bytearray(original)
    struct.pack_into("<II",b,34,18+len(values),values[-1]+1)
    b.extend(struct.pack("<4sI4sIII",b"GRUP",24+len(body),b"ARMO",0,0,0)); b.extend(body)
    need(len(b)<=512<<10, "Oversize extended ESP")
    return bytes(b)


def cap(role):
    if not isinstance(role,str) or len(role)>180 or any(
            not ATOMIC.fullmatch(v) or v in (".","..") for v in role.split("/")):
        return 0
    for folder, ext, size in (("meshes","nif",32),("textures","dds",128),("materials","bgsm",1)):
        if role.startswith(folder+"/f4paport/parts/") and role.endswith("."+ext):
            return size<<20
    return 0


def role_line(role, entry, allowed):
    n,digest=entry
    need(type(n) is int and 0<n<=allowed and isinstance(digest,str) and DIGEST.fullmatch(digest),
         "Invalid role inventory: "+role)
    return f"file\t{role}\t{n}\t{digest}"


def record(buf):
    return len(buf),sha(buf)


def check_native_motion(worn_catalog,worn_exterior):
    need(len(worn_catalog)==1_248_468 and sha(worn_catalog)==WORN_CATALOG_SHA,
         "Native worn-action catalog differs from the approved stock recipe")
    need(len(worn_exterior)==292_717 and sha(worn_exterior)==WORN_EXTERIOR_SHA,
         "Native exterior motion differs from the approved stock recipe")


def encode(base, original, rows, frames, sources, assets, worn, parked, *,
           worn_catalog=None,worn_exterior=None):
    """Return ESP, catalog and outer manifest, with canonical order and checked role closure."""
    need(len(base)<=128<<10 and base.endswith(b"\n") and b"\r" not in base, "Invalid base manifest wire")
    lines=base.decode("ascii").splitlines()
    need(lines and lines[0]=="F4PAPORT-source-runtime/2", "Expected fresh stock /2 core descriptor")
    need(len(rows)<=128 and 0<len(frames)<=64 and 0<len(sources)<=11
         and all(source==source.lower() and DIGEST.fullmatch(d) for source,d in sources.items()),
         "Invalid catalog sources or bounds")
    rows=sorted(rows,key=lambda r:r["output_local"])
    keys={}
    used={}
    for row in rows:
        k=wire(row["key"])
        need(k not in keys, "Duplicate typed key")
        keys[k]=row["slot"]
        need(row["key"]["source"]["plugin"] in sources and
             (row["key"]["variant"] is None or row["key"]["variant"]["plugin"] in sources),
             "Typed source not in installed input roster")
        need(0<len(row["materials"])<=24 and len({x["role"] for x in row["materials"]})==len(row["materials"]),
             "Invalid appearance dependency count or duplication")
        for role_item in (row["mesh"],*row["materials"]):
            name=role_item["role"]
            inv=assets.get(name)
            need(inv and inv[1]==role_item["sha256"] and used.get(name,inv)==inv,
                 "Unverified role mapping: "+name)
            used[name]=inv
    placements=set()
    for frame in frames:
        need(frame["placement_local"] not in placements, "Duplicate authored frame placement")
        placements.add(frame["placement_local"])
        initial=frame["initial"]
        if initial is not None:
            need(len(initial["parts"])==len(SLOTS) and initial["source_furn"]["plugin"] in sources
                 and initial["source_lvli"]["plugin"] in sources, "Unknown original frame identity")
            need(all(k is None or keys.get(wire(k))==slot for slot,k in zip(SLOTS,initial["parts"],strict=True)),
                 "Wrong side or unavailable starting armor")
    need(used.keys()==assets.keys() and 0<len(assets)<=4096 and sum(v[0] for v in assets.values())<=4<<30,
         "Orphan, empty or oversized appearance payload")
    es=stock_extension(original,rows)
    if len({r["edid"] for r in rows})!=len(rows):
        raise ValueError("Duplicate typed editor ID")
    inner=wire(dict(schema="f4paport.armor-catalog/1",output_sha256=sha(es),sources=sorted(sources),
                    source_sha256=sources,definitions=rows,frames=frames))
    lines[0]="F4PAPORT-source-runtime/3-armor"
    old_esp=role_line(ESP,record(original),128<<20)
    need(lines.count(old_esp)==1, "The same source-built ESP must be named in the fresh core manifest")
    lines[lines.index(old_esp)]=role_line(ESP,record(es),512<<10)
    lines.extend((role_line(CATALOG,record(inner),2<<20),role_line(WORN,record(worn),3<<20),
                  role_line(PARK,record(parked),16<<10)))
    if worn_catalog is not None or worn_exterior is not None:
        need(worn_catalog is not None and worn_exterior is not None,"Incomplete native motion roles")
        check_native_motion(worn_catalog,worn_exterior)
        lines.extend((role_line(WORN_CATALOG,record(worn_catalog),2<<20),
                      role_line(WORN_EXTERIOR,record(worn_exterior),1<<20)))
    lines.extend(role_line(role,assets[role],cap(role)) for role in sorted(assets))
    result=("\n".join(lines)+"\n").encode("ascii")
    need(len(result)<=128<<10, "Extended manifest exceeds consumer limit")
    return es,inner,result
