"""Rebuild the v2 exit shoulder clearance from regenerated mesh samples.

The accepted solver uses actual exposed contacts, neighboring vertices and
half-frames, not a fixed shape or a replacement arm animation. Blender's BVH
is used for geometric intersections and directional visibility.
"""
import math
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree
from transition import quintic

FRAMES = tuple(f/2 for f in range(2*469, 2*490+1))
KEYS = tuple(range(469, 491))
VIEWS = np.array(((0,-1,.035), (0,1,.035), (-1,0,.035), (1,0,.035)), dtype=float)
VIEWS /= np.linalg.norm(VIEWS, axis=1)[:, None]
BARY = np.array(((1/3,1/3,1/3),(.76,.13,.11),(.12,.75,.13),(.14,.12,.74),
                 (.61,.35,.04),(.31,.64,.05),(.04,.34,.62),(.035,.65,.315),
                 (.65,.035,.315),(.35,.045,.605)))


def _bvh(points, tris):
    return BVHTree.FromPolygons(points.tolist(), tris.tolist(), all_triangles=True)


def _arm_support(p):
    x,y,z = p.T
    return quintic((-x-8)/4)*quintic((z-103)/7)*quintic((128-z)/6)*quintic((y+14)/4)


def _fade(f):
    return quintic((f-470)/3)*quintic((489-f)/4)


def _is_shoulder(p):
    x,y,z = p
    return x < -10 and 108 < z < 123.5 and y > -13.5


def _contact_constraints(meshes, body, metals):
    trees = {k:_bvh(*v) for k,v in meshes.items()}
    for i in body:
        skin, tris = meshes[i]
        bs = trees[i]
        for logical in metals:
            if logical not in trees:
                continue
            bm = trees[logical]
            pairs = np.array(bs.overlap(bm))
            if not len(pairs):
                continue
            for h in np.unique(pairs[:,0]):
                ii = tris[h]
                p = skin[ii]
                if not _is_shoulder(p.mean(0)):
                    continue
                ids = set(pairs[pairs[:,0] == h, 1].tolist())
                for b, q in zip(BARY, BARY@p):
                    for view in VIEWS:
                        ray = Vector(-view)
                        hit, normal, idx, depth = bm.ray_cast(Vector(q+view*3), ray, 7.8)
                        if idx is None or idx not in ids or not .025 < depth-3 < 4.6 or normal.dot(-ray) < .08:
                            continue
                        norm = np.array(normal)
                        if abs(norm).sum() < .15:
                            continue
                        far = Vector(q+view*340)
                        sx = bs.ray_cast(far, ray, 340.025)
                        if sx[2] is None or abs(sx[3]-340) > .05:
                            continue
                        if any(tree.ray_cast(far, ray, 339.93)[2] is not None for k,tree in trees.items() if k != i):
                            continue
                        dist = float(np.dot(q-np.array(hit), norm))
                        if dist >= .02:
                            yield i,ii,b,norm,dist


def _adjacency(tris, verts):
    # Preserve fixed vertex order and avoid summing geometric neighbors from
    # separate limbs. Split-skin boundaries are explicitly matched later.
    links = np.zeros((verts, verts), dtype=np.float32)
    for s in range(3):
        a,b = tris[:,s], tris[:,(s+1)%3]
        links[a,b] = 1
        links[b,a] = 1
    valence = links.sum(1)
    ns = np.zeros((verts, int(valence.max())), dtype=int)
    ptr = np.zeros(verts, dtype=int)
    for a,b in np.argwhere(links):
        ns[a,ptr[a]] = b
        ptr[a] += 1
    keep = np.arange(ns.shape[1])[None,:] < valence[:,None]
    return ns, keep, np.maximum(1,valence)[None,:,None]


def shoulder_delta(samples, body, metals):
    """Return dictionary from object ID to evaluated deltas [key,vertex,xyz].

    samples(frame) returns {ID: (world positions, triangle indices)} for all
    visible Courier and armor objects on the regenerated timeline. body holds
    the two original split torso/arm mesh IDs. metals is the original outer left
    arm and mechanical frame IDs in that order. The order of the two body IDs
    matches the corresponding original Arms:0 / Arms:1 split.
    """
    if len(body) != 2 or len(metals) != 2 or len(set((*body,*metals))) != 4:
        raise ValueError("Supply two distinct body and collider objects")
    poses = {f:samples(f) for f in FRAMES}
    left,right = body
    center = {i:poses[478][i] for i in body}
    for by_id in poses.values():
        for i,(v,t) in center.items():
            vv,tt = by_id[i]
            if vv.shape != v.shape or not np.array_equal(tt,t):
                raise ValueError("Transition changes topology or is missing a body mesh")
    contacts = {f:list(_contact_constraints(p, sorted(body), sorted(metals)))
                for f,p in poses.items()}
    if not any(contacts.values()):
        raise ValueError("No reported shoulder contact found on regenerated inputs")
    masks = {i:_arm_support(v) if any(row[0] == i for q in contacts.values() for row in q)
             else np.zeros(len(v)) for i,(v,t) in center.items()}
    neigh = {i:_adjacency(t,len(v)) for i,(v,t) in center.items()}
    distance = np.linalg.norm(center[left][0][:,None]-center[right][0][None],axis=2)
    seams = tuple(zip(*np.where(distance<.06)))
    y = {i:np.zeros((len(KEYS),len(v),3), dtype=np.float32) for i,(v,_) in center.items()}
    start = KEYS[0]
    for _ in range(14):
        accum = {i:np.zeros_like(z) for i,z in y.items()}
        div = {i:np.zeros(z.shape[:2],dtype=np.float32) for i,z in y.items()}
        for f,rows in contacts.items():
            k, k2 = math.floor(f)-start, math.ceil(f)-start
            fc = _fade(f)
            if fc < .01:
                continue
            for i,ii,b,normal,dist in rows:
                n = normal*np.array([1,1,.55])
                frac = dist+.08+float(np.dot(b@((y[i][k,ii]+y[i][k2,ii])*.5),n))
                if frac <= 0:
                    continue
                w = masks[i][ii]
                den = (w*b*b).sum()*np.dot(n,n)
                if den < .035:
                    continue
                step = min(1.5,1.15*frac/max(den,.095))
                for key in (k,k2):
                    np.add.at(accum[i][key],ii,-step*(w*b)[:,None]*n*fc)
                    np.add.at(div[i][key],ii,b)
        for i in center:
            x = y[i]+accum[i]/np.maximum(1,div[i][...,None])
            ns,keep,den = neigh[i]
            x = x*(1-.31)+(x[:,ns]*keep[None,:,:,None]).sum(2)*.31/den
            blended = x.copy()
            blended[1:-1] = (1-.58)*x[1:-1]+.58*.5*(x[:-2]+x[2:])
            blended *= masks[i][None,:,None]
            blended *= np.minimum(1,2.15/np.maximum(np.linalg.norm(blended,axis=-1),1e-5))[...,None]
            y[i] = blended.astype(np.float32)
        for a,b in seams:
            merged = (y[left][:,a]+y[right][:,b])*.5*min(masks[left][a],masks[right][b])
            y[left][:,a] = y[right][:,b] = merged
    for i in y:
        for k,f in enumerate(KEYS):
            y[i][k] *= _fade(f)
        y[i] *= 1.22
    early_contact_triangles = _guard_seed(poses, y, left, metals)
    roots = np.unique(center[left][1][list(early_contact_triangles)])
    if len(roots):
        vertices = center[left][0]
        d = np.linalg.norm(vertices[:, None] - vertices[roots][None], axis=2).min(1)
        weight = np.exp(-d*d/(2.2**2))
        for j,f in enumerate(KEYS):
            fade = quintic((f-470)/1.5)*quintic((475.7-f)/1.3)
            y[left][j] *= (1-.68*fade*weight[:,None])
    for i in y:
        for j,f in enumerate(KEYS):
            y[i][j] *= quintic((485-f)/1.3)
    return y


# Same directional approach as the published elbow/transition QA: track only
# genuinely exposed crossings and ignore skin visible through open metal.
_GUARD_BARY = np.array(((1/3,1/3,1/3),(.65,.2,.15),(.2,.65,.15),(.15,.2,.65),
                       (.8,.1,.1),(.1,.8,.1),(.1,.1,.8)))


def _visible_witness(meshes, skin_id, target):
    trees = {k:_bvh(*v) for k,v in meshes.items()}
    skin, tris = meshes[skin_id]
    bs, bm = trees[skin_id], trees[target]
    overlaps = np.asarray(bs.overlap(bm))
    if not len(overlaps):
        return {}
    result = {}
    for tri in np.unique(overlaps[:,0]):
        p = skin[tris[tri]]
        area = np.linalg.norm(np.cross(p[1]-p[0],p[2]-p[0]))*.5
        if area < 1e-7:
            continue
        hits = set(overlaps[overlaps[:,0] == tri, 1].tolist())
        for idir,view in enumerate(VIEWS):
            ray = Vector(-view)
            for q in _GUARD_BARY@p:
                _,normal,i,d = bm.ray_cast(Vector(q+view*3.), ray, 8)
                if i is None or i not in hits or not .04<d-3<4.7 or normal.dot(-ray)<.08:
                    continue
                far = Vector(q+view*370)
                _,_,j,s = bs.ray_cast(far,ray,370.04)
                if j is None or abs(370-s)>.055:
                    continue
                if any(tree.ray_cast(far,ray,369.95)[2] is not None for k,tree in trees.items() if k!=skin_id):
                    continue
                result[(int(tri),idir)] = result.get((int(tri),idir),0.) + area/len(_GUARD_BARY)
    return result


def _guard_seed(samples, delta, first_body, metals):
    # The early outer guard may not transfer a left shoulder crossing onto
    # the mechanical frame. Derive the witness in current topology, not via
    # asset-specific vertex or triangle tables.
    target = metals[1]
    regressions = {}
    for f in FRAMES:
        if not 470 < f < 475.7 or target not in samples[f]:
            continue
        before = samples[f]
        after = before.copy()
        k,k2 = math.floor(f)-KEYS[0], math.ceil(f)-KEYS[0]
        for i,d in delta.items():
            v,t = before[i]
            after[i] = (v+(d[k]+d[k2])*.5,t)
        prev = _visible_witness(before, first_body, target)
        post = _visible_witness(after, first_body, target)
        for item,value in post.items():
            diff = value - prev.get(item,0.)
            if diff>.03:
                regressions[item[0]] = regressions.get(item[0],0.) + diff
    if not regressions:
        return []
    return [max(regressions,key=regressions.get)]
