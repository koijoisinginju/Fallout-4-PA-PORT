# SPDX-License-Identifier: GPL-3.0-or-later
"""Source-only F459 body handoff witness. No production manifest or activation."""
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import json,sys

sys.dont_write_bytecode=True
import numpy as np
V=1529
NAME="f459-mesh-19.p6"
RECEIPT="owned-f459-body-edge-qa.json"
SCHEMA="F4PAPORT.owned-f459-body-edge-qa/v1"
FIRST,LAST=459.,np.nextafter(np.float32(460.),np.float32(459.))
POS,NORM=.002,.005

def sha(raw):return sha256(raw).hexdigest()

def runtime_contract(source,runtime):
    roots={"exporter":source/"export_approved_handoff.py",
           "cache":runtime/"player_body/f4paport_v2_cache.rs",
           "render":runtime/"player_body/f4paport_v2_render_mesh.rs"}
    exact={
        "exporter":('before=np.nextafter(np.float32(end),np.float32(edge))',
            'frames=np.linspace(edge,end,129,dtype=', 'frames[-1]=before', 'tracks[key]=(a[::2].copy(),p,n)',
            'if p>0.002 or n>0.005'),
        "cache":('h.samples_per_frame!=64','h.handoffs.get("459")?.len()!=10',
            'bd.rows!=65','bd.bytes!=bd.vertices*65*24','get_boundary("459",d.role=="courier-worn")'),
        "render":('const BOUNDARY_ROWS: usize = 65;', 'let i=u*64.0;',
            'else { (253.0..460.0).contains(&frame) }', 'if (459.0..460.0).contains(&frame32)',
            'before_460.ok_or(Fault::Samples)?.sample(frame32-459.0,out)?',
            'normal*Vec3A::from(row[3..6])')
    }
    # Renderer normal expression varies between shorthand source spellings;
    # require the actual observed normalized expression instead of grep ambiguity.
    exact["render"]=(*exact["render"][:-1], 'normal*Vec3A::new(row[3],row[4],row[5])')
    for k,p in roots.items():
        text=p.read_text(encoding="utf8")
        if not all(w in text for w in exact[k]):raise ValueError(f"Actual exporter or ABI3 source contract drifted: {k}")
    return {k:sha(p.read_bytes()) for k,p in roots.items()}

def frame_grid():
    f=np.linspace(459.,460.,129,dtype="<f4");f[-1]=LAST
    return f

def checked(data,rows):
    if data.shape!=(rows,V,6) or not np.isfinite(data).all() or (abs(data[...,:3])>10000.).any():
        raise ValueError("Wrong native body handoff shape or positions")
    z=np.linalg.norm(data[...,3:],axis=-1)
    if (z<.974).any() or (z>1.025).any():raise ValueError("Malformed native-body surface normals")
    return data

def decode(raw):
    return checked(np.frombuffer(raw,dtype="<f4").reshape(65,V,6),65)

def probed(a,grid):
    checked(a,129)
    if not np.array_equal(grid,frame_grid()) or grid[-1]>=460:
        raise ValueError("Dense edge must exclude the first exit frame")
    mid=(a[::2][1:]+a[::2][:-1])*.5
    pos=np.linalg.norm(mid[...,:3]-a[1::2,:,:3],axis=2)
    n=mid[...,3:]/np.maximum(np.linalg.norm(mid[...,3:],axis=2,keepdims=True),1.e-8)
    nor=np.linalg.norm(n-a[1::2,:,3:],axis=2)
    p,err=float(pos.max()),float(nor.max())
    if p>POS or err>NORM:
        raise ValueError(f"Real 129-to-65 exporter midpoint gate failed: {p}, {err}")
    return {"position_max":p,"normal_max":err,"position_worst_mid_vertex":list(map(int,np.unravel_index(pos.argmax(),pos.shape))),
      "normal_worst_mid_vertex":list(map(int,np.unravel_index(nor.argmax(),nor.shape)))}

def sample_runtime(a,f):
    f=np.float32(f)
    if not 459.<=f<460.:raise ValueError("not owned by worn edge")
    step=(f-np.float32(459.))*np.float32(64.)
    lo=int(np.floor(step));k=min(lo+1,64)
    return a[lo]+(a[k]-a[lo])*np.float32(step-lo)

def render_check(a,t):
    positions=[];surface=[]
    for f,p in zip(t,a,strict=True):
        r=sample_runtime(a[::2],f)
        r[:,3:]/=np.linalg.norm(r[:,3:],axis=1,keepdims=True)
        positions.append(np.linalg.norm(r[:,:3]-p[:,:3],axis=1).max())
        surface.append(np.linalg.norm(r[:,3:]-p[:,3:],axis=1).max())
    result={"position_max":float(max(positions)),"normal_max":float(max(surface)),
        "near_exit_position_max":float(positions[-1]),"near_exit_normal_max":float(surface[-1]),
        "first_exit_hidden":True}
    if result["position_max"]>POS or result["normal_max"]>NORM:
        raise ValueError("Actual renderer-clock offline interpolation failed even after legal capture")
    try:sample_runtime(a[::2],460.)
    except ValueError:pass
    else:raise ValueError("Worn edge retained the exact exit frame")
    return result

def body_eval(source,fo4,fnv,tool,addon,scratch,*,clock=None):
    from owned_worn_body import build_owned_body
    from owned_worn_clock import OwnedWornClock
    from procedural_worn_elbow import compute_elbow
    from owned_dynamic_elbow_preview import ease
    from owned_cuff_pose_preview import cuff_polygon_normals
    from owned_three_slot_wire_qa import body_wires
    if clock is None:clock=OwnedWornClock(fo4,addon,first_step_swing=True)
    grid=frame_grid()
    with TemporaryDirectory(prefix=".owned-f459-body-",dir=scratch) as work:
        w=Path(work)
        B=build_owned_body(fo4,fnv,tool,addon,w)
        static,proof=compute_elbow(B,clock,fo4,addon,w)
    if proof["vertices"]!=364 or proof["max_bind_delta"]>1.2:
        raise ValueError("Independent existing elbow scope drift")
    W=np.asarray(B["weights"],dtype=float)
    inv=np.asarray([B["armor_rest"][n].inverted() for n in B["joints"]])
    rows=[]
    for item in grid:
        f=float(item);q=clock.sample(f)
        if ease((f-253.)/7.)*ease((459.-f)/7.)!=0.:
            raise ValueError("Existing dynamic elbow unexpectedly contributes to the F459 edge")
        # Exact source matrix and aggregation convention of the joined 56/58
        # wire. Retain the actual static elbow fade to f459.5; no hold/copy or
        # interpolation of stored native-body rows at any of the 129 samples.
        M=np.asarray([q[n.casefold()] for n in B["joints"]])@inv
        A=np.einsum("vj,jkl->vkl",W,M[:,:3,:3],optimize=True)
        T=W@M[:,:3,3]
        span=ease((f-252.5)/6.5)*ease((459.5-f)/6.5)
        u=B["vertices"]+static*span
        p=(np.einsum("vij,vj->vi",A,u)+T).astype("<f4")
        rows.append(np.column_stack((p,cuff_polygon_normals(p,B["faces"]))))
    try:clock.sample(460.)
    except ValueError:pass
    else:raise ValueError("The stock source clock incorrectly includes first exit")
    high=np.asarray(rows,dtype="<f4")
    return high,grid,B,body_wires(B)
