"""Launcher-side no-scene source preflight. Never installs or activates a mod."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
from stat import S_ISDIR, S_ISREG
import subprocess
import sys
import time

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
FROZEN = {
    "entry": "d91671733868769bc0af3ff4df5ba71bb31f2083f753fd252c261f88b90a4d2f",
    "worn": "376aefbb4a522a7f5aeec98c17b62ce57537dc1f2ba9b58f3e1dc447bbb3fcc8",
    "exit": "0598224eccc0873f9adb686811889670bc344b0f62d0674cf04570795fa55217",
}
SENTINEL = b"f4paport.source-preflight/1 NO_MOUNT NO_INSTALL\n"
# Separate local authoring witnesses, not extra installable actions. The shown
# worn scene starts on closed_to_walk_qa, outside the 14 standard action slots.
WORN_REVIEW = {
    "closed_to_walk_qa": "58462796b94987e03034211014deabe95a07cbe5c6aa53df6141808b70c110da",
    "fall_sustained_candidate_qa": "0f74c09a3c002d7e2e5c31ec23ebb2f35979bafdc726cb3f2ff482ed527ac631",
    "land_stationary_to_idle_qa": "f6c741d826c408cf4fce6423acd729e9e024bb80df288332fd347f157b8a1706",
    "walk_to_open_qa": "94f2c7d4e6027c2c50c11c7610ab510e322988df303967799a9afe54f6482540",
}


def local_absolute(path):
    p = path.absolute()
    prefix = chr(92) * 2 + "?" + chr(92)
    raw = str(p)
    if os.name == "nt" and raw.startswith(prefix):
        raw = raw[4:]
        if not re.match(r"^[A-Za-z]:[\\/]", raw):
            raise ValueError("Only an ordinary local drive path is supported")
        p = Path(raw)
    return p


def ordinary(path, directory):
    p = local_absolute(path)
    if p != p.resolve(strict=True):
        raise ValueError("A redirected path is not supported in source preflight")
    for q in (p, *p.parents):
        s = q.lstat()
        if getattr(s, "st_file_attributes", 0) & 0x400:
            raise ValueError("A reparse point is not supported in source preflight")
    data = p.lstat()
    if directory and not S_ISDIR(data.st_mode):
        raise ValueError("A directory was expected")
    if not directory and (not S_ISREG(data.st_mode) or data.st_nlink != 1):
        raise ValueError("A regular, non-linked input file was expected")
    return p


def hash_file(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def write_once(path, value):
    with path.open("xb") as stream:
        stream.write((json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + "\n").encode("utf-8"))


def check_tree(root):
    spec = ordinary(root / "source-roster.json", False)
    if spec.stat().st_size > 32000:
        raise ValueError("Invalid source preflight roster")
    manifest = json.loads(spec.read_text(encoding="ascii"))
    if (set(manifest) != {"schema", "files"} or manifest["schema"] != "f4paport.source-code-roster/1"
            or not isinstance(manifest["files"], dict)):
        raise ValueError("Wrong source preflight roster schema")
    declared = manifest["files"]
    if os.name == "nt" and any(len(str(root / name)) >= 260 for name in declared):
        raise ValueError("Checkout path is too long for Blender. Move the source or launcher tools to a shorter local folder.")
    found = {}
    for raw in root.rglob("*"):
        is_dir = raw.is_dir()
        p = ordinary(raw, is_dir)
        if is_dir:
            continue
        name = p.relative_to(root).as_posix()
        if name == "source-roster.json":
            continue
        if p.suffix != ".py" or name not in declared:
            raise ValueError("Unexpected non-source file in the bundled preflight tools")
        found[name] = hash_file(p)
    if not declared or found != declared:
        raise ValueError("Bundled preflight source is missing or has changed")
    return declared


def stop_requested(marker):
    if os.path.lexists(marker):
        raise ValueError("Source preflight cancelled; nothing was installed")


def run(argv, cancel, cwd, log=None):
    stop_requested(cancel)
    command = list(map(str, argv))
    # Embedded Blender does not always honor PYTHONDONTWRITEBYTECODE.
    # Set it before any project script import; never weaken source scanning.
    if "--background" in command and "--factory-startup" in command and "--python" in command:
        at = command.index("--python")
        command[at:at] = ["--python-expr", "import sys; sys.dont_write_bytecode = True"]
    if any(re.search(r"(?i)\.blend\d*(?:$|[\\/])|--commit|--approved-blend|--isolated-next", x) for x in command):
        raise ValueError("Cannot use a scene, old cache or install command in preflight")
    env = os.environ.copy()
    for key in ("PYTHONPATH", "PYTHONHOME", "PYTHONSTARTUP"):
        env.pop(key, None)
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    env["OPENBLAS_NUM_THREADS"] = "1"
    with subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                          stdout=log, stderr=subprocess.STDOUT if log else None) as child:
        end = time.monotonic() + 900
        while child.poll() is None:
            if os.path.lexists(cancel) or time.monotonic() > end:
                child.terminate()
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()
                stop_requested(cancel)
                raise TimeoutError("Source preflight producer did not finish")
            time.sleep(.10)
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, command)
    stop_requested(cancel)


def generate(args):
    checked = check_tree(HERE)
    # The embedded interpreter is invoked with -I; only this verified bundled
    # path can supply the validator and its authoritative asset readers.
    sys.path.insert(0, str(HERE / "verifier"))
    from prepare_source_animation_qa import CATALOG, RECEIPT, run_source_animation_check, scan

    fnv = ordinary(args.fnv, True)
    if not (fnv / "FalloutNV.esm").is_file():
        fnv = ordinary(fnv / "Data", True)
    fo4 = ordinary(args.fo4, True)
    for root, master in ((fnv, "FalloutNV.esm"), (fo4, "Fallout4.esm")):
        with ordinary(root / master, False).open("rb") as f:
            if f.read(4) != b"TES4":
                raise ValueError("Expected an installed base game and its original Data directory")
    tool, blender, addon = (ordinary(args.fnvtool, False), ordinary(args.blender, False),
                           ordinary(args.addon, True))
    out = ordinary(args.output, True)
    marker = local_absolute(args.cancel)
    if os.name == "nt" and len(str(out)) > 150:
        raise ValueError("Use a shorter private temporary output for Windows game conversion")
    if (not out.name.startswith("qa-source-") or any(out.iterdir())
            or marker.parent != out.parent or marker.name != "cancel"
            or any(out.is_relative_to(p) or p.is_relative_to(out) for p in (fnv.parent, fo4.parent, HERE, addon))
            or any((p / ".git").exists() or p.name.casefold() in {"mods", "profiles", "saves"} for p in (out, *out.parents))):
        raise ValueError("Use the new empty private source-preflight folder and its sibling cancellation marker")
    stop_requested(marker)

    # Nothing below can be considered for mounting, even if a later producer fails.
    write_once(out / "F4PAPORT-incomplete.json",
               {"schema": "f4paport.source-animation-cohort/1", "mount_allowed": False,
                "installable": False, "reason": "Not validated as a complete production runtime package."})
    dirs = {role: HERE / role for role in FROZEN}
    donor = HERE / "donor"
    helper = HERE / "shared"
    A, B, E, C, V = (out / p for p in ("entry-work", "worn-work", "exit-work", "exit-work/prepare-exit-stage",
                                         "qa-source-cohort-verify"))
    for p in (A, B, E, C, V):
        p.mkdir()
    base = [blender, "--background", "--factory-startup", "--disable-autoexec", "--python-exit-code", "7", "--python"]
    tasks = {
        "entry": [dirs["entry"] / "Export-Entry-Source-Cohort.py", "--", A, donor, helper, fnv, fo4, tool, addon],
        "worn": [dirs["worn"] / "run_source_worn_stage.py", "--", fo4, fnv, tool, addon, B],
        "exit": [dirs["exit"] / "Source-Exit-Stage.py", "--", donor, C, fo4, fnv, tool, addon, helper],
    }
    for k, child in tasks.items():
        print("SOURCE_PREFLIGHT_STARTED", k, flush=True)
        with (out / (k + ".log")).open("xb") as log:
            run([*base, *child], marker, out, log)
        print("SOURCE_PREFLIGHT_FINISHED", k, flush=True)

    generated = {"entry": A / "local-entry-source-action-cohort-v1", "worn": B / "worn", "exit": C}
    cat = {"schema": CATALOG, "stages": {}}
    compact = {}
    for role, path in generated.items():
        same = hash_file(ordinary(path / "stage.json", False))
        if same != FROZEN[role]:
            raise ValueError(f"Frozen source {role} motion descriptor changed")
        desc = json.loads((path / "stage.json").read_text(encoding="utf-8"))
        if desc.get("mountable", True) is not False:
            raise ValueError("A source preflight stage cannot be used for Play")
        mapping = {k: hash_file(v) for k, v in scan(dirs[role]).items()}
        cat["stages"][role] = {"root": str(path), "manifest_sha256": same,
                              "code": {"root": str(dirs[role]), "files": mapping}}
        compact[role] = {"descriptor_sha256": same, "qa_tree": path.relative_to(out).as_posix(),
                         "acceptance": desc["acceptance"]}


    review = B / "qa-actions"
    review_actual = {}
    for name in WORN_REVIEW:
        leaf = ordinary(review / (name + ".motion.json"), False)
        review_actual[name] = hash_file(leaf)
    if (review_actual != WORN_REVIEW
            or set(p.name for p in review.iterdir()) != {n + ".motion.json" for n in WORN_REVIEW}):
        raise ValueError("Frozen worn authoring-preview actions changed")
    catalog = out / "source-animation-validation.qa.json"
    write_once(catalog, cat)
    proof = run_source_animation_check(V, catalog, fnv, fo4, tool, marker,
                                        lambda cmd, cancel: run(cmd, cancel, out), stop_requested)
    if (proof.get("schema") != RECEIPT or proof.get("diagnostics_only") is not True
            or set(proof.get("stages", ())) != set(FROZEN) or proof.get("checked_installed_members") != 36
            or any(proof.get(key) is not False for key in ("installable", "mount_allowed", "compile_ready"))
            or check_tree(HERE) != checked):
        raise ValueError("Incomplete or changed source preflight")
    stop_requested(marker)
    print("SOURCE_PREFLIGHT_STARTED", "native64-core", flush=True)
    sys.path.insert(0, str(HERE))
    from source_runtime_core import emit
    pending = emit(out, marker, HERE.parent, fnv, fo4, tool, blender, addon,
                   ordinary, hash_file, write_once, stop_requested, run, sys.executable, publish=False)
    from source_runtime_fit import emit_skin
    emit_skin(out, pending, marker, HERE, review, fnv, fo4, tool, addon, blender,
              ordinary, hash_file, write_once, stop_requested, run)
    from source_runtime_transition import emit_transition
    emit_transition(out, pending, marker, HERE, fnv, fo4, tool, addon, blender, ordinary, hash_file,
                    write_once, stop_requested, run)
    from source_runtime_materials import emit_materials
    emit_materials(out, pending, marker, HERE, fnv, fo4, tool, addon, blender, sys.executable,
                   ordinary, hash_file, write_once, stop_requested, run)
    from source_runtime_final_native import emit_final_native
    emit_final_native(out, pending, marker, HERE, fnv, fo4, tool, addon, blender, ordinary, hash_file,
                      write_once, stop_requested, run)
    from source_runtime_raider import emit_raider
    emit_raider(out, pending, marker, HERE, fo4, addon, blender, ordinary, hash_file, write_once, stop_requested, run)
    stop_requested(marker)
    pending.rename(out.parent / "runtime-source-seed")
    stop_requested(marker)
    if check_tree(HERE) != checked:
        raise ValueError("Bundled source preflight code changed")
    stop_requested(marker)
    write_once(out / "CLEAN-SOURCE-RERUN-QA.json",
               {"schema": "f4paport.local-source-cohort-rerun/1", "authoring_app_scene_required": False,
                "mounted": False, "published": False, "cohort_stages": compact,
                "review_alignment": {"entry": "visible authored source branch A",
                                     "worn_review_actions_qa_only": review_actual,
                                     "exit": "source transition exit"},
                "material_note": "Blender UV/normals only; do not transplant editor transforms into runtime.",
                "immutable_reference_source_digests": checked, "not_approved_for_live_actions": True})
    stop_requested(marker)
    final = out / "F4PAPORT-source-preflight.complete"
    pending = out / "F4PAPORT-source-preflight.complete.tmp"
    with pending.open("xb") as f:
        f.write(SENTINEL)
    stop_requested(marker)
    pending.rename(final)
    try:
        stop_requested(marker)
    except ValueError:
        final.unlink()
        raise
    print("Source preflight verified; no runtime package was installed or mounted.", flush=True)


def main():
    a = argparse.ArgumentParser(description=__doc__)
    a.add_argument("--source-preflight", action="store_true", required=True)
    for key in ("fnv", "fo4", "fnvtool", "blender", "addon", "output", "cancel"):
        a.add_argument("--" + key, type=Path, required=True)
    args = a.parse_args()
    try:
        generate(args)
    except (OSError, ValueError, subprocess.SubprocessError) as e:
        print(f"F4PAPORT source preflight stopped: {e}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
