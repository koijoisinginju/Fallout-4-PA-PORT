"""Decode real installed FNV fallback/live-cloth links and FO4 base/neutral/cuff PNGs."""
from argparse import ArgumentParser
from hashlib import sha256
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import json,math,struct,sys
from PIL import Image,ImageChops,ImageFilter

def produce(a):
    root=a.code.resolve(strict=True)
    sys.path[:0]=list(map(str,(root/"materials",root/"donor",root/"worn")))
    import owned_fnv_transition_albedo_qa as f
    import owned_native_cuff_material_wire_qa as cuff
    import owned_native_hand_pre_neutral_qa as hand
    from neutral_worn_hands import regenerate
    from types import SimpleNamespace
    a.importer=root/"donor"
    h=lambda b:sha256(b).hexdigest()
    checked=lambda x:json.loads(x.read_text(encoding="utf8"))
    fit=a.job/"reviewed-fit-witness"
    sd=checked(fit/"reviewed-clock-fitted-skin.qa.json")
    t=a.job/"frozen-carrier-work/transition"
    fn=a.job/"frozen-carrier-work/worn-face"
    td=checked(t/"frozen-transition-wire.qa.json");fd=checked(fn/"reviewed-owned-worn-face-qa.json")
    tint=checked(a.tint/"COLLAR-311-AND-TINT.QA.json")
    def need(ok,why):
        if not ok:raise ValueError(why)
    need(all(p.get("installable") is False and p.get("mount_allowed") is False for p in (sd,td,fd,tint)),
         "Foreign or enabled source material cohort")
    def raw(p,meta):
        b=p.read_bytes()
        need(h(b)==meta["sha256"] and len(b)==meta.get("bytes",meta.get("size")),"Material chart or clock changed: "+p.name)
        return b
    def png(im):
        b=BytesIO();im.save(b,"PNG",compress_level=6);return b.getvalue()
    claims={};atlas={}
    a.scratch=a.job/"stock-material-scratch";a.scratch.mkdir()
    with TemporaryDirectory(dir=a.scratch,prefix="stock-material-") as folder:
        d=Path(folder)
        charts={};tex={}
        for k,(model,shape,native,idx,nv,nt) in f.SHAPES.items():
            member=f"meshes/characters/{model}.nif"
            if member not in charts:
                p=d/(Path(model).name+".nif")
                b=f.extract(a,f.MESH_BSA,member,p,4<<20)
                charts[member]=(h(b),json.loads(f.tool(a,"nif","decode","--schema",a.tool.parent/"schemas/nif",p)))
            digest,nif=charts[member];texture,nuv=f.native_graph(nif,shape)
            need(texture==native and len(nuv)==nv,"Wrong native FNV shader/material assignment "+k)
            record=(fd["source_faces"][k] if idx==5 else td["actual_face_sources"][k] if idx==1 else
                    td["installed_skin_sources"][k]["source_material"])
            need(record["member"]==member and record.get("source_sha256",record.get("sha256"))==digest,"Foreign FNV source shape")
            bed,manifest=(fn,fd["files"]) if idx==5 else (t/"qa-wire",td["payload"])
            blob={e:raw(bed/(k+"."+e+".nvqa"),manifest[k+"."+e]) for e in ("tri","uv","p6")}
            u=list(struct.iter_unpack("<ff",blob["uv"]));tri=list(struct.iter_unpack("<7I",blob["tri"]))
            need(len(tri)==nt and len(u)==3*nt and len(blob["p6"])==nv*24*(414 if idx==5 else 745) and
                 all(max(r[:3])<nv and max(r[3:6])<len(u) and r[6]==0 for r in tri),"Foreign FNV material-role topology")
            delta=max(abs(a-b) for r in tri for v,l in zip(r[:3],r[3:6]) for a,b in zip(u[l],nuv[v]))
            need(math.isfinite(delta) and delta<=1e-7,"Unexpected UV flip or remap")
            if native not in tex:
                b=f.extract(a,f.TEX_BSA,native,d/Path(native).name,8<<20)
                need(b[:4]==b"DDS " and b[84:88]==b"DXT1","Unsupported original FNV BC1")
                tex[native]=b
            claims[k]={"native_live_albedo":native,"fallback_slot":idx if f.ATLAS[idx][0]==native else None,
                       "live_material_has_priority":True,"fallback_forces_override":False,
                       "native_uv_delta":delta,"native_albedo_sha256":h(tex[native]),"uv_corners":len(u)}
        for idx,(native,dims,stem) in f.ATLAS.items():
            with Image.open(BytesIO(tex[native])) as im:
                need(im.size==(dims,dims),"Wrong native FNV fallback atlas size")
                atlas[idx]=png(im.convert("RGB"))
        # The old image-000 descriptor is not a substitute for the live Arms:0
        # cloth material. Keep the independently decoded native cloth as QA only.
        with Image.open(BytesIO(tex[f.UNDERWEAR])) as im:
            need(im.size==(512,512) and claims["mesh-07"]["fallback_slot"] is None,"Cloth fallback must remain native")
            underwear=png(im.convert("RGB"))
    base,im,base_png,nuv,faces=hand.source(a)
    n=base["nif"]
    need(sd["arm_sources"]["mesh-18"]=={"archive":n["archive"],"member":n["member"],"shape":hand.SHAPE,
                                       "length":n["bytes"],"sha256":n["sha256"]},"FO4 hand original differs from fitted source")
    readfit=lambda n:raw(fit/"qa-wire"/(n+".nvqa"),sd["payload"][n])
    coords=list(struct.iter_unpack("<ff",readfit("mesh-18.uv"))); tri=list(struct.iter_unpack("<7I",readfit("mesh-18.tri")))
    need(len(coords)==3978 and len(tri)==1326 and all(r[6]==0 and max(r[:3])<2237 and max(r[3:6])<3978 for r in tri),
         "FO4 hand fitted source topology differs")
    pairs=[(coords[l],nuv[v]) for r in tri for v,l in zip(r[:3],r[3:6])]
    err=max(max(abs(u-a),abs(v-(1-b))) for (u,v),(a,b) in pairs)
    need(err<=6e-8,"FO4 fitted hand changed its one stored UV-V convention")
    scope=hand.chart(nuv,faces)
    neutral=regenerate(a.fo4,a.fnv,a.tool,a.addon,a.scratch)
    ni=neutral["color"]
    need(ni.mode==im.mode=="RGBA" and ni.size==im.size and ni.getchannel("A").tobytes()==im.getchannel("A").tobytes(),
         "Neutral hand source loses stock alpha")
    rd,gd,bd=ImageChops.difference(ni.convert("RGB"),im.convert("RGB")).split()
    changed=ImageChops.lighter(rd,ImageChops.lighter(gd,bd)).point([0]+[255]*255)
    need(changed.getextrema()==(0,255) and ImageChops.subtract(changed,scope.filter(ImageFilter.MaxFilter(5))).getextrema()==(0,0),
         "Neutral hand affects protected source pixels")
    atlas[3]=base_png;atlas[4]=png(neutral["normal"]);neutral_png=png(ni)
    body_raw=(a.tint/"body-neutral.rgba.nvqa").read_bytes()
    need(h(body_raw)==tint["wire"]["body-neutral.rgba.nvqa"] and len(body_raw)==640*640*4,"Wrong fresh worn body atlas")
    atlas[6]=atlas[7]=png(Image.frombytes("RGBA",(640,640),body_raw))
    aliases,cimages,cframe,cbgsm=cuff.stock_images(a)
    need(sd["arm_sources"]["mesh-20"]=={"archive":cframe["archive"],"member":cframe["member"],"source_shape":cframe["shape"],
              "length":cframe["bytes"],"sha256":cframe["sha256"]},"Foreign FO4 cuff native source")
    uv=list(struct.iter_unpack("<ff",readfit("mesh-20.uv")));cf=list(struct.iter_unpack("<7I",readfit("mesh-20.tri")))
    need(len(uv)==400 and len(cf)==144 and all(r[6]==0 and max(r[:3])<106 and max(r[3:6])<400 for r in cf) and
         all(.63<=u<1 and .41<=v<.57 for u,v in uv),"Wrong owned cuff chart or an EGT assignment")
    def signed(t):
        (u,v),(x,y),(a,b)=[uv[i] for i in t[3:6]]
        return (x-u)*(b-v)-(a-u)*(y-v)
    signs=[signed(t) for t in cf]
    need(sum(x>0 for x in signs)==sum(x<0 for x in signs)==72,
         "Wrong native mirrored cuff UV orientation")
    for idx,_,_,_,side,mode,color in cuff.SAMPLES:
        entry=aliases[f"F4PAPORT-v2/mesh-cache/image-{idx:03}.png"];b=cimages[entry["wire"]["member"]]
        need(h(b)==entry["wire"]["sha256"],"Wrong decoded cuff semantic atlas")
        with Image.open(BytesIO(b)) as ck:need(ck.size==(side,side) and ck.mode==mode,"Wrong cuff color channels or dimensions")
        atlas[idx]=b
    need(set(atlas)==set(range(10)) and len({h(atlas[3]),h(atlas[4]),h(neutral_png)})==3,"Wrong original/normal/neutral hand roles")
    need(not any(a.scratch.iterdir()),"Stock decode retained intermediate extracted assets")
    a.out.mkdir()
    wire={}
    for name,data in {**{f"image-{i:03}.png.nvqa":b for i,b in atlas.items()},
                      "hand-color.png.nvqa":neutral_png,"underwear-native-source.png.nvqa":underwear}.items():
        with Image.open(BytesIO(data)) as im:im.verify()
        (a.out/name).write_bytes(data);wire[name]=h(data)
    evidence={"schema":"f4paport.fresh-owned-stock-images/1","installable":False,"mount_allowed":False,
        "native_fnv_assignments":claims,"mesh07_private_underwear_source":h(underwear),
        "stock_fo4_hands":base,"stock_fo4_cuffs":aliases,"stock_fo4_cuff_bgsm":cbgsm,"native_cuff_egt":False,
        "normal_channels":"Non-Color; no secondary V flip","body_neck_neutral_shared":True,
        "neutral_hand_changed_rgb_pixels":changed.histogram()[255],"hand_cache_uv_max_error":err,
        "live_material_override_enabled":False,"live_renderer_proven":False,"role_pngs":wire}
    (a.out/"SOURCE-STOCK-IMAGE-READBACK.QA.json").write_text(json.dumps(evidence,sort_keys=True),encoding="utf8")
    print("SOURCE_STOCK_MATERIAL_IMAGES_COMPLETE",len(wire),flush=True)
if __name__=="__main__":
    p=ArgumentParser()
    for k in ("code","job","fnv","fo4","tool","addon","tint","out"):p.add_argument("--"+k,type=Path,required=True)
    produce(p.parse_args())
