"""Export regenerated transition rig and clips into an empty offline fixture.

The actor transform is in the approved comparison basis. Align it to the
runtime furniture marker before installation; this tool never writes .ready.
"""
import argparse
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode = True
sys.path.insert(0,str(Path(__file__).resolve().parent))
import json
from math import radians
from mathutils import Matrix, Quaternion, Vector
from armor_donors import append_exterior_geometry, exterior_surfaces, furniture_mounts
from export_frame_donor import export
from paired_v35 import glob, hierarchy
from stock_pose_audit import at, curves, decode
from transition_donors import generate
from transition_motion import recover
from transition_rig import transition_rig


def _local_rows(world, layout, axes):
    base = Matrix.Identity(4)
    for pose in world:
        canonical = {n: pose[n] @ axes[n] for n in layout}
        yield {n: tuple(map(tuple, (canonical.get(p, base).inverted() @ canonical[n]).decompose()[:2]))
               for n,(p,_) in layout.items()}


def _carried_rows(world, layout, axes, ground):
    """Bip01 XY drives player feet; only NonAccum carries roof/floor-relative Z."""
    root = "Bip01"
    for pose in world:
        canonical = {n: pose[n] @ axes[n] for n in layout}
        origin = canonical[root].translation.copy()
        carrier = Matrix.Translation(Vector((origin.x,origin.y,ground)))
        row = {root: ((origin.x,origin.y,0.), (1.,0.,0.,0.))}
        for n,(parent,_) in layout.items():
            if n == root:
                continue
            if parent is None:
                raise ValueError("Unexpected additional transition root")
            relative = (carrier if parent == root else canonical[parent]).inverted() @ canonical[n]
            t,q,_ = relative.decompose()
            row[n] = tuple(t),tuple(q)
        yield row


def _verify_roundtrip(tool, path, name, duration, rows, layout, *, carried=False):
    from mathutils import Quaternion
    decoded_time, channels = curves(decode(tool,path),name)
    if abs(decoded_time-duration)>1e-5 or channels.keys()!=layout.keys():
        raise ValueError(f"{name}: decoded mismatched clock or skeletal binding")
    furthest=(0.,0.,"")
    worst_length=(0.,0.,"")
    n=len(rows)-1
    for i in range(2*n+1):
        j=i//2
        u=0.5 if i%2 else 0.
        a,b=rows[j], rows[min(j+1,n)]
        sample=i*duration/(2*n)
        baseline={k:(Vector(p).lerp(Vector(b[k][0]),u),
                     Quaternion(q).slerp(Quaternion(b[k][1]),u)) for k,(p,q) in a.items()}
        loaded=at(channels,sample)
        actual,expected=glob(layout,loaded),glob(layout,baseline)
        furthest=max(furthest,max(((actual[k][0]-expected[k][0]).length,sample,k)
                                   for k in layout))
        worst_length=max(worst_length,max(
            (abs(loaded[k][0].length-rest[0].length),sample,k)
            for k,(parent,rest) in layout.items() if parent is not None
            and (not carried or k != 'Bip01 NonAccum')))
    if furthest[0]>.001 or worst_length[0]>.001:
        raise ValueError(f"{name}: key roundtrip {furthest} or segment-length {worst_length}")
    print("KF_ROUNDTRIP",name,2*n+1,len(layout),furthest,worst_length,flush=True)


def build(fo4, fnv, tool, addon, output, pair_frame=False, textures=None, frame_only=False, stock_kf_basis=False):
    if any(output.iterdir()) or any(output.is_relative_to(g.parent) for g in (fo4,fnv)):
        raise ValueError("Use an empty fixture outside the game directories")
    entry,exit,report=recover(fo4,fnv,tool,addon,output)
    with TemporaryDirectory(dir=output) as d:
        temp=Path(d)
        stock=temp/"stock.nif"
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                        "meshes/characters/_male/skeleton.nif",stock],check=True)
        skeleton=output/"f4paport-transition.nif"
        axes=transition_rig(fo4,addon,tool,stock,skeleton)
        layout=hierarchy(decode(tool,stock if stock_kf_basis else skeleton),"Bip01")
        if stock_kf_basis:
            # recover() already solves in the stock FNV world rest axes.
            axes={name: Matrix.Identity(4) for name in layout}
        print("KF_RIG_BASIS", "FNV stock" if stock_kf_basis else "adapted transition", flush=True)
        if pair_frame:
            inputs=temp/"inputs"
            inputs.mkdir()
            subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                            "meshes/furniture/stool01.nif",inputs/"template.nif"],check=True)
            surfaces=exterior_surfaces(fo4,addon,temp)
            mounts=furniture_mounts(fo4,addon,surfaces)
            start=entry[0]["Bip01"].translation
            ground=export(fo4,addon,temp,tool,include_inset=False,
                          extra_bones={a for a,_ in mounts.values()},unit_scale=1.0,
                          basis_yaw=radians(report["yaw_deg"]),entry_marker=(start.x,start.y,0.))
            basis=Matrix.Translation(Vector((0.,0.,-ground)))@Matrix.Rotation(
                radians(report["yaw_deg"]),4,"Z")
            (output/"frame-coordinate.json").write_text(json.dumps([list(r) for r in basis]),encoding="utf-8")
            if frame_only:
                (temp/"frame-donor.nif").rename(output/"frame-pair-coordinate.nif")
            else:
                append_exterior_geometry(temp/"frame-donor.nif",output/"frame-pair-coordinate.nif",
                                         surfaces,mounts,1.0,texture_dir=textures)
        # Reuse the existing KF writer, which is initialized with stock donors.
        writer=generate(fo4,fnv,tool,addon,temp)
        writer["order"][:]=list(layout)
        for name,poses,duration in (("NVFT45Enter01",entry,report["entry_duration"]),
                                    ("NVFT45Exit01",exit,report["exit_duration"])):
            rows=list(_carried_rows(poses,layout,axes,ground) if pair_frame else _local_rows(poses,layout,axes))
            writer["save"](name,rows,duration)
            path=temp/(name+".kf")
            _verify_roundtrip(tool,path,name,duration,rows,layout,carried=pair_frame)
            path.rename(output/path.name)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    for n in ("fo4","fnv","tool","addon","output"):
        parser.add_argument(n,type=Path)
    parser.add_argument('--pair-frame', action='store_true')
    parser.add_argument('--textures',type=Path)
    parser.add_argument('--frame-only',action='store_true')
    parser.add_argument('--stock-kf-basis',action='store_true')
    opts=parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    build(*(getattr(opts,n).resolve(strict=True) for n in ("fo4","fnv","tool","addon","output")),pair_frame=opts.pair_frame,textures=opts.textures,frame_only=opts.frame_only,stock_kf_basis=opts.stock_kf_basis)
