"""Build and stage the Windows x64 F4PAPORT fork from a clean checkout."""
import argparse
import hashlib
from pathlib import Path, PurePosixPath
import platform
import shutil
import stat
import subprocess
import sys
import tempfile
from types import SimpleNamespace
from urllib.request import Request, urlopen
from zipfile import ZipFile

from stage_support import checked_tree, stage

ROOT = Path(__file__).resolve().parents[2]
TARGET = "x86_64-pc-windows-msvc"
PY_NIFLY = (
    "https://github.com/BadDogSkyrim/PyNifly/releases/download/V30.3.0/io_scene_nifly.zip",
    "e00da181ae1c15a785d6aa6f9a9a1bf4f4b7212eda3b8f1f9abe53a05122a359",
)
FFMPEG = (
    "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip",
    "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd",
)


def verified_archive(work, spec, archives=None):
    url, expected = spec
    name = url.rsplit("/", 1)[-1]
    path = (archives or work) / name
    if archives is None:
        print(f"Downloading {name}", flush=True)
        request = Request(url, headers={"User-Agent": "NVForever-F4PAPORT-build/1"})
        with urlopen(request, timeout=90) as response, path.open("xb") as output:
            if not response.url.startswith("https://"):
                raise ValueError(f"Insecure redirect while downloading {name}")
            shutil.copyfileobj(response, output)
    with path.open("rb") as data:
        actual = hashlib.file_digest(data, "sha256").hexdigest()
    if actual != expected:
        raise ValueError(f"{name}: SHA-256 mismatch ({actual}); expected {expected}")
    return path


def pynifly_member(path):
    if len(path.parts) < 2 or path.parts[0] != "io_scene_nifly":
        return None
    rel = Path(*path.parts[1:])
    if rel.parts[0].lower() in {"skeletons", "blender_assets", "tests"}:
        return None
    if rel.suffix == ".py" or rel.as_posix() in {"NiflyDLL.dll", "bgsm.csv", "LICENSE", "LICENSE.txt"}:
        return rel
    return None


def ffmpeg_member(path):
    if path.parts[0] != "ffmpeg-9.1-essentials_build":
        return None
    if path.parts[1:] == ("bin", "ffmpeg.exe"):
        return Path("ffmpeg.exe")
    if path.parts[1:] == ("LICENSE",):
        return Path("LICENSE")
    return None


def select_zip(archive, dest, select):
    """Extract a small allowlist, never the skeletons and other bundled game data."""
    with ZipFile(archive) as bundle:
        for entry in bundle.infolist():
            if entry.is_dir():
                continue
            name = PurePosixPath(entry.filename)
            if (name.is_absolute() or ".." in name.parts or "\\" in entry.filename
                    or ":" in entry.filename or stat.S_ISLNK(entry.external_attr >> 16)):
                raise ValueError(f"Unsafe archive path: {entry.filename}")
            target = select(name)
            if target is None:
                continue
            output = dest / target
            output.parent.mkdir(parents=True, exist_ok=True)
            with bundle.open(entry) as data, output.open("xb") as dst:
                shutil.copyfileobj(data, dst)


def get_tools(work, archives=None):
    addon, ffmpeg, notices = (work / name for name in ("addon", "ffmpeg", "notices"))
    select_zip(verified_archive(work, PY_NIFLY, archives), addon, pynifly_member)
    select_zip(verified_archive(work, FFMPEG, archives), ffmpeg, ffmpeg_member)
    for name in ("__init__.py", "NiflyDLL.dll", "pyn/pynifly.py", "hkx/anim_fo4.py"):
        if not (addon / name).is_file():
            raise ValueError(f"PyNifly archive missing {name}")
    program = ffmpeg / "ffmpeg.exe"
    if not (ffmpeg / "LICENSE").is_file():
        raise ValueError("FFmpeg archive is missing its LICENSE file")
    for flag, identifiers in [("-demuxers", ("xwma",)), ("-decoders", ("xma2", "wmav2"))]:
        listing = subprocess.check_output([program, "-hide_banner", flag], text=True, errors="replace")
        for identifier in identifiers:
            if not any(identifier in line.split()[:2] for line in listing.splitlines()):
                raise ValueError(f"FFmpeg build lacks {identifier} ({flag})")
    notices.mkdir()
    (notices / "THIRD-PARTY.md").write_text(
        "# Locally obtained F4PAPORT tools\n\n"
        f"- PyNifly 30.3.0 and NiflyDLL: {PY_NIFLY[0]}\n"
        "  Upstream sources: https://github.com/BadDogSkyrim/PyNifly/tree/V30.3.0\n"
        "  Only converter code and its DLL are staged. No add-on skeletons or Blender assets.\n"
        f"- Gyan FFmpeg 9.1 essentials: {FFMPEG[0]}\n"
        "  Release details and build source: https://github.com/GyanD/codexffmpeg/releases/tag/9.1\n"
        "  See ../ffmpeg/LICENSE.\n\n"
        "This is a local build. Redistribution requires a separate license/provenance audit.\n",
        encoding="utf-8",
    )
    return SimpleNamespace(pynifly=addon, ffmpeg=ffmpeg, notices=notices)


def build(root, cargo, profile, target_root, jobs=None, shared_target=False):
    # Build artifacts are never written beneath the publishable checkout.
    invocations = [
        (root, ["-p", "fnvtool", "--bin", "fnvtool", "-p", "nvf-launcher", "--bin", "nvforever-launcher"]),
        (root / "engine", ["-p", "nvforever", "--bin", "nvforever"]),
    ]
    outputs = []
    for workspace, packages in invocations:
        target_dir = target_root if shared_target else target_root / ("main" if workspace == root else "engine")
        command = [cargo, "build", "--locked", "--target", TARGET, "--target-dir", target_dir]
        if profile == "release":
            command.append("--release")
        if jobs is not None:
            command += ["--jobs", str(jobs)]
        subprocess.run([*command, *packages], cwd=workspace, check=True)
        outputs.append(target_dir / TARGET / profile)
    return outputs


def write_runtime_pair(output):
    """A local integrity receipt. Never publish this or its binaries."""
    pair = ["F4PAPORT-source-runtime/2 ABI3 Raider+FaceGen\n"]
    for name in ("nvforever-launcher.exe", "nvforever.exe"):
        with (output / name).open("rb") as f:
            digest = hashlib.file_digest(f, "sha256").hexdigest()
        pair.append(f"{name}\t{digest}\n")
    with (output / "F4PAPORT-runtime-pair-v2.txt").open("xb") as f:
        f.write("".join(pair).encode("ascii"))


def populate(output, root, cli, engine, support):
    for folder in ("schemas", "lang"):
        checked_tree((root / folder).resolve(strict=True))
        shutil.copytree(root / folder, output / folder)
    for source in (cli / "nvforever-launcher.exe", engine / "nvforever.exe"):
        shutil.copy2(source, output / source.name)
    (output / "F4PAPORT-Portable.txt").touch(exist_ok=False)
    for name in ("LICENSE", "LEGAL.md"):
        shutil.copy2(root / name, output / name)
    stage(SimpleNamespace(release=output, fnvtool=cli / "fnvtool.exe", schemas=root / "schemas",
                          **vars(support)))
    checked_tree(output)
    write_runtime_pair(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path,
                        help="New output directory in the separate local build folder")
    parser.add_argument("--target-root", type=Path, help="Separate Cargo target directory; defaults beside output")
    parser.add_argument("--profile", choices=("debug", "release"), default="debug")
    parser.add_argument("--shared-target", action="store_true", help="Share one compatible target cache across the two sequential locked workspaces.")
    parser.add_argument("--jobs", type=int)
    parser.add_argument("--archives", type=Path, help="Use local copies of the same hash-pinned ZIPs.")
    args = parser.parse_args()
    if sys.platform != "win32" or platform.machine().lower() not in {"amd64", "x86_64"}:
        parser.error("This F4PAPORT build command targets Windows x64.")
    if sys.version_info[:2] != (3, 12) or sys.maxsize <= 2**32:
        parser.error("Run with 64-bit Python 3.12: py -3.12 -B tools/f4paport-import/build_windows.py")
    cargo = shutil.which("cargo")
    if cargo is None:
        parser.error("Cargo not found: install Rust stable x64 MSVC and Visual Studio C++ Build Tools.")
    output = args.output.absolute()
    target_root = (args.target_root or output.parent / "cargo-target").absolute()
    if output.resolve() != output or output.exists() or output.is_relative_to(ROOT):
        parser.error(f"Output must be a new, non-redirected directory outside the checkout: {output}")
    if (target_root.resolve() != target_root or target_root.is_relative_to(ROOT)
            or ROOT.is_relative_to(target_root) or target_root.is_relative_to(output)):
        parser.error("Cargo outputs must be outside both the public checkout and launcher output.")
    if args.jobs is not None and args.jobs < 1:
        parser.error("--jobs must be positive")
    output.parent.mkdir(parents=True, exist_ok=True)
    try:
        with tempfile.TemporaryDirectory(prefix=".f4paport-build-", dir=output.parent) as temp:
            work = Path(temp)
            support = get_tools(work, args.archives)
            cli, engine = build(ROOT, cargo, args.profile, target_root, args.jobs, args.shared_target)
            result = work / "ready"
            result.mkdir()
            populate(result, ROOT, cli, engine, support)
            if output.exists():
                raise ValueError(f"Output appeared during the build: {output}")
            result.rename(output)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"F4PAPORT build failed: {error}")
    print(f"Build ready: {output / 'nvforever-launcher.exe'}")


if __name__ == "__main__":
    main()
