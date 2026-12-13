"""Regenerate the worn skin and underwear atlas from owned game assets.

Copyright (C) 2026 F4PAPORT contributors
SPDX-License-Identifier: GPL-3.0-or-later

No textures, meshes, calibration screenshots, saves or absolute paths are included.
"""

import struct
import numpy as np
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree
from mathutils.geometry import barycentric_transform


def decode_bc1_rgba(raw):
    """Read the first 2D mip from the DXT1/BC1 textures used by the owned games."""
    if len(raw) < 128 or raw[:4] != b'DDS ' or struct.unpack_from('<I', raw, 4)[0] != 124:
        raise ValueError('invalid DDS header')
    h, w = struct.unpack_from('<II', raw, 12)
    if not (0 < h <= 4096 and 0 < w <= 4096):
        raise ValueError('unsupported texture dimensions')
    kind = raw[84:88]
    start = 128
    if kind == b'DX10' and len(raw) >= 148:
        fmt, dimension, flags, array_size = struct.unpack_from('<IIII', raw, 128)
        if fmt not in (71, 72) or dimension != 3 or flags & 4 or array_size != 1:
            raise ValueError('expected one 2D BC1 texture')
        start = 148
    elif kind != b'DXT1':
        raise ValueError('expected a BC1 top mip')
    nx, ny = (w + 3) // 4, (h + 3) // 4
    if len(raw) < start + nx * ny * 8:
        raise ValueError('truncated BC1 top mip')
    blocks = np.frombuffer(raw, dtype=[('a', '<u2'), ('b', '<u2'), ('bits', '<u4')],
                           count=nx * ny, offset=start)
    def rgb565(col):
        v = np.column_stack([(col >> 11) & 31, (col >> 5) & 63, col & 31]).astype(np.int32)
        return (v << np.array([3, 2, 3])) | (v >> np.array([2, 4, 2]))
    a, b = rgb565(blocks['a']), rgb565(blocks['b'])
    four = (blocks['a'] > blocks['b'])[:, None]
    c = np.where(four, (2 * a + b) // 3, (a + b) // 2)
    d = np.where(four, (a + 2 * b) // 3, 0)
    table = np.stack((a, b, c, d), axis=1).astype(np.uint8)
    ids = (blocks['bits'][:, None] >> np.arange(0, 32, 2, dtype=np.uint32)) & 3
    pixels = table[np.arange(len(blocks))[:, None], ids]
    pixels = pixels.reshape(ny, nx, 4, 4, 3).transpose(0, 2, 1, 3, 4)
    rgba = np.ones((h, w, 4), dtype=np.float32)
    rgba[:, :, :3] = pixels.reshape(ny * 4, nx * 4, 3)[:h, :w] / np.float32(255)
    return rgba


def sw(rec):
 return np.asarray(rec['v']),np.asarray(rec['f']),np.asarray(rec['uv'])

def merged(records):
 vs,fs,uv=[],[],[]
 for rec in records:
  v,f,u=sw(rec);fs.append(f+sum(len(k) for k in vs));vs.append(v);uv.append(u)
 return np.vstack(vs),np.vstack(fs),np.vstack(uv)

def center(v,s,n):
 a=np.asarray(s['w'].get(n,[]))
 if not len(a):return None
 return np.average(v[a[:,0].astype(int)],axis=0,weights=a[:,1])

def vrange(v,t,mi=.025,ma=.975):
 # Bounds for preview projection only, without moving the actual FO4 mesh.
 lo,hi=np.quantile(v,[mi,ma],axis=0); l,h=np.quantile(t,[mi,ma],axis=0)
 return (v-(lo+hi)/2)*(h-l)/np.maximum(1e-5,hi-lo)+(h+l)/2

def human_rest(m, HR, hk):
 a=np.asarray(m['v']);p=np.zeros_like(a);z=np.zeros(len(a))
 for n,ls in m['w'].items():
  if len(ls) == 0:continue
  i,w=np.asarray(ls).T;i=i.astype(int)
  T=np.asarray(HR[hk[n.lower()]]@Matrix(m['ib'][n]))
  p[i]+=(a[i]@T[:3,:3].T+T[:3,3])*w[:,None];z[i]+=w
 return p/z[:,None]

def atlas(target, sources, mapped, src_img, ID, size=512, *, skin_start=None):
 V,F,U=sources
 tree=BVHTree.FromPolygons(V.tolist(),F.tolist(),all_triangles=True)
 p=src_img.copy(); H,W=p.shape[:2]
 # Ignore the unused black gutters of the source skin UV atlas.
 ok=(p[:,:,:3].max(2)>.055); color=p[ok,:3].mean(0)
 for _ in range(24):
  old=ok.copy()
  for ax in (0,1):
   for sg in (-1,1):
    mask=np.roll(old,sg,axis=ax)&~ok; p[mask]=np.roll(p,sg,axis=ax)[mask];ok|=mask
 p[~ok,:3]=color; p[~ok,3]=1
 T=np.asarray(target['f']); uv=np.asarray(target['uv']); pix=np.zeros((size,size,4),np.float32); z=np.full((size,size),1e5,np.float32);filled=np.zeros((size,size),bool)
 raw_uv=np.zeros((size,size,2),dtype=np.float64) if skin_start is not None else None
 skin=np.zeros((size,size),dtype=bool) if skin_start is not None else None
 stock_sample=np.zeros((size,size),dtype=bool) if skin_start is not None else None
 for t in T:
  a,b,c=uv[t]*size-.5
  x0,y0=np.maximum(np.floor(np.minimum(np.minimum(a,b),c)).astype(int),0);x1,y1=np.minimum(np.ceil(np.maximum(np.maximum(a,b),c)).astype(int),size-1)
  if x1<x0 or y1<y0:continue
  Y,X=np.mgrid[y0:y1+1,x0:x1+1]; M=np.stack((b-a,c-a),axis=-1); det=np.linalg.det(M)
  if abs(det)<1e-7:continue
  K=(np.stack((X,Y),axis=-1)-a)@np.linalg.inv(M).T
  i,j=np.where((K[:,:,0]>=-1e-4)&(K[:,:,1]>=-1e-4)&(K.sum(axis=-1)<=1.0001))
  if not len(i):continue
  P=K[i,j]@(mapped[t[1:]]-mapped[t[:1]])+mapped[t[0]]
  yu=Y[i,j];xu=X[i,j]
  for k,point in enumerate(P):
   loc,n,face,dist=tree.find_nearest(Vector(point))
   xx,yy=xu[k],yu[k]
   if face is None or dist>=z[yy,xx]:continue
   tri=F[face]; u,v=barycentric_transform(loc,*[Vector(V[t]) for t in tri],*[Vector((*U[t],0)) for t in tri])[:2]
   iy=int(np.clip((1-v)*(H-1),0,H-1)); ix=int(np.clip(u*(W-1),0,W-1))
   pix[yy,xx]=p[iy,ix]; z[yy,xx]=dist;filled[yy,xx]=True
   if raw_uv is not None:
    raw_uv[yy,xx]=(u,v)
    skin[yy,xx]=face>=skin_start
    raw=src_img[iy,ix,:3]
    # Trace additional stock skin only when the sampled pixel came directly
    # from the original diffuse and was neither a gutter nor a low-chroma
    # dark fabric candidate. Target cloth is independently masked below.
    stock_sample[yy,xx]=(raw.max()>.055
                        and not (raw.mean()<.33 and raw.max()-raw.min()<.145)
                        and np.equal(raw,p[iy,ix,:3]).all())
 assert filled.sum()>2000,ID
 # Pad UV island edges, leaving valid interior texels untouched.
 for _ in range(10):
  old=filled.copy()
  for ax in (0,1):
   for sgn in (-1,1):
    mask=np.roll(old,sgn,axis=ax)&~filled; pix[mask]=np.roll(pix,sgn,axis=ax)[mask];filled|=mask
 pix[~filled,:3]=color;pix[:,:,3]=1
 return pix if raw_uv is None else (pix,raw_uv,skin,stock_sample)

def fix_material(p,a,fnv):
    p=p.copy(); h,w=p.shape[:2]
    Y,X=np.mgrid[0:h,0:w];x=(X+.5)/w;y=(Y+.5)/h; raw=p[:,:,:3].copy()
    # Restrict the two underwear islands to native FO4 UV boundaries, calibrated
    # against the original diffuse map. Restore black cloth only in these regions.
    ref=a[np.minimum((y*a.shape[0]).astype(int),a.shape[0]-1),np.minimum((x*a.shape[1]).astype(int),a.shape[1]-1),:3]
    sat=ref.max(2)-ref.min(2)
    region=((y>.14)&(y<.321)|(y>.841)&(y<.994))&(x>.345)&(x<.668)
    base=region&(sat<.172)&(ref.mean(2)>.26)
    # Pull the silhouette of the fabric from the largest connected light islands.
    seen=np.zeros_like(base);components=[]
    for i,j in zip(*np.nonzero(base)):
     if seen[i,j]:continue
     comp=[]; stack=[(i,j)];seen[i,j]=1
     while stack:
      A,B=stack.pop();comp.append((A,B))
      for R,C in ((A-1,B),(A+1,B),(A,B-1),(A,B+1)):
       if 0<=R<h and 0<=C<w and base[R,C] and not seen[R,C]:
        seen[R,C]=1;stack.append((R,C))
     if len(comp)>1300:components.append(comp)
    assert len(components)>=2, sorted(map(len,components))
    mask=np.zeros_like(base)
    for comp in components:
     for i,j in comp: mask[i,j]=1
    # Bridge internal folds where the fabric is darker than the mask threshold.
    for i in range(h):
     row=np.flatnonzero(mask[i])
     if len(row)>12:mask[i,row[0]:row[-1]+1]=True
    dark=(raw.mean(2)<.33)&((raw.max(2)-raw.min(2))<.145)
    wrong=dark&~mask
    good=~dark; work=raw.copy(); valid=good.copy()
    for _ in range(115):
     sm=np.zeros_like(work);ct=np.zeros((h,w),np.float32)
     for axis in (0,1):
      for side in (-1,1):
       b=np.roll(valid,side,axis=axis);ct+=b;sm+=np.roll(work,side,axis=axis)*b[:,:,None]
     upd=(ct>0)&~valid
     if not np.any(upd):break
     work[upd]=sm[upd]/ct[upd,None];valid|=upd
    work[~valid]=np.median(raw[good],axis=0)
    p[wrong,:3]=work[wrong]
    X1=np.clip((x-.35)/.32,0,1)
    # Sample the actual FNV black cloth, away from its source island's skin border.
    fux=.374+.246*X1
    fvy=np.where(y<.5,.087+.063*np.clip((y-.16)/.15,0,1),.785+.070*np.clip((y-.85)/.12,0,1))
    fx=np.clip((fux*fnv.shape[1]).astype(int),0,fnv.shape[1]-1);fy=np.clip((fvy*fnv.shape[0]).astype(int),0,fnv.shape[0]-1)
    cloth=fnv[fy,fx,:3]
    alpha=(mask.astype(float)*4+np.roll(mask,1,0)+np.roll(mask,-1,0)+np.roll(mask,1,1)+np.roll(mask,-1,1))/8
    p[:,:,:3]=(1-alpha[:,:,None])*p[:,:,:3]+alpha[:,:,None]*cloth
    return p,mask

def project_body_atlas(native_body, fnv_torso_parts, human_rest_matrices,
                       fnv_diffuse_dds, fo4_diffuse_dds, *, with_skin_lookup=False):
    """Return (top-down RGBA, original underwear mask), generated from owned files.

    Geometry records contain v, f, uv and w, and the native body also carries
    ib, its inverse bind matrices. w maps original bone names to (index, weight)
    pairs. The two FNV source meshes must be Arms:0 and Arms:1, in archive order.
    """
    if (len(native_body['v']) != 1523 or len(native_body['f']) != 2698
            or [len(p['v']) for p in fnv_torso_parts] != [602, 650]):
        raise ValueError('unexpected stock body or source mesh topology')
    reference = {name.lower(): name for name in human_rest_matrices}
    sources = merged(fnv_torso_parts)
    mapped = vrange(human_rest(native_body, human_rest_matrices, reference), sources[0])
    anchors = [('Pelvis_skin', 'Bip01 Pelvis'), ('SPINE1', 'Bip01 Spine'),
               ('SPINE2', 'Bip01 Spine1'), ('Chest', 'Bip01 Spine2'),
               ('Neck_skin', 'Bip01 Neck1')]
    for side in 'LR':
        for native, source in (('Arm_UpperArm_skin', 'UpperArm'),
                               ('Arm_ForeArm1_skin', 'Forearm'),
                               ('Leg_Thigh_skin', 'Thigh'),
                               ('Leg_Calf_skin', 'Calf'), ('Leg_Foot', 'Foot')):
            anchors.append((side + native, 'Bip01 ' + side + ' ' + source))
    centers, delta = [], []
    for name, donor in anchors:
        p = center(mapped, native_body, name)
        q = [center(np.array(part['v']), part, donor) for part in fnv_torso_parts]
        q = [point for point in q if point is not None]
        if p is not None and q:
            centers.append(p)
            delta.append(np.mean(q, 0) - p)
    if len(centers) != 15:
        raise ValueError('unexpected body projection anchor mapping')
    a = np.exp(-np.linalg.norm(mapped[:, None] - np.array(centers)[None], axis=2)**2 / 450)
    mapped += (a @ np.array(delta)) / (.45 + a.sum(axis=1, keepdims=True))
    fnv = decode_bc1_rgba(fnv_diffuse_dds)
    fo4 = decode_bc1_rgba(fo4_diffuse_dds)
    if (fnv.shape, fo4.shape) != ((1024, 1024, 4), (2048, 2048, 4)):
        raise ValueError('wrong stock FNV or FO4 diffuse maps')

    if not with_skin_lookup:
        uncorrected=atlas(native_body,sources,mapped,fnv[::-1],'FNV-body-to-FO4',640)
        return fix_material(uncorrected,fo4,fnv)
    neutral,uv,skin,stock=atlas(native_body,sources,mapped,fnv[::-1],'FNV-body-to-FO4',640,
                          skin_start=len(fnv_torso_parts[0]["f"]))
    texture,underwear=fix_material(neutral,fo4,fnv)
    # The historical atlas may paint seams or fill gaps. These pixels are
    # not a verified source sample and must never receive live source tint.
    exact=np.equal(neutral[:,:,:3],texture[:,:,:3]).all(axis=2)
    return texture,underwear,dict(uv=uv,direct_skin=(skin|stock)&exact,
                                  primary_skin=skin&exact)
