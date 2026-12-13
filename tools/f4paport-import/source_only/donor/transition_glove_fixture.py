"""Compute the approved exit glove silhouette on original FNV skin inputs."""
import argparse
from importlib import import_module
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode = True
sys.path.insert(0,str(Path(__file__).resolve().parent))
import numpy as np
from glove_webbing import exit_webbing
from transition_motion import recover
from verify_donors import load_decoder


def _read_glove(fnv, tool, addon, scratch):
    load_decoder(addon)
    pyn=import_module("_t45_local_decoder.pyn.pynifly")
    pyn.NifFile.Load(str(addon/"NiflyDLL.dll"))
    with TemporaryDirectory(dir=scratch) as d:
        path=Path(d)/"glove.nif"
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                        "meshes/characters/_male/lefthandpipboyglove.nif",path],check=True)
        shapes={}
        with pyn.NifFile(str(path)) as model:
            for shape in model.shapes:
                if not shape.name.startswith("LeftHandPipBoyGlove:"):
                    continue
                influences=[]
                for n,weights in shape.bone_weights.items():
                    if not weights:
                        continue
                    ids,w=zip(*weights)
                    skin=shape.get_shape_skin_to_bone(n)
                    bind=np.eye(4)
                    bind[:3,:3]=np.array(skin.rotation)*skin.scale
                    bind[:3,3]=skin.translation
                    influences.append((n,bind,np.array(ids),np.array(w)))
                shapes[shape.name] = np.array(shape.verts),tuple(map(tuple,shape.tris)),influences
    if shapes.keys() != {"LeftHandPipBoyGlove:0","LeftHandPipBoyGlove:1"}:
        raise ValueError("Unsupported left Pip-Boy glove mesh")
    return shapes


def _skin(vertices, influences, frames):
    matrices=np.zeros((len(frames),len(vertices),3,4))
    total=np.zeros(len(vertices))
    for n,bind,ids,weight in influences:
        t=np.array([np.asarray(row[n])@bind for row in frames])[:,:3,:]
        matrices[:,ids]+=t[:,None]*weight[None,:,None,None]
        total[ids]+=weight
    if total.min()<.5:
        raise ValueError("Glove skin has missing vertex weights")
    matrices/=total[None,:,None,None]
    v=np.column_stack((vertices,np.ones(len(vertices))))
    return np.einsum('fvij,vj->fvi',matrices,v).astype(np.float32),matrices


def _edge_repair(shapes, poses):
    parts=list(shapes)
    points=np.concatenate([shapes[n][0] for n in parts])
    original=np.concatenate([poses[n] for n in parts],axis=1)
    mob=np.zeros(len(points)); edges=[]; offset=0
    groups={}
    for i,v in enumerate(points):
        groups.setdefault(tuple(np.round(v,4)),[]).append(i)
    for n in parts:
        v,tris,skin=shapes[n]
        for bone,_,ids,w in skin:
            if bone.startswith("Bip01 L Finger"):
                mob[offset+ids]+=w
        seen={}
        for a,b,c in tris:
            for i,j in ((a,b),(b,c),(c,a)):
                seen.setdefault(tuple(sorted((i+offset,j+offset))),None)
        edges.extend(seen)
        offset+=len(v)
    a,b=np.asarray(edges).T
    span=np.linalg.norm(points[b]-points[a],axis=1)
    valid=(span>.14)&(span<1.60)&(mob[a]>.30)&(mob[b]>.30)
    a,b,span=a[valid],b[valid],span[valid]
    mobility=np.clip((mob-.30)/.45,0,1)
    count=np.maximum(1,np.bincount(np.r_[a,b],minlength=len(points)))[:,None]
    seams=[np.array(ids) for ids in groups.values() if len(ids)>1 and min(mobility[ids])>.1]
    fixed=original.copy()

    def ease(t):
        t=max(0,min(1,t))
        return t*t*(3-2*t)
    for i,row in enumerate(original):
        strength=ease((i-14)/10)*ease((91-i)/14)
        if not strength:
            continue
        x=row.copy()
        for _ in range(18):
            vec=x[b]-x[a]
            length=np.linalg.norm(vec,axis=1)
            move=vec*(np.maximum(.68*span-length,0)/np.maximum(length,1e-6))[:,None]*.70*strength
            change=np.zeros_like(x)
            np.add.at(change,a,-move*mobility[a,None])
            np.add.at(change,b,move*mobility[b,None])
            x+=change/count
            for ids in seams:
                if np.max(np.linalg.norm(row[ids]-row[ids[0]],axis=1))<.055:
                    x[ids]=x[ids].mean(0)
            delta=x-row
            length=np.linalg.norm(delta,axis=1)
            x=row+delta*np.minimum(1,.68*strength/np.maximum(length,1e-6))[:,None]
        fixed[i]=x
    offset=0
    out={}
    for n in parts:
        size=len(shapes[n][0])
        out[n]=fixed[:,offset:offset+size].copy()
        offset+=size
    return out


def build(fo4,fnv,tool,addon,output):
    _,poses,report=recover(fo4,fnv,tool,addon,output)
    shapes=_read_glove(fnv,tool,addon,output)
    evaluated={n:_skin(v,w,poses) for n,(v,_,w) in shapes.items()}
    baseline={n:rows for n,(rows,_) in evaluated.items()}
    patched=_edge_repair(shapes,baseline)
    target="LeftHandPipBoyGlove:1"
    # Geometry uses stock axes; the artistic recess direction is calibrated on
    # the adapted hand axis. This rest-only postmultiply is also used by the KF.
    from paired_v35 import hierarchy
    from stock_pose_audit import decode
    from transition_rig import transition_rig
    with TemporaryDirectory(dir=output) as d:
        d=Path(d)
        stock=d/"stock.nif"
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                        "meshes/characters/_male/skeleton.nif",stock],check=True)
        axes=transition_rig(fo4,addon,tool,stock,d/"adapted.nif")
    joints=[{n:M.translation for n,M in row.items()} for row in poses]
    hand="Bip01 L Hand"
    hands=[(row[hand]@axes[hand]).to_quaternion() for row in poses]
    for i,changed in exit_webbing(patched[target],joints,hands,shapes[target][1]).items():
        for v,delta in changed.items():
            patched[target][i,v]+=delta
    doc={"duration":report["exit_duration"],"sample_count":len(poses),"shapes":{}}
    for name,mesh in patched.items():
        before,skin=evaluated[name]
        delta=mesh-before
        samples=[]
        for i,ds in enumerate(delta):
            ix=np.flatnonzero(np.linalg.norm(ds,axis=1)>1e-6)
            if len(ix):
                d=np.linalg.solve(skin[i,ix,:3,:3],ds[ix,:,None])[:,:,0]
                if np.max(np.abs((skin[i,ix,:3,:3]@d[:,:,None])[:,:,0]-ds[ix]))>1e-6:
                    raise ValueError("Glove pre-skin correction failed to invert")
                samples.append([i,[[int(j),*map(float,v)] for j,v in zip(ix,d)]])
        signature=0xcbf29ce484222325
        for byte in np.asarray(shapes[name][0], dtype="<f4").tobytes():
            signature=((signature^byte)*0x100000001b3)&0xffffffffffffffff
        doc["shapes"][name]={"vertex_count":mesh.shape[1],"positions_hash":signature,"offsets":samples}
        print("GLOVE_SURFACE",name,mesh.shape[1],len(samples),"max posed offset",
              float(np.linalg.norm(delta,axis=2).max()),flush=True)
    (output/"exit-glove-offsets.json").write_text(json.dumps(doc,separators=(",",":")),encoding="utf-8")
    np.savez(output/"surface-reference-local.npz",**patched)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("fo4","fnv","tool","addon","output"):
        p.add_argument(n,type=Path)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    if any(a.output.iterdir()):
        raise ValueError("Expected empty output")
    build(a.fo4,a.fnv,a.tool,a.addon,a.output)
