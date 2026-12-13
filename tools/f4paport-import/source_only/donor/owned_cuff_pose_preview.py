# SPDX-License-Identifier: GPL-3.0-or-later
"""Original FO4 cuff skin and pose clock for private QA .p6 only.

No receipt, source .blend, accepted poses, or cached vertex data is an input.
World refers to the native source wearer before the installed frame basis.
"""
from hashlib import sha256
from math import isfinite
import numpy as np
from mathutils import Matrix

CUFF_BONES=("LArm_ForeArm1","LArm_UpperArm","RArm_ForeArm1","RArm_UpperArm")
VERTICES=106
ROW_BYTES=VERTICES*24
TICKS=tuple(range(504,918))
BOUNDARY_FRAMES=tuple(np.linspace(459.0,460.0,129,dtype="<f4")[:-1])+(
    np.nextafter(np.float32(460.0),np.float32(459.0)),)


def validate_rows(raw, row_count):
    if type(row_count) is not int or row_count not in (len(TICKS),65):
        raise ValueError("Wrong cuff record clock")
    if len(raw)!=row_count*ROW_BYTES:
        raise ValueError("Wrong cuff pose record length")
    data=np.frombuffer(raw,dtype="<f4").reshape(row_count,VERTICES,6)
    _checked(data)
    return data


def _checked(data):
    nsq=np.sum(np.square(data[...,3:],dtype=np.float32),axis=-1,dtype=np.float32)
    if (not np.isfinite(data).all() or np.any(np.abs(data[...,:3])>10000.)
            or np.any(nsq<.95) or np.any(nsq>1.05)):
        raise ValueError("Cuff .p6 contains invalid positions or normals")


class NativeCuffSkin:
    def __init__(self,mesh):
        self.xyz=np.asarray(mesh["positions"],dtype="<f4")
        self.norm=np.asarray(mesh["normals"],dtype="<f4")
        if (self.xyz.shape!=(VERTICES,3) or self.norm.shape!=self.xyz.shape
                or not np.isfinite(self.xyz).all() or not np.isfinite(self.norm).all()):
            raise ValueError("Invalid original cuff vertices or normal table")
        rosters=set(mesh["skin_to_bone"])
        if rosters!=set(CUFF_BONES):
            raise ValueError("Unexpected original cuff driver set")
        self.bind={}
        for name in CUFF_BONES:
            t,r,s=mesh["skin_to_bone"][name]
            if not isfinite(s) or not 0.98<s<1.02:
                raise ValueError("Unexpected original cuff inverse-bind scale")
            m=np.eye(4,dtype="<f4")
            m[:3,:3]=np.asarray(r,dtype="<f4")*s
            m[:3,3]=np.asarray(t,dtype="<f4")
            if (not np.isfinite(m).all()
                    or abs(np.linalg.det(m[:3,:3])-1)>0.1):
                raise ValueError("Singular original cuff inverse bind")
            self.bind[name]=Matrix(m.tolist())
        if len(mesh["weights"])!=VERTICES:
            raise ValueError("Unexpected original cuff skin rows")
        self.weights=np.zeros((len(CUFF_BONES),VERTICES,1),dtype="<f4")
        for index,row in enumerate(mesh["weights"]):
            present=set()
            for joint,w in row:
                if joint not in self.bind or joint in present or not isfinite(w) or not 0.<=w<=1.:
                    raise ValueError("Invalid original cuff weight")
                self.weights[CUFF_BONES.index(joint),index,0]=w
                present.add(joint)
        if not np.allclose(self.weights.sum(axis=0),1.,atol=.002,rtol=0.):
            raise ValueError("Cuff weights do not conserve the original bind")
        self.polygons=tuple(mesh["polygons"])

    def sample(self,native_pose,normal_from_pose=None):
        """Apply LBS in fixed joint order; never infer a fit from a comparison."""
        world=np.zeros_like(self.xyz)
        normal=np.zeros_like(self.norm)
        for name,w in zip(CUFF_BONES,self.weights,strict=True):
            transform=np.asarray(native_pose[name.casefold()]@self.bind[name],dtype="<f4")
            if not np.isfinite(transform).all() or abs(np.linalg.det(transform[:3,:3])-1)>0.1:
                raise ValueError("Invalid native cuff carrier transform")
            world+=(self.xyz@transform[:3,:3].T+transform[:3,3])*w
            if normal_from_pose is None:
                try:
                    axis=np.linalg.inv(transform[:3,:3])
                except np.linalg.LinAlgError as exc:
                    raise ValueError("Singular native cuff normal transform") from exc
                normal+=(self.norm@axis)*w
        if normal_from_pose is not None:
            normal=np.asarray(normal_from_pose(world,self.polygons),dtype="<f4")
        if normal.shape!=(VERTICES,3):
            raise ValueError("Unexpected cuff normal provider shape")
        norm=np.linalg.norm(normal,axis=-1,keepdims=True)
        if not np.isfinite(norm).all() or np.any(norm<1e-7):
            raise ValueError("Cuff sample has a missing surface normal")
        data=np.column_stack((world,normal/norm)).astype("<f4",copy=False)
        _checked(data)
        return data


def cuff_polygon_normals(points, polygons):
    """Recalculate point normals in pose, keeping original quads and UV splits.

    Weight each normalized Newell polygon normal by the internal corner
    angle. Don't use unweighted face area, triangulate the quads, join
    coincident seam points, or transform the stored NIF vertex normals.
    """
    xyz=np.asarray(points,dtype=np.float64)
    if xyz.ndim!=2 or xyz.shape[1]!=3 or not np.isfinite(xyz).all():
        raise ValueError("Invalid posed cuff vertices")
    if any(len(f) not in (3,4) or len(set(f))!=len(f)
           or any(type(i) is not int or not 0<=i<len(xyz) for i in f) for f in polygons):
        raise ValueError("Invalid original cuff polygon")
    field=np.zeros_like(xyz)
    for width in (3,4):
        faces=np.asarray([f for f in polygons if len(f)==width],dtype=np.intp)
        if not len(faces):continue
        poly=xyz[faces]
        forward=np.roll(poly,-1,axis=1)
        backward=np.roll(poly,1,axis=1)
        area=np.sum(np.cross(poly,forward),axis=1)
        mag=np.linalg.norm(area,axis=-1)
        u=forward-poly
        v=backward-poly
        if np.any(mag<1e-10) or min(np.linalg.norm(u,axis=-1).min(),
                                    np.linalg.norm(v,axis=-1).min())<1e-10:
            raise ValueError("Degenerate original cuff polygon in pose")
        radians=np.arctan2(np.linalg.norm(np.cross(u,v),axis=-1),np.sum(u*v,axis=-1))
        add=(area/mag[:,None])[:,None,:]*radians[...,None]
        np.add.at(field,faces.reshape(-1),add.reshape(-1,3))
    lengths=np.linalg.norm(field,axis=-1,keepdims=True)
    if np.any(lengths<1e-7):
        raise ValueError("A cuff point has no original polygon normal")
    return (field/lengths).astype("<f4")


def generate(clock, mesh, *, normal_from_pose=cuff_polygon_normals):
    cuffs=NativeCuffSkin(mesh)
    def frame(at):
        return cuffs.sample(clock.sample(float(at)),normal_from_pose)
    poses=np.asarray([frame(1+t/2) for t in TICKS],dtype="<f4")
    high=np.asarray([frame(f) for f in BOUNDARY_FRAMES],dtype="<f4")
    rows=high[::2]
    mid=(rows[1:]+rows[:-1])*.5
    pd=np.linalg.norm(mid[...,:3]-high[1::2,...,:3],axis=-1)
    mn=mid[...,3:]
    denom=np.linalg.norm(mn,axis=-1,keepdims=True)
    if np.any(denom<1e-7):
        raise ValueError("Unexpected opposite normals across the cuff boundary")
    nd=np.linalg.norm(mn/denom-high[1::2,...,3:],axis=-1)
    proof={"count":len(poses),"boundary_count":len(rows),
           "first_tick":TICKS[0],"last_tick":TICKS[-1],
           "first_native_frame":253.,"last_native_frame":459.5,
           "boundary_first":float(BOUNDARY_FRAMES[0]),
           "boundary_last":float(BOUNDARY_FRAMES[-1]),
           "midpoint_position_max":float(pd.max()),
           "midpoint_normal_max":float(nd.max()),
           "basis":"native-carrier-world-before-runtime-frame-matrix",
           "positional_step_max":float(np.linalg.norm(np.diff(poses[...,:3],axis=0),axis=-1).max())}
    if proof["midpoint_position_max"]>.002 or proof["midpoint_normal_max"]>.005:
        raise ValueError(f"Owned cuff handoff cannot be represented at 64 samples: {proof}")
    wire,edge=poses.tobytes(),rows.tobytes()
    validate_rows(wire,len(TICKS))
    validate_rows(edge,65)
    return wire,edge,proof
