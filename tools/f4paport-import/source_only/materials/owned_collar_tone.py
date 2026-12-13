"""Original, optional collar color from the player's stock FNV/FO4 assets.

Copyright (C) 2026 F4PAPORT contributors
SPDX-License-Identifier: GPL-3.0-or-later

The torso and donor head keep their original UVs. Only collar RGB is edited;
no persisted atlas, approved image/slot, normal map or lighting is an input.
"""
from collections import defaultdict
from hashlib import sha256
from heapq import heapify, heappop, heappush
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

import numpy as np

from owned_body_tint_preview import _exclude_near
from owned_neck_preview import _boundary_components
from owned_worn_head import read_owned_head_basis


_HEAD_DDS = "textures/characters/male/headhuman.dds"


def _surface(vertices,faces):
    v=np.asarray(vertices,dtype=float)
    f=tuple(tuple(map(int,p)) for p in faces)
    if (v.ndim!=2 or v.shape[1]!=3 or not np.isfinite(v).all() or not f
            or any(len(p) not in (3,4) or len(set(p))!=len(p)
                   or min(p)<0 or max(p)>=len(v) for p in f)):
        raise ValueError("Invalid native collar surface")
    return v,f


def _edge_depth(vertices,faces,ring):
    neighbors=defaultdict(set)
    for polygon in faces:
        for a,b in zip(polygon,(*polygon[1:],polygon[0])):
            neighbors[a].add(b)
            neighbors[b].add(a)
    if not ring or any(i not in neighbors for i in ring):
        raise ValueError("Missing owned neck-ring seeds")
    depth=np.full(len(vertices),1.e6)
    depth[list(ring)]=0.
    work=[(0.,i) for i in ring]
    heapify(work)
    while work:
        x,i=heappop(work)
        if x!=depth[i]:
            continue
        for j in neighbors[i]:
            y=x+float(np.linalg.norm(vertices[i]-vertices[j]))
            if y<depth[j]:
                depth[j]=y
                heappush(work,(y,j))
    return depth


def _depth_image(faces,uv,depth,shape):
    """Min and max geodesic distance across every native chart occurrence.

    A UV reused by a far-away body region must not acquire the collar shade.
    """
    h,w=shape
    near=np.full((h,w),np.inf)
    far=np.full((h,w),-np.inf)
    for polygon,coords in zip(faces,uv,strict=True):
        q=np.asarray(coords,dtype=float)
        if q.shape!=(len(polygon),2) or not np.isfinite(q).all() or np.any(np.abs(q)>2.):
            raise ValueError("Invalid native collar UV")
        q=q*[w,h]-.5
        ds=depth[list(polygon)]
        for k in range(1,len(polygon)-1):
            a,b,c=q[[0,k,k+1]]
            m=np.stack((b-a,c-a),axis=1)
            if abs(np.linalg.det(m))<1.e-8:
                continue
            inv=np.linalg.inv(m).T
            # The owned FO4 UV extends beyond V=1 on some ordinary islands.
            for dy in (-h,0,h):
                for dx in (-w,0,w):
                    shift=np.array([dx,dy])
                    pts=np.array([a,b,c])+shift
                    xy=np.maximum(0,np.floor(pts.min(0)).astype(int))
                    XY=np.minimum([w-1,h-1],np.ceil(pts.max(0)).astype(int))
                    if np.any(xy>XY):
                        continue
                    x,y=xy
                    X,Y=XY
                    ry,rx=np.mgrid[y:Y+1,x:X+1]
                    p0,p1=((np.stack((rx,ry),axis=-1)-pts[0])@inv).transpose(2,0,1)
                    hit=(p0>=-1.e-5)&(p1>=-1.e-5)&(p0+p1<=1.00001)
                    value=np.maximum(0.,ds[0]*(1-p0-p1)+ds[k]*p0+ds[k+1]*p1)
                    lo=near[y:Y+1,x:X+1]
                    hi=far[y:Y+1,x:X+1]
                    lo[hit]=np.minimum(lo[hit],value[hit])
                    hi[hit]=np.maximum(hi[hit],value[hit])
    return near,far


def _rgba(a):
    p=np.asarray(a)
    if (p.ndim!=3 or p.shape[-1]!=4 or p.dtype.kind!="f" or not np.isfinite(p).all()
            or np.any((p<0.)|(p>1.))):
        raise ValueError("Expected normalized finite RGBA")
    return p


def _mask(a,shape):
    q=np.asarray(a)
    if q.dtype!=np.bool_ or q.shape!=shape:
        raise ValueError("Expected exact UV mask")
    return q


def _lin(s):
    return np.where(s<=.04045,s/12.92,((s+.055)/1.055)**2.4)


def _srgb(a):
    return np.where(a<=.0031308,a*12.92,1.055*a**(1./2.4)-.055)


def _smooth(x):
    x=np.clip(x,0.,1.)
    return x*x*(3.-2.*x)


def _linear_match(body,head,body_sample,head_sample,weight):
    body,head=_rgba(body),_rgba(head)
    bl=_mask(body_sample,body.shape[:2]);hl=_mask(head_sample,head.shape[:2])
    weight=np.asarray(weight,dtype=float)
    if (not bl.any() or not hl.any() or weight.shape!=bl.shape or not np.isfinite(weight).all()
            or np.any((weight<0.)|(weight>1.)) or np.any(bl&(weight<=0.))):
        raise ValueError("Missing supported donor or collar calibration footprint")
    source=np.median(body[bl,:3],axis=0)
    target=np.median(head[hl,:3],axis=0)
    g=_lin(target)/np.maximum(_lin(source),1.e-8)
    if not np.all((g>.55)&(g<1.6)):
        raise ValueError(f"Native head/body color ratio outside safe collar range: body {source*255.}, head {target*255.}, gain {g}, samples {bl.sum()}/{hl.sum()}")
    active=weight>0.
    changed=_lin(body[active,:3])*np.exp(weight[active,None]*np.log(g))
    if np.any(changed>1.):
        raise ValueError("Collar shade would clip skin detail")
    result=body.copy()
    result[active,:3]=np.clip(_srgb(changed),0.,1.)
    return result,source,target,g


def apply_uniform_skin_rgb(rgba,skin_mask,srgb_code_offset):
    """Offline synthetic of a shared tint, in stored sRGB byte-code units.

    This is not the engine EGT/FaceGen sampler. A preview caller can use
    the same RGB value on the two visible skin draws after neutral matching.
    Alpha, non-skin and any caller-excluded cloth remain bit-exact.
    """
    a=_rgba(rgba)
    use=_mask(skin_mask,a.shape[:2])
    d=np.asarray(srgb_code_offset,dtype=float)
    if d.shape!=(3,) or not np.isfinite(d).all() or np.any(np.abs(d)>64.):
        raise ValueError("Invalid synthetic skin RGB offset")
    out=a.copy()
    out[use,:3]=np.clip(a[use,:3]+d/255.,0.,1.)
    return out


def _read_head(fnv,tool,scratch):
    import bpy

    basis,doc=read_owned_head_basis(fnv,tool,scratch,include_source_document=True)
    records=doc["blocks"]
    sh,=(r["fields"] for r in records if r["fields"].get("name")=="HeadMale")
    maps=[r["fields"]["textures"][0].replace("\\","/").casefold()
          for r in records if r["type"]=="BSShaderTextureSet" and r["fields"].get("textures")]
    if maps!=[_HEAD_DDS]:
        raise ValueError("Installed HeadMale does not use the original male diffuse")
    geo=records[sh["data"]]["fields"]
    M=np.linalg.inv(np.asarray(basis.bone))@np.asarray(basis.shape)
    v,f=_surface(np.asarray(geo["vertices"])@M[:3,:3].T+M[:3,3],
                 np.asarray(geo["triangles"]).reshape(-1,3))
    rim=max(_boundary_components(f),key=len)
    # Original head-bone +X is up. The large perimeter also includes the
    # back of the head; only points below the head pivot are neck donors.
    ring=tuple(i for i in rim if v[i,0]<0.)
    if len(v)!=1211 or len(rim)!=78 or len(ring)!=27:
        raise ValueError("Unsupported original FNV neck donor")
    uv=np.asarray(geo["uv_sets"][0])[np.asarray(f)]
    with TemporaryDirectory(prefix="f4pa-collar-head-",dir=scratch) as td:
        p=Path(td)/"head.dds"
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Textures.bsa",_HEAD_DDS,p],
                       check=True,capture_output=True,timeout=60)
        if not 128<p.stat().st_size<=16*1024*1024:
            raise ValueError("Unsupported stock head diffuse size")
        digest=sha256(p.read_bytes()).hexdigest()
        image=bpy.data.images.load(str(p),check_existing=False)
        try:
            w,h=image.size
            if not 64<=w<=2048 or not 64<=h<=2048:
                raise ValueError("Unsupported stock head texture dimensions")
            rgba=np.asarray(image.pixels[:],dtype=np.float32).reshape(h,w,4)[::-1].copy()
        finally:
            bpy.data.images.remove(image)
    info=_rgba(rgba)
    depth,_=_depth_image(f,uv,_edge_depth(v,f,ring),info.shape[:2])
    return info,depth,digest


def shade_owned_collar(body,fnv,tool,scratch):
    """Return an in-memory preview. The caller supplies a freshly owned fitted body."""
    fnv,tool=(Path(p).resolve(strict=True) for p in (fnv,tool))
    scratch=Path(scratch).absolute()
    if not scratch.is_dir() or scratch.resolve()!=scratch:
        raise ValueError("Use non-redirected local collar scratch")
    v,f=_surface(body["vertices"],body["faces"])
    base=_rgba(body["body_atlas"])
    cloth=_mask(body["underwear_mask"],base.shape[:2])
    ring=max(_boundary_components(f),key=lambda t:v[list(t),2].mean())
    if len(v)!=1529 or len(ring)!=24 or base.shape!=(640,640,4):
        raise ValueError("Unsupported source-owned FO4 collar anatomy")
    # World-distance sizing from the original collar, not old pixel/face IDs:
    # one and a half median local radii of feathered skin below the rim.
    rv=v[list(ring)]
    width=1.5*float(np.median(np.linalg.norm(rv-rv.mean(0),axis=1)))
    if not 4.<width<12.:
        raise ValueError("Unexpected owned neck-ring scale")
    inner=width*.25
    uv=[np.asarray(t)*[1.,-1.]+[0.,1.] for t in body["uv"]]
    near,far=_depth_image(f,uv,_edge_depth(v,f,ring),base.shape[:2])
    src,h_near,identity=_read_head(fnv,tool,scratch)
    active=(near<width)&(far<=width)&~_exclude_near(cloth)&(base[:,:,3]>=.999)
    weight=np.zeros_like(near)
    weight[active]=_smooth((width-near[active])/(width-inner))
    sample=active&(near>width*.03)&(far<=inner)
    # Sample only the immediate native FNV seam. The larger FO4 shoulder
    # fade is not an anatomical head region; head texels are not edited.
    hsample=(h_near>.25)&(h_near<=2.)&(src[:,:,3]>=.999)
    if np.count_nonzero(sample)<100 or np.count_nonzero(hsample)<100:
        raise ValueError("Incomplete owned skin rim coverage")
    atlas,old,donor,gain=_linear_match(base,src,sample,hsample,weight)
    median=np.median(atlas[sample,:3],axis=0)
    if np.max(np.abs(median-donor))*255.>1.:
        raise ValueError("Generated collar does not match its local donor")
    return dict(atlas=atlas, head=src, body_sample=sample, head_sample=hsample,
                weight=weight, metrics=dict(width_units=width, inner_units=inner,
                    source_ring_vertices=len(ring), collar_texels=int(active.sum()),
                    body_sample_texels=int(sample.sum()), head_sample_texels=int(hsample.sum()),
                    neutral_body_rgb=(old*255.).tolist(), head_donor_rgb=(donor*255.).tolist(),
                    matched_body_rgb=(median*255.).tolist(), linear_gain=gain.tolist(),
                    head_diffuse_sha256=identity))
