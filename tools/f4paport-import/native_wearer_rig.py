"""Generate a native-worn skeleton with New Vegas bone identities.

Outfit models, ARMO records and the equipped-item list are not importer inputs.
Vault 21 is only a reference for the isolated Blender comparison.
"""
import argparse
from ctypes import byref
from importlib import import_module
from math import atan2
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parent))

from mathutils import Matrix, Quaternion, Vector
from armor_seated_geometry import _world
from paired_v35 import glob, hierarchy
from prepare_inputs import PA, read_gnrl
from stock_pose_audit import decode, map_bones
from verify_donors import load_decoder

ROOT="Bip01"


def bind_layout(stock,native):
    """Assign equivalent native joints; unmapped NV-only sockets keep local placement."""
    aliases=map_bones(stock,native)
    for side in "LR":
        for nv,fo4 in ((f"Bip01 {side}UpArmTwistBone",f"{side}Arm_UpperTwist1"),
                       (f"Bip01 {side} ForeTwist",f"{side}Arm_ForeArm2")):
            if nv in stock and fo4 in native:
                aliases[nv]=fo4
    old=glob(stock,{})
    def yaw_delta(left,right):
        d=left-right
        return atan2(d.y,d.x)
    heading=yaw_delta(old["Bip01 L Thigh"][0],old["Bip01 R Thigh"][0])-yaw_delta(
        native["LLeg_Thigh"].translation,native["RLeg_Thigh"].translation)
    basis=Matrix.Rotation(heading,4,"Z")

    def world(motion):
        results={}
        for n,(parent,(t,q)) in stock.items():
            if n==ROOT:
                results[n]=Matrix.Identity(4)
            elif (d:=aliases.get(n)) is not None:
                results[n]=basis@motion[d]
            else:
                local=Matrix.LocRotScale(t,q,None)
                results[n]=results.get(parent,Matrix.Identity(4))@local
        return results
    return aliases, world


def build(fo4,fnv,tool,addon,output):
    if any(output.iterdir()) or any(output.is_relative_to(x.parent) for x in (fo4,fnv)):
        raise ValueError("Use empty output outside both games")
    hk=load_decoder(addon)
    key=f"{PA}/characterassets/skeleton.hkx"
    _,blob=next(read_gnrl(fo4/"Fallout4 - Animations.ba2",[key]))
    rig=hk._parse_skeleton_hkx(blob)
    original=_world(rig)
    donor={n:original[n.casefold()] for n in rig.bones}
    with TemporaryDirectory(dir=output) as temp:
        stock=Path(temp)/"skeleton.nif"
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                        "meshes/characters/_male/skeleton.nif",stock],check=True)
        layout=hierarchy(decode(tool,stock),"Bip01")
        aliases,world=bind_layout(layout,donor)
        desired=world(donor)
        pyn=import_module("_t45_local_decoder.pyn.pynifly")
        structs=import_module("_t45_local_decoder.pyn.structs")
        pyn.NifFile.Load(str(addon/"NiflyDLL.dll"))
        out=output/"f4paport-worn-native.nif"
        with pyn.NifFile(str(stock)) as nif:
            for n,mat in desired.items():
                parent=layout[n][0]
                local=desired[parent].inverted()@mat if parent else mat
                p,q,s=local.decompose()
                buf=structs.TransformBuf()
                buf.store(p,q.to_matrix(),s)
                node=nif.nodes[n]
                node.transform=buf
                pyn.nifly.setBlock(nif._handle,node.id,byref(node.properties))
            nif.filepath=str(out);nif.save()
        decoded=hierarchy(decode(tool,out),"Bip01")
        if layout.keys()!=decoded.keys() or any(layout[n][0]!=decoded[n][0] for n in layout):
            raise ValueError("Native worn rig changed an outfit-visible bone identity or hierarchy")
        got=glob(decoded,{})
        maximum=max(((t - desired[n].translation).length,n) for n,(t,_) in got.items())
        if maximum[0]>.001:
            raise ValueError(f"Native wearer rig roundtrip changed joint {maximum}")
        print("WORN_NATIVE_LAYOUT",len(decoded),len(aliases),maximum,flush=True)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    for name in ("fo4","fnv","tool","addon","output"):
        p.add_argument(name,type=Path)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    build(*(getattr(a,n).resolve(strict=True) for n in ("fo4","fnv","tool","addon","output")))
