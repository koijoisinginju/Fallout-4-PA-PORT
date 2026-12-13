
"""Installed-games-only motion and live wearer authoring stage; local QA, not an installer."""
import argparse, hashlib, json, sys
from pathlib import Path
from tempfile import TemporaryDirectory
from math import acos, degrees
import bpy, numpy as np
sys.path.insert(0,str(Path(__file__).resolve().parent))
from mathutils import Matrix, Quaternion, Vector
sys.dont_write_bytecode=True
from prepare_inputs import PA,FURN,GAIT,worn_entries,read_gnrl
from worn_source import read_worn
from worn_air_pass import apply_air
from owned_worn_clock import OwnedWornClock
from armor_seated_geometry import _binds, _rows, _world
from verify_donors import load_decoder

TRAVEL=("armor_walk","armor_run","armor_sprint","crouch_walk")
CYCLIC=("armor_idle",*TRAVEL,"crouch_idle","fall_loop")
JOIN_BONES=("pelvis","head","larm_forearm1","rarm_forearm1","lleg_foot","rleg_foot")
LOCAL_CATALOG_SCHEMA="f4paport.source-action-stage/1"

def canonical(obj):return json.dumps(obj,separators=(",",":"),sort_keys=True,allow_nan=False).encode("utf-8")+b"\n"
def sha(data):return hashlib.sha256(data).hexdigest()
def store(out,n,data):
    path=out/n
    path.parent.mkdir(parents=True,exist_ok=True)
    with path.open("xb") as f:f.write(data)
    return {"path":n,"bytes":len(data),"sha256":sha(data)}
def check_dirs(fo4,fnv,out):
    for a,n in ((fo4,"Fallout4.esm"),(fnv,"FalloutNV.esm")):
        with (a/n).open("rb") as f:
            if f.read(4)!=b"TES4":raise ValueError(f"{n}: wrong original game")
    if not out.is_dir() or any(out.iterdir()) or any(out.is_relative_to(g.parent) for g in (fo4,fnv)):
        raise ValueError("Use a new empty private output outside both game trees")

def tr(m):return [round(float(t),7) for t in m.translation]
def q4(q):return [round(float(v),8) for v in (q.x,q.y,q.z,q.w)]
def rot_angle(a,b):return degrees(2*acos(min(1.,abs(a.to_quaternion().dot(b.to_quaternion())))))
def mm(row):
    t,q,s=row; x,y,z,w=q
    return Matrix.LocRotScale(Vector(t),Quaternion((w,x,y,z)),Vector(s))
def linear_world(N,P,row):
    v=[]
    for p,m in zip(P,row,strict=True):v.append(m if p<0 else v[p]@m)
    return dict(zip(N,v,strict=True))
def localize(N,P,world):
    return tuple(world[n] if p<0 else world[N[p]].inverted()@world[n] for n,p in zip(N,P,strict=True))

def fix_stationary_end(N,P,land,base_idle):
    """Offline counterpart of the separately staged engine hold for Land→Idle."""
    anchor=land[-1]
    zero=base_idle[0]
    planted=lambda n:n in {"pelvis","pelvis_armor",N[0]} or n.startswith(("rleg_","lleg_"))
    result=[]
    for row in base_idle:
        world={}
        for n in N:
            a,b,p=zero[n],row[n],anchor[n]
            if planted(n):world[n]=p.copy()
            else:
                # World orientation delta matches the native runtime stage patch,
                # applied only to this ordinary no-input stationary test action.
                turn=b.to_quaternion()@a.to_quaternion().inverted()
                world[n]=Matrix.LocRotScale(p.translation+b.translation-a.translation,turn@p.to_quaternion(),None)
        result.append(world)
    return result


def sustained_fall_candidate(N,fall):
    """Use only a bounded final airborne movement range, not a loop of takeoff settling."""
    last=len(fall)-1
    names=("pelvis","head","lleg_foot","rleg_foot","larm_forearm1","rarm_forearm1")
    anchor=fall[-1]
    def span_ok(a):
        rows=fall[a:]
        return all(max((f[n].translation-anchor[n].translation).length for n in names)<=2.0 and
                   max(rot_angle(f[n],anchor[n]) for n in names)<=10. for f in rows)
    good=[a for a in range(last//2,last-5) if span_ok(a)]
    if not good:return None,None
    lo=min(good);out=[]
    # Periodic traversal of a measured, already sustained terminal pose region.
    # At wrap both position and phase velocity match; no ground/contact claim.
    for i in range(len(fall)):
        x=last-(last-lo)*(.5-.5*np.cos(2*np.pi*i/last));a=int(x)
        if a>=last:out.append(fall[last]);continue
        b=fall[a+1];u=float(x-a)
        out.append({n:Matrix.LocRotScale(m.translation.lerp(b[n].translation,u),
                m.to_quaternion().slerp(b[n].to_quaternion(),u),None) for n,m in fall[a].items()})
    return out,[lo,last]

def read_stage(fo4,addon):
    pack=read_worn(fo4,addon)
    clip_path=worn_entries()
    ab=fo4/"Fallout4 - Animations.ba2"
    rig_path=PA+"/characterassets/skeleton.hkx"
    additions=(FURN+"/characterassets/skeleton.hkx",FURN+"/animations/enterfromstand.hkx",FURN+"/animations/exittostand.hkx")
    raw=dict(read_gnrl(ab,(rig_path,*clip_path.values(),*additions)))
    H=pack["armor"];N=tuple(n.casefold() for n in H["bones"]);P=tuple(map(int,H["parents"]))
    if len(N)!=110 or len(set(N))!=110 or list(P).count(-1)!=1:
        raise ValueError("Unknown native worn skeleton")
    if any(x>=i or x< -1 for i,x in enumerate(P)):raise ValueError("Invalid topology of native wearable skeleton")
    rest=linear_world(N,P,tuple(mm(m) for m in H["rest"]))
    if set(GAIT)!=set(pack["clips"]):raise ValueError("Incomplete locomotion roster")
    world={}
    motion={}
    for name,data in pack["clips"].items():
        seq=[linear_world(N,P,tuple(mm(m) for m in row)) for row in data["frames"]]
        # Identical horizontal translation stripping to the production native
        # frame tracks; never replace a true airborne/root Z with a floor clamp.
        travel=seq[-1][N[0]].translation-seq[0][N[0]].translation if name in TRAVEL else Vector()
        travel.z=0
        for i,frame in enumerate(seq):
            d=travel*(i/(len(seq)-1))
            for m in frame.values():m.translation-=d
        world[name]=seq
        root=[list(map(float,p)) for p in data["root_motion"]]
        if not np.isfinite(root).all():raise ValueError(f"Non-finite original travel {name}")
        motion[name]={"motion_duration_seconds":float(data["duration"]),"fo4_root_track":root,
          "root_strip_xy":tr(Matrix.Translation(travel))[:2],"audio_markers":data["audio_keys"]}
    native=OwnedWornClock(fo4,addon)
    if native.names!=N or native.parents!=P:raise ValueError("Owner clock rig differs")
    world["closed_to_walk_qa"]=[native.sample(float(f)) for f in range(253,315)]
    motion["closed_to_walk_qa"]={"motion_duration_seconds":61/30.,"role":"251→253 furniture end to worn start, local geometry pending"}
    world["walk_to_open_qa"]=[native.sample(float(f)) for f in np.linspace(451.,459.999,10)]
    motion["walk_to_open_qa"]={"motion_duration_seconds":.3,"role":"wearer pre-exit reference, no ownership at f460"}
    world["land_stationary_to_idle_qa"]=fix_stationary_end(N,P,world["land"],world["armor_idle"])
    motion["land_stationary_to_idle_qa"]={"motion_duration_seconds":motion["armor_idle"]["motion_duration_seconds"],"role":"only normal stationary Land→Idle; not moving or HardLand"}
    fall,band=sustained_fall_candidate(N,world["fall_loop"])
    if fall is not None:
        world["fall_sustained_candidate_qa"]=fall
        motion["fall_sustained_candidate_qa"]={"motion_duration_seconds":motion["fall_loop"]["motion_duration_seconds"],"role":"QA later sustained airborne loop, not install-ready","source_timing_range":band}
    codec=load_decoder(addon)
    fr,ec,xc=(codec._parse_skeleton_hkx(raw[additions[0]]),codec._parse_animation_hkx(raw[additions[1]]),codec._parse_animation_hkx(raw[additions[2]]))
    boundary=(("entry",world["closed_to_walk_qa"][0],_world(fr,ec,ec.num_frames-1)),
              ("exit_before_switch",world["walk_to_open_qa"][-1],_world(fr,xc,0)))
    handoffs={}
    for role,a,b in boundary:
        # This verifies common METAL driver names only, not the FNV human carrier switch.
        common=[n for n in JOIN_BONES if n in b]
        handoffs[role]={n:{"position_gap_u":(a[n].translation-b[n].translation).length,
                              "rotation_gap_deg":rot_angle(a[n],b[n])} for n in common}
        if len(common)<4:raise ValueError(f"Incomplete furniture {role} driver match")
    choices={
        "closed_to_walk_qa":(rig_path,additions[0],additions[1],clip_path["armor_start"]),
        "walk_to_open_qa":(rig_path,additions[0],additions[2],clip_path["armor_stop"]),
        "land_stationary_to_idle_qa":(rig_path,clip_path["land"],clip_path["armor_idle"]),
    }
    if "fall_sustained_candidate_qa" in world: choices["fall_sustained_candidate_qa"]=(rig_path,clip_path["fall_loop"])
    source_catalog=[{"game":"fo4","archive":ab.name,"member":n,"sha256":sha(raw[n])} for n in sorted(raw)]
    index={a["member"]:i for i,a in enumerate(source_catalog)}
    return N,P,rest,world,motion,handoffs,source_catalog,index,clip_path,choices

def action_matrix(N,P,rows):
    poses=[]
    prev={}
    for f in rows:
        local=localize(N,P,f)
        row=[]
        for i,(name,m) in enumerate(zip(N,local,strict=True)):
            t,q,scale=m.decompose()
            if max(abs(v-1) for v in scale)>.001:
                raise ValueError(f"Unexplained animated scale {name}")
            q.normalize()
            if name in prev and prev[name].dot(q)<0:q.negate()
            prev[name]=q
            row.append([tr(m),q4(q)])
        poses.append(row)
    return poses

def anim_metrics(N,W,M):
    out={}
    for name,poses in W.items():
        first,last=poses[0],poses[-1]
        t=M[name]["motion_duration_seconds"]
        metrics={}
        for n in JOIN_BONES:
            p=np.asarray([tuple(w[n].translation) for w in poses])
            metrics[n]={"cut_position_u":float(np.linalg.norm(p[-1]-p[0])),
                        "cut_orientation_deg":rot_angle(first[n],last[n]),
                        "max_step_u":float(np.linalg.norm(np.diff(p,axis=0),axis=1).max()),
                        "max_second_difference_u":float(np.linalg.norm(np.diff(p,n=2,axis=0),axis=1).max())}
        if name in TRAVEL:
            q=np.asarray(M[name]["fo4_root_track"])[:,:3]
            S=np.asarray(M[name]["root_strip_xy"])
            root=np.column_stack(((q[:,:2]-q[0,:2]),np.zeros(len(q))))
            d=root[-1]
            metrics["travel_source"]={"game_units_sec_stored_root":(d/t).tolist(),
                "world_support_status":"feet still need floor/contact validation",
                "horizontal_root_strip_u":S.tolist()}
        out[name]=metrics
    left,right="lleg_foot","rleg_foot"
    p=W["land"][-1];idle=W["armor_idle"][0];settled=W["land_stationary_to_idle_qa"]
    out["stationary_join"]={"old_ankle_delta_u":{side:(idle[n].translation-p[n].translation).length for side,n in (("left",left),("right",right))},
        "new_ankle_delta_u":{side:max((s[n].translation-p[n].translation).length for s in settled) for side,n in (("left",left),("right",right))},
        "new_ankle_turn_deg":{side:max(rot_angle(s[n],p[n]) for s in settled) for side,n in (("left",left),("right",right))},
        "new_pelvis_delta_max_u":max((s["pelvis"].translation-p["pelvis"].translation).length for s in settled),
        "ordinary_stationary_only":True,"not_game_verified":True}
    return out

def cli():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("fo4","fnv","fnvtool","addon","output"):p.add_argument(n,type=Path)
    p.add_argument("--live-visual",action="store_true")
    args=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    f4,nv,tool,addon,out=(v.resolve(strict=True) for v in (args.fo4,args.fnv,args.fnvtool,args.addon,args.output))
    check_dirs(f4,nv,out)
    # Only input directories are games and required code/tools; no reference path accepted.
    (out/"DO-NOT-MOUNT.txt").write_text("Private QA; source-only animation validation incomplete; cannot mount or install.\n",encoding="utf-8")
    N,P,rest,world,meta,handoff,sources,idx,paths,extra=read_stage(f4,addon)
    actions={};private={}; portable=out/"worn"; portable.mkdir()
    for name,poses in world.items():
        refs=(PA+"/characterassets/skeleton.hkx",paths[name]) if name in paths else extra[name]
        ts=meta[name]["motion_duration_seconds"]
        emission={"schema":"f4paport.native-motion-rows/1","role":"worn","coordinate_space":"native_fo4_game_units",
                  "curve_name":name,"duration":ts,"parents":list(P),"bones":list(N),"pose_basis":"parent-relative translation; unit quaternion XYZW",
                  "sample_timing":"inclusive first and last local pose","rows":action_matrix(N,P,poses),**meta[name]}
        ar=store(out if name in extra else portable,(f"qa-actions/{name}.motion.json" if name in extra else f"local-actions/{name}.motion.json"),canonical(emission))
        (private if name in extra else actions)[name]={"duration_seconds":ts,"samples":len(poses),
                  "source_indices":[idx[x] for x in refs],"outputs":[ar]}
    d={"schema":LOCAL_CATALOG_SCHEMA,"stage":"worn","mountable":False,"sources":sources,"actions":actions,
       "acceptance":{"geometry":"pending","continuity":"pending","contacts":"pending"}}
    # Create native file even if visual stage later fails closed; standalone bytes are still
    # useful. Separate report contains physics/seams and cannot unlock installation.
    store(portable,"stage.json",canonical(d))
    tests=anim_metrics(N,world,meta)
    m={"mode":"installed-game-source-only","old_blend_reads":False,"cache_reads":False,"mountable":False,
       "serialized":len(actions),"qa_actions":private,"mechanical_pose_handoffs":handoff,"motion_metrics":tests,
       "actor_swap_validated":False,"in_game_contact_checked":False,"worn_assembly_accepted":False}
    store(out,"worn-motion-checks.json",canonical(m))
    print("WORN_MOTION_SERIALIZED",len(actions), [(k,v["samples"]) for k,v in actions.items()],flush=True)
    print("WORN_NATIVE_HANDOFFS",json.dumps(handoff),flush=True)
    print("WORN_STATIONARY_JOIN",json.dumps(tests["stationary_join"]),flush=True)
    print("WORN_STOCK_FALL_SEAM",json.dumps({k:tests["fall_loop"][k]["cut_position_u"] for k in ("lleg_foot","rleg_foot","head")}),flush=True)
    print("WORN_AUTHORED_SUSTAINED_FALL",json.dumps({"frames":meta.get("fall_sustained_candidate_qa",{}).get("source_timing_range"),"phase_wrap":tests.get("fall_sustained_candidate_qa",{}).get("lleg_foot")}),flush=True)
    if args.live_visual:
        from source_worn_live_qa import make_visual
        make_visual(f4,nv,tool,addon,out,N,P,rest,world,meta)
if __name__=="__main__":cli()

