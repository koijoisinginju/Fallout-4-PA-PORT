"""Fresh single-job stock carrier and bank adapter. Blender diagnostic only."""
from argparse import ArgumentParser
from hashlib import sha256
from pathlib import Path
from types import SimpleNamespace
import sys

def main():
    p=ArgumentParser()
    p.add_argument("phase",choices=("capture-entry","capture-exit","normalize-entry","normalize-exit","transition","worn-face","both-banks"))
    for k in ("source","work","fnv","fo4","tool","addon","fresh-skin"):p.add_argument("--"+k,type=Path,required=True)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    a.source=a.source.resolve(strict=True)
    code=a.source/"carrier"
    sys.path[:0]=list(map(str,(code,a.source/"donor",a.source/"worn",a.source/"fit")))
    a.work=a.work.resolve(strict=True)
    if (a.work.name!="frozen-carrier-work" or not a.work.parent.name=="qa-source-cohort"
        or a.fresh_skin.resolve(strict=True)!=a.work.parent/"reviewed-fit-witness"
        or any(a.work.is_relative_to(z.parent) for z in (a.fnv,a.fo4))):
        raise ValueError("All carrier phases require one fresh job with a same-invocation fitted skin")
    scratch=a.work/"scratch"
    scratch.mkdir(exist_ok=True)
    opts=dict(fnv=a.fnv,fo4=a.fo4,tool=a.tool,addon=a.addon,scratch=scratch)
    if a.phase.startswith("capture-"):
        from capture_frozen_stock_carrier_qa import run
        role=a.phase[8:]
        out=a.work/("raw-"+role);out.mkdir()
        run(SimpleNamespace(**opts,role=role,frozen=a.source,out=out,entry=a.work/"raw-entry"))
    elif a.phase.startswith("normalize-"):
        from normalized_stock_kf_replay_qa import run
        role=a.phase[10:]
        out=a.work/("normalized-"+role);out.mkdir()
        run(SimpleNamespace(**opts,input=a.work/("raw-"+role),out=out,entry=a.work/"normalized-entry"))
    elif a.phase=="transition":
        from assemble_frozen_transition_boundaries_qa import transition,unique_roots
        job=SimpleNamespace(**opts,entry=a.work/"normalized-entry",exit=a.work/"normalized-exit",out=a.work/"transition")
        unique_roots(job);transition(job)
    elif a.phase=="worn-face":
        from owned_reviewed_worn_face_qa import read_new_entry_witness,build_reviewed_worn_face,write_qa
        root=a.work/"raw-entry";rec=root/"frozen-carrier-conversion.qa.json"
        h,source=read_new_entry_witness(root/"entry-a-f252-head.qa.json",sha256(rec.read_bytes()).hexdigest())
        files,report=build_reviewed_worn_face(a.fo4,a.fnv,a.tool,a.addon,scratch,
           entry_a_f252_head=h,entry_provenance=source,frozen_clock_source=a.source/"worn/owned_worn_clock.py",
           face_producer_code=code/"owned_worn_face_f459_qa.py",face_reader_code=code/"owned_transition_face_assembly_qa.py")
        write_qa(a.work/"worn-face",files,report,(a.fo4.parent,a.fnv.parent,a.source,a.addon))
    else:
        from assemble_frozen_transition_boundaries_qa import complete,unique_roots
        job=SimpleNamespace(**opts,entry=a.work/"normalized-entry",exit=a.work/"normalized-exit",
               transition=a.work/"transition",worn_skin=a.fresh_skin,worn_face=a.work/"worn-face",
               worn_face_descriptor="reviewed-owned-worn-face-qa.json",worn_face_edge_dir="",
               out=a.work/"complete-banks")
        unique_roots(job);complete(job)
if __name__=="__main__":main()
