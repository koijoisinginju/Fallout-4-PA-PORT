"""Final three source-owned runtime/1 roles, no lifecycle activation."""
import json,shutil
def emit_final_native(out,pending,cancel,source,fnv,fo4,tool,addon,blender,ordinary,hash_file,write_once,stop,run):
    stop(cancel)
    work=out/"final-native-work";work.mkdir()
    own=work/"startup";head=out/"inhibited-weighted-head"
    pre=[blender,"--background","--factory-startup","--disable-autoexec","--python-exit-code","7","--python"]
    with (out/"source-final-native-startup.log").open("xb") as log:
        run([*pre,source/"final_native/source_startup_pair_job.py","--","--job",out,
             "--source",source,"--fo4",fo4,"--addon",addon,"--out",own],cancel,out,log)
    with (out/"source-final-weighted-head.log").open("xb") as log:
        run([*pre,source/"final_native/emit_owned_weighted_head_source_qa.py","--","--cohort",out,
             "--fnv",fnv,"--fnvtool",tool,"--addon",addon,"--out",head,
             *(v for d in ("final_native","carrier","worn","donor","fit") for v in ("--import-dir",source/d))],cancel,out,log)
    def info(path):
        p=ordinary(path,False)
        d=json.loads(p.read_text(encoding="utf8"))
        if d.get("installable") is not False or d.get("mount_allowed") is not False:
            raise ValueError("Not an inhibited original source final phase")
        return d,hash_file(p)
    sd,sh=info(own/"SOURCE-PAIR-AND-OWNED-STARTUP.QA.json")
    hd,hh=info(head/"SOURCE-WEIGHTED-HEAD-WIRE.QA.json")
    if (sd["schema"]!="f4paport.same-job-native-pair-and-startup/1" or not sd["separate_startup_never_stock_clip_fallback"]
        or sd["reviewed_absolute_startup"]["f263_u"]["19"]>6e-5 or hd["frame_count"]!=104
        or hd["stock_skin_readback_max_u"]>=8e-4 or hd["runtime_draw_bound"] is not False
        or hd["same_source_startup_skin_match_sha256"]!=hash_file(ordinary(out/"reviewed-fit-witness/reviewed-clock-fitted-skin.qa.json",False))):
        raise ValueError("Final native source phase does not share actual startup/face ownership")
    files={}
    for role,src,sha in (
        ("paired-poses.json",out/"native64-witness/candidate/paired-poses.json.nvqa",sd["relative_native_clips"]["sha256"]),
        ("source-v1/native-startup.f4bind",own/"native-startup.f4bind.nvqa",sd["reviewed_absolute_startup"]["sha256"]),
        ("source-v1/weighted-head.f4ph",head/"weighted-head.f4ph.nvqa",hd["wire"]["sha256"]),
    ):
        stop(cancel)
        p=ordinary(src,False)
        leaf=pending/(role+".nvqa")
        leaf.parent.mkdir(parents=True,exist_ok=True)
        if hash_file(p)!=sha:raise ValueError("Final native bytes changed before staging: "+role)
        with p.open("rb") as f,leaf.open("xb") as t:shutil.copyfileobj(f,t)
        if hash_file(p)!=sha or hash_file(leaf)!=sha:raise ValueError("Final native bytes changed in staging: "+role)
        files[role]=sha
    write_once(out/"SOURCE-STARTUP-PAIRED-AND-WEIGHTED-HEAD.QA.json",
        {"schema":"f4paport.source-final-owned-roles/1","installable":False,"mount_allowed":False,
         "source_native_startup_and_pair_sha256":sh,"source_weighted_stock_head_sha256":hh,
         "remaining_live_pose_verification":True,"seed_roles_sha256":files})
    stop(cancel)
    print("SOURCE_PREFLIGHT_FINAL_NATIVE_ROLES_FINISHED",len(files),flush=True)
