
"""Source-only live Blender preview and original-geometry witnesses for worn actions."""
from pathlib import Path
import math,json,sys
from tempfile import TemporaryDirectory
import numpy as np,bpy
from mathutils import Matrix, Vector,Quaternion
from armor_inner_skin import export as inner_bind
from armor_outer_skin import export as outer_bind, evaluate as exact_outer
from armor_donors import exterior_surfaces
from native_worn_cuffs import load_native_cuff_inputs
from owned_worn_body import build_owned_body
from owned_worn_hand_pose_preview import read_owned_hands
from owned_worn_head import read_owned_head_basis
from armor_seated_geometry import _binds, _rows
from mathutils.bvhtree import BVHTree

def collection(n):
    d=bpy.data.collections.new(n);bpy.context.scene.collection.children.link(d);return d
def M(a):return Matrix(np.asarray(a,dtype=float).tolist())
def tria(f):return tuple((int(row[0]),int(row[i]),int(row[i+1])) for row in f for i in range(1,len(row)-1))
def world_pts(v,m):
    k=np.asarray(m);return v@k[:3,:3].T+k[:3,3]
def binds(N,R,W):
    return tuple((n, np.asarray(R[n].inverted()), np.flatnonzero(w), w[w>0]) for n,w in zip(N,W.T,strict=True) if np.any(w>0))
def source_weight_table(shape):
    return tuple((n,ib,ix,w) for n,(ix,w) in _rows(shape).items() for ib in (_binds(shape)[n],))
def indexed_weight_table(bnames,raw,ii):
    result=[]
    for j,n in enumerate(bnames):
        hits=[(v,float(w)) for v,row in enumerate(raw) for b,w in row if b==j and w>0]
        if hits:
            ix,ww=map(np.asarray,zip(*hits));result.append((n,np.asarray(ii[j],dtype=float),ix.astype(int),ww))
    return tuple(result)
def deform(v,skin,W):
    P=np.zeros_like(v,dtype=float)
    for name,inv,ids,wt in skin:
        p=np.asarray(W[name])@inv
        P[ids]+=wt[:,None]*(v[ids]@p[:3,:3].T+p[:3,3])
    return P

def rig(target,n,rest,parents,visible):
    b=bpy.data.armatures.new(n);obj=bpy.data.objects.new(n,b);target.objects.link(obj)
    bpy.context.view_layer.objects.active=obj;obj.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    for n,h in rest.items():
        bone=b.edit_bones.new(n);bone.head=h.translation;bone.tail=h.translation+h.to_quaternion()@Vector((0,1,0))
        bone.matrix=h
        bone.use_deform=not visible
    for n,pa in parents.items():
        if pa is not None:b.edit_bones[n].parent=b.edit_bones[pa]
    bpy.ops.object.mode_set(mode="OBJECT")
    obj.select_set(False);obj.hide_render=True;obj.show_in_front=visible
    b.display_type="STICK" if visible else "WIRE"
    if not visible:obj.hide_set(True)
    return obj
def vertex_skin(dst,aux,name,v,f,skin,driver,color=(.2,.28,.33,1),uv=None):
    mesh=bpy.data.meshes.new(name)
    mesh.from_pydata(np.asarray(v,dtype=float).tolist(),[],tuple(map(tuple,f)));mesh.update()
    if uv is not None:
        us=mesh.uv_layers.new(name="Original donor chart")
        if len(uv)==len(mesh.polygons) and len(uv[0]) in (3,4) and len(uv[0][0])==2:
            for poly,row in zip(mesh.polygons,uv,strict=True):
                for loop,xy in zip(poly.loop_indices,row,strict=True):us.data[loop].uv=xy
        else:
            for poly in mesh.polygons:
                for loop,ix in zip(poly.loop_indices,poly.vertices,strict=True):us.data[loop].uv=uv[ix]
    obj=bpy.data.objects.new(name,mesh);dst.objects.link(obj)
    obj.color=color
    setup={n:M(inv).inverted() for n,inv,ix,w in skin}
    auxrig=rig(aux,name+" | exact per-shape binds",setup,{},False)
    for n,inv,ix,w in skin:
        if (b:=auxrig.pose.bones.get(n)) is None or not driver.pose.bones.get(n):
            raise ValueError(f"missing shared native control {n}")
        acc=b.constraints.new("COPY_TRANSFORMS");acc.name="Same live PowerArmorRace motion";acc.target=driver;acc.subtarget=n
        acc.owner_space="POSE";acc.target_space="POSE"
        g=obj.vertex_groups.new(name=n)
        for i,t in zip(ix,w,strict=True):g.add([int(i)],float(t),"REPLACE")
    mod=obj.modifiers.new("Installed source skin binding","ARMATURE");mod.object=auxrig
    return obj
def action(driver,name,N,parents,rest,rows,duration):
    a=bpy.data.actions.new("Worn | "+name)
    s=a.slots.new(id_type="OBJECT",name=driver.name)
    layer=a.layers.new("Locally reimported original game source")
    strip=layer.strips.new(type="KEYFRAME");g=strip.channelbag(s,ensure=True)
    a.use_fake_user=True
    fs=np.linspace(1.,1.+duration*30.,len(rows))
    for bone,pa in zip(N,parents,strict=True):
        P=rest[pa].inverted()@rest[bone] if pa else rest[bone]
        inv=P.inverted()
        data=np.empty((len(rows),7))
        q0=None
        for i,W in enumerate(rows):
            pose=W[pa].inverted()@W[bone] if pa else W[bone]
            l,q,_s=(inv@pose).decompose()
            driver.pose.bones[bone].rotation_mode="QUATERNION"
            if q0 is not None and q.dot(q0)<0:q.negate()
            q0=q.copy()
            data[i]=(*l,*q)
        for k in range(7):
            suffix="location" if k<3 else "rotation_quaternion"; c=k if k<3 else k-3
            curve=g.fcurves.new(f'pose.bones["{bone}"].{suffix}',index=c)
            key=curve.keyframe_points; key.add(len(rows))
            key.foreach_set("co",np.column_stack((fs,data[:,k])).flatten())
            for p in key:p.interpolation="LINEAR"
            curve.update()
    return a,s
def choose(driver,act):
    a,s=act
    driver.animation_data_create(); driver.animation_data.action=a;driver.animation_data.action_slot=s
def vertex_data(obj):
    eo=obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    ms=eo.to_mesh();v=np.empty(len(ms.vertices)*3,dtype=np.float32);ms.vertices.foreach_get("co",v);eo.to_mesh_clear()
    return v.reshape(-1,3)
def tree(v,f):
    return BVHTree.FromPolygons(v.tolist(),f,all_triangles=True,epsilon=0.)

def make_visual(fo4,fnv,tool,addon,out,N,parent_ids,rest,world,meta):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene=bpy.context.scene
    scene.render.fps=30; scene.render.fps_base=1.
    scene["scope"]="Local offline ownership, deformation and motion authoring only. No accepted mesh or generated cache input. Do not mount."
    scene["reproducible"]="The original source script regenerates this scene; this scene is never Prepare input."
    metal=collection("02 | Mechanical frame")
    plates=collection("01 | Armor plates")
    pilot=collection("03 | Courier source-fit wearer (QA)")
    control=collection("04 | Select wearer rig, choose Worn action")
    skin_rigs=collection("Internal | per-shape native bind rig helpers")
    pa=dict(zip(N,(None if v<0 else N[v] for v in parent_ids),strict=True))
    drive=rig(control,"Courier · PowerArmorRace (worn native live rig)",rest,pa,True)
    actions={name:action(drive,name,N,tuple(pa.values()),rest,w,meta[name]["motion_duration_seconds"])
             for name,w in world.items()}
    with TemporaryDirectory(dir=out,prefix="worn_visual_sources_") as w:
        wp=Path(w)
        bod=build_owned_body(fo4,fnv,tool,addon,wp)
        inner=inner_bind(fo4,addon,wp)
        outer=outer_bind(fo4,addon,wp)
        ex=exterior_surfaces(fo4,addon,wp)
        hw=exterior_surfaces(fo4,addon,wp,inner=True)
        hand,_=read_owned_hands(fo4,addon,wp)
        cuffs,_=load_native_cuff_inputs(fo4,addon,wp,elbow_extension=True)
        stock,head=read_owned_head_basis(fnv,tool,wp,include_source_document=True)

    F,=hw["furniture"]
    frame_f=tria(F["triangles"])
    frame_v=np.asarray(inner["bind"])
    frame_w=indexed_weight_table(inner["bones"],inner["weights"],inner["skin_inverse"])
    central=vertex_skin(metal,skin_rigs,"Mechanical frame | source authored binds",frame_v,frame_f,frame_w,drive)
    plate_base={}
    for source in (q for a in ex.values() for q in a):
        name=source["name"];info=outer["shapes"][name]
        v=np.asarray(info["bind"]);tf=tria(source["triangles"]); wt=indexed_weight_table(info["bones"],info["weights"],info["inverse"])
        plate_base[name]=(v,tf,wt)
        vertex_skin(plates,skin_rigs,"Plate | "+name,v,tf,wt,drive,color=(.31,.38,.46,1))
    pv=np.asarray(bod["vertices"]);pt=tria(bod["faces"])
    # Body bind is still a source-fit approximation, not the old private body cache.
    lower=tuple(n.casefold() for n in bod["joints"])
    S={k.casefold():m for k,m in bod["armor_rest"].items()}
    pw=binds(lower,S,bod["weights"])
    wearer=vertex_skin(pilot,skin_rigs,"Courier body | installed FNV UV + FO4 base fit (QA)",pv,bod["faces"],pw,drive,(.72,.49,.31,1),bod["uv"])
    bv=np.asarray(hand.xyz)
    if not hasattr(hand,"faces"):raise ValueError("Missing installed reduced-hand topology")
    bt=tria(hand.faces)
    bw=tuple((k.casefold(),np.asarray(inv),np.asarray(ix,int),np.asarray(wt)) for k,inv,ix,wt in hand_skin_with_inverse(hand))
    vertex_skin(pilot,skin_rigs,"Courier fists | installed reduced hands",bv,bt,bw,drive,(.72,.49,.31,1))
    cv,ct,cw=np.asarray(cuffs["positions"]),tria(cuffs["triangles"]),source_weight_table(cuffs)
    vertex_skin(pilot,skin_rigs,"Courier cuffs | original liners only (not Vault suit)",cv,ct,cw,drive,(.43,.32,.23,1))
    blocks=head["blocks"]; face,=(q["fields"] for q in blocks if q["fields"].get("name")=="HeadMale")
    pts=blocks[face["data"]]["fields"]
    hf=tuple(map(tuple,np.asarray(pts["triangles"],dtype=int).reshape(-1,3)))
    srcv=np.asarray(pts["vertices"])
    # Rigid temporary stock HeadMale can move with the source rig, but is explicitly
    # NOT an accepted FaceGen assembly or a body/transition edge alignment.
    hv=world_pts(srcv,rest["head"]@Matrix(stock.bone).inverted()@Matrix(stock.shape))
    head_weights=(("head",np.asarray(rest["head"].inverted()),np.arange(len(hv)),np.ones(len(hv))),)
    vertex_skin(pilot,skin_rigs,"Courier HeadMale | QA reference, complete face not validated",hv,hf,head_weights,drive,(.78,.56,.37,1))

    tests={}
    # Explicit separation between generic rigged preview and exact panel evaluator.
    ns=("armor_idle","armor_start","armor_walk","armor_run","crouch_in","crouch_idle","crouch_walk","crouch_out","jump_up","fall_loop","land","hard_land")
    for name in ns:
        rows=world[name];res=[]
        for phase in (0.,.25,.5,.75,1.):
            i=round((len(rows)-1)*phase);W=rows[i]
            torso=deform(pv,pw,W);hands=deform(bv,bw,W);frame=deform(frame_v,frame_w,W)
            if not np.isfinite(torso).all() or not np.isfinite(hands).all():raise ValueError("Bad worn actor skinning")
            panelled=exact_outer(outer,W,0.)
            mt=tree(frame,frame_f)
            upper=tree(torso,pt); ft=tree(hands,bt)
            pair={"body_frame":len(upper.overlap(mt)),"hand_frame":len(ft.overlap(mt))}
            active={"frame":(frame,frame_f)}
            for n in ("PA_T45_Body:0","PA_T45_RLeg:2","PA_T45_LLeg:2","PA_T45_RArm:1","PA_T45_LArm:1"):
                v=panelled[n];f=plate_base[n][1];bt0=tree(v,f)
                pair[n]=[len(upper.overlap(bt0)),len(ft.overlap(bt0))]
                active[n]=(v,f)
            row={"sample":i,"source_time":i*meta[name]["motion_duration_seconds"]/(len(rows)-1),
                 "raw_bvh_pairs":pair}
            res.append(row)
        tests[name]=res
    max_live=0.0
    for name,i in (("armor_walk",0),("armor_walk",24),("armor_run",10),("crouch_walk",15),("jump_up",8),("land",10),("closed_to_walk_qa",0),("walk_to_open_qa",9)):
        choose(drive,actions[name]); t=1.+i*meta[name]["motion_duration_seconds"]*30./(len(world[name])-1)
        scene.frame_set(int(t),subframe=t%1)
        bpy.context.view_layer.update()
        got=vertex_data(wearer);wanted=deform(pv,pw,world[name][i])
        x=float(np.abs(got-wanted).max());max_live=max(max_live,x)
        print("WORN_LIVE_SOURCE_BIND_QA",name,i,x,flush=True)
    if max_live>.0015:raise ValueError(f"Live wearable preview deviates from independent native skin evaluate: {max_live}")
    info={"mode":"raw bvh candidate pairs, not a visible-clear claim","validated_pose_subset":list(ns),
            "raw_penetration_diagnostics":tests,"max_live_body_register_delta_u":max_live,
            "no_game":True,"no_old_blend_or_cache":True,"render_1x_watched":False,
            "known_incomplete":["full facial assembly and dynamic body/UV parity","joint handoff to FNV transition rig","visible clearance and real floor contacts","runtime leg cap and parked transform parity"]}
    (out/"worn-geometry-checks.json").write_text(json.dumps(info,indent=2,allow_nan=False),encoding="utf-8")
    choose(drive,actions["closed_to_walk_qa"])
    scene.frame_start=1;scene.frame_end=62
    scene.timeline_markers.new("f253 shared native from closing",frame=1)
    scene.timeline_markers.new("first source step",frame=9)
    scene.timeline_markers.new("Other states: switch the rig action under Animation",frame=45)
    bpy.context.view_layer.objects.active=drive;drive.select_set(True)
    scene.frame_set(1)
    scene["qa_appearance"]="Local test rig and body fit. HeadMale is a stock control, not accepted named face."
    bpy.context.preferences.filepaths.save_version=0
    bpy.ops.wm.save_as_mainfile(filepath=str(out/"F4PAPORT-Worn-Motion-EDITABLE-QA.blend"))
    print("WORN_SOURCE_LIVE_BLEND_SAVED",flush=True)

def hand_skin_with_inverse(hand):
    # Native hands object records one normalized bind map per real bone; no matrix inferred from scene.
    return tuple((k,np.asarray(ib),ix,np.ones(len(ix))) for k,ix,ib in hand.skin)

