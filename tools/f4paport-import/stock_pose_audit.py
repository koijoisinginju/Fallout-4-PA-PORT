"""Decode and sample locally generated NIF/KF skeletons."""
import bisect
import json
import subprocess

from mathutils import Matrix, Quaternion, Vector


def qxy(q):
    return Quaternion((q[3],*q[:3])).normalized()
def xy(q):
    return q.x,q.y,q.z,q.w
def decode(tool,p):
    return json.loads(subprocess.check_output([tool,"nif","decode","--schema",tool.parent/"schemas"/"nif",p]))["blocks"]
def load_rig(blocks,prefix=None):
    def walk(i,parent):
        a=blocks[i]["fields"]
        if not all(k in a for k in ("name","children","translation","rotation","scale")): return
        n=a["name"]
        m=a["rotation"]
        if prefix is None or n.startswith(prefix):
            rig[n]=(parent,Vector(a["translation"]),Matrix((m[:3],m[3:6],m[6:])).to_quaternion(),a["scale"])
            parent=n
        for child in a["children"]:
            if child>=0: walk(child,parent)
    rig={}
    walk(0,None)
    return rig

def map_bones(rig,source):
    m={"Bip01 "+f:h for f,h in zip(("Pelvis","Spine","Spine1","Spine2","Neck","Head"),
                                 ("Pelvis","Spine1","Spine2","Chest","Neck","Head"))}
    for s in "LR":
        for a,b in zip(("Clavicle","UpperArm","Forearm","Hand","Thigh","Calf","Foot","Toe0"),
                       ("Arm_Collarbone","Arm_UpperArm","Arm_ForeArm1","Arm_Hand","Leg_Thigh","Leg_Calf","Leg_Foot","Leg_Toe1")):
            m[f"Bip01 {s} {a}"]=s+b
        for i in range(5):
            for j in range(3):
                n=("Thumb1","Thumb11","Thumb12")[j] if i==0 else f"Finger{i}"+(str(j) if j else "")
                m[f"Bip01 {s} {n}"]=f"{s}Arm_Finger{i+1}{j+1}"
    return {n:h for n,h in m.items() if n in rig and h in source}

def donor_world(skel,a=None,i=0):
    src={}
    tracks=dict(zip(a.track_to_bone_indices,a.tracks)) if a else {}
    worlds=[]
    for idx,(name,parent,rest) in enumerate(zip(skel.bones,skel.parents,skel.reference_pose)):
        track=tracks.get(idx)
        t,q=(track.translations[i],track.rotations[i]) if track else (rest.translation,rest.rotation)
        P,Q=worlds[parent] if parent>=0 else (Vector((0,0,0)),Quaternion())
        worlds.append((P+Q@Vector(t),(Q@qxy(q)).normalized()))
        src[name]=worlds[-1]
    return src

def curves(blocks,name):
    seq=next(a["fields"] for a in blocks if a["type"]=="NiControllerSequence" and a["fields"]["name"]==name)
    rows={}
    for ct in seq["controlled_blocks"]:
        ctl=blocks[ct["interpolator"]]["fields"]
        a=ctl["transform"]; keys=blocks[ctl["data"]]["fields"] if ctl["data"]>=0 else {}
        def channel(ks,default,conv):
            keys=[(k["time"],conv(k["value"])) for k in ks]
            return [t for t,_ in keys],[v for _,v in keys],conv(default)
        rows[ct["node_name"]]=(channel(keys.get("translations",{}).get("keys",[]),a["translation"],Vector),
                             channel(keys.get("quaternion_keys",[]),a["rotation"],lambda q: Quaternion(q).normalized()))
    return seq["stop_time"],rows

def at(curve,t):
    def channel(c):
        times,x,default=c
        if not times:return default
        i=bisect.bisect_right(times,t)
        if i<=0:return x[0]
        if i>=len(times):return x[-1]
        u=(t-times[i-1])/(times[i]-times[i-1])
        return x[i-1].slerp(x[i],u) if isinstance(x[0],Quaternion) else x[i-1].lerp(x[i],u)
    return {k:(channel(a),channel(b)) for k,(a,b) in curve.items()}
