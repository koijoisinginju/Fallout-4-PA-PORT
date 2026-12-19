"""Native worn-frame pose channels for the existing paired locomotion clock.

The local package stores joint tracks, not a replay of the Blender preview or
vertex animation. The same timed decisions also drive the pilot.
"""
from pathlib import Path
import json
from mathutils import Matrix, Quaternion, Vector
from worn_source import read_worn

_TRAVEL=("armor_walk", "armor_run", "armor_sprint", "crouch_walk", "crouch_run",
         "jump_walk", "jump_run", "fall_walk", "fall_run", "land_walk", "land_run",
         "fists_walk_", "fists_run_", "fists_sprint")


def _world(rig, row):
    out=[]
    for p,(t,q,s) in zip(rig["parents"],row,strict=True):
        x,y,z,w=q
        m=Matrix.LocRotScale(Vector(t),Quaternion((w,x,y,z)),Vector(s))
        out.append(out[p]@m if p>=0 else m)
    return dict(zip((n.casefold() for n in rig["bones"]),out,strict=True))


def _serialize(t):
    pos,q,scale=t.decompose()
    if max(abs(x-1) for x in scale)>.001:
        raise ValueError("Non-unit scale on native worn skin track")
    q.normalize()
    return [[round(v,6) for v in pos],[round(v,8) for v in (q.x,q.y,q.z,q.w)]]


def add_native_tracks(fo4,addon,skin,paired,outer=None,*,local_fitted_wearer=False):
    """Attach frames to corresponding clip indices, enforcing clock parity."""
    native=read_worn(fo4,addon,True,True)
    rig=native["armor"]
    bones=[*skin["bones"]]
    extra=sorted({n for d in outer["shapes"].values() for n in d["bones"]}) if outer else ()
    for n in ("pelvis","pelvis_armor",*extra):
        if n not in bones:
            bones.append(n)
    if local_fitted_wearer:
        # Verified against the approved scene at frames 315, 330 and 363.
        for n in ("larm_collarbone", "larm_forearm2", "larm_forearm3", "larm_uppertwist2",
                  "neck", "rarm_collarbone", "rarm_forearm2", "rarm_forearm3",
                  "rarm_uppertwist2", "head"):
            if n not in bones:
                bones.append(n)
    rear=Matrix(skin["rear_local"])
    if native["clips"].keys()!=paired["clips"].keys():
        raise ValueError("Native/paired worn clip lists differ")
    paired["native_bones"]=bones
    for name,found in native["clips"].items():
        target=paired["clips"][name]
        frames=found["frames"]
        if len(target["frames"])!=len(frames) or abs(target["duration"]-found["duration"])>1e-5:
            raise ValueError(f"Mismatched native/paired playhead: {name}")
        strip=name.startswith(_TRAVEL)
        root=rig["bones"][0].casefold()
        delta=(_world(rig,frames[-1])[root].translation-_world(rig,frames[0])[root].translation
               if strip else Vector())
        delta.z=0
        samples=[]
        for i,row in enumerate(frames):
            pose=_world(rig,row)
            if strip:
                d=delta*(i/(len(frames)-1))
                for m in pose.values():
                    m.translation-=d
            if name=="armor_idle":
                pose["pelvis_armor"]=pose["pelvis"]@rear
            samples.append([_serialize(pose[b]) for b in bones])
        target["native_frame"]=samples
        target["native_thigh_lock"]=1.0 if name=="armor_idle" else 0.0
    return paired
