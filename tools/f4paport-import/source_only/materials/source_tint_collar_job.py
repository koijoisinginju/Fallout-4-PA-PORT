"""Source-derived tint maps and independent exact 311-face collar classification."""
from argparse import ArgumentParser
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import json,struct,subprocess,sys
import numpy as np

def emit(a):
    root=a.code.resolve(strict=True);worn=a.job/"reviewed-fit-witness";source=worn/"qa-wire"
    sys.path[:0]=list(map(str,(root/"materials",root/"worn",root/"donor",root/"carrier")))
    from owned_worn_hand_pose_preview import read_owned_hands
    from owned_worn_body import build_owned_body
    from owned_hand_tint_preview import build_owned_hand_tint
    from owned_collar_tone import shade_owned_collar
    from owned_collar_socket_preview import OwnedCollarSocket
    from prepare_inputs import read_gnrl
    import owned_body_tint_preview as tint
    from owned_three_slot_tint_link_qa import HAND,BODY,NECK,HEAD_EGT,body_tri,sampled_uv_footprint,replace_role,egt_replay,need
    h=lambda b:sha256(b).hexdigest()
    proof=json.loads((worn/"reviewed-clock-fitted-skin.qa.json").read_text(encoding="utf8"))
    need(proof.get("installable") is False and proof.get("mount_allowed") is False and
         proof["frozen_review_numerical_proof"]["verified_integer_frames"]==62,
         "Tint must follow the fresh reviewed worn source clock")
    def checked(n):
        b=(source/(n+".nvqa")).read_bytes(); d=proof["payload"][n]
        need(h(b)==d["sha256"] and len(b)==d["size"],"Changed same-job material owner: "+n)
        return b
    a.out.mkdir()
    with TemporaryDirectory(prefix="material-projection-",dir=a.job) as scratch:
        w=Path(scratch)
        body=build_owned_body(a.fo4,a.fnv,a.tool,a.addon,w,with_skin_lookup=True)
        tone=shade_owned_collar(body,a.fnv,a.tool,w)
        hand=build_owned_hand_tint(a.fo4,a.fnv,a.tool,a.addon,w)
        hand_wire,_=read_owned_hands(a.fo4,a.addon,w)
        tri,uv=body_tri(body)
        for slot,pair in ((18,hand_wire.wire()),(19,(tri.tobytes(),uv.tobytes()))):
            for kind,raw in zip(("tri","uv"),pair,strict=True):
                need(raw==checked(f"mesh-{slot}.{kind}"),"Native chart differs from fitted geometry owner")
        need(not np.frombuffer(checked("mesh-20.tri"),"<u4").reshape(144,7)[:,6].any(),"Cloth receives tinted material")
        source_body="meshes/actors/character/characterassets/malebody.nif"
        source_frame="meshes/actors/powerarmor/characterassets/frame.nif"
        owners={k:h(b) for k,b in read_gnrl(a.fo4/"Fallout4 - Meshes.ba2",(source_body,source_frame))}
        need(set(owners)=={source_body,source_frame} and owners[source_body]==proof["body_source"]["body_member_sha256"] and
             all(owners[source_frame]==n["sha256"] for n in proof["arm_sources"].values()),"Wrong parent source mesh")
        source_pose=checked("mesh-19.p6")
        evaluated=np.frombuffer(source_pose,"<f4").reshape(414,1529,6)[194,:,:3]
        support=OwnedCollarSocket(body["vertices"],evaluated,body["faces"]).mask>1e-6
        owner=np.any(support[tri[:,:3]],axis=1)
        split=replace_role(tri,owner)
        need(np.count_nonzero(owner)==311 and np.array_equal(split[:,:6],tri[:,:6]) and
             np.all(tri[:,6]==0) and np.array_equal(split[:,6],owner.astype(np.uint32)),
             "Collar is not the exact 311-face source ownership cutover")
        target=uv[tri[:,3:6]].astype(np.float64)*[1.,-1.]+[0.,1.]
        need(np.all((1./640<target)&(target<1.-1./640)),"Unqualified wrapped atlas")
        patch=target[owner]
        taps=sampled_uv_footprint(patch,1.,640); covered=tint._visible_uv_mask(patch,640)
        need(np.all(taps[covered]),"Invisible collar tap outside known footprint")
        uvs,mask,stat=tint.conservative_body_lookup(body["original_skin_lookup"],body["uv"],body["underwear_mask"])
        cloth=tint._exclude_near(body["underwear_mask"]);neck=taps&mask
        changed=tone["weight"]>0.
        need((hand["mask"].sum(),mask.sum(),neck.sum(),changed.sum())==(37219,224781,15061,11461) and
             stat["visible_body_texels"]==262055 and np.all(mask[changed]) and not neck[cloth].any() and
             np.array_equal(tone["atlas"][~changed],body["body_atlas"][~changed]) and
             np.array_equal(tone["atlas"][:,:,3],body["body_atlas"][:,:,3]),
             "Fitted tint leaks onto protected cloth/outside atlas or changes alpha")
        masks={HAND:hand["mask"],BODY:mask,NECK:neck}
        maps={HAND:hand["payload"],BODY:tint.encode_uvmap(uvs,mask),NECK:tint.encode_uvmap(uvs,neck)}
        for key,payload in maps.items():
            side=512 if key==HAND else 640
            claim=(b"F4PATUV1",side,side)
            need(len(payload)==12+side*side*4 and struct.unpack_from("<8sHH",payload)==claim,"Bad typed EGT atlas header")
            tint.verify_roundtrip(payload,hand["coordinates"] if key==HAND else uvs,masks[key])
            xy=np.frombuffer(payload[12:],dtype="<u2").reshape(side,side,2)[::-1]
            need(np.array_equal((xy<65535).all(2),masks[key]) and (xy[~masks[key]]==65535).all(),"Bad EGT mask")
        members={HAND:"meshes/characters/_male/lefthandmale.egt",BODY:"meshes/characters/_male/upperbodyhumanmale.egt",
                 "native_head":HEAD_EGT}
        egt={}
        for k,member in members.items():
            path=w/(member.rsplit("/",1)[-1])
            subprocess.run([a.tool,"bsa","extract",a.fnv/"Fallout - Meshes.bsa",member,path],
                            capture_output=True,check=True,timeout=30)
            egt[k]=path.read_bytes()
        check=egt_replay(egt,{k:b[12:] for k,b in maps.items()},tone,covered,taps,cloth)
        for k,n in ((HAND,"hands"),(BODY,"body"),(NECK,"neck")):
            (a.out/(n+".uvmap.nvqa")).write_bytes(maps[k])
        (a.out/"collar-311.tri.nvqa").write_bytes(split.tobytes())
        (a.out/"body-neutral.rgba.nvqa").write_bytes(np.rint(tone["atlas"]*255).astype(np.uint8).tobytes())
        m={"schema":"f4paport.fresh-owned-tint-and-311-collar/1","installable":False,"mount_allowed":False,
           "source_meshes":owners,"source_fitted_p6_sha256":h(source_pose),"source_body_tri_sha256":h(tri.tobytes()),
           "collar_tri_sha256":h(split.tobytes()),"collar_faces":311,"body_faces":2377,
           "unchanged_indices_and_uv":True,"unchanged_cloth_and_alpha":True,"cuff_tinted":False,
           "source_egt":{k:{"member":members[k],"sha256":h(v)} for k,v in egt.items()},
           "native_projections":check,"texels":{k:int(mask.sum()) for k,mask in masks.items()},
           "wire":{x.name:h(x.read_bytes()) for x in a.out.iterdir()}}
        (a.out/"COLLAR-311-AND-TINT.QA.json").write_text(json.dumps(m,sort_keys=True),encoding="utf8")
        print("SOURCE_COLLAR_311_AND_TINT_COMPLETE",m["texels"],m["collar_tri_sha256"],flush=True)
if __name__=="__main__":
    p=ArgumentParser()
    for k in ("code","job","fnv","fo4","tool","addon","out"):p.add_argument("--"+k,type=Path,required=True)
    emit(p.parse_args(sys.argv[sys.argv.index("--")+1:]))
