"""Join only real normalized stock and two complete fresh banks into inert source seed."""
import json, shutil

def emit_transition(out, pending, cancel, source, fnv,fo4,tool,addon,blender,ordinary,hash_file,write_once,stop,run):
    root=out/"frozen-carrier-work";root.mkdir()
    owned=out/"reviewed-fit-witness"
    for phase in ("capture-entry","capture-exit","normalize-entry","normalize-exit","transition","worn-face","both-banks"):
        stop(cancel)
        with (out/f"carrier-{phase}.log").open("xb") as log:
            run([blender,"--background","--factory-startup","--disable-autoexec","--python-exit-code","7",
                 "--python",source/"carrier/source_carrier_job.py","--",phase,"--source",source,
                 "--work",root,"--fnv",fnv,"--fo4",fo4,"--tool",tool,"--addon",addon,"--fresh-skin",owned],
                 cancel,out,log)
    def get(relative):
        f=ordinary(root/relative,False);d=json.loads(f.read_text(encoding="utf-8"))
        if d.get("mount_allowed") is not False or d.get("installable") is not False:
            raise ValueError("Carrier document is not an explicitly inhibited source output")
        return d,hash_file(f)
    banks,bd=get("complete-banks/frozen-complete-boundaries.qa.json")
    tr,td=get("transition/frozen-transition-wire.qa.json")
    face,fd=get("worn-face/reviewed-owned-worn-face-qa.json")
    if (banks.get("schema")!="f4paport.frozen-complete-boundary-audit-qa/1" or
        banks.get("production_approved") is not False or banks.get("rows")!={"252":12,"459":10,"rows_per_role":65}
        or banks["worn_face"]["sha256"]!=fd or banks["transition"]["sha256"]!=td or
        banks["worn_skin"]["sha256"]!=hash_file(ordinary(owned/"reviewed-clock-fitted-skin.qa.json",False))):
        raise ValueError("Not the same fresh complete two-bank cohort")
    packed={}
    def pin(relative, role, meta):
        stop(cancel)
        base=ordinary(root/relative,False)
        h=hash_file(base)
        if h!=meta["sha256"] or base.stat().st_size!=meta["bytes"]:
            raise ValueError(f"Carrier component changed before seed join: {role}")
        leaf=pending/(role+".nvqa");leaf.parent.mkdir(parents=True,exist_ok=True)
        with base.open("rb") as f, leaf.open("xb") as g:shutil.copyfileobj(f,g)
        if hash_file(leaf)!=h or hash_file(base)!=h:raise ValueError(f"Carrier role changed during join: {role}")
        packed[role]=h
    kf={}
    for phase,seq in (("entry","NVFT45Enter01"),("exit","NVFT45Exit01")):
        parent=f"normalized-{phase}"
        d,h=get(parent+"/frozen-carrier-conversion.qa.json")
        n=seq+".kf.nvqa";e=d["payloads"][n]
        if (d["frozen_role"]!=phase or d["source_unchanged_stock_kf"]!=e or
            d["max_absolute_determinant_error_after_normalization"]>=1.5e-5 or
            d["count"]!=(504 if phase=="entry" else 241) or
            tr[phase+"_carrier"]["sha256"]!=h):
            raise ValueError("Carrier readback or handoff is inconsistent")
        pin(parent+"/"+n,f"meshes/characters/_male/idleanims/nvft45pa/{seq}.kf",e)
        kf[phase]={"stock_kf":e["sha256"],"normalized_rows":d["count"],
                   "rigid_basis_error":d["max_absolute_determinant_error_after_normalization"]}
    for i in range(18):
        for ext in ("tri","uv","p6"):
            n=f"mesh-{i:02}.{ext}"
            start,table=("transition/qa-wire/",tr["payload"]) if i>=7 else ("worn-face/",face["files"])
            pin(start+n+".nvqa","F4PAPORT-v2/mesh-cache/"+n,table[n])
    for frame,indices,start in ((252,range(7,18),"transition/qa-edges/"),(459,range(7),"worn-face/")):
        for i in indices:
            n=f"f{frame}-mesh-{i:02}.p6"
            pin(start+n+".nvqa","F4PAPORT-v2/handoffs/"+n,banks["boundary_roles"][n])
    if len(packed)!=74:
        raise ValueError("Expected 74 exact transition/facial roles")
    write_once(out/"SOURCE-FROZEN-CARRIER-BANK-ROLES.QA.json",
       {"schema":"f4paport.local-source-frozen-carrier-banks/1","installable":False,"mount_allowed":False,
        "source_banks_sha256":bd,"structure":banks["rows"],"source_check":kf,"seed_roles_sha256":packed,
        "no_visual_or_live_head_acceptance_claim":True})
    stop(cancel)
    print("SOURCE_PREFLIGHT_FROZEN_BANKS_FINISHED",len(packed),"22 total banks",flush=True)
