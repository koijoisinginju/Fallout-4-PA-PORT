"""Export the runtime inner-frame skin using the installed Fallout 4 topology.

Durable asset: one set of bind points/weights and a closing-reference array.
No Blender scene, previously generated shapes or precomputed vertex animation.
"""
import argparse
import json
from pathlib import Path
import sys

sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parent))
import numpy as np
from armor_donors import exterior_surfaces
from armor_seated_geometry import _binds, _frame_map, _rows, _skin, _world
from prepare_inputs import FURN, PA, read_gnrl
from verify_donors import load_decoder


def export(fo4,addon,scratch):
    worn_raw=exterior_surfaces(fo4,addon,scratch,inner=True)
    worn,=worn_raw["frame"]
    src,=worn_raw["furniture"]
    remap=_frame_map(src,worn)
    archive=fo4/"Fallout4 - Animations.ba2"
    assets=[f"{FURN}/characterassets/skeleton.hkx",f"{FURN}/animations/enterfromstand.hkx",
            f"{PA}/characterassets/skeleton.hkx",f"{PA}/animations/mt/idle.hkx"]
    raw=dict(read_gnrl(archive,assets))
    hk=load_decoder(addon)
    fr,pa=(hk._parse_skeleton_hkx(raw[assets[i]]) for i in (0,2))
    enter,idle=(hk._parse_animation_hkx(raw[assets[i]]) for i in (1,3))
    rest, at0=_world(pa),_world(pa,idle,0)
    close=_world(fr,enter,enter.num_frames-1)
    points=np.asarray(worn["positions"])
    rows,inv=_rows(worn),_binds(worn)
    rest_inv={n:np.asarray(rest[n].inverted()) for n in rows}
    idle_skin=_skin(points,rows,{b:np.asarray(at0[b]) @ inv[b] for b in rows})
    weighted=np.zeros((len(points),4,4))
    for name,(ix,w) in rows.items():
        weighted[ix]+=w[:,None,None]*(np.asarray(at0[name]) @ rest_inv[name])
    v=np.linalg.solve(weighted[:,:3,:3],(idle_skin-weighted[:,:3,3])[...,None])[...,0][remap]
    sr=_rows(src)
    closing=_skin(np.asarray(src["positions"]),sr,{b:np.asarray(close[b]) @ j for b,j in _binds(src).items()})
    y=np.clip((closing[:,2]-56)/12,0,1)
    y=y*y*(3-2*y)
    mask=np.zeros(len(closing))
    for side in "lr":
        for part,mul in (("thigh",1),("calf",y)):
            ix,w=sr[side+"leg_"+part]
            mask[ix]+=(mul*w if np.isscalar(mul) else mul[ix]*w)
    mask=np.clip(mask,0,1)
    influences=sorted(rows)
    ids={b:i for i,b in enumerate(influences)}
    remapped=[[(ids[n.casefold()],w) for n,w in worn["weights"][i]] for i in remap]
    rest_array=np.array([rest_inv[b] for b in influences])
    anchors=[name.casefold() for name in pa.bones]
    parents=list(pa.parents)
    closed_panel=close["pelvis_armor"]
    rear_local=close["pelvis"].inverted() @ closed_panel
    return {
        "schema":1,
        "bones":influences,
        "skin_inverse":rest_array.astype(np.float32).tolist(),
        "worn_parent_names":anchors,
        "worn_parent_indices":parents,
        "vertex_count":len(src["positions"]),
        "bind":v.astype(np.float32).tolist(),
        "weights":remapped,
        "closing":closing.astype(np.float32).tolist(),
        "thigh":mask.astype(np.float32).tolist(),
        "closed_rear":np.array(closed_panel,dtype=np.float32).tolist(),
        "rear_local":np.array(rear_local,dtype=np.float32).tolist(),
    }


def evaluate(doc, world, lock):
    """Independent reader for the load-side math, in original donor-world units."""
    if not 0<=lock<=1:
        raise ValueError("Invalid thigh mask strength")
    vertices=np.asarray(doc["bind"])
    result=np.zeros_like(vertices)
    bones=doc["bones"]
    current=np.array([world[b] for b in bones]) @ np.asarray(doc["skin_inverse"])
    for j,weights in enumerate(doc["weights"]):
        for i,w in weights:
            m=current[i]
            result[j]+=w*(m[:3,:3]@vertices[j]+m[:3,3])
    if lock:
        M=np.array(world["pelvis_armor"]) @ np.linalg.inv(np.asarray(doc["closed_rear"]))
        shell=np.asarray(doc["closing"])
        fixed=shell@M[:3,:3].T+M[:3,3]
        result+=(fixed-result)*(np.asarray(doc["thigh"])[:,None]*lock)
    return result


def verify(doc,fo4,addon,folder):
    from mathutils import Matrix
    from armor_seated_geometry import seated_surfaces
    k={i:i-267 for i in (281,300,320,328)}
    walk={350:11,402:15,434:47}
    _,truth,_,_=seated_surfaces(fo4,addon,folder,[*k,*walk],preview_cycle=True)
    paths=[f"{PA}/characterassets/skeleton.hkx",f"{PA}/animations/mt/idle.hkx",f"{PA}/animations/mt/walkforward.hkx"]
    data=dict(read_gnrl(fo4/"Fallout4 - Animations.ba2",paths))
    hk=load_decoder(addon)
    rig=hk._parse_skeleton_hkx(data[paths[0]])
    a,b=[hk._parse_animation_hkx(data[n]) for n in paths[1:]]
    rear=Matrix(doc["rear_local"])
    root=rig.bones[0].casefold()
    drift=_world(rig,b,48)[root].translation-_world(rig,b,0)[root].translation
    drift.z=0
    for frame,i in (k|walk).items():
        moving=frame in walk
        pose=_world(rig,b if moving else a,i)
        if moving:
            for mat in pose.values():
                mat.translation-=drift*(i/48)
        else:
            pose["pelvis_armor"]=pose["pelvis"]@rear
        u=min(1,max(0,(338-frame)/10))
        ans=evaluate(doc,pose,0 if moving else u*u*(3-2*u))
        d=np.linalg.norm(ans-truth[frame]["Furniture"],axis=1)
        print("INNER_FRAME_ROUNDTRIP",frame,float(d.max()),int(d.argmax()),flush=True)
        if d.max()>.001:
            raise ValueError(f"Inner frame correspondence error at sample {frame}")


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    for name in ("fo4","addon","out"):
        p.add_argument(name,type=Path)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    if any(a.out.iterdir()):
        raise ValueError("Expected empty fixture directory")
    path=a.out/"inner-worn-skin.json"
    doc=export(a.fo4,a.addon,a.out)
    path.write_text(json.dumps(doc,separators=(",",":"),allow_nan=False),encoding="utf-8")
    verify(json.loads(path.read_text(encoding="utf-8")),a.fo4,a.addon,a.out)
