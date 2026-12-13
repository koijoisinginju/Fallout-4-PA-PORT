"""Generate the native pre-correction wearer and base atlas from owned games.

This stage is independent of Blender scene files, the closed pose corrections,
the runtime material mapper and accepted package assets. It returns its data
to the caller and does not install or claim a playable package.
"""
from importlib import import_module
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from mathutils import Matrix
import numpy as np

from armor_materials import read_dx10_top
from armor_seated_geometry import _world
from prepare_inputs import HUMAN, PA, read_gnrl
from verify_donors import load_decoder
from worn_body_atlas import project_body_atlas
from worn_body_base import bind_body, trim_native_cuffs

_BODY="meshes/actors/character/characterassets/malebody.nif"
_FO4_TEXTURE="textures/actors/character/basehumanmale/basemalebody_d.dds"
_FNV_BODY="meshes/characters/_male/upperbody.nif"
_FNV_TEXTURE="textures/characters/male/upperbodymale.dds"


def _inverse(bind):
    m=Matrix.Identity(4)
    for i in range(3):
        for j in range(3):
            m[i][j]=float(bind.rotation[i][j])*float(bind.scale)
    m.translation=bind.translation
    return m


def _read_shapes(nif,path,expected,needs_bind=False):
    result=[]
    with nif.NifFile(str(path)) as model:
        picked={s.name:s for s in model.shapes if s.name in expected}
        if set(picked)!=set(expected):
            raise ValueError(f"Stock body shape roster changed for {path.name}")
        for name in expected:
            shape=picked[name]
            weights={j:tuple((int(i),float(w)) for i,w in rows)
                     for j,rows in shape.bone_weights.items() if rows}
            item=dict(name=name,v=np.asarray(shape.verts,dtype=np.float64),
                      f=np.asarray(shape.tris,dtype=np.intp),
                      uv=np.asarray(shape.uvs,dtype=np.float64),w=weights)
            if needs_bind:
                item["ib"]={j:_inverse(shape.get_shape_skin_to_bone(j)) for j in weights}
            for vs in (item["v"],item["uv"]):
                if not np.isfinite(vs).all(): raise ValueError(f"Non-finite stock {name}")
            result.append(item)
    return result


def _armatures(fo4, decoder, nif, scratch):
    # Human HKX contains animation drivers but omits genuine skin helpers
    # such as Belly_skin. Read the original Human skin skeleton NIF, not a
    # synthetic fallback bind or a sampled private skeleton.
    key=f"{HUMAN}/characterassets/skeleton.nif"
    path=scratch/"human-bind.nif"
    path.write_bytes(dict(read_gnrl(fo4/"Fallout4 - Meshes.ba2",[key]))[key])
    with nif.NifFile(str(path)) as skeleton:
        human={n:_inverse(node.global_transform) for n,node in skeleton.nodes.items()}
        parents={n:node.parent.name if node.parent else None for n,node in skeleton.nodes.items()}
    key=f"{PA}/characterassets/skeleton.hkx"
    raw=dict(read_gnrl(fo4/"Fallout4 - Animations.ba2",[key]))[key]
    armor=decoder._parse_skeleton_hkx(raw)
    world=_world(armor)
    return human,parents,{n:world[n.casefold()] for n in armor.bones}


def build_owned_body(fo4,fnv,tool,addon,scratch,*,with_skin_lookup=False):
    """Extract only named stock assets in isolated temporary scratch."""
    scratch=Path(scratch)
    if (not scratch.is_absolute() or not scratch.is_dir() or scratch.resolve()!=scratch
            or any(scratch.is_relative_to(game.parent) for game in (fo4,fnv))
            or any((p/".git").exists() for p in (scratch,*scratch.parents))):
        raise ValueError("Use isolated, non-redirected scratch outside the games and Git trees")
    decoder=load_decoder(addon)
    nif=import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon/"NiflyDLL.dll"))
    with TemporaryDirectory(prefix=".worn-body-source-",dir=scratch) as folder:
        folder=Path(folder)
        human,parents,armor=_armatures(fo4,decoder,nif,folder)
        body=folder/"male-fo4.nif"
        body.write_bytes(dict(read_gnrl(fo4/"Fallout4 - Meshes.ba2",[_BODY]))[_BODY])
        native,=_read_shapes(nif,body,("BaseMaleBody:0",),needs_bind=True)
        source=folder/"upperbody-fnv.nif"
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",_FNV_BODY,source],check=True)
        torso=_read_shapes(nif,source,("Arms:0","Arms:1"))
        dds=folder/"upperbody-fnv.dds"
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Textures.bsa",_FNV_TEXTURE,dds],check=True)
        fo4_dds=dict(read_dx10_top(fo4/"Fallout4 - Textures3.ba2",[_FO4_TEXTURE]))[_FO4_TEXTURE]
        names=list(native["w"])
        weights=np.zeros((len(native["v"]),len(names)),dtype=np.float64)
        for j,n in enumerate(names):
            for i,w in native["w"][n]:
                if not 0<=i<len(weights) or not np.isfinite(w) or w<0 or weights[i,j]!=0:
                    raise ValueError(f"Invalid stock body influence {n}")
                weights[i,j]=w
        v,joints,weights=bind_body(native["v"],weights,names,native["ib"],human,parents,armor)
        v,faces,uv,weights=trim_native_cuffs(v,native["f"],native["uv"],joints,weights,armor)
        if (np.any(weights<0) or not np.allclose(weights.sum(1),1.,atol=.0005)
                or not np.isfinite(v).all()):
            raise ValueError("Unnormalized or malformed fitted base")
        projected=project_body_atlas(native,torso,human,dds.read_bytes(),fo4_dds,
                                     with_skin_lookup=with_skin_lookup)
        atlas,underwear=projected[:2]
        if atlas.shape!=(640,640,4) or underwear.shape!=(640,640) or not np.isfinite(atlas).all():
            raise ValueError("Malformed projected base atlas")
        return dict(vertices=v,faces=faces,uv=uv,joints=joints,weights=weights,armor_rest=armor,
                    body_atlas=atlas,underwear_mask=underwear,
                    **({"original_skin_lookup":projected[2]} if with_skin_lookup else {}))

