"""Original, local FNV-to-FO4 collar surface socket geometry, private QA only.

Replays the historical graph operators, not their baked attributes or pose keys.
The torso ring, several geodesic maps and all evaluated surface positions come
from a locally generated installed-game mesh. This does not prove metal clearance.
"""
from heapq import heappop, heappush

import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree

from owned_neck_preview import _boundary_components
from owned_cuff_pose_preview import cuff_polygon_normals


def triangles(faces):
    return [tuple(int(i) for i in (f[0],f[j],f[j+1]))
            for f in faces for j in range(1,len(f)-1)]


def coordinate_field(values,n):
    q=np.asarray(values,dtype=np.float64)
    if q.shape!=(n,3) or not np.isfinite(q).all():
        raise ValueError("Malformed collar field")
    return q


class OwnedCollarSocket:
    def __init__(self, bind, reference_pose, faces):
        n=len(bind)
        bind=coordinate_field(bind,n)
        posed=coordinate_field(reference_pose,n)
        # The highest open component is the original 24-point neck hole.
        ring=max(_boundary_components(faces),key=lambda idx:posed[list(idx),2].mean())
        if len(ring)!=24:
            raise ValueError("Installed FO4 torso has no validated neck ring")
        self.ring=np.asarray(ring,dtype=np.intp)
        self.n=n
        # Use coincident UV vertices as the same node for measuring path
        # distance only. The final mesh remains split, with unchanged faces.
        _,first,inv=np.unique(np.round(bind,4),axis=0,return_inverse=True,return_index=True)
        if len(set(inv[self.ring]))!=len(self.ring):
            raise ValueError("Duplicate physical neck anchors")
        lengths=posed[first]
        graph=[{} for _ in lengths]
        for face in faces:
            for j,p in enumerate(face):
                a,b=inv[p],inv[face[(j+1)%len(face)]]
                if a==b:
                    continue
                size=float(np.linalg.norm(lengths[a]-lengths[b]))
                if size<=1e-8:
                    raise ValueError("Invalid native collar edge span")
                graph[a][b]=graph[b][a]=size

        rows=[]
        for i in inv[self.ring]:
            dist=np.full(len(lengths),np.inf)
            dist[i]=0.
            q=[(0.,i)]
            while q:
                d,k=heappop(q)
                if d!=dist[k] or d>10.5:
                    continue
                for other,cost in graph[k].items():
                    v=d+cost
                    if v<dist[other]:
                        dist[other]=v
                        heappush(q,(v,other))
            rows.append(dist[inv])
        d=np.stack(rows,axis=1)
        near=np.argsort(d,axis=1,kind="stable")[:,:3]
        d=np.take_along_axis(d,near,axis=1)
        self.near=near
        # Match the historical geodesic collar support and normalized falloff.
        frac=np.clip(d[:,0]/10.5,0.,1.)
        rim=1.-frac**2*(3.-2.*frac)
        gains=1./np.maximum(d,.0001)**2.5
        self.weights=rim[:,None]*(gains/np.maximum(gains.sum(1)[:,None],1.e-9))
        self.mask=rim
        support=self.mask>0.
        if int(support.sum())<24 or int(support.sum())>205:
            raise ValueError("Original collar support unexpectedly reaches unrelated skin")

    def apply(self, body, head, faces, posed_head_normals=None):
        """Using the posed FNV HeadMale, re-run the real local socket contour."""
        body=coordinate_field(body,self.n)
        n=len(head)
        head=coordinate_field(head,n)
        if posed_head_normals is None:
            posed_head_normals=cuff_polygon_normals(head,faces)
        normals=coordinate_field(posed_head_normals,n)
        tree=BVHTree.FromPolygons(head.tolist(),faces,all_triangles=True)
        offsets=[]
        for at in body[self.ring]:
            p,nrm,index,_=tree.find_nearest(Vector(at))
            if index is None:
                raise ValueError("Native head does not supply a collar target")
            ids=faces[index]
            v=head[list(ids)]
            a,b=v[1]-v[0],v[2]-v[0]
            gram=np.array([[a@a,a@b],[b@a,b@b]])
            rel=np.asarray(p)-v[0]
            v1,v2=np.linalg.solve(gram,np.array([a@rel,b@rel]))
            normal=np.asarray([1.-v1-v2,v1,v2])@normals[list(ids)]
            mag=float(np.linalg.norm(normal))
            if mag<1.e-5:
                raise ValueError("Native HeadMale has invalid surface normals")
            # Sole non-geometry calibration from the original active graph:
            # slight inset under the real head skin, not a fabricated bridge.
            goal=np.asarray(p)-.32*normal/mag
            offsets.append(goal-at)
        offset=np.asarray(offsets,dtype=float)[self.near]
        moved=body+np.sum(offset*self.weights[...,None],axis=1)
        if not np.isfinite(moved).all() or np.linalg.norm(moved-body,axis=1).max()>6.1:
            raise ValueError("Refuse an excessive stretch at the worn neck")
        return moved