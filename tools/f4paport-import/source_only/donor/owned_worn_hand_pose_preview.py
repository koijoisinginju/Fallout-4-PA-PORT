"""Local source-only native reduced hands. Not an installable cache or package.

Copyright (C) 2026 F4PAPORT contributors
SPDX-License-Identifier: GPL-3.0-or-later
"""
from hashlib import sha256
from importlib import import_module
from pathlib import Path
from tempfile import TemporaryDirectory
import sys

sys.dont_write_bytecode = True
if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))

import numpy as np

from owned_components_qa import MARKER, PENDING, _location, _ordinary, _write_once, canonical
from owned_cuff_pose_preview import cuff_polygon_normals
from owned_worn_body import _read_shapes
from owned_worn_clock import OwnedWornClock
from prepare_inputs import read_gnrl
from verify_donors import load_decoder

HAND_MEMBER = "meshes/actors/powerarmor/characterassets/frame.nif"
HAND_SHAPE = "BaseMaleHands_reduced:0"
HAND_BONES = ("RArm_ForeArm1", "LArm_ForeArm1")
VERTICES, TRIANGLES, LOOPS = 2237, 1326, 3978
TICKS = range(503, 918)
ROW_BYTES = VERTICES * 24


def read_owned_hands(fo4, addon, scratch):
    """Decode only the original reduced shape; no outputs survive extraction."""
    fo4,addon = (Path(p).resolve(strict=True) for p in (fo4,addon))
    scratch = Path(scratch)
    _location(scratch, (fo4.parent,))
    _ordinary(scratch,directory=True)
    if not (fo4/"Fallout4.esm").is_file():
        raise ValueError("Select the original Fallout 4 Data directory")
    archive=fo4/"Fallout4 - Meshes.ba2"
    key,raw=next(read_gnrl(archive,(HAND_MEMBER,)))
    load_decoder(addon)
    decoder=import_module("_t45_local_decoder.pyn.pynifly")
    decoder.NifFile.Load(str(addon/"NiflyDLL.dll"))
    with TemporaryDirectory(prefix="owned-reduced-hands-",dir=scratch) as tmp:
        f=Path(tmp)/"frame.nif"
        f.write_bytes(raw)
        rec,=_read_shapes(decoder,f,(HAND_SHAPE,),needs_bind=True)
    return NativeHands(rec), dict(archive=archive.name, member=key, sha256=sha256(raw).hexdigest(),
                                  length=len(raw),shape=HAND_SHAPE)


class NativeHands:
    def __init__(self, src):
        self.xyz=np.asarray(src["v"],dtype="<f4")
        self.faces=np.asarray(src["f"],dtype=np.intp)
        self.uv=np.asarray(src["uv"],dtype="<f4")
        if (src["name"] != HAND_SHAPE or self.xyz.shape!=(VERTICES,3)
                or self.faces.shape!=(TRIANGLES,3) or self.uv.shape!=(VERTICES,2)
                or not np.isfinite(self.xyz).all() or not np.isfinite(self.uv).all()
                or self.faces.min()!=0 or self.faces.max()!=VERTICES-1
                or len(np.unique(self.faces))!=VERTICES
                or any(len(set(row))!=3 for row in self.faces)
                or set(src["w"])!=set(HAND_BONES) or set(src["ib"])!=set(HAND_BONES)):
            raise ValueError("Unexpected original reduced hands, topology or driver roster")
        self.triangles=tuple(tuple(map(int,row)) for row in self.faces)
        used=set()
        self.skin=[]
        for bone in HAND_BONES:
            rows=src["w"][bone]
            indices=[]
            for i,w in rows:
                if (not isinstance(i,int) or not 0<=i<VERTICES or i in used or float(w)!=1.):
                    raise ValueError("Native reduced hands require one original full-weight binding")
                used.add(i)
                indices.append(i)
            mat=src["ib"][bone]
            values=np.asarray(mat,dtype="<f4")
            if (not indices or values.shape!=(4,4) or not np.isfinite(values).all()
                    or np.linalg.det(values[:3,:3])<.9):
                raise ValueError("Invalid native reduced-hand inverse bind")
            self.skin.append((bone,np.asarray(indices,dtype=np.intp),mat))
        if len(used)!=VERTICES:
            raise ValueError("Original hand skin leaves a point unbound")

    def wire(self):
        """The original NIF triangle order, one UV corner row per loop."""
        loops=np.arange(LOOPS,dtype="<u4").reshape(TRIANGLES,3)
        tri=np.column_stack((self.faces,loops,np.zeros(TRIANGLES,dtype="<u4"))).astype("<u4")
        gallery=self.uv[self.faces].reshape(LOOPS,2).copy()
        gallery[:,1]=1.-gallery[:,1]
        return tri.tobytes(), gallery.tobytes()

    def sample(self, native):
        """Rigid native ForeArm1 skin per side, then posed point normals."""
        xyz=np.empty_like(self.xyz)
        for bone,ids,bind in self.skin:
            m=np.asarray(native[bone.casefold()]@bind,dtype="<f4")
            if not np.isfinite(m).all() or abs(np.linalg.det(m[:3,:3])-1.)>.1:
                raise ValueError("Invalid native reduced-hand driver transform")
            xyz[ids]=self.xyz[ids]@m[:3,:3].T+m[:3,3]
        normal=cuff_polygon_normals(xyz,self.triangles)
        return np.column_stack((xyz,normal)).astype("<f4")


def validate_hands_rows(raw,count):
    if type(count) is not int or count not in (len(TICKS),65) or len(raw)!=count*ROW_BYTES:
        raise ValueError("Wrong native hand pose wire clock or length")
    values = np.frombuffer(raw,dtype="<f4").reshape(count,VERTICES,6)
    n2=np.sum(values[...,3:]**2,axis=-1)
    if not (np.isfinite(values).all() and abs(values[...,:3]).max()<=10000.
            and np.all((n2>=.95)&(n2<=1.05))):
        raise ValueError("Invalid native hand wire positions or normals")
    return values


def generate_hands(clock,hands):
    """Generate 415 source-only native poses in the raw approved-space basis.

    Half-frame 252.5 starts hand-only ownership at the final closed furniture
    pose. It does not begin native-body ownership or add an extra blend.
    """
    rows=np.stack([hands.sample(clock.sample(max(253.,1+t/2))) for t in TICKS])
    if rows.shape!=(len(TICKS),VERTICES,6) or rows.dtype!=np.dtype("<f4"):
        raise ValueError("Malformed offline hand pose rows")
    raw = rows.tobytes()
    validate_hands_rows(raw,len(TICKS))
    return raw


def regenerate_hands(fo4,addon,scratch):
    """Return geometry, preview p6 bytes and source provenance; never install."""
    mesh,origin=read_owned_hands(fo4,addon,scratch)
    p6=generate_hands(OwnedWornClock(Path(fo4),Path(addon),first_step_swing=True),mesh)
    return mesh,p6,origin



def generate_handoffs(clock, hands):
    """Separate dense rows for the real open (252,253) and [459,460) windows."""
    held=hands.sample(clock.sample(253.))
    closed=np.repeat(held[None,...],65,axis=0)
    t=np.linspace(459.,460.,129,dtype="<f4")
    t[-1]=np.nextafter(np.float32(460.),np.float32(459.))
    edge=np.asarray([hands.sample(clock.sample(float(i))) for i in t],dtype="<f4")
    samples=edge[::2]
    mid=(samples[:-1]+samples[1:])*.5
    mn=mid[...,3:]
    return closed.tobytes(),samples.tobytes(),dict(
        f252_open_start=float(np.nextafter(np.float32(252.),np.float32(253.))),
        f252_last=float(np.nextafter(np.float32(253.),np.float32(252.))),
        f459_last=float(t[-1]),
        f459_midpoint_position_max=float(np.linalg.norm(mid[...,:3]-edge[1::2,...,:3],axis=-1).max()),
        f459_midpoint_normal_max=float(np.linalg.norm(
            mn/np.linalg.norm(mn,axis=-1,keepdims=True)-edge[1::2,...,3:],axis=-1).max()))


def build_preview_files(fo4,addon,scratch):
    """Source-only buffers; missing families or manifest cannot be inferred."""
    hands,origin=read_owned_hands(fo4,addon,scratch)
    clock=OwnedWornClock(Path(fo4),Path(addon),first_step_swing=True)
    tri,uv=hands.wire()
    main=generate_hands(clock,hands)
    early,exit,checks=generate_handoffs(clock,hands)
    if (checks["f459_midpoint_position_max"]>.002 or checks["f459_midpoint_normal_max"]>.005
            or len(early)!=65*VERTICES*24 or len(exit)!=len(early)):
        raise ValueError("Owned hand edge fails existing wire interpolation contract")
    validate_hands_rows(early,65)
    validate_hands_rows(exit,65)
    return {"mesh-18.tri":tri,"mesh-18.uv":uv,"mesh-18.p6":main,
            "f252-mesh-18.p6":early,"f459-mesh-18.p6":exit}, origin,checks


def main(argv):
    import argparse
    import json

    p=argparse.ArgumentParser(description="Private source-only hand preview; never install or mount")
    for name in ("fo4","addon","scratch"):
        p.add_argument("--"+name,type=Path,required=True)
    p.add_argument("--out",type=Path,help="optional fresh private output folder; omit to validate in memory")
    a=p.parse_args(argv)
    if a.out is not None:
        dest=a.out
        _location(dest,(a.fo4.resolve(strict=True).parent,))
        if dest.exists():
            raise ValueError("Use a fresh private hand preview path")
    files,origin,result=build_preview_files(a.fo4,a.addon,a.scratch)
    proof=dict(schema="F4PAPORT.owned-hands-preview/v1",installable=False,source=origin,
               material_images_emitted=False,position_parity="not-asserted",
               ticks=[TICKS.start,TICKS.stop-1],edge=result,
               files={name:dict(bytes=len(blob),sha256=sha256(blob).hexdigest())
                      for name,blob in files.items()})
    if a.out is not None:
        dest.mkdir()
        _write_once(dest/MARKER,canonical(PENDING))
        for name,blob in files.items():
            _write_once(dest/name,blob)
    print(json.dumps(proof,sort_keys=True),flush=True)


if __name__=="__main__":
    main(sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else sys.argv[1:])
