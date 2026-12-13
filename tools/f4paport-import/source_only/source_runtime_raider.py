# SPDX-License-Identifier: GPL-3.0-or-later
"""Attach the verified original Raider liner to this one private source cohort."""
import json
import shutil

from source_raider_wire import ORDER, ORIGINAL_CHART, SOURCE, verify_files


def emit_raider(out,pending,cancel,source,fo4,addon,blender,ordinary,hash_file,write_once,stop,run):
    stop(cancel)
    work=out/"native-raider-witness"
    with (out/"source-raider.log").open("xb") as log:
        run([blender,"--background","--factory-startup","--disable-autoexec","--python-exit-code","7",
             "--python",source/"source_raider_wire.py","--",
             "--fo4",fo4,"--addon",addon,"--source",source,"--out",work],cancel,out,log)
    proof=ordinary(work/"proof.json",False)
    evidence=json.loads(proof.read_text(encoding="utf8"))
    if (evidence.get("schema")!="f4paport.native-raider-liner-verified/1"
        or evidence.get("mount_allowed") is not False or evidence.get("installable") is not False
        or evidence.get("chart")!=ORIGINAL_CHART or set(evidence.get("roles",()))!=set(ORDER)
        or evidence.get("source",{}).get("original_member_hashes")!={k:v[2] for k,v in SOURCE.items()}
        or (evidence.get("vertices"),evidence.get("triangles"))!=(2768,4414)
        or (evidence.get("first_frame"),evidence.get("end_exclusive_frame"))!=(253,460)
        or evidence.get("native_fo4_uv_not_blender_v_flip") is not True):
        raise ValueError("Wrong original closed Raider liner geometry/material/phase")
    files={r:ordinary(work/(r+".nvqa"),False) for r in ORDER}
    verify_files({k:p.read_bytes() for k,p in files.items()})
    selected={}
    for n,p in files.items():
        stop(cancel)
        role="source-v1/raider/"+n
        d=evidence["roles"][n]
        h=hash_file(p)
        if h!=d["sha256"] or p.stat().st_size!=d["bytes"]:
            raise ValueError("Raider role changed prior to join: "+role)
        to=pending/(role+".nvqa")
        to.parent.mkdir(parents=True,exist_ok=True)
        with p.open("rb") as f,to.open("xb") as g:shutil.copyfileobj(f,g)
        if to.stat().st_size!=d["bytes"] or hash_file(to)!=h or hash_file(p)!=h:
            raise ValueError("Raider role or provenance changed during join: "+role)
        selected[role]=h
    stop(cancel)
    write_once(out/"SOURCE-CLOSED-RAIDER-ROLES.QA.json",
               {"schema":"f4paport.source-closed-raider-roles/1","mount_allowed":False,"installable":False,
                "producer_receipt_sha256":hash_file(proof),"visibility_owner":"closed wearer only [253,460)",
                "prior_mesh_19_and_cuffs_are_validation_only":True,
                "native_uv_preserved":True,"seed_roles_sha256":selected})
    print("SOURCE_PREFLIGHT_CLOSED_RAIDER_FINISHED",len(selected),"original runtime-format roles",flush=True)

