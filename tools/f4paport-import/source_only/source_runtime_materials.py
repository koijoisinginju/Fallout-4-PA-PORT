"""Same-job original material bytes; never issues a live/publish/install receipt."""
import json,shutil
def emit_materials(out,pending,cancel,source,fnv,fo4,tool,addon,blender,python,ordinary,hash_file,write_once,stop,run):
    stop(cancel)
    raw=out/"fresh-tint-and-collar";images=out/"fresh-stock-images"
    base=["--code",source,"--job",out,"--fnv",fnv,"--fo4",fo4,"--tool",tool,"--addon",addon]
    with (out/"source-collar-tint.log").open("xb") as log:
        run([blender,"--background","--factory-startup","--disable-autoexec","--python-exit-code","7",
             "--python",source/"materials/source_tint_collar_job.py","--",*base,"--out",raw],cancel,out,log)
    with (out/"source-stock-images.log").open("xb") as log:
        run([python,"-B",source/"materials/source_stock_images_job.py",*base,"--tint",raw,"--out",images],cancel,out,log)
    def doc(dir,n):
        p=ordinary(dir/n,False);d=json.loads(p.read_text(encoding="utf8"))
        if d.get("mount_allowed") is not False or d.get("installable") is not False:
            raise ValueError("Unqualified material component")
        return d,hash_file(p)
    skin,sid=doc(raw,"COLLAR-311-AND-TINT.QA.json")
    art,aid=doc(images,"SOURCE-STOCK-IMAGE-READBACK.QA.json")
    if (skin["schema"]!="f4paport.fresh-owned-tint-and-311-collar/1" or
        art["schema"]!="f4paport.fresh-owned-stock-images/1" or skin["collar_faces"]!=311 or
        skin["texels"]!={"mesh-18:0":37219,"mesh-19:0":224781,"mesh-19:1":15061} or
        art["native_fnv_assignments"]["mesh-07"]["fallback_slot"] is not None or
        art["live_material_override_enabled"] is not False or
        hash_file(ordinary(pending/"F4PAPORT-v2/mesh-cache/mesh-19.p6.nvqa",False))!=skin["source_fitted_p6_sha256"]):
        raise ValueError("Fresh material policy, collar subset or body pose owner changed")
    roles={}
    def pin(src,role,digest):
        stop(cancel)
        src=ordinary(src,False);dest=pending/(role+".nvqa");dest.parent.mkdir(parents=True,exist_ok=True)
        if hash_file(src)!=digest:raise ValueError("Native material bytes changed before seed: "+role)
        with src.open("rb") as f,dest.open("xb") as g:shutil.copyfileobj(f,g)
        if hash_file(src)!=digest or hash_file(dest)!=digest:raise ValueError("Native material bytes changed during copy: "+role)
        roles[role]=digest
    cache="F4PAPORT-v2/mesh-cache/"
    for i in range(10):
        n=f"image-{i:03}.png.nvqa";pin(images/n,cache+n[:-5],art["role_pngs"][n])
    pin(images/"hand-color.png.nvqa","F4PAPORT-v2/worn-skin/hand-color.png",art["role_pngs"]["hand-color.png.nvqa"])
    pin(raw/"collar-311.tri.nvqa",cache+"mesh-19.tri",skin["collar_tri_sha256"])
    for area in ("hands","body","neck"):
        n=area+".uvmap.nvqa";pin(raw/n,"F4PAPORT-v2/worn-skin/live-tint/"+n[:-5],skin["wire"][n])
    if len(roles)!=15:raise ValueError("Wrong exact remaining native material roles")
    write_once(out/"SOURCE-NATIVE-MATERIAL-ROLES.QA.json",
        {"schema":"f4paport.fresh-native-material-roles/1","installable":False,"mount_allowed":False,
        "source_collar_and_tint_sha256":sid,"source_stock_images_sha256":aid,"seed_roles_sha256":roles,
        "retained_stock_underwear_not_overridden":True,"live_renderer_proven":False})
    stop(cancel)
    print("SOURCE_PREFLIGHT_NATIVE_MATERIALS_FINISHED",len(roles),"including 311-face split",flush=True)
