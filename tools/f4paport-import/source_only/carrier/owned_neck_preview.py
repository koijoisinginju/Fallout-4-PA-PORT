"""Optional owned-geometry placement for the native worn Courier face.

The preview fits horizontal neck position from the real open contours and
matches the transition eye-line in world Z. It deliberately retains native
FO4 rotation; it does not restore the unavailable authored rotation from a
frozen private scene or export a production binding.
"""
from collections import Counter, defaultdict
from dataclasses import dataclass
from math import hypot

from mathutils import Matrix, Vector
import numpy as np

from owned_worn_eye_line import apply_worn_eye_line, eye_line_shift
from owned_worn_head import authored_local_attachment, bind_worn_head


def _boundary_components(faces):
    counts=Counter()
    for poly in faces:
        a=tuple(map(int,poly))
        if len(a)<3 or len(set(a))!=len(a):
            raise ValueError("Malformed topology in neck fitting input")
        counts.update(tuple(sorted((i,j))) for i,j in zip(a,a[1:]+a[:1]))
    nodes=defaultdict(set)
    for (i,j),n in counts.items():
        if n==1:
            nodes[i].add(j)
            nodes[j].add(i)
    pending=set(nodes)
    curves=[]
    while pending:
        seed=min(pending)
        pending.remove(seed)
        queue=[seed]
        for i in queue:
            linked=nodes[i]&pending
            pending.difference_update(linked)
            queue.extend(sorted(linked))
        curves.append(tuple(sorted(queue)))
    return curves


def _owned_neck_trace(document, basis):
    blocks=document["blocks"]
    face,=(r["fields"] for r in blocks if r["fields"].get("name")=="HeadMale")
    g=blocks[face["data"]]["fields"]
    v=np.asarray(g["vertices"],dtype=float)
    t=np.asarray(g["triangles"],dtype=np.intp).reshape(-1,3)
    largest=max(_boundary_components(t),key=len)
    # Head scope is validated in owned_worn_head. The large exposed
    # border contains both the rear/head strip and the neck. The head-local
    # X axis is up; the section below the stock head pivot is the neck.
    M=np.asarray(Matrix(basis.bone).inverted()@Matrix(basis.shape))
    v=v @ M[:3,:3].T+M[:3,3]
    section=v[[i for i in largest if v[i,0]<0.]]
    if len(section)!=27 or len(largest)!=78 or not np.isfinite(section).all():
        raise ValueError("Unrecognized owned HeadMale neck boundary")
    return section


def _matrix(m):
    return tuple(tuple(map(float,row)) for row in m)


@dataclass(frozen=True)
class OwnedNeckPreview:
    local_attachment: tuple
    z_shift: float

    def evaluate(self, native_fo4_head):
        return apply_worn_eye_line(bind_worn_head(_matrix(native_fo4_head),self.local_attachment),
                                   self.z_shift)


def prepare_neck_preview(stock,head_document,eyes,posed_body,body_faces,
                         transition_head_252,native_fo4_head_253):
    """Fit solely from owned meshes and independently evaluated poses."""
    vertices=np.asarray(posed_body,dtype=float)
    if vertices.ndim!=2 or vertices.shape[1:]!=(3,) or not np.isfinite(vertices).all():
        raise ValueError("Malformed owned fitting vertices")
    groups=_boundary_components(body_faces)
    if not groups or min(min(x) for x in groups)<0 or max(max(x) for x in groups)>=len(vertices):
        raise ValueError("Invalid owned fitting topology")
    top=max(groups,key=lambda x:float(vertices[list(x),2].mean()))
    if len(top)!=24:
        raise ValueError("Unrecognized owned fitted torso neck boundary")
    target=vertices[list(top)].mean(0)
    section=_owned_neck_trace(head_document,stock)
    native=Matrix(native_fo4_head_253)
    if (native.to_quaternion()@Vector((1.,0.,0.))).z<.85:
        raise ValueError("Expected an upright original FO4 head fitting pose")
    head=Matrix.LocRotScale(native.translation,native.to_quaternion().normalized(),None)
    origin=np.asarray(head@Vector(section.mean(0)))
    dx,dy=map(float,target[:2]-origin[:2])
    if hypot(dx,dy)>4.:
        raise ValueError("Unreasonable horizontal alignment of the native neck")
    head.translation.x+=dx
    head.translation.y+=dy
    # Rotate and scale nothing in the native face assembly. Height is based on
    # the original FNV eye markers and applied in WORLD Z by this second stage.
    z_shift=eye_line_shift(_matrix(transition_head_252),_matrix(head),eyes)
    shape=head@Matrix(stock.shape_to_live_bone).inverted()
    attachment=authored_local_attachment(stock,_matrix(native),_matrix(shape))
    return OwnedNeckPreview(attachment,z_shift)
