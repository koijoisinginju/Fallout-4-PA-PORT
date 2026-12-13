"""Local-only original donor input producer for a future worn pilot / phase adapter.

Reads a small allowlist from the player's two installations. Writes extracted
individual inputs only in an isolated chosen destination. Does not create a
package, supply manual motion, or claim to reproduce the accepted body or hands.
"""
from argparse import ArgumentParser
from hashlib import file_digest
from importlib import import_module
import json
from math import isfinite
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode = True

FO4_MESHES = {
    "fo4-body.nif": "meshes/actors/character/characterassets/malebody.nif",
    "fo4-hands.nif": "meshes/actors/character/characterassets/malehands.nif",
    "fo4-head.nif": "meshes/actors/character/characterassets/basemalehead.nif",
}
FO4_BODY_TEXTURE = "textures/actors/character/basehumanmale/basemalebody_d.dds"
FNV_MESHES = {
    "fnv-body.nif": "meshes/characters/_male/upperbody.nif",
    "fnv-left-hand.nif": "meshes/characters/_male/lefthand.nif",
    "fnv-right-hand.nif": "meshes/characters/_male/righthand.nif",
    "fnv-head.nif": "meshes/characters/head/headhuman.nif",
    "fnv-mouth.nif": "meshes/characters/head/mouthhuman.nif",
}
FNV_TEXTURES = {
    "fnv-body-diffuse.dds": "textures/characters/male/upperbodymale.dds",
    "fnv-hand-diffuse.dds": "textures/characters/male/handmale.dds",
    "fnv-head-diffuse.dds": "textures/characters/male/headhuman.dds",
    "fnv-mouth-diffuse.dds": "textures/characters/mouth/mouthhuman.dds",
}
PHASES = {
    "human_entry": (1, 252, 252),
    "human_exit": (460, 580, 106),
    "furniture_entry": (1, 252, 252),
    "furniture_exit": (460, 580, 121),
}
FPS = 30


def source_sample(phase, scene_frame):
    """Return fractional donor-sample index or None outside that scene phase.

    The documented exit hold affects the Human donor only, not furniture.
    This describes stock donor playback, not the hand-authored motion.
    """
    start, end, count = PHASES[phase]
    if not isfinite(scene_frame):
        raise ValueError("Scene frame must be finite")
    return min(scene_frame - start, count - 1) if start <= scene_frame <= end else None


def require_local_output(output, fo4, fnv):
    if (output.exists() or output.absolute() != output.resolve() or
            not output.parent.is_dir()):
        raise ValueError("Supply a new non-redirected output under an existing local folder")
    if any(output.is_relative_to(game.parent) for game in (fo4, fnv)):
        raise ValueError("Keep extracted inputs outside both game directories")
    if any((parent/".git").exists() for parent in output.parents):
        raise ValueError("Keep extracted inputs outside Git worktrees")


def snapshot(importer, fo4, fnv, fnvtool, addon, output):
    require_local_output(output, fo4, fnv)
    if any(not root.is_dir() for root in (fo4, fnv, addon, importer)) or not fnvtool.is_file():
        raise ValueError("Expected both Data folders and existing importer, fnvtool and PyNifly paths")
    sys.path.insert(0, str(importer))
    from armor_materials import read_dx10_top
    from prepare_inputs import FURN, HUMAN, read_gnrl
    from verify_donors import load_decoder

    decoder=load_decoder(addon)
    nif=import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon/"NiflyDLL.dll"))
    wanted = {
        "human_entry": f"{HUMAN}/animations/furniture/powerarmor/neutral/enterfromstand.hkx",
        "human_exit": f"{HUMAN}/animations/furniture/powerarmor/neutral/exittostand.hkx",
        "furniture_entry": f"{FURN}/animations/enterfromstand.hkx",
        "furniture_exit": f"{FURN}/animations/exittostand.hkx",
    }
    animations = dict(read_gnrl(fo4/"Fallout4 - Animations.ba2", wanted.values()))
    clocks = {}
    for phase, entry in wanted.items():
        clip = decoder._parse_animation_hkx(animations[entry])
        start, end, count = PHASES[phase]
        if clip is None or clip.num_frames != count or abs(clip.duration-(count-1)/FPS)>0.001:
            raise ValueError(f"Unexpected donor sample clock: {phase}")
        clocks[phase] = dict(source=entry, samples=count, seconds=clip.duration,
                             scene_start=start, scene_end=end, final_sample_hold_frames=end-start-(count-1))
    with TemporaryDirectory(prefix=".f4pa-v2-input-",dir=output.parent) as temp:
        inputs=Path(temp)/"inputs"
        inputs.mkdir()
        provenance={}
        def record(name, game, archive, entry):
            p=inputs/name
            if not p.is_file() or not p.stat().st_size:
                raise ValueError(f"{entry}: missing generated donor input")
            with p.open("rb") as f:
                sha=file_digest(f,"sha256").hexdigest()
            provenance[name]=dict(game=game, archive=archive, entry=entry, sha256=sha, bytes=p.stat().st_size)
        archive="Fallout4 - Meshes.ba2"
        data=dict(read_gnrl(fo4/archive,FO4_MESHES.values()))
        for name, entry in FO4_MESHES.items():
            (inputs/name).write_bytes(data[entry])
            record(name,"Fallout 4",archive,entry)
        archive="Fallout4 - Textures3.ba2"
        dds=dict(read_dx10_top(fo4/archive,[FO4_BODY_TEXTURE]))
        name="fo4-body-diffuse-top.dds"
        (inputs/name).write_bytes(dds[FO4_BODY_TEXTURE])
        record(name,"Fallout 4",archive,FO4_BODY_TEXTURE)
        for archive, table in (("Fallout - Meshes.bsa",FNV_MESHES),("Fallout - Textures.bsa",FNV_TEXTURES)):
            for name, entry in table.items():
                subprocess.run([fnvtool,"bsa","extract",fnv/archive,entry,inputs/name],check=True)
                record(name,"Fallout New Vegas",archive,entry)
        for name in (*FO4_MESHES,*FNV_MESHES):
            with nif.NifFile(str(inputs/name)) as m:
                provenance[name]["shapes"]=[dict(name=s.name,vertices=len(s.verts),triangles=len(s.tris),skin_joints=len(s.bone_names))
                                             for s in m.shapes]
        shape = next(s for s in provenance["fo4-body.nif"]["shapes"] if s["name"]=="BaseMaleBody:0")
        if shape["vertices"]!=1523:
            raise ValueError("The installed FO4 MaleBody stock topology is unsupported")
        (inputs/"donor-inputs.json").write_text(json.dumps(dict(asset_level="original inputs; not an approved package",
             clocks=clocks, files=provenance),sort_keys=True,indent=2)+"\n",encoding="utf8")
        if output.exists():
            raise ValueError("The destination appeared during extraction")
        inputs.rename(output)


def main():
    argv=sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else sys.argv[1:]
    parser=ArgumentParser(description=__doc__)
    for key in ("importer","fo4","fnv","fnvtool","addon","output"):
        parser.add_argument("--"+key,required=True,type=Path)
    args=parser.parse_args(argv)
    source_paths=[getattr(args,key).resolve(strict=True) for key in ("importer","fo4","fnv","fnvtool","addon")]
    snapshot(*source_paths,args.output.absolute())


if __name__=="__main__":
    main()
