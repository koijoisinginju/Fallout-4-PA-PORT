"""Aggregate owned source components behind a hard non-installable QA boundary.

The established component producers are rerun from installed FO4/FNV, and
their real format-checked results are joined, not copied from a package.
This is not a production cache, Prepare input, mod folder, or activation proof.
"""
from argparse import ArgumentParser
from math import isfinite
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import re
import struct
import subprocess
import sys

sys.dont_write_bytecode=True
from owned_components_qa import (
    HAND, FRAME_FILES, TRI as CUFF_TRI, UV as CUFF_UV, MARKER, PENDING, H,
    _frame_dds, _location, _ordinary, _png, _read_json, _write_once, canonical, digest,
    verify as verify_components,
)
from owned_cuff_wire_preview import inspect_cuff_wire

HERE=Path(__file__).resolve().parent
RECEIPT="owned-family-aggregate-qa.json"
CUFF_COHORT="F4PAPORT-v2/mesh-cache/mesh-20.p6"
CUFF_EDGE="F4PAPORT-v2/handoffs/f459-mesh-20.p6"
BODY_FILES={
    "source-body-preview.tri":(2688,7*4),
    "source-body-preview.uv":(8012,2*4),
    "source-body-selected-poses.p6":(13,1529*24),
}
HAND_FILES={
    "mesh-18.tri":(1326,7*4),
    "mesh-18.uv":(3978,2*4),
    "mesh-18.p6":(415,2237*24),
    "f252-mesh-18.p6":(65,2237*24),
    "f459-mesh-18.p6":(65,2237*24),
}
COMPONENT_MAP={
    HAND:"textures/neutral-worn-hand-color.png",
    "textures/T45StockProbe/frame_d.dds":"textures/frame-original-diffuse.dds",
    "textures/T45StockProbe/frame_n.dds":"textures/frame-original-normal.dds",
    CUFF_TRI:"cuffs/native-cuff-layout.tri",
    CUFF_UV:"cuffs/native-cuff-uv.uv",
}
CUFF_MAP={
    CUFF_TRI:COMPONENT_MAP[CUFF_TRI],CUFF_UV:COMPONENT_MAP[CUFF_UV],
    CUFF_COHORT:"cuffs/native-cuff-closed-cohort.p6",
    CUFF_EDGE:"cuffs/native-cuff-exit-edge.p6",
}
HAND_MAP={n:"hands/"+n for n in HAND_FILES}
BODY_MAP={n:"body-qa/"+n for n in BODY_FILES}
SIZE={
    **{COMPONENT_MAP[k]:128+3*n*n for k,(_,n) in FRAME_FILES.items()},
    CUFF_MAP[CUFF_TRI]:4032,CUFF_MAP[CUFF_UV]:3200,
    CUFF_MAP[CUFF_COHORT]:414*106*24,CUFF_MAP[CUFF_EDGE]:65*106*24,
    **{HAND_MAP[k]:a*b for k,(a,b) in HAND_FILES.items()},
    **{BODY_MAP[k]:a*b for k,(a,b) in BODY_FILES.items()},
}
FILES={COMPONENT_MAP[HAND],*SIZE}
FAMILY_SET={"original-frame-dds","neutral-hand-color","closed-cuffs","closed-hands","sparse-worn-body"}
BODY_FRAME_SET=[253.,256.,265.,315.,334.5,335.,382.5,383.,399.,406.,452.,459.,459.5]
GAPS={
    "role": "wire diagnostics, not certified playback",
    "normal_prepare_enabled": False,
    "required_regular_meshes":21,
    "locally_generated_full_sample_witnesses":["mesh-18","mesh-20"],
    "sparse_noncompatible_body_witness":"mesh-19",
    "unbuilt_regular_ranges":["mesh-00..mesh-17","mesh-19 complete cohort"],
    "entry_edge_missing":[f"mesh-{n:02d}" for n in range(7,18)],
    "exit_edge_missing":[*[f"mesh-{n:02d}" for n in range(7)],"mesh-19"],
    "entry_edge_existing_qa":["mesh-18"],
    "exit_edge_existing_qa":["mesh-18","mesh-20"],
    "blocking_families":[
        "complete source-derived Courier entry/exit and live left glove/device clearance",
        "fitted native wearer shape, body collar and both live face/neck boundaries",
        "verified matching first step and complete worn pose/material/normal/tint linkage",
        "complete source-derived runtime armature/cache, paired motion, frame/armor and placement assets",
        "clean preparation receipt and profile activation with no old/QA fallback",
        "isolated end-to-end run from own installs, including both handoffs and compatibility",
    ],
}
def _valid_hash(v):
    return isinstance(v,str) and H.fullmatch(v) is not None


def _table(raw):
    return {p:{"bytes":len(b),"sha256":digest(b)} for p,b in raw.items()}


def _receipt(raw,proof):
    if (not isinstance(proof,dict) or set(proof)!=FAMILY_SET
            or not all(_valid_hash(v) for v in proof.values())):
        raise ValueError("Missing or invalid local source proof identities")
    table=_table(raw)
    return {"schema":"F4PAPORT.owned-family-aggregate-qa/v1",
        "complete":False,"installable":False,"mount_allowed":False,"runtime_visual_parity":False,
        "approval_or_old_package_input":False,"source_families":proof,"gap":GAPS,
        "sparse_body_frames":BODY_FRAME_SET,"files":table,"manifest_sha256":digest(canonical(table)),
        "source_proof_table_sha256":digest(canonical(proof))}


def _check_triangle_wire(T,U,n,vertices,loops):
    used=set()
    if len(T)!=n*28 or len(U)!=loops*8:
        raise ValueError("Unexpected source layout wire size")
    for t in struct.iter_unpack("<7I",T):
        if (max(t[:3])>=vertices or len(set(t[:3]))!=3 or max(t[3:6])>=loops or t[6]!=0):
            raise ValueError("Out-of-range native vertex/UV or non-diagnostic material")
        used.update(t[:3])
    if len(used)!=vertices or any(not isfinite(x) for v in struct.iter_unpack("<2f",U) for x in v):
        raise ValueError("Missing native topology or nonfinite UV")


def _check_pose_wire(raw,rows,n):
    if len(raw)!=rows*n*24:
        raise ValueError("Unexpected pose wire length")
    for x,y,z,a,b,c in struct.iter_unpack("<6f",raw):
        if (not all(isfinite(v) for v in (x,y,z,a,b,c)) or max(abs(x),abs(y),abs(z))>10000.
                or not .95<=a*a+b*b+c*c<=1.05):
            raise ValueError("Corrupt local pose coordinates or normal")


def validation(raw):
    if set(raw)!=FILES or any(len(raw[p])!=l for p,l in SIZE.items()):
        raise ValueError("Missing, extra, or wrong-size aggregate QA member")
    _png(raw[COMPONENT_MAP[HAND]])
    for name in FRAME_FILES:
        _frame_dds(name,raw[COMPONENT_MAP[name]])
    inspect_cuff_wire(raw[CUFF_MAP[CUFF_TRI]],raw[CUFF_MAP[CUFF_UV]])
    _check_triangle_wire(raw[HAND_MAP["mesh-18.tri"]],raw[HAND_MAP["mesh-18.uv"]],1326,2237,3978)
    _check_triangle_wire(raw[BODY_MAP["source-body-preview.tri"]],raw[BODY_MAP["source-body-preview.uv"]],2688,1529,8012)
    for k,L in ((CUFF_COHORT,414),(CUFF_EDGE,65)):
        _check_pose_wire(raw[CUFF_MAP[k]],L,106)
    for k,(L,record) in HAND_FILES.items():
        if record==2237*24:
            _check_pose_wire(raw[HAND_MAP[k]],L,2237)
    _check_pose_wire(raw[BODY_MAP["source-body-selected-poses.p6"]],13,1529)


def _list_exact(root,filepaths):
    paths=set(filepaths)
    dirs={parent.as_posix() for p in paths for parent in Path(p).parents if parent!=Path(".")}
    _ordinary(root,directory=True)
    todo=[root]
    while todo:
        for path in todo.pop().iterdir():
            key=path.relative_to(root).as_posix()
            if key in paths:
                _ordinary(path,directory=False)
                paths.remove(key)
            elif key in dirs:
                _ordinary(path,directory=True)
                dirs.remove(key);todo.append(path)
            else:
                raise ValueError(f"Unsupported aggregate item: {key}")
    if paths or dirs:
        raise ValueError("Missing required aggregate file or marker")


def verify(out):
    _location(out,())
    _list_exact(out,{MARKER,RECEIPT,*("qa-payload/"+f for f in FILES)})
    if canonical(_read_json(out/MARKER))!=canonical(PENDING):
        raise ValueError("Aggregate QA marker must forbid installation")
    content={}
    for p in FILES:
        item=out/"qa-payload"/p
        l=item.stat().st_size
        if (p in SIZE and l!=SIZE[p]) or (p not in SIZE and not 33<l<=32<<20):
            raise ValueError(f"Unexpected aggregate size: {p}")
        content[p]=item.read_bytes()
    current=_read_json(out/RECEIPT)
    if not isinstance(current,dict) or canonical(current)!=canonical(_receipt(content,current.get("source_families"))):
        raise ValueError("Aggregate receipt or manifest disagrees with generated files")
    validation(content)
    return current


def _collect(container,route,raw,prefix=None):
    top=container/prefix if prefix else container
    for key,mapped in route.items():
        source=top/key
        _ordinary(source,directory=False)
        expected=SIZE.get(mapped)
        length=source.stat().st_size
        if (expected is not None and length!=expected) or (expected is None and not 33<length<=32<<20):
            raise ValueError(f"Wrong verified-producer file length: {key}")
        blob=source.read_bytes()
        if mapped in raw and raw[mapped]!=blob:
            raise ValueError("Owned cuff layout disagrees between independent family generators")
        raw[mapped]=blob


def _run(command):
    child=subprocess.run(command,capture_output=True,text=True,encoding="utf-8",errors="replace",check=False)
    if child.returncode:
        # Local CLI error only, no package or publication action.
        msg=(child.stderr+"\n"+child.stdout)[-1800:]
        raise ValueError(f"Private QA producer failed (exit {child.returncode}):\n{msg}")
    return child.stdout


def _json_banner(stdout,schema):
    rows=[]
    for line in stdout.splitlines():
        if line.startswith("{"):
            x=json.loads(line)
            if isinstance(x,dict) and x.get("schema")==schema:
                rows.append(x)
    if len(rows)!=1:
        raise ValueError(f"Missing unique verified {schema} banner")
    return rows[0]


def build(fo4,fnv,tool,addon,blender,scratch,out):
    fo4,fnv,tool,addon,blender=[x.resolve(strict=True) for x in (fo4,fnv,tool,addon,blender)]
    protected=(fo4.parent,fnv.parent)
    _location(scratch,protected);_ordinary(scratch,directory=True)
    _location(out,protected)
    if out.exists():
        raise ValueError("Use a new private aggregate QA destination")
    if not (fo4/"Fallout4.esm").is_file() or not (fnv/"FalloutNV.esm").is_file():
        raise ValueError("Both original games are required")
    raw={}
    with TemporaryDirectory(prefix="owned-family-proof-",dir=scratch) as tmp:
        work=Path(tmp)
        components,cuff,hand,body=(work/n for n in ("paint","cuffs","hands","body"))
        _run([sys.executable,"-B",HERE/"owned_components_qa.py","hand","--include-cuff-layout",
              "--include-frame-textures","--fo4",fo4,"--fnv",fnv,"--tool",tool,"--addon",addon,"--out",components])
        comp_rcpt=verify_components(components)
        headless=[blender,"-b","-t","2","--factory-startup","--disable-autoexec","--python-exit-code","4","--python"]
        bargs=["--fo4",fo4,"--fnv",fnv,"--tool",tool,"--addon",addon,"--scratch",work]
        cuff_cli=HERE/"owned_cuff_pose_qa.py"
        _run([*headless,cuff_cli,"--","create",*bargs,"--out",cuff])
        _run([*headless,cuff_cli,"--","verify","--out",cuff])
        cuff_doc=_read_json(cuff/"owned-cuff-p6-qa.json")
        hargs=["--fo4",fo4,"--addon",addon,"--scratch",work]
        hdoc=_json_banner(_run([*headless,HERE/"owned_worn_hand_pose_preview.py","--",*hargs,"--out",hand]),
                          "F4PAPORT.owned-hands-preview/v1")
        _list_exact(hand,{MARKER,*HAND_FILES})
        bcli=HERE/"run_owned_body_partial_qa.py"
        _run([*headless,bcli,"--","create",*bargs,"--out",body])
        _run([*headless,bcli,"--","verify","--out",body])
        bdoc=_read_json(body/"owned-body-partial-qa.json")

        # Normalize the private members into one clearly non-production tree.
        _collect(components,COMPONENT_MAP,raw,"payload")
        _collect(cuff,CUFF_MAP,raw,"payload")
        _collect(hand,HAND_MAP,raw)
        _collect(body,BODY_MAP,raw)
        if (_table({k:raw[m] for k,m in HAND_MAP.items()})!=hdoc.get("files")
                or hdoc.get("installable") is not False
                or canonical(_read_json(hand/MARKER))!=canonical(PENDING)):
            raise ValueError("Standalone hand proof no longer matches verified rows")
        proof={
            "neutral-hand-color":digest(canonical(comp_rcpt["families"]["worn-neutral-hand-color"])),
            "original-frame-dds":digest(canonical(comp_rcpt["families"]["native-mechanical-frame-textures"])),
            "closed-cuffs":cuff_doc["manifest_sha256"],
            "closed-hands":digest(canonical(hdoc)),
            "sparse-worn-body":bdoc["manifest_sha256"],
        }
    validation(raw)
    doc=_receipt(raw,proof)
    out.mkdir()
    _write_once(out/MARKER,canonical(PENDING))
    for name,blob in raw.items():
        p=out/"qa-payload"/name
        p.parent.mkdir(parents=True,exist_ok=True)
        _write_once(p,blob)
    _write_once(out/RECEIPT,canonical(doc))
    return verify(out)


def main(argv=None):
    p=ArgumentParser(description=__doc__)
    sub=p.add_subparsers(dest="mode",required=True)
    c=sub.add_parser("create")
    for name in ("fo4","fnv","tool","addon","blender","scratch","out"):
        c.add_argument("--"+name,type=Path,required=True)
    sub.add_parser("verify").add_argument("--out",type=Path,required=True)
    a=p.parse_args(argv)
    d=build(a.fo4,a.fnv,a.tool,a.addon,a.blender,a.scratch,a.out) if a.mode=="create" else verify(a.out)
    print("OWNED_AGGREGATE_SOURCE_QA_NONMOUNTABLE",len(d["files"]),d["manifest_sha256"],
          d["source_proof_table_sha256"],flush=True)


if __name__=="__main__":
    try:
        main()
    except (ValueError,OSError) as e:
        sys.exit(f"Private aggregate QA failed: {e}")