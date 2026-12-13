"""Same-job reviewed-clock fitted skin; no old cache or accepted scene."""
import json
import shutil
WIRE={
 **{f"mesh-{i}.{e}":f"F4PAPORT-v2/armored-bind/mesh-{i}.{e}" for i in (18,19,20) for e in ("bp32","ib32","w32")},
 **{f"mesh-{i}.{e}":f"F4PAPORT-v2/mesh-cache/mesh-{i}.{e}" for i in (18,19,20) for e in ("p6","tri","uv") if (i,e)!=(19,"tri")},
 **{n:"F4PAPORT-v2/handoffs/"+n for n in ("f252-mesh-18.p6","f459-mesh-18.p6","f459-mesh-19.p6","f459-mesh-20.p6")},
}
def emit_skin(out,pending,cancel,source,reviewed,fnv,fo4,tool,addon,blender,ordinary,hash_file,write_once,stop,run):
    stop(cancel)
    review=ordinary(reviewed/"closed_to_walk_qa.motion.json",False)
    scratch=out/"reviewed-fit-work";private=out/"reviewed-fit-witness";scratch.mkdir()
    with (out/"reviewed-fit.log").open("xb") as log:
        run([blender,"--background","--factory-startup","--disable-autoexec","--python-exit-code","7",
             "--python",source/"fit/regenerate_reviewed_worn_skin_qa.py","--",
             "--source-root",source,"--review",review,"--scratch",scratch,"--out",private,
             "--fo4",fo4,"--fnv",fnv,"--tool",tool,"--addon",addon],cancel,out,log)
    desc=ordinary(private/"reviewed-clock-fitted-skin.qa.json",False)
    proof=json.loads(desc.read_text(encoding="utf8"));slots=proof.get("slots",{});body=slots.get("mesh-19",{})
    if (proof.get("schema")!="f4paport.reviewed-clock-fitted-skin-qa/1"
        or proof.get("installable") is not False or proof.get("mount_allowed") is not False
        or proof.get("frozen_review_numerical_proof",{}).get("verified_integer_frames")!=62
        or body.get("paired_rows")!=414 or not 0<=body.get("f263_error_u",1)<=6e-5
        or not all(0<=slots.get(k,{}).get("position_error",1)<=limit
          for k,limit in (("mesh-18",1e-4),("mesh-19",6e-5),("mesh-20",6e-5)))
        or "wrong-f263-bind" not in proof.get("negative_checks",{})):
        raise ValueError("Fresh fitted bind did not pass paired f253/f263 and 414 rows")
    selected={}
    for n,role in WIRE.items():
        stop(cancel)
        src=ordinary(private/"qa-wire"/(n+".nvqa"),False)
        h=hash_file(src); item=proof["payload"][n]
        if h!=item["sha256"] or src.stat().st_size!=item["size"]:
            raise ValueError(f"Fresh reviewed bind disagrees with typed inventory: {role}")
        to=pending/(role+".nvqa");to.parent.mkdir(parents=True,exist_ok=True)
        with src.open("rb") as f,to.open("xb") as g:shutil.copyfileobj(f,g)
        if hash_file(to)!=h or hash_file(src)!=h:raise ValueError(f"Fresh bind changed: {role}")
        selected[role]=h
    write_once(out/"SOURCE-REVIEWED-SKIN-ROLE-PROOF.QA.json",
        {"schema":"f4paport.local-source-reviewed-bind/1","installable":False,"mount_allowed":False,
         "producer_sha256":hash_file(desc),"seed_roles_sha256":selected,"slots":slots,"edges":proof["edges"],
         "material_exclusion":"mesh-19.tri remains private until 311-face collar role is deterministically linked"})
    stop(cancel)
    print(f"SOURCE_PREFLIGHT_REVIEWED_FIT_FINISHED {len(selected)} inert roles",flush=True)
