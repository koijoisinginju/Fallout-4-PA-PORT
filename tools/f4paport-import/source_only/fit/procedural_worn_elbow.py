"""Locally recompute the authored elbow fillet on the native worn-body preview.

The only inputs are the rebuilt body, procedural stock clock and original
animated collision meshes; no scene, neutral-cache vertex deltas or sampled
private poses are required. A guarded fillet is not the whole worn polish.
"""
from pathlib import Path
from tempfile import TemporaryDirectory
import runpy
import numpy as np
from mathutils.bvhtree import BVHTree

from armor_donors import exterior_surfaces
from armor_seated_geometry import _rows,_binds,_skin

FITS=(253,293,315,350,372,409,459)
GUARD=tuple(t/4 for t in range(399*4,406*4+1))


def _surface(shape):
    return np.asarray(shape["positions"]),np.asarray(shape["triangles"]),_rows(shape),_binds(shape)


def compute_elbow(body,clock,fo4,addon,scratch):
    corr=Path(__file__).resolve().parent.parent/"f4paport-corrections"/"elbow.py"
    recipe=runpy.run_path(str(corr))
    names=body["joints"]
    bind=body["vertices"]
    w=body["weights"]
    rigs=body["armor_rest"]
    inv=[rigs[n].inverted() for n in names]
    pivots=np.asarray([list(rigs[k+"Arm_ForeArm1"].translation) for k in "LR"])
    tris=np.asarray([(f[0],f[i],f[i+1]) for f in body["faces"] for i in range(1,len(f)-1)])
    edges=np.asarray(sorted({tuple(sorted((f[i],f[(i+1)%len(f)])))
                         for f in body["faces"] for i in range(len(f))}))
    masks=[]
    for side in "LR":
        j=[i for i,n in enumerate(names) if n.startswith(side+"Arm_") and ("Upper" in n or "Fore" in n)]
        masks.append(w[:,j].sum(axis=1))
    rig=recipe["ElbowRig"](bind,edges,tris,w,np.column_stack(masks),pivots)
    solver=recipe["ElbowFillet"](rig)
    with TemporaryDirectory(prefix=".owned-elbow-",dir=scratch) as area:
        area=Path(area)
        frame,=exterior_surfaces(fo4,addon,area,inner=True)["frame"]
        armor=exterior_surfaces(fo4,addon,area)
        ordered=[frame]
        for key,target in (("larm","PA_T45_LArm:1"),("rarm","PA_T45_RArm:1"),("body","PA_T45_Body:0")):
            part,=(s for s in armor[key] if s["name"]==target)
            ordered.append(part)
        metal=tuple(map(_surface,ordered))
        def sample(frame,include_colliders):
            whole=clock.sample(frame)
            deform=np.asarray([whole[key.casefold()]@r for key,r in zip(names,inv,strict=True)])
            pos=np.zeros_like(bind,dtype=np.float64)
            for i,m in enumerate(deform):
                pos+=(bind@m[:3,:3].T+m[:3,3])*w[:,i,None]
            shapes=[]
            if include_colliders:
                for v,t,groups,invs in metal:
                    p=_skin(v,groups,{n:np.asarray(whole[n])@k for n,k in invs.items()})
                    shapes.append(BVHTree.FromPolygons(p.tolist(),t.tolist(),all_triangles=True))
            return frame,pos,deform[:,:3,:3],shapes
        def contact(p,tri,shapes):
            own=BVHTree.FromPolygons(p.tolist(),tri.tolist(),all_triangles=True)
            return [set(own.overlap(q)) for q in shapes]
        return solver.build((sample(f,False) for f in FITS),
                            (sample(f,True) for f in GUARD),contact)

