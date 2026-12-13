"""Conservative, source-owned body tint lookup for offline validation only."""
import struct
import numpy as np

_MAGIC=b"F4PATUV1"

def _visible_uv_mask(faces_uv,size):
    result=np.zeros((size,size),dtype=bool)
    for poly in faces_uv:
        q=np.asarray(poly,dtype=float)
        if q.ndim!=2 or q.shape[0] not in (3,4) or q.shape[1]!=2 or not np.isfinite(q).all():
            raise ValueError("Malformed fitted body UV")
        for i in range(1,len(q)-1):
            a,b,c=q[[0,i,i+1]]*size-.5
            x0,y0=np.maximum(np.floor(np.minimum(np.minimum(a,b),c)).astype(int),0)
            x1,y1=np.minimum(np.ceil(np.maximum(np.maximum(a,b),c)).astype(int),size-1)
            if x0>x1 or y0>y1:
                continue
            m=np.stack((b-a,c-a),axis=1)
            if abs(np.linalg.det(m))<1.e-7:
                continue
            y,x=np.mgrid[y0:y1+1,x0:x1+1]
            t=(np.stack((x,y),axis=-1)-a)@np.linalg.inv(m).T
            result[y,x]|=(t>=-1.e-4).all(-1)&(t.sum(-1)<=1.0001)
    return result

def _exclude_near(mask):
    """Never tint cloth or two neighboring texels, including a feathered edge."""
    grown=mask.copy()
    for _ in range(2):
        prior=grown.copy()
        for dy,dx in ((0,1),(0,-1),(1,0),(-1,0)):
            a=slice(max(0,dy),mask.shape[0]+min(0,dy))
            b=slice(max(0,dx),mask.shape[1]+min(0,dx))
            c=slice(max(0,-dy),mask.shape[0]-max(0,dy))
            d=slice(max(0,-dx),mask.shape[1]-max(0,dx))
            grown[a,b]|=prior[c,d]
    return grown

def conservative_body_lookup(lookup,faces_uv,underwear):
    """Only keep rendered, exact, unpainted stock-skin samples, never invent UV."""
    uv=lookup["uv"]
    hit=lookup["direct_skin"]
    if uv.shape[:2]!=hit.shape or uv.shape[-1]!=2 or underwear.shape!=hit.shape:
        raise ValueError("Body tint lookup and underwear coverage do not match")
    size=hit.shape[0]
    if hit.shape[1]!=size or size!=640:
        raise ValueError("Unexpected stock body tint size")
    # Worn draw converts cached Blender V to base-texture V before sampling.
    # Raster only that drawn atlas footprint, including its repeated V seam.
    base_uv=[np.asarray(uv,dtype=float)*[1.,-1.]+[0.,1.] for uv in faces_uv]
    visible=np.zeros(hit.shape,dtype=bool)
    for v_shift in (-1.,0.,1.):
        visible|=_visible_uv_mask([uv+[0.,v_shift] for uv in base_uv],size)
    blocked=_exclude_near(underwear)
    use=hit&visible&~blocked
    if not np.isfinite(uv[use]).all() or np.any((uv[use]<0.)|(uv[use]>1.)):
        raise ValueError("Invalid direct FNV body UVs")
    primary=lookup.get('primary_skin',hit)
    n=int(use.sum())
    if not 10000<n<int(visible.sum()):
        raise ValueError("Unsupported source body skin lookup coverage")
    return uv,use,dict(mapped_direct_skin_texels=n,visible_body_texels=int(visible.sum()),
                       direct_primary_skin_shape_texels=int((use&primary).sum()),
                       direct_other_original_skin_texels=int((use&~primary).sum()),
                       blocked_cloth_or_padding_texels=int((visible&blocked).sum()),
                       masked_cloth_pixels=int((use&underwear).sum()),
                       qualified_neck_material=False,
                       per_character_live_tint_verified=False)

def encode_uvmap(uv,mask):
    """Format back-to-front target rows and the source image V convention."""
    if (mask.ndim!=2 or uv.shape!=(*mask.shape,2) or mask.dtype!=np.bool_
            or not np.isfinite(uv[mask]).all() or np.any((uv[mask]<0)|(uv[mask]>1))):
        raise ValueError("Malformed body-tint UV map")
    height,width=mask.shape
    if not (0<width<=4096 and 0<height<=4096):
        raise ValueError("Body-tint UV map dimensions out of bounds")
    values=np.full((height,width,2),65535,dtype="<u2")
    values[mask]=np.rint((uv[mask]*[1.,-1.]+[0.,1.])*65534).astype("<u2")
    return struct.pack("<8sHH",_MAGIC,width,height)+np.ascontiguousarray(values[::-1]).tobytes()

def verify_roundtrip(payload,uv,mask):
    h,w=mask.shape
    if len(payload)!=12+h*w*4 or struct.unpack_from("<8sHH",payload)!=(_MAGIC,w,h):
        raise ValueError("Wrong F4PAPORT live-tint test format")
    data=np.frombuffer(payload,dtype="<u2",offset=12).reshape(h,w,2)[::-1]
    if not (np.all(data[~mask]==65535) and np.all(data[mask]<65535)):
        raise ValueError("Unexpected mapped or unmapped UV sentinel")
    decoded=data[mask].astype(float)/65534
    decoded[:,1]=1.-decoded[:,1]
    error=float(np.abs(decoded-uv[mask]).max()) if mask.any() else 0.
    if error>1./65534:
        raise ValueError("Unexpected F4PAPORT live-tint UV encoding error")
    return error
