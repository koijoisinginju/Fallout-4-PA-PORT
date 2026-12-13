"""Camera-observable collar witnesses and a local joint fit over owned geometry.

No approved geometry, hidden parts, texture masks, scene records or pose arrays
are used to solve the independent candidate. The oracle is a separate caller.
"""
from collections import defaultdict
from itertools import product
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree

# Four cardinal and four diagonal cameras plus a mild crown inclination.
CAMERA_XY=((1.,0.),(0.,1.),(-1.,0.),(0.,-1.),(1.,1.),(-1.,1.),(-1.,-1.),(1.,-1.))
_CAM=np.asarray([(x,y,z) for z in (.05,.25) for x,y in CAMERA_XY])
_CAM=_CAM/np.linalg.norm(_CAM,axis=1)[:,None]
_GRID=np.asarray([(a/8,b/8,(8-a-b)/8) for a,b in product(range(1,7),repeat=2) if a+b<=7])
_EPS=.045


def tree(v,f):
    return BVHTree.FromPolygons(v.tolist(),f,all_triangles=True,epsilon=0.)


def seam_targets(base,ring,head,hf):
    headtree=tree(head,hf)
    hits=[]
    for p in base[ring]:
        q,n,k,d=headtree.find_nearest(Vector(p))
        if k is None:
            raise ValueError("HeadMale has no source neck witness")
        hits.append(tuple(q))
    return np.asarray(hits),headtree


def classify_skin_seam(body,faces,head,hf,base,ring,anchors=None):
    """Find empty or back-facing first hits in the same seam sightlines."""
    body_tree,head_tree=tree(body,faces),tree(head,hf)
    if anchors is None:
        anchors,_=seam_targets(base,ring,head,hf)
    seed=base[ring]
    origin=(seed+anchors).mean(0)*.5
    per_camera=defaultdict(set)
    for i,p in enumerate(seed):
        # Probe interior of fixed rays between original exposed edges.
        radial=(p+anchors[i])*.5-origin
        radial[2]=0.
        if np.linalg.norm(radial)<.01:
            continue
        angles=_CAM@radial/np.linalg.norm(radial)
        for j in np.flatnonzero(angles>=.62):
            view=_CAM[j]; ray=Vector(-view)
            for q in (.20,.40,.60,.80):
                target=Vector(p*(1-q)+anchors[i]*q)
                screen=target+Vector(view*54.)
                traces=[t.ray_cast(screen,ray,67.) for t in (body_tree,head_tree)]
                hit=min((r for r in traces if r[2] is not None),key=lambda r:r[3],default=None)
                if hit is None or hit[1].dot(ray)>.12:
                    per_camera[int(j)].add((i,q,"missing" if hit is None else "back-facing"))
    return per_camera


def _bounds(arr):
    return np.asarray((arr.min(0),arr.max(0)))

def _near_focus(arr,roi):
    b=_bounds(arr)
    return not np.any(b[0]>roi[1]+5.) and not np.any(b[1]<roi[0]-5.)


def _first(screen,ray,trees,far):
    return min(((h[3],name,h) for name,t in trees.items()
                    if (h:=t.ray_cast(screen,ray,far))[2] is not None),
               default=None,key=lambda x:x[0])


def visible_crossings(body,faces,neck_face_ids,head,hf,metal):
    """Count raw collision pairs and skin genuinely visible in front of solid metal.

    A positive witness requires a triangle with a geometric crossing, actual
    solid in the same screen projection (through an intersecting face), exterior
    skin and metal normals, and the skin as first hit over all scene occluders.
    """
    scoped=[faces[i] for i in neck_face_ids]
    local=tree(body,scoped)
    actor=tree(body,faces)
    h=tree(head,hf)
    roi=_bounds(body[np.unique(scoped)])
    armatures={name:(v,f,tree(v,f)) for name,(v,f) in metal.items()}
    surfaces={"skin":actor,"head":h,**{name:t for name,(_,_,t) in armatures.items()}}
    geom={}; output={}
    for name,(mvert,mface,mt) in armatures.items():
        if not _near_focus(mvert,roi):
            continue
        pairs=set((neck_face_ids[i],j) for i,j in local.overlap(mt))
        if not pairs:
            continue
        geom[name]=pairs
        crossed=defaultdict(set)
        for i,j in pairs:crossed[i].add(j)
        for i,ids in crossed.items():
            xyz=body[list(faces[i])]
            n=np.cross(xyz[1]-xyz[0],xyz[2]-xyz[0])
            area=.5*float(np.linalg.norm(n))
            if area<1e-6:
                continue
            unit=n/(area*2.)
            samples=_GRID@xyz
            for j,view in enumerate(_CAM):
                if unit@view<.12:
                    continue
                ray=Vector(-view)
                for k,p in enumerate(samples):
                    # The same physical surface must be right behind the outer skin.
                    local_origin=Vector(p+view*.10)
                    proj=mt.ray_cast(local_origin,ray,2.35)
                    if (proj[2] is None or proj[2] not in ids or proj[1].dot(-ray)<.10
                           or not .10+_EPS<proj[3]<2.25):
                        continue
                    screen=Vector(p+view*170.)
                    first=_first(screen,ray,surfaces,170.08)
                    if first is None or first[1]!="skin" or first[0]<169.955 or first[2][2]!=i:
                        continue
                    output[(name,i,j,k)]=(float(proj[3]-.1),_GRID[k],tuple(faces[i]),view,area)
    return geom,output


def witness_summary(geom,visible):
    count={name:len(pairs) for name,pairs in geom.items()}
    visible_counts=defaultdict(int)
    area=defaultdict(float)
    maxdepth=defaultdict(float)
    for (name,_i,j,_k),r in visible.items():
        key=f"{name}/view-{j}"
        visible_counts[key]+=1
        area[key]+=r[4]/len(_GRID)
        maxdepth[key]=max(maxdepth[key],r[0])
    return {"contact_pairs":count,"confirmed_sample_counts":dict(visible_counts),
            "area_samples_max_view":max(area.values(),default=0.),
            "max_visible_depth":max(maxdepth.values(),default=0.)}


def solve_visible_compromise(body,plain,faces,head,hf,metal,socket):
    """Joint, bounded geometric rule, not an axis or width sweep.

    Take the real HeadMale socket as soft target; enforce actual visible depth
    constraints on the solid substrate where possible without breaking the
    source pose, fixed face, or opening bounds. Preserve duplicate UV seams.
    """
    p=np.asarray(body.copy(),dtype=float)
    plain=np.asarray(plain,dtype=float)
    active=np.asarray(socket.mask)>0.
    _,orig,group=np.unique(np.round(plain,4),axis=0,return_index=True,return_inverse=True)
    # Protect exact pose anchors and never affect the larger body. Joint solving
    # can use at most 0.70 game units away from the historical socket.
    ids=[i for i,f in enumerate(faces) if active[list(f)].any()]
    graph=[set() for _ in orig]
    for f in faces:
        for a,b in zip(f,(*f[1:],f[0])):
            ia,ib=group[a],group[b]
            if ia!=ib:graph[ia].add(int(ib));graph[ib].add(int(ia))
    bound=np.asarray(socket.mask)[orig]*.70
    qtrace={}
    full_correction=np.zeros((len(orig),3),dtype=float)
    for step in range(3):
        contact,visible=visible_crossings(p,faces,ids,head,hf,metal)
        qtrace[step]=witness_summary(contact,visible)
        if not visible:
            break
        proposed=np.zeros_like(full_correction)
        # Limit repeated rays on the same physical body triangle and plate.
        # Keep the two worst independent camera directions before projection.
        by_id=defaultdict(list)
        for (name,i,j,k),r in sorted(visible.items(),key=lambda a:-a[1][0]):
            row=by_id[(name,i)]
            if len(row)<2 and all(abs(float(x[3]@r[3]))<.92 for x in row):
                row.append(r)
        for dist,w,vi,direction,_ in (r for rows in by_id.values() for r in rows):
            ix=group[list(vi)]
            h=w*np.asarray(socket.mask)[list(vi)]
            if h@h<.06:
                continue
            # Only displace enough along the proven obstructed sightline.
            desired=min(.32,(dist+.015)*.85)
            remain=max(0.,desired+(h@proposed[ix])@direction)
            for j,a in zip(ix,h):
                proposed[j]-=min(.22,remain*a/(h@h))*direction
        for j,q in enumerate(graph):
            if bound[j]>0.:
                friends=[i for i in q if bound[i]>0.]
                if friends:
                    proposed[j]=.80*proposed[j]+.20*np.mean(proposed[friends],axis=0)
        full_correction+=proposed
        l=np.linalg.norm(full_correction,axis=1)
        full_correction*=np.minimum(1.,bound/np.maximum(l,1e-7))[:,None]
        p=body+full_correction[group]
    if not np.array_equal(p[~active],body[~active]):
        raise ValueError("Joint collar rule moved skin outside the source support")
    contact,visible=visible_crossings(p,faces,ids,head,hf,metal)
    return p,qtrace,contact,visible