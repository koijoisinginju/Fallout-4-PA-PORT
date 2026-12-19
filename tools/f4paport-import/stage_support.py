"""Stage the F4PAPORT converter support for Windows. Python and Blender are installed separately."""
import argparse
from pathlib import Path
import shutil
import tempfile

HERE = Path(__file__).resolve().parent
IMPORTERS = (
    "armor_assets.py",
    "armor_convert.py",
    "armor_neutral_fx.py",
    "armor_park_bind.py",
    "armor_prepare.py",
    "armor_roster.py",
    "armor_slots.py",
    "armor_supplements.py",
    "armor_wire.py",
    "armor_donors.py",
    "armor_inner_skin.py",
    "armor_materials.py",
    "armor_outer_skin.py",
    "armor_seated_geometry.py",
    "export_frame_donor.py",
    "glove_webbing.py",
    "kf_linear_blocks.py",
    "native_wear_tracks.py",
    "native_wearer_rig.py",
    "native_wearer_tracks.py",
    "paired_v35.py",
    "paired_v42.py",
    "prepare_inputs.py",
    "prepare_runtime.py",
    "stage_next_worn.py",
    "stock_pose_audit.py",
    "transition_arms.py",
    "transition_donors.py",
    "transition_glove_fixture.py",
    "transition_kf_fixture.py",
    "transition_motion.py",
    "transition_rig.py",
    "verify_donors.py",
    "worn_catalog.py",
    "worn_catalog_recipe.tsv",
    "worn_exterior.py",
    "worn_exterior_native.py",
    "worn_exterior_recipes.py",
    "worn_air_pass.py",
    "worn_boot_fit.py",
    "worn_chain_v70.py",
    "worn_chain_v87.py",
    "worn_fit_v87.py",
    "worn_source.py",
)
ASSET_SUFFIXES = {
    ".esm", ".esp", ".esl", ".bsa", ".ba2", ".nif", ".kf", ".hkx",
    ".dds", ".xwm", ".fos", ".nvse", ".blend", ".mp4", ".wav",
}


def ignore_caches(_path, names):
    return [n for n in names if n == "__pycache__" or n.endswith(".pyc")]


def checked_tree(path):
    for item in path.rglob("*"):
        if item.is_symlink() or item.resolve() != item:
            raise ValueError(f"Unreviewable link: {item}")
        if item.is_file() and item.suffix.lower() in ASSET_SUFFIXES:
            raise ValueError(f"Do not include game assets in the tool bundle: {item}")


def stage(args):
    release = args.release.resolve(strict=True)
    if not (release/"nvforever-launcher.exe").is_file():
        raise ValueError("Select the prepared Windows launcher release directory")
    destination = release/"tools"/"F4PAPORT"
    if destination.exists():
        raise ValueError("Stage into a clean Windows release; tools/F4PAPORT already exists")
    tools = {
        "io_scene_nifly": args.pynifly,
        "ffmpeg": args.ffmpeg,
        "licenses": args.notices,
    }
    required = {
        "io_scene_nifly": "NiflyDLL.dll", "ffmpeg": "ffmpeg.exe",
        "licenses": "THIRD-PARTY.md",
    }
    for name, root in tools.items():
        if not (root/required[name]).is_file():
            raise ValueError(f"{name}: missing {required[name]}")
        checked_tree(root.resolve())
    if not args.fnvtool.is_file() or not (args.schemas/"fnv").is_dir():
        raise ValueError("Supply the built fnvtool executable and its schemas")
    checked_tree(args.schemas.resolve())
    destination.parent.mkdir(exist_ok=True)
    if destination.parent.resolve() != destination.parent:
        raise ValueError("The release tools folder must not redirect elsewhere")
    with tempfile.TemporaryDirectory(prefix=".f4paport-stage-", dir=destination.parent) as tmp:
        payload = Path(tmp)/"payload"
        (payload/"importer").mkdir(parents=True)
        for name in IMPORTERS:
            shutil.copy2(HERE/name, payload/"importer"/name)
        source_only = HERE / "source_only"
        if source_only.exists():
            import runpy
            checked_tree(source_only)
            endpoint = source_only / "prepare_source_only.py"
            runpy.run_path(str(endpoint))["check_tree"](source_only)
            shutil.copytree(source_only, payload / "importer" / "source_only")
        for name, source in tools.items():
            shutil.copytree(source, payload/name, ignore=ignore_caches)
        shutil.copy2(args.fnvtool, payload/"fnvtool.exe")
        shutil.copytree(args.schemas, payload/"schemas", ignore=ignore_caches)
        payload.rename(destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("release", "pynifly", "ffmpeg", "notices", "fnvtool", "schemas"):
        parser.add_argument("--"+option, type=Path, required=True)
    stage(parser.parse_args())
