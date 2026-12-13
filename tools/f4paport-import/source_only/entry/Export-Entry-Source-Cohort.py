
"""Local non-mountable source entry cohort writer, uses no .blend or pose cache."""
from pathlib import Path
import runpy
api=runpy.run_path(str(Path(__file__).with_name("Author-Entry-Contacts.py")),run_name="entry_contact_authoring")
globals().update({k:v for k,v in api.items() if k not in ("__file__","__name__","__spec__","__package__","__cached__","__loader__")})
from transition_kf_fixture import _verify_roundtrip,_carried_rows
from transition_donors import generate
from export_frame_donor import export
out=stage/"local-entry-source-action-cohort-v1"
if out.exists():raise ValueError("Do not overwrite a prior QA stage tree")
with TemporaryDirectory(dir=stage,prefix="fresh-entry-kf-writer-") as t:
    w=Path(t); inp=w/"inputs";inp.mkdir()
    pairs=[("meshes/characters/_male/skeleton.nif","fnv-stock.nif"),
      ("meshes/furniture/stool01.nif","inputs/template.nif"),
      ("meshes/characters/_male/righthand.nif","fnv-R.nif"),
      ("meshes/characters/_male/lefthand.nif","fnv-L.nif"),
      ("meshes/characters/_male/lefthandpipboyglove.nif","fnv-glove.nif"),
      ("meshes/characters/_male/upperbody.nif","fnv-upperbody.nif"),
      ("meshes/pipboy3000/pipboyarm.nif","fnv-pipboy.nif")]
    srcnotes=[{"game":"fo4","archive":"Fallout4 - Animations.ba2","member":n,"sha256":sha} for n,sha in catalog.items()]
    for source,name in pairs:
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",source,w/name],
                       check=True,capture_output=True)
        srcnotes.append({"game":"fnv","archive":"Fallout - Meshes.bsa","member":source,"sha256":sha256((w/name).read_bytes()).hexdigest()})
    p="meshes/furniture/powerarmor/characterassets/powerarmorfurniture.nif"
    m0,blob=next(read_gnrl(fo4/"Fallout4 - Meshes.ba2",(p,)))
    srcnotes.append({"game":"fo4","archive":"Fallout4 - Meshes.ba2","member":m0,"sha256":sha256(blob).hexdigest()})
    from armor_donors import PARTS,ROOT
    for source in [f"{ROOT}/pa_t45_{n}.nif" for n in PARTS]+[f"{ROOT.removesuffix('/mods')}/frame.nif"]:
        try:
            nm,ba0=next(read_gnrl(fo4/"Fallout4 - Meshes.ba2",(source,)))
        except (StopIteration,TypeError,ValueError):
            continue
        srcnotes.append({"game":"fo4","archive":"Fallout4 - Meshes.ba2","member":nm,"sha256":sha256(ba0).hexdigest()})
    extra=(HUMAN+"/animations/furniture/powerarmor/neutral/exittostand.hkx",FURN+"/animations/exittostand.hkx",
           "meshes/actors/powerarmor/characterassets/skeleton.hkx")
    for nm,b0 in read_gnrl(fo4/"Fallout4 - Animations.ba2",extra):
        srcnotes.append({"game":"fo4","archive":"Fallout4 - Animations.ba2","member":nm,"sha256":sha256(b0).hexdigest()})
    skeleton=w/"fresh-transition.nif"
    axes=transition_rig(fo4,addon,tool,w/"fnv-stock.nif",skeleton)
    assert sha256(skeleton.read_bytes()).hexdigest()==game_inputs["generated_transition_nif"]
    p=K[0]["Bip01"].translation;ground=export(fo4,addon,w,tool,include_inset=False,
        extra_bones={b for b,_ in mounts.values()},unit_scale=1.,basis_yaw=float(info["yaw_deg"])*np.pi/180.,
        entry_marker=(p.x,p.y,0.))
    writer=generate(fo4,fnv,tool,addon,w)
    writer["order"][:]=list(tlayout)
    A=tuple(stock(float(f)) for f in range(1,253))
    name="NVFT45Enter01"
    rows=list(_carried_rows(A,tlayout,axes,ground))
    writer["save"](name,rows,Mclip.duration)
    wire=w/(name+".kf")
    _verify_roundtrip(tool,wire,name,Mclip.duration,rows,tlayout,carried=True)
    payload={"NOT_INSTALLABLE-entry-Courier.nvqa":wire.read_bytes(),
             "NOT_INSTALLABLE-entry-transition-rig.nvqa":skeleton.read_bytes(),
             "NOT_INSTALLABLE-entry-frame-donor.nvqa":(w/"frame-donor.nif").read_bytes()}
    def source_exact(s):
        return s["game"]+":"+s["member"]
    assert len({source_exact(s) for s in srcnotes})==len(srcnotes)
    files=[{"path":n,"sha256":sha256(x).hexdigest(),"bytes":len(x)} for n,x in sorted(payload.items())]
    metadata={"schema":"f4paport.source-action-stage/1","stage":"entry","mountable":False,
      "sources":srcnotes,"actions":{"entry":{"duration_seconds":Mclip.duration,"samples":Mclip.num_frames,
      "source_indices":list(range(len(srcnotes))),"outputs":files}},
      "acceptance":{"geometry":"failed","continuity":"failed","contacts":"failed"}}
    out.mkdir()
    for n,x in payload.items(): (out/n).write_bytes(x)
    (out/"stage.json").write_text(json.dumps(metadata,sort_keys=True,indent=2)+"\n",encoding="utf-8")
print("ENTRY_LOCAL_COHORT_CREATED",str(out),json.dumps(files),flush=True)

