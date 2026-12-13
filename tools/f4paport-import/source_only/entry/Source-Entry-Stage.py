
"""F4PAPORT private source-only entry authoring and QA; never installs assets."""
from pathlib import Path
from tempfile import TemporaryDirectory
from hashlib import sha256
from math import degrees,acos,sqrt
from functools import lru_cache
from collections import Counter
import argparse,json,sys,subprocess
sys.dont_write_bytecode=True
p=argparse.ArgumentParser()
for n in ("stage","source","live","fnv","fo4","tool","addon"):p.add_argument(n,type=Path)
p.add_argument("--probe",action="store_true")
a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
paths={k:Path(v).resolve(strict=True) for k,v in vars(a).items() if k!="probe"}
stage,src,live,fnv,fo4,tool,addon=(paths[x] for x in ("stage","source","live","fnv","fo4","tool","addon"))
if any(stage.is_relative_to(m) for m in (fnv.parent,fo4.parent)) or any((x/".git").exists() for x in (stage,*stage.parents)):
    raise ValueError("The output is only a private tester stage outside Git and game installations")
sys.path[:0]=[str(src),str(live)]
import bpy,numpy as np
from mathutils import Matrix,Quaternion,Vector
from mathutils.bvhtree import BVHTree
from prepare_inputs import FURN,HUMAN,read_gnrl
from verify_donors import load_decoder
from transition_motion import recover
from transition_rig import transition_rig
from paired_v35 import glob,hierarchy
from stock_pose_audit import decode
from courier_transition_driver import _load_transition_body,_load_hands,oppose_thumb
from owned_transition_pipboy import load_owned,pose_assembly
from transition_glove_fixture import _skin as player_skin
from armor_donors import exterior_surfaces,furniture_mounts
from armor_seated_geometry import _world,_rows,_binds,_skin
from local_cycle_live_bind import create_rig,key_pose_bones,bound_live_mesh

memb=(FURN+"/characterassets/skeleton.hkx",FURN+"/animations/enterfromstand.hkx",
      HUMAN+"/characterassets/skeleton.hkx",HUMAN+"/animations/furniture/powerarmor/neutral/enterfromstand.hkx")
ba=fo4/"Fallout4 - Animations.ba2"
data=dict(read_gnrl(ba,memb))
hk=load_decoder(addon)
Mrig,Mclip,Hrig,Hclip=(parse(data[tag]) for parse,tag in zip((hk._parse_skeleton_hkx,hk._parse_animation_hkx)*2,memb))
assert Mclip.num_frames==Hclip.num_frames==252 and abs(Mclip.duration-Hclip.duration)<.00001
catalog={x:sha256(data[x]).hexdigest() for x in memb}
with TemporaryDirectory(dir=stage,prefix="source-entry-installed-") as w0:
    w=Path(w0)
    P,_unused,info=recover(fo4,fnv,tool,addon,w,guide_exit=False)
    original=w/"original-stock.nif"
    target=w/"fresh-transition.nif"
    subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa","meshes/characters/_male/skeleton.nif",original],check=True,capture_output=True)
    delta=transition_rig(fo4,addon,tool,original,target)
    nlayout=hierarchy(decode(tool,original),"Bip01")
    tlayout=hierarchy(decode(tool,target),"Bip01")
    game_inputs={"fo4_ba2_members":catalog,"fnv_skeleton_nif":sha256(original.read_bytes()).hexdigest(),
         "generated_transition_nif":sha256(target.read_bytes()).hexdigest(),"no_scene_or_old_cache":True}
    hands=_load_hands(fnv,tool,addon,w)
    bodies=_load_transition_body(fnv,tool,addon,w)
    device=load_owned(fnv,tool,addon,w)
    armor=exterior_surfaces(fo4,addon,w)
    armorBase=exterior_surfaces(fo4,addon,w,inner=True)["furniture"][0]
    mounts=furniture_mounts(fo4,addon,armor)
    K=tuple(P)
print("FRESH_INPUTS",json.dumps(game_inputs),flush=True)
R={n:Matrix.LocRotScale(x,q,None) for n,(x,q) in glob(nlayout,{}).items()}
T={n:Matrix.LocRotScale(x,q,None) for n,(x,q) in glob(tlayout,{}).items()}
pre={n:T[n].inverted()@R[n] for n in R}
assert set(R)==set(T) and len(K)==252
Y=Matrix.Rotation(float(info["yaw_deg"])*np.pi/180.,4,"Z")
plate={x["name"]:x for kind,ls in armor.items() if kind in ("body","helmet","larm","lleg","rarm","rleg") for x in ls}
all_metal={"Frame":armorBase,**plate}
source_metal={k:(np.asarray(g["positions"]),_rows(g),_binds(g),tuple(tuple(map(int,t)) for t in g["triangles"])) for k,g in all_metal.items()}
def mt(v,faces):
    return BVHTree.FromPolygons(np.asarray(v).tolist(),faces,all_triangles=True)
def m(v):
    return np.asarray(v.to_tuple() if isinstance(v,Vector) else v,dtype=float)
def lerp(a,b,u):
    return {n:Matrix.LocRotScale(g.translation.lerp(b[n].translation,u),g.to_quaternion().slerp(b[n].to_quaternion(),u),None) for n,g in a.items()}
@lru_cache(maxsize=285)
def carrier(f):
    i=int(f-1);j=min(251,i+1);u=f-1-i
    x,y=_world(Mrig,Mclip,i),_world(Mrig,Mclip,j)
    return {n:Y@g for n,g in lerp(x,y,u).items()}
@lru_cache(maxsize=16)
def surfaces(f):
    pose=carrier(f)
    out={}
    for k,(v,rs,ibs,tf) in source_metal.items():
        mm={n:(np.asarray(pose[n])@z if k=="Frame" else np.asarray(pose[mounts[n][0]]@mounts[n][1])@z) for n,z in ibs.items()}
        x=_skin(v,rs,mm)
        out[k]=(x,tf)
    return out
def stock(f):
    lo=int(f-1);hi=min(251,lo+1)
    a,b=oppose_thumb(K[lo],lo+1.),oppose_thumb(K[hi],hi+1.)
    return lerp(a,b,f-1.-lo)
def hairpart(s):
    return s[6:].strip().casefold()
def dominant(k):
    v,r,ib,t=source_metal[k]
    label=np.full(len(v),"",object);top=np.zeros(len(v))
    for n,(ids,w) in r.items():
        q=w>top[ids];label[ids[q]]=n;top[ids[q]]=w[q]
    ss=np.asarray(t,dtype=int)
    return [Counter(label[u] for u in t).most_common(1)[0][0] for t in ss]
frame_tags=dominant("Frame")
def skin_shape(S,P):
    V,_=player_skin(S.vertices,S.skin,[P])
    return V[0].astype(float)
def left_parts(P):
    return pose_assembly(device,P,P,0.,0.)
def select_hand(side):
    H=hands[side]
    patterns=("Hand","Finger12","Finger22","Finger32","Finger42","Thumb12")
    scores={}
    for label in patterns:
        n=f"Bip01 {side} {label}"
        w=np.zeros(len(H.vertices))
        for key,_,ix,v in H.skin:
            if n==key:w[ix]+=v
        scores[label]=np.flatnonzero(w>=.63)
    if not all(len(x)>6 for x in scores.values()):raise ValueError((side,[(k,len(x)) for k,x in scores.items()]))
    return scores
idx={s:select_hand(s) for s in "LR"}
def near_detail(V,trees):
    out=[]
    for v in V:
        c=[(name,bt.find_nearest(Vector(v))) for name,bt in trees.items()]
        key,hit=min((x for x in c if x[1][0] is not None),key=lambda x:x[1][3])
        Q,N,i,d=hit
        if key=="Frame":tag=frame_tags[i]
        else:tag=key
        out.append((tag,float(d),float((Vector(v)-Q).dot(N)),int(i),m(Q).tolist()))
    return out
def contact_f(f,P,vis=False):
    A=surfaces(f)
    trees={n:mt(v,tf) for n,(v,tf) in A.items()}
    # Relevance is physical geometry, not a bone/marker distance.
    tri={"L":("Frame","PA_T45_LArm:1","PA_T45_Body:0"),"R":("Frame","PA_T45_RArm:1","PA_T45_Body:0")}
    r={}
    for side in "LR":
        H=hands[side]
        x=skin_shape(H,P)
        labels={}
        for name,ix in idx[side].items():
            z=near_detail(x[ix],{k:v for k,v in trees.items() if k in tri[side]})
            by=sorted(z,key=lambda k:k[1])
            focus=by[:max(1,min(5,len(z)//3))]
            labels[name]={"nearest":by[0][0],"min_u":round(by[0][1],4),
                "p5mean_u":round(float(np.mean([q[1] for q in focus])),4),
                "near_count":sum(k[1]<.55 and -.08<=k[2] for k in z),
                "best_vert":int(ix[z.index(by[0])]),"nearest_xyz":by[0][4],"nearest_triangle":by[0][3]}
        r[side]=labels
    return r
if a.probe:
    data={}
    grid=(11,14,18,22,26,29,35,40,44,50,63,83,102,112,115,117,120,123,125,128,132,135,137,139,142,144,147,150,152,154,157,159,162,165,171,183,195,205,219,231,244,250,252)
    for f in grid:
        r=contact_f(f,stock(f));data[str(f)]=r
        for s,all in r.items():
            print("BARE_CONTACT_PROBE",f,s,[(k,q["nearest"],q["p5mean_u"],q["near_count"]) for k,q in all.items()],flush=True)
    (stage/"ENTRY-PHYSICAL-CONTACT-BASE.json").write_text(json.dumps({"inputs":game_inputs,"native_baseline_contact":data},indent=2))

