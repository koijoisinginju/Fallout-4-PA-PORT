"""Generate a wearer hand tint lookup from the installed games, no scene input.

Copyright (C) 2026 F4PAPORT contributors
SPDX-License-Identifier: GPL-3.0-or-later
"""
from hashlib import sha256
from importlib import import_module
from pathlib import Path
from tempfile import TemporaryDirectory
import subprocess

from mathutils import Vector
from mathutils.bvhtree import BVHTree
from mathutils.geometry import barycentric_transform
import numpy as np

from owned_body_tint_preview import encode_uvmap
from owned_worn_body import _armatures, _read_shapes
from owned_worn_clock import OwnedWornClock
from prepare_inputs import read_gnrl
from verify_donors import load_decoder

_FULL = "meshes/actors/character/characterassets/malehands.nif"
_REDUCED = "meshes/actors/powerarmor/characterassets/frame.nif"
_DIGITS = ("Thumb1", "Finger1", "Finger2", "Finger3", "Finger4")
_SIZE = 512


def _dense_weights(record):
    names = tuple(record["w"])
    weights = np.zeros((len(record["v"]),len(names)),dtype=float)
    for j,n in enumerate(names):
        for i,w in record["w"][n]:
            if not 0 <= i < len(weights) or not np.isfinite(w) or not 0 < w <= 1 or weights[i,j]:
                raise ValueError("Invalid source hand influence")
            weights[i,j]=w
    total = weights.sum(1)
    if not np.allclose(total,1.,rtol=0.,atol=.002):
        raise ValueError("Non-normalized stock hand skin")
    return names,weights/total[:,None]


def _apply(mat, positions):
    m = np.asarray(mat,dtype=float)
    if m.shape != (4,4) or not np.isfinite(m).all():
        raise ValueError("Malformed original hand transform")
    return positions @ m[:3,:3].T + m[:3,3]


def _closed_vertices(full,reduced,human,parents,armor,closed):
    hn={n.lower():n for n in human}
    an={n.lower():n for n in armor}
    names,w = _dense_weights(full)
    rest=np.zeros_like(full["v"])
    drivers={}
    for n, row in zip(names,w.T,strict=True):
        key=n.lower()
        source=human[hn[key]]
        driver=key.removesuffix("_skin")
        if driver not in an:
            driver=key
            while driver not in an and driver in hn and parents.get(hn[driver]):
                driver=parents[hn[driver]].lower()
        if driver not in an or driver not in closed:
            raise ValueError(f"Missing homologous worn hand driver {n}")
        anchor=human[hn[driver]] if driver in hn else source
        mat=armor[an[driver]]@anchor.inverted()@source@full["ib"][n]
        rest+=_apply(mat,full["v"])*row[:,None]
        drivers.setdefault(driver,np.zeros(len(rest)))[:]+=row
    posed=np.zeros_like(rest)
    for n,row in drivers.items():
        posed+=_apply(closed[n]@armor[an[n]].inverted(),rest)*row[:,None]

    names,w=_dense_weights(reduced)
    if set(names)!={"LArm_ForeArm1","RArm_ForeArm1"} or not np.all(np.count_nonzero(w,axis=1)==1):
        raise ValueError("Unexpected original reduced hand bindings")
    worn=np.zeros_like(reduced["v"])
    for n,row in zip(names,w.T,strict=True):
        worn+=_apply(closed[n.lower()]@reduced["ib"][n],reduced["v"])*row[:,None]
    return posed,worn


def _centroid(record, name):
    pairs=record["w"].get(name)
    if not pairs:
        raise ValueError(f"Missing homologous digit anchor {name}")
    i=np.asarray([a for a,_ in pairs],dtype=np.intp)
    w=np.asarray([b for _,b in pairs],dtype=float)
    if i.min()<0 or i.max()>=len(record["v"]) or not np.isfinite(w).all() or w.min()<0 or w.sum()==0:
        raise ValueError(f"Invalid homologous digit anchor {name}")
    return np.average(record["v"][i],axis=0,weights=w)


def _side(record, side):
    ids=sorted({i for n,pairs in record["w"].items() if n.startswith(side)
                for i,w in pairs if w>.05})
    if not ids:
        raise ValueError(f"No stock FO4 hand vertices for {side}")
    return np.array(ids,dtype=np.intp)


def _hand_homology(full, fnv, side):
    src=[]; dst=[]
    for i,digit in enumerate(_DIGITS,1):
        for j,suffix in enumerate(("","1","2"),1):
            src.append(_centroid(full,f"{side}Arm_Finger{i}{j}"))
            dst.append(_centroid(fnv,f"Bip01 {side} {digit}{suffix}"))
    src,dst=np.asarray(src),np.asarray(dst)
    ids=_side(full,side)
    p=full["v"][ids]
    affine=np.column_stack((src,np.ones(len(src))))
    fit,_,rank,_=np.linalg.lstsq(affine,dst,rcond=None)
    if rank!=4:
        raise ValueError(f"Collapsed hand mapping contacts for {side}")
    g=np.exp(-np.linalg.norm(p[:,None]-src[None,:],axis=2)**2/14.)
    result=np.zeros_like(full["v"])
    result[ids]=np.column_stack((p,np.ones(len(p))))@fit+(
        g@(dst-affine@fit))/(.2+g.sum(axis=1,keepdims=True))
    return result,ids


def _raster(uv, points, faces):
    found=np.zeros((_SIZE,_SIZE),dtype=bool)
    positions=np.zeros((_SIZE,_SIZE,3),dtype=float)
    overlaps=0
    max_overlap_error=0.
    for face in faces:
        u,P=uv[face],points[face]
        for shift in (-1,0,1):
            corners=u+[0,shift]
            if corners[:,1].min()>1. or corners[:,1].max()<0.:
                continue
            t=corners*_SIZE-.5
            lo=np.maximum(np.floor(t.min(0)).astype(int),0)
            hi=np.minimum(np.ceil(t.max(0)).astype(int),_SIZE-1)
            v=(t[1:]-t[0]).T
            if np.any(lo>hi) or abs(np.linalg.det(v))<1e-9:
                continue
            y,x=np.mgrid[lo[1]:hi[1]+1,lo[0]:hi[0]+1]
            bc=(np.stack((x,y),axis=-1)-t[0])@np.linalg.inv(v).T
            use=(bc>=-1e-4).all(-1)&(bc.sum(-1)<=1.0001)
            y,x=y[use],x[use]
            result=bc[use]@(P[1:]-P[0])+P[0]
            old=found[y,x]
            if old.any():
                overlaps+=int(old.sum())
                max_overlap_error=max(max_overlap_error,float(np.linalg.norm(
                    positions[y[old],x[old]]-result[old],axis=1).max()))
            found[y,x]=True
            positions[y,x]=result
    return found,positions,overlaps,max_overlap_error


def _project(full,reduced,posed,worn,fnv):
    uv=np.zeros((_SIZE,_SIZE,2))
    mask=np.zeros((_SIZE,_SIZE),dtype=bool)
    metrics={}
    for side in ("L","R"):
        donor=fnv[side]
        mapped,ix = _hand_homology(full,donor,side)
        srcfaces=full["f"][np.isin(full["f"],ix).all(1)]
        rid=_side(reduced,side)
        tgtfaces=reduced["f"][np.isin(reduced["f"],rid).all(1)]
        if not len(srcfaces) or not len(tgtfaces):
            raise ValueError("Missing native donor or reduced triangles")
        src_tree=BVHTree.FromPolygons(posed.tolist(),srcfaces.tolist(),all_triangles=True)
        dst_tree=BVHTree.FromPolygons(donor["v"].tolist(),donor["f"].tolist(),all_triangles=True)
        covering,points,overlaps,overlap_max=_raster(reduced["uv"],worn,tgtfaces)
        if np.any(mask&covering):
            raise ValueError("Conflicting left/right target hand UV islands")
        mask|=covering
        pV=list(map(Vector,posed))
        mV=list(map(Vector,mapped))
        dV=list(map(Vector,donor["v"]))
        dUV=[Vector((u,v,0.)) for u,v in donor["uv"]]
        sources=[]; donors=[]
        for y,x in zip(*np.nonzero(covering)):
            near,_,f,d=src_tree.find_nearest(Vector(points[y,x]))
            if f is None:
                raise ValueError("Hand target has no native full-hand support")
            i,j,k=srcfaces[f]
            mapped_pt=barycentric_transform(near,pV[i],pV[j],pV[k],mV[i],mV[j],mV[k])
            near,_,f,dd=dst_tree.find_nearest(mapped_pt)
            if f is None:
                raise ValueError("Hand target has no FNV hand support")
            i,j,k=donor["f"][f]
            uv[y,x]=barycentric_transform(near,dV[i],dV[j],dV[k],dUV[i],dUV[j],dUV[k])[:2]
            sources.append(d);donors.append(dd)
        if max(sources,default=float("inf"))>=2.05 or max(donors,default=float("inf"))>=6.0:
            raise ValueError(f"Unsupported hand projection distances for {side}")
        metrics[side]=dict(mapped_texels=int(covering.sum()),anchors=15,
                           same_chart_revisits=overlaps,same_chart_revisit_max_units=overlap_max,
                           full_hand_p95_max=np.quantile(sources,[.95,1.]).tolist(),
                           fnv_hand_p95_max=np.quantile(donors,[.95,1.]).tolist())
    if not 35000<int(mask.sum())<40000:
        raise ValueError("Unexpected reduced worn hand tint coverage")
    if not np.isfinite(uv[mask]).all() or np.any((uv[mask] < -.01)|(uv[mask] > 1.01)):
        raise ValueError("Invalid projected FNV hand UVs")
    return np.clip(uv,0.,1.),mask,metrics


def build_owned_hand_tint(fo4,fnv,tool,addon,scratch):
    """Return F4PATUV1 payload and provenance in memory without installing it."""
    fo4,fnv,tool,addon=map(lambda p:Path(p).resolve(strict=True),(fo4,fnv,tool,addon))
    scratch=Path(scratch).absolute()
    if (not scratch.is_dir() or scratch.resolve()!=scratch
            or any(scratch.is_relative_to(p.parent) for p in (fo4,fnv))
            or any((p/".git").exists() for p in (scratch,*scratch.parents))
            or not (fo4/"Fallout4.esm").is_file() or not (fnv/"FalloutNV.esm").is_file()):
        raise ValueError("Use installed game data and isolated non-redirected scratch")
    deco=load_decoder(addon)
    nif=import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon/"NiflyDLL.dll"))
    source=dict(read_gnrl(fo4/"Fallout4 - Meshes.ba2",(_FULL,_REDUCED)))
    provenance={k:sha256(v).hexdigest() for k,v in source.items()}
    with TemporaryDirectory(prefix="f4pa-live-hand-",dir=scratch) as folder:
        folder=Path(folder)
        human,parents,armor=_armatures(fo4,deco,nif,folder)
        full_nif,reduced_nif=(folder/"full.nif",folder/"frame.nif")
        full_nif.write_bytes(source[_FULL]); reduced_nif.write_bytes(source[_REDUCED])
        full,=_read_shapes(nif,full_nif,("BaseMaleHands3rd:0",),needs_bind=True)
        reduced,=_read_shapes(nif,reduced_nif,("BaseMaleHands_reduced:0",),needs_bind=True)
        original={}
        for s,n in (("L","left"),("R","right")):
            k=f"meshes/characters/_male/{n}hand.nif"
            out=folder/f"{n}.nif"
            subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",k,out],
                           check=True,capture_output=True)
            provenance[k]=sha256(out.read_bytes()).hexdigest()
            original[s],=_read_shapes(nif,out,(f"{n.title()}Hand:0",))
    for rec,count in ((full,2424),(reduced,2237),(original["L"],780),(original["R"],780)):
        if (rec["v"].shape!=(count,3) or rec["uv"].shape!=(count,2)
                or rec["f"].ndim!=2 or rec["f"].shape[1]!=3 or rec["f"].min()<0
                or rec["f"].max()>=count):
            raise ValueError("Unsupported native hand topology")
    if len(reduced["f"])!=1326:
        raise ValueError("Unsupported reduced hand triangle count")
    closed=OwnedWornClock(fo4,addon).sample(253)
    posed,worn=_closed_vertices(full,reduced,human,parents,armor,closed)
    coords,mask,metrics=_project(full,reduced,posed,worn,original)
    return dict(payload=encode_uvmap(coords,mask),coordinates=coords,mask=mask,
                metrics=metrics,provenance=provenance)

