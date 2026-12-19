"""Mechanical source-only gate for a staged F4PAPORT publication."""
import argparse
from pathlib import Path, PurePosixPath
import re
import subprocess

ROOT = Path(__file__).resolve().parents[2]
REQUIRED = {
    "Cargo.toml", "Cargo.lock", "engine/Cargo.toml", "engine/Cargo.lock", "README.md",
    "LEGAL.md", "LICENSE", "crates/nvf-launcher/Cargo.toml", "crates/fnvtool/Cargo.toml",
    "engine/nvforever/Cargo.toml", "crates/fnv-install/src/fo4_port_source_producer.rs",
    "tools/f4paport-import/build_windows.py",
    "tools/f4paport-import/source_only/prepare_source_only.py",
    "tools/f4paport-import/source_only/source-roster.json",
    "tools/f4paport-import/worn_catalog.py",
    "tools/f4paport-import/worn_catalog_recipe.tsv",
}
FORBIDDEN = frozenset("""
 .esm .esp .esl .bsa .ba2 .nif .kf .hkx .sdp .spt .egm .egt .lip .tri .dds .xwm
 .mp3 .ogg .wav .bik .mp4 .mkv .webm .avi .mov .fos .npz .p6 .bp32 .ib32 .w32
 .uvmap .f4bind .f4ph .nvqa .exe .dll .pdb .pyd .so .dylib .msi .apk .aab .zip
 .7z .rar .log
""".split())
PRIVATE_DIRS = frozenset("""
 cargo-target nvforeverwork nvforever-reports nvforever-f4paport-local
 profiles f4paport-source-v1 f4paport-v2 qa-source-cohort runtime-source-seed
 pr-pictures captures __pycache__
""".split())
RECEIPTS = frozenset("""
 f4paport-source-manifest-v1.txt f4paport-prepare.json f4paport-incomplete.json
 f4paport-source-selection-v1.txt f4paport-source-last-request-v1.txt
 worn-catalog-v1.tsv worn-exterior-guide-v1.tsv worn-guides-v1.json native-worn-catalog.tsv
""".split())
EMBEDDED_NATIVE_TABLES = frozenset("""
 engine/nvf-play/src/combat/catalog.tsv
 engine/nvforever/src/player_body/f4paport_clip_keys.rs
""".split())
# Original application icons/art and unchanged vendored examples; no screenshots
# from this port, including images renamed to otherwise allowed extensions.
APP_IMAGES = frozenset("""
 crates/nvf-launcher/assets/icon-64.png crates/nvf-launcher/assets/logo-256.png
 crates/nvf-launcher/assets/nvf-launcher.ico engine/nvforever/assets/nvforever.ico
 engine/nvforever/assets/icon.png engine/nvf-play/assets/dialogue/classic.png
 engine/vendor/bevy_pbr/src/meshlet/meshlet_preview.png
 engine/vendor/gilrs/SDL_GameControllerDB/mapping_guide.png
 engine/vendor/winit/examples/data/cross.png engine/vendor/winit/examples/data/cross2.png
 engine/vendor/winit/examples/data/gradient.png engine/vendor/winit/examples/data/icon.png
""".split())
RASTER = {".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif", ".tiff", ".tif", ".ico"}


def classify(names):
    names = set(names)
    bad = sorted(f"missing: {p}" for p in REQUIRED - names)
    seen = set()
    for name in sorted(names):
        p = PurePosixPath(name)
        lower = name.lower()
        parts = lower.split("/")
        if lower in seen:
            bad.append(f"case collision: {name}")
        seen.add(lower)
        if (lower in EMBEDDED_NATIVE_TABLES
                or p.suffix.lower() in FORBIDDEN or re.search(r"\.blend[0-9]*$", lower)
                or any(q in PRIVATE_DIRS or q.startswith(("qa-source-f4paport-", "inhibited-runtime-",
                                                           "inhibited-install-check-")) for q in parts)
                or parts[-1] in RECEIPTS or parts[-1].endswith(".qa.json")
                or ("tools", "f4paport") in zip(parts, parts[1:])
                or ("mods", "f4paport") in zip(parts, parts[1:])
                or (p.suffix.lower() in RASTER and name not in APP_IMAGES)):
            bad.append(f"forbidden: {name}")
    return bad


# Also reject common game/compiled signatures disguised under a source extension.
def signature_denied(name, head):
    if head.startswith((b"\x89PNG", b"\xff\xd8\xff", b"GIF87a", b"GIF89a")):
        return name not in APP_IMAGES
    return head.startswith((b"WORN_V1\t", b"F4PAPORT-WORN-EXTERIOR/1", b"BLENDER", b"BTDX", b"BSA\0", b"TES4", b"DDS ",
                            b"Gamebryo File Format", b"NetImmerse File Format",
                            b"F4PBSR1\0", b"F4PHSR1\0", b"MZ", b"\x7fELF"))


def staged_signatures(oids):
    bad = []
    with subprocess.Popen(["git", "cat-file", "--batch"], cwd=ROOT,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as git:
        for name, oid in oids:
            git.stdin.write(oid + b"\n")
            git.stdin.flush()
            head = git.stdout.readline().split()
            if len(head) != 3 or head[1] != b"blob" or head[0] != oid:
                raise ValueError("cannot inspect staged object")
            size = int(head[2])
            lead = git.stdout.read(min(32, size))
            if signature_denied(name, lead):
                bad.append(f"forbidden content: {name}")
            remain = size - len(lead)
            while remain:
                block = git.stdout.read(min(1 << 16, remain))
                if not block:
                    raise ValueError("truncated staged object")
                remain -= len(block)
            if git.stdout.read(1) != b"\n":
                raise ValueError("bad staged object terminator")
        git.stdin.close()
        if git.wait():
            raise ValueError("git could not inspect the staged objects")
    return bad


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--tree", action="store_true",
                      help="check regular files in an unpacked checkout instead of a staged Git index")
    mode = args.parse_args()
    oids = []
    if mode.tree:
        names = []
        for p in ROOT.rglob("*"):
            rel = p.relative_to(ROOT)
            if ".git" in rel.parts:
                continue
            if p.is_symlink() or getattr(p.lstat(), "st_file_attributes", 0) & 0x400:
                args.error(f"redirected source entry: {rel.as_posix()}")
            if p.is_file():
                names.append(rel.as_posix())
    else:
        raw = subprocess.run(["git", "ls-files", "-z", "--stage"], cwd=ROOT,
                             capture_output=True, check=True).stdout
        names = []
        for item in raw.rstrip(b"\0").split(b"\0") if raw else ():
            meta, name = item.split(b"\t", 1)
            entry_mode, oid, stage = meta.split()
            if entry_mode not in (b"100644", b"100755") or stage != b"0":
                args.error("unmerged, linked, or submodule source entry")
            rel = name.decode("utf-8")
            names.append(rel)
            oids.append((rel, oid))
    bad = classify(names)
    if not bad:
        if mode.tree:
            for name in names:
                with (ROOT / name).open("rb") as f:
                    if signature_denied(name, f.read(32)):
                        bad.append(f"forbidden content: {name}")
        else:
            bad = staged_signatures(oids)
    if bad:
        args.error("\n".join(bad))
    print(f"Source inventory passed ({len(names)} files); still review authorship and changes.")


if __name__ == "__main__":
    main()
