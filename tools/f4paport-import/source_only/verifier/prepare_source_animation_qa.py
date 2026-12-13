"""Fail-closed diagnostic seam for independently generated source animation stages.

Only validates local outputs and pinned code; does not execute catalog code,
confer artistic approval, install a mod, or attest to sandboxed generation.
"""
from collections import defaultdict
from hashlib import file_digest, sha256
import json
from math import isfinite
from pathlib import Path
import re
import subprocess
from stat import S_ISDIR, S_ISREG
from tempfile import TemporaryDirectory

from prepare_inputs import FURN, HUMAN, PA, read_gnrl, worn_entries

CATALOG = "f4paport.source-animation-catalog/1"
STAGE = "f4paport.source-action-stage/1"
RECEIPT = "f4paport.source-animation-preflight/1"
ROLES = ("entry", "worn", "exit")
WORN = worn_entries()
ARCHIVES = {"fo4": {"Fallout4 - Animations.ba2", "Fallout4 - Meshes.ba2",
                    "Fallout4 - Materials.ba2", "Fallout4 - Startup.ba2"},
            "fnv": {"Fallout - Meshes.bsa", "Fallout - Textures.bsa"}}
MARKER = "F4PAPORT-incomplete.json"
QA_RECEIPT = "source-animation-preflight.qa.json"
FORBIDDEN = {".git", "mods", "profiles", "saves", "save", "data", "__pycache__",
             "approved-cache", "mesh-cache", "cache", "old-cache", "diagnostics"}
FORBIDDEN_LEAF = {"f4paport-prepare.json", "f4paport-local-v2.json", "approved-f4paport-scene.json",
                  "approved-v2-cache.json", MARKER.casefold(), QA_RECEIPT.casefold()}
WORD = re.compile(r"[a-zA-Z0-9_-][a-zA-Z0-9_.-]*\Z")
DIGEST = re.compile(r"[0-9a-f]{64}\Z")
LIMIT_JSON = 1024 * 1024
LIMIT_BYTES = 256 * 1024 * 1024
MAX_FILES = 512


def strict_pairs(fields):
    values = dict(fields)
    if len(values) != len(fields):
        raise ValueError("Duplicate JSON field")
    return values


def impossible_constant(value):
    raise ValueError(f"Non-finite JSON constant: {value}")


def doc(path):
    with path.open("rb") as stream:
        raw = stream.read(LIMIT_JSON + 1)
    if not 0 < len(raw) <= LIMIT_JSON:
        raise ValueError(f"Missing or oversized description: {path.name}")
    result = json.loads(raw.decode("utf-8"), object_pairs_hook=strict_pairs,
                        parse_constant=impossible_constant)
    if type(result) is not dict:
        raise ValueError(f"Expected JSON object: {path.name}")
    return result


def fields(value, names, where):
    if type(value) is not dict or set(value) != set(names):
        raise ValueError(f"Unexpected fields or incomplete {where}")
    return value


def digest(value):
    if not isinstance(value, str) or not DIGEST.fullmatch(value):
        raise ValueError("Invalid SHA-256")
    return value


def filehash(path):
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def guarded_path(path, directory):
    # lstat on all existing ancestors is needed for Windows joins/junctions
    # which do not present as a normal file's symlink.
    if any((x.lstat().st_file_attributes & 0x0400 if hasattr(x.lstat(), "st_file_attributes")
            else x.is_symlink()) for x in (path, *path.parents)):
        raise ValueError(f"Redirected input: {path.name}")
    stat = path.lstat()
    if path.resolve(strict=True) != path or not (S_ISDIR(stat.st_mode) if directory else
            S_ISREG(stat.st_mode) and stat.st_nlink == 1):
        raise ValueError(f"Not an ordinary independent {'directory' if directory else 'file'}: {path.name}")
    return stat


def overlap(a, b):
    return a == b or a.is_relative_to(b) or b.is_relative_to(a)


def private_path(value, protected, directory, *, allow_git=False):
    if type(value) not in (str, type(Path())):
        raise ValueError("Expected an explicit absolute local path")
    path = Path(value)
    if (not path.is_absolute() or any(x.casefold() in FORBIDDEN or x == ".." for x in path.parts)
            or any(overlap(path, p) for p in protected)
            or (not allow_git and any((a / ".git").exists() for a in path.parents if a.is_dir()))):
        raise ValueError(f"Not a private QA path outside active profiles, installs or Git checkout: {path.name}")
    guarded_path(path, directory)
    return path


def relative(s, *, archived_member=False):
    if type(s) is not str or not 1 <= len(s) <= 200:
        raise ValueError("Invalid stage-relative filename")
    parts = s.split("/")
    if any(not WORD.fullmatch(x) or x.endswith(".") or (not archived_member and x.casefold() in (FORBIDDEN | FORBIDDEN_LEAF))
           or x.split(".")[0].casefold() in {"con","nul","aux","prn","com1","lpt1"} for x in parts):
        raise ValueError(f"Invalid stage-relative filename: {s}")
    return s.casefold()


def scan(root):
    found = {}
    todo = [(root, "")]
    count = 0
    while todo:
        current, prefix = todo.pop()
        for item in current.iterdir():
            count += 1
            if count > MAX_FILES:
                raise ValueError("Stage contains too many files or directories")
            name = prefix + item.name
            key = relative(name)
            info = item.lstat()
            if S_ISDIR(info.st_mode):
                guarded_path(item, True)
                todo.append((item, name + "/"))
            else:
                guarded_path(item, False)
                if key in found:
                    raise ValueError("Case-aliased stage outputs")
                found[key] = item
    return found


def expect_files(root, expected):
    actual = scan(root)
    if set(actual) != set(expected):
        diff = sorted((set(actual) - set(expected)) or (set(expected) - set(actual)))
        raise ValueError(f"Unlisted or missing file(s) in {root.name}: {', '.join(diff[:4])}")
    return actual


def expect_bytes(path, expected, length=None):
    size = path.stat().st_size
    if not 0 < size <= LIMIT_BYTES or (length is not None and size != length):
        raise ValueError(f"Bad artifact size: {path.name}")
    if filehash(path) != expected:
        raise ValueError(f"Fingerprint mismatch: {path.name}")


def module_code(ref, protected):
    fields(ref, ("root", "files"), "producer code locator")
    root = private_path(ref["root"], protected, True, allow_git=True)
    files = ref["files"]
    if not isinstance(files, dict) or not files or len(files) > 100:
        raise ValueError("Missing or oversized pinned producer source set")
    keys = {}
    for name, fingerprint in files.items():
        key = relative(name)
        if key in keys or Path(key).suffix not in (".py", ".json", ".md"):
            raise ValueError("Producer directory is original code/recipes only")
        keys[key] = digest(fingerprint)
    if not any(x.endswith(".py") for x in keys):
        raise ValueError("Missing pinned Python source module")
    for k, p in expect_files(root, keys).items():
        expect_bytes(p, keys[k])
    identity = sha256(json.dumps(keys, sort_keys=True, separators=(",", ":")).encode("ascii")).hexdigest()
    return root, identity


def sources(lst):
    if not isinstance(lst, list) or not 1 <= len(lst) <= 128:
        raise ValueError("Missing or oversized stage source list")
    seen = set()
    result = []
    for d in lst:
        fields(d, ("game", "archive", "member", "sha256"), "installed member provenance")
        game, archive, member = d["game"], d["archive"], d["member"]
        if not isinstance(game, str) or not isinstance(archive, str) or archive not in ARCHIVES.get(game, ()):
            raise ValueError("Unrecognized installed archive")
        if relative(member, archived_member=True) != member or not member.startswith(("meshes/", "materials/", "textures/")) or Path(member).suffix not in (
                ".hkx", ".nif", ".kf", ".bgsm", ".dds"):
            raise ValueError("Source member must identify a corresponding canonical game asset")
        key = (game, archive, member)
        if key in seen:
            raise ValueError("Stage claims duplicate installed member")
        seen.add(key)
        result.append((*key, digest(d["sha256"])))
    return result


def anchors(role, name):
    if role == "worn":
        return {WORN[name]}
    raw_name = "enterfromstand" if role == "entry" else "exittostand"
    return {f"{FURN}/animations/{raw_name}.hkx",
            f"{HUMAN}/animations/furniture/powerarmor/neutral/{raw_name}.hkx"}


def action_data(role, actions, original):
    names = set(WORN) if role == "worn" else {role}
    fields(actions, names, f"{role} action list")
    outputs = {}
    for name, a in sorted(actions.items()):
        fields(a, ("duration_seconds", "samples", "source_indices", "outputs"), f"action {name}")
        length, samples = a["duration_seconds"], a["samples"]
        if (type(length) not in (int, float) or not 0 < length <= 180 or not isfinite(length)
                or type(samples) is not int or not 2 <= samples <= 12000):
            raise ValueError(f"Invalid action clock: {name}")
        indices = a["source_indices"]
        if (type(indices) is not list or not indices or any(
                type(i) is not int or not 0 <= i < len(original) for i in indices)
                or len(set(indices)) != len(indices)):
            raise ValueError(f"Invalid original sources for action {name}")
        mo = {original[i][2] for i in indices if original[i][:2] == ("fo4", "Fallout4 - Animations.ba2")}
        if not anchors(role, name) <= mo:
            raise ValueError(f"Missing exact paired/direct stock motion for {name}")
        out = a["outputs"]
        if not isinstance(out, list) or not 1 <= len(out) <= 64:
            raise ValueError(f"No authored output named for {name}")
        action_paths = set()
        for item in out:
            fields(item, ("path", "sha256", "bytes"), f"{name} output")
            key = relative(item["path"])
            if key == "stage.json" or Path(key).suffix not in (".json", ".bin", ".nvqa"):
                raise ValueError(f"Stage output is not an animation/rig artifact: {key}")
            if key.endswith(".nvqa") and (role not in ("entry", "exit") or
                    Path(key).name not in ("not_installable-" + role + ".nvqa",
                                           "not_installable-" + role + "-courier.nvqa",
                                           "not_installable-" + role + "-transition-rig.nvqa",
                                           "not_installable-entry-frame-donor.nvqa" if role == "entry" else "",
                                           "transition-rig.not_installable.nvqa")):
                raise ValueError("Local transition payload must have an explicitly inert name")
            fingerprint = digest(item["sha256"])
            length = item["bytes"]
            if type(length) is not int or not 0 < length <= LIMIT_BYTES:
                raise ValueError("Invalid declared artifact size")
            if key in action_paths or (key in outputs and outputs[key] != (fingerprint, length)):
                raise ValueError("Aliased or contradictory output")
            action_paths.add(key)
            outputs[key] = (fingerprint, length)
    return outputs


def check_native_rows(path, stage, name, a):
    """Validate the first real motion payload format, not arbitrary claimed review flags."""
    with path.open("rb") as stream:
        raw = stream.read(16 * 1024 * 1024 + 1)
    if not 0 < len(raw) <= 16 * 1024 * 1024:
        raise ValueError(f"Native motion document is oversized: {name}")
    d = json.loads(raw.decode("utf8"), object_pairs_hook=strict_pairs, parse_constant=impossible_constant)
    if (type(d) is not dict or d.get("schema") != "f4paport.native-motion-rows/1"
            or d.get("role") != stage or d.get("curve_name") != name
            or d.get("pose_basis") != "parent-relative translation; unit quaternion XYZW"
            or d.get("sample_timing") != "inclusive first and last local pose"):
        raise ValueError(f"Unknown native motion format, basis or action: {name}")

    def vector(v, width):
        return (type(v) is list and len(v) == width
                and all(type(x) in (float, int) and abs(x) <= 1e6 and isfinite(x) for x in v))

    bones, parents = d.get("bones"), d.get("parents")
    if (type(bones) is not list or not 1 <= len(bones) <= 512
            or any(type(k) is not str or not 1 <= len(k) <= 128 for k in bones)
            or len({k.casefold() for k in bones}) != len(bones)
            or type(parents) is not list or len(parents) != len(bones)
            or parents.count(-1) != 1 or parents[0] != -1
            or any(type(p) is not int or not -1 <= p < i for i, p in enumerate(parents))):
        raise ValueError(f"Invalid or unbound native motion hierarchy: {name}")

    rows, root = d.get("rows"), d.get("fo4_root_track")
    clock = d.get("motion_duration_seconds")
    duration = d.get("duration")
    if (type(clock) not in (float, int) or type(duration) not in (float, int)
            or not 0 < clock <= 180 or not 0 < duration <= 180
            or abs(clock - a["duration_seconds"]) > .000001 or abs(duration - clock) > .000001
            or type(rows) is not list or len(rows) != a["samples"]
            or type(root) is not list or len(root) != len(rows)
            or not vector(d.get("root_strip_xy"), 2) or any(not vector(r, 4) for r in root)):
        raise ValueError(f"Native motion clock or sample count differs from descriptor: {name}")
    for row in rows:
        if type(row) is not list or len(row) != len(bones):
            raise ValueError(f"Native motion row is not bound to every joint: {name}")
        for pair in row:
            if (type(pair) is not list or len(pair) != 2 or not vector(pair[0], 3)
                    or not vector(pair[1], 4)
                    or abs(sum(q*q for q in pair[1]) - 1.0) > .0002):
                raise ValueError(f"Malformed translation or non-unit native quaternion: {name}")
    return len(rows), len(bones)


def stage_spec(role, item, protected):
    fields(item, ("root", "manifest_sha256", "code"), f"{role} catalog entry")
    root = private_path(item["root"], protected, True)
    manifest = root / "stage.json"
    guarded_path(manifest, False)
    result = doc(manifest)
    fields(result, ("schema", "stage", "mountable", "sources", "actions", "acceptance"),
           f"{role} descriptor")
    if result["schema"] != STAGE or result["stage"] != role or result["mountable"] is not False:
        raise ValueError("Input stage is foreign or claims mountability")
    sh = digest(item["manifest_sha256"])
    expect_bytes(manifest, sh)
    acceptance = fields(result["acceptance"], ("geometry", "continuity", "contacts"), "review flags")
    if any(type(x) is not str or x not in ("pending", "passed", "failed") for x in acceptance.values()):
        raise ValueError("Unknown review flag")
    original = sources(result["sources"])
    out = action_data(role, result["actions"], original)
    files = expect_files(root, {"stage.json", *out})
    for key, (h, size) in out.items():
        expect_bytes(files[key], h, size)
    native_rows = {}
    inert = []
    for name, a in sorted(result["actions"].items()):
        for payload in a["outputs"]:
            key = relative(payload["path"])
            if key.endswith(".nvqa"):
                path = files[key]
                with path.open("rb") as stream:
                    if not stream.read(64).startswith(b"Gamebryo File Format, Version 20.2.0.7\n"):
                        raise ValueError("Unexpected inert Gamebryo transition header")
                inert.append((path,role,name,a["duration_seconds"],payload["sha256"]))
            if key.endswith(".motion.json"):
                if name in native_rows:
                    raise ValueError(f"More than one native motion payload for {name}")
                rows, joints = check_native_rows(files[key], role, name, a)
                native_rows[name] = {"rows": rows, "joints": joints}
    code_root, code_id = module_code(item["code"], (*protected, root))
    return (root, code_root), original, {
        "action_names": sorted(result["actions"]), "descriptor_sha256": sh, "verified_source_set_sha256": code_id,
        "producer_replayed_by_this_mode": False, "reported_review_flags": acceptance,
        "native_motion_rows_validated": native_rows, "outputs": len(out),
    }, inert


def validate_inert_nif(path, role, action, duration, fingerprint, tool):
    """Use the checked local fnvtool schema to identify only inert transition assets."""
    if path.stat().st_size > 8 * 1024 * 1024:
        raise ValueError("Inert transition asset exceeds decoder bounds")
    try:
        stream = subprocess.check_output([tool, "nif", "decode", "--schema",
            tool.parent / "schemas" / "nif", path], timeout=30, stderr=subprocess.STDOUT)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        raise ValueError(f"Cannot decode inert transition payload: {path.name}") from error
    data = json.loads(stream, object_pairs_hook=strict_pairs, parse_constant=impossible_constant)
    expect_bytes(path, fingerprint)
    blocks = data.get("blocks")
    if type(blocks) is not list or not 1 <= len(blocks) <= 5000:
        raise ValueError("Invalid inert transition block roster")
    nodes = {"Bip01 Pelvis","Bip01 L Hand","Bip01 R Hand","Bip01 R ForeTwist"}
    seq = [v.get("fields",{}) for v in blocks if v["type"] == "NiControllerSequence"]
    label = path.name.casefold()
    if label == "not_installable-entry-frame-donor.nvqa":
        actions = {v.get("name"):v for v in seq}
        bones = {"T45_Root","T45_LArm_ForeArm1","T45_RArm_ForeArm1"}
        if len(seq) != 2 or set(actions) != {"Forward","Backward"} or not any(
                    v.get("type") == "NiSkinInstance" for v in blocks):
            raise ValueError("Inert furniture must carry Forward, Backward and real mechanical skin")
        for n,s in actions.items():
            clock = (s.get("start_time"), s.get("stop_time"), s.get("frequency"))
            curves = s.get("controlled_blocks", ())
            if (any(type(v) not in (float,int) or not 0 <= v <= 180 for v in clock)
                    or abs(clock[0]) > 1.e-6 or abs(clock[2]-1)>1.e-6
                    or abs(clock[1]-(duration if n=="Forward" else 4.0))>1.e-5
                    or not bones <= {v.get("node_name") for v in curves}):
                raise ValueError("Inert furniture tracks or paired mechanism clocks differ")
        return {"kind":"inert furniture NIF", "forward_duration":actions["Forward"]["stop_time"],
                "backward_duration":actions["Backward"]["stop_time"], "installable":False}
    if label in {"transition-rig.not_installable.nvqa", "not_installable-" + role + "-transition-rig.nvqa"}:
        named = {v.get("fields",{}).get("name") for v in blocks if v.get("type") in {"NiNode","BSFadeNode"}}
        if seq or not nodes <= named:
            raise ValueError("Inert skeleton does not carry the required Courier joint roster")
        return {"kind":"transition rig", "named_nodes":len(named), "installable":False}
    want = {"entry":"NVFT45Enter01","exit":"NVFT45Exit01"}.get(role)
    if want is None or len(seq)!=1 or seq[0].get("name") != want:
        raise ValueError(f"Inert KF does not match the transition action: {action}")
    s = seq[0]
    clk = (s.get("start_time"),s.get("stop_time"),s.get("frequency"))
    if (any(type(v) not in (float,int) or not 0 <= v <= 180 for v in clk)
            or abs(clk[0]) > 1.e-6 or abs(clk[1]-duration)>1.e-5 or abs(clk[2]-1)>1.e-6):
        raise ValueError(f"Inert transition KF clock differs from descriptor: {action}")
    curves = s.get("controlled_blocks")
    if type(curves) is not list or any(type(r) is not dict or type(r.get("node_name")) is not str for r in curves):
        raise ValueError("Inert transition KF has no validated channels")
    current = {r["node_name"] for r in curves}
    if len(current) != len(curves) or not nodes <= current:
        raise ValueError("Inert transition KF has missing or duplicate Courier channels")
    return {"kind":"transition KF", "sequence":want, "duration":clk[1],
            "unique_channels":len(current), "dense_row_count_validated":False, "installable":False}


def installed(rows, fnv, fo4, tool, tmp, cancel, run):
    combined = defaultdict(dict)
    for game, arc, member, h in rows:
        collection = combined[game, arc]
        if collection.setdefault(member, h) != h:
            raise ValueError(f"Conflicting claims for installed {member}")
    count = 0
    for (game, arc), wanted in sorted(combined.items()):
        base = fnv if game == "fnv" else fo4
        archive = base / arc
        if not archive.is_file() or archive.resolve(strict=True) != archive:
            raise ValueError(f"Missing original archive: {arc}")
        if game == "fo4":
            loaded = set()
            for member, raw in read_gnrl(archive, wanted):
                if sha256(raw).hexdigest() != wanted[member]:
                    raise ValueError(f"Installed FO4 member fingerprint mismatch: {member}")
                loaded.add(member)
            if loaded != wanted.keys():
                raise ValueError("Missing installed FO4 member")
        else:
            for i, (member, fingerprint) in enumerate(sorted(wanted.items()), start=count):
                dest = tmp / f"origin-{i}.bsa-member"
                run([tool, "bsa", "extract", archive, member, dest], cancel)
                expect_bytes(dest, fingerprint)
        count += len(wanted)
    return count


def write_once(path, value):
    with path.open("xb") as stream:
        stream.write((json.dumps(value, sort_keys=True, indent=2) + "\n").encode("utf-8"))


def run_source_animation_check(home, catalog, fnv, fo4, tool, cancel, run, cancelled):
    protected = (fnv.parent, fo4.parent)
    home = private_path(home, protected, True)
    if not home.name.startswith("qa-source-") or any(home.iterdir()):
        raise ValueError("Source animation check requires a new empty qa-source- folder")
    catalog = private_path(catalog, (*protected, home), False)
    cfg = fields(doc(catalog), ("schema", "stages"), "source animation catalog")
    if cfg["schema"] != CATALOG:
        raise ValueError("Unknown source animation catalog")
    values = fields(cfg["stages"], ROLES, "entry/worn/exit catalog")
    roots = []
    rows = []
    results = {}
    inactive_nifs = []
    for role in ROLES:
        cancelled(cancel)
        current, source, result, inert = stage_spec(role, values[role], (*protected, home, *roots))
        if any(overlap(p, catalog) for p in current):
            raise ValueError("The catalog must be separate from the code and stage artifact trees")
        roots.extend(current)
        rows.extend(source)
        results[role] = result
        inactive_nifs.extend(inert)
    with TemporaryDirectory(prefix="animation-members-", dir=home) as tmp:
        count = installed(rows, fnv, fo4, tool, Path(tmp), cancel, run)
    checks = defaultdict(dict)
    for p, role, action, duration, fingerprint in inactive_nifs:
        cancelled(cancel)
        checks[role][p.name] = validate_inert_nif(p,role,action,duration,fingerprint,tool)
    for role in ROLES:
        results[role]["inert_transition_payloads_validated"] = checks[role]
    cancelled(cancel)
    if any(home.iterdir()):
        raise ValueError("QA folder changed during checking")
    # Write the marker first even if receipt writing is interrupted.
    # The 065136 loader additionally requires a production receipt this mode never creates.
    write_once(home / MARKER, {"schema": RECEIPT, "mount_allowed": False,
                              "installable": False, "diagnostics_only": True})
    receipt = {"schema": RECEIPT, "diagnostics_only": True, "installable": False,
               "mount_allowed": False, "compile_ready": False, "checked_installed_members": count,
               "stages": results,
               "not_proven": ["producer filesystem isolation", "geometry and material acceptance",
                              "21-family ABI3 production serialization", "dense phase and native-rig ownership",
                              "launcher source-only routing and package replacement"]}
    write_once(home / QA_RECEIPT, receipt)
    print("F4PAPORT_SOURCE_ANIMATION_CHECK " + json.dumps(receipt, sort_keys=True), flush=True)
    return receipt
