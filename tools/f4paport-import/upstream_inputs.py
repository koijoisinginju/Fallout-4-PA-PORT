"""Recover unchanged NVForever inputs that are not source, never any game data."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import stat
import tempfile
from urllib.request import urlopen
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
COMMIT = "a7f5fb5285e0f3163f8e45390462294e01ad24b8"
URL = "https://codeload.github.com/LootJunkieAzza/NVForever/zip/" + COMMIT
MANIFEST = Path(__file__).with_name("upstream-inputs.json")
PIN = "f36550d29fd1ffedf73dc7c3301508d29a189f47e4e3e5760c0f723e61bd92cf"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def check(root, name, row):
    p = PurePosixPath(name)
    if (p.is_absolute() or not p.parts or p.as_posix() != name or
            any(x in name for x in (":", "\\")) or ".." in p.parts):
        raise ValueError(f"invalid input name: {name}")
    path = root
    for part in p.parts:
        path /= part
        if path.is_symlink() or (path.exists() and
                getattr(path.lstat(), "st_file_attributes", 0) & 0x400):
            raise ValueError(f"refusing redirected path: {name}")
    if path.exists():
        if not path.is_file() or path.stat().st_size != row["size"] or sha(path.read_bytes()) != row["sha256"]:
            raise ValueError(f"existing file differs; nothing overwritten: {name}")
        return True
    return False


def stage(root, archive, manifest):
    selected = {}
    # Resolve only pinned paths. Never use ZipFile.extract or arbitrary archive names.
    with ZipFile(archive) as z:
        for info in z.infolist():
            prefix, sep, name = info.filename.partition("/")
            if not sep or name not in manifest:
                continue
            if not prefix or name in selected or stat.S_ISLNK(info.external_attr >> 16):
                raise ValueError(f"invalid or duplicate input: {name}")
            row = manifest[name]
            if info.file_size != row["size"]:
                raise ValueError(f"size mismatch: {name}")
            data = z.read(info)
            if sha(data) != row["sha256"]:
                raise ValueError(f"hash mismatch: {name}")
            selected[name] = data
    missing = manifest.keys() - selected.keys()
    if missing:
        raise ValueError(f"missing upstream entries: {sorted(missing)[:3]}")
    # Verify all existing inputs before writing any. Do not replace existing files.
    pending = [n for n in selected if not check(root, n, manifest[n])]
    for name in pending:
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        if not check(root, name, manifest[name]):
            with path.open("xb") as f:
                f.write(selected[name])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, help="Local ZIP of pinned NVForever commit")
    opts = parser.parse_args()
    data = MANIFEST.read_bytes().replace(b"\r\n", b"\n")
    if sha(data) != PIN:
        parser.error("upstream-inputs.json does not match this bootstrap")
    items = json.loads(data)["files"]
    if not all([check(ROOT, n, row) for n, row in items.items()]):
        if opts.archive:
            stage(ROOT, opts.archive, items)
        else:
            with tempfile.TemporaryFile() as tmp, urlopen(URL, timeout=120) as stream:
                while block := stream.read(1024 * 1024):
                    if tmp.tell() + len(block) > 256 * 1024**2:
                        raise ValueError("upstream archive too large")
                    tmp.write(block)
                tmp.seek(0)
                stage(ROOT, tmp, items)
    if not all(check(ROOT, n, row) for n, row in items.items()):
        raise ValueError("incomplete upstream bootstrap")
    print(f"Verified {len(items)} unchanged upstream inputs from {COMMIT}.")


if __name__ == "__main__":
    main()
