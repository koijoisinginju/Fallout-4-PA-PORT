"""Owned FNV eye landmarks and world-Z alignment of the closed facial group.

Inputs are proper rigid matrices in one Z-up authoring space. No approved scene,
baked correction or implicit head fit is an input. Calibrate once from the
procedural 252/253 poses, after positioning the unshifted worn head but before
adding this world translation. Keep the offset out of the FO4 Head local bind.
"""
from hashlib import sha256
import json
from math import dist, isfinite
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from owned_worn_head import _checked_matrix, _nif_matrix, bind_worn_head


_EYES = (
    ("EyeLeftHuman", "af8bb507bbe6c5d208305a3978b91572971c792ab19572246ddef0d0972e0e70"),
    ("EyeRightHuman", "d3bde10d59ba6422465674302bf1d8a983ee81b184db0447ce69306655130fcf"),
)


def _point(values):
    if (not isinstance(values, (list, tuple)) or len(values) != 3
            or any(type(v) not in (int, float) or not -32. < v < 32. or not isfinite(v)
                   for v in values)):
        raise ValueError("Malformed head-local eye landmark")
    return tuple(map(float, values))


def _point_in(matrix, point):
    return tuple(sum(x*y for x, y in zip(row[:3], point, strict=True)) + row[3]
                 for row in matrix[:3])


def _eye_local_center(doc, name):
    if doc.get("schema") != "fnv.nif.decode/1" or doc.get("roots") != [0]:
        raise ValueError(f"Unsupported stock {name} scene root")
    blocks = doc["blocks"]
    root = blocks[0]["fields"]
    if blocks[0]["type"] != "NiNode" or root["name"] != name:
        raise ValueError(f"Unexpected stock {name} NIF root")
    attachments = [blocks[i]["fields"]["string_data"] for i in root["extra_data"]
                   if blocks[i]["type"] == "NiStringExtraData" and
                   blocks[i]["fields"].get("name") == "Prn"]
    children = [i for i in root["children"] if i >= 0]
    if attachments != ["Bip01 Head"] or len(children) != 1:
        raise ValueError(f"Stock {name} not rigidly attached to Bip01 Head")
    shape = blocks[children[0]]
    f = shape["fields"]
    s = f["scale"]
    if (shape["type"] != "NiTriStrips" or f["name"] != f"{name}:0"
            or not abs(s-1.) < 1e-5 or f["skin_instance"] != -1):
        raise ValueError(f"Unsupported local {name} mesh")
    geometry = blocks[f["data"]]
    points = tuple(_point(p) for p in geometry["fields"]["vertices"])
    if geometry["type"] != "NiTriStripsData" or len(points) != 49:
        raise ValueError(f"Unsupported stock {name} topology")
    center = tuple(sum(col)/len(points)*s for col in zip(*points))
    return _point_in(_nif_matrix(root), _point_in(_nif_matrix(dict(f, scale=1.)), center))


def read_owned_eye_centers(fnv_data, fnvtool, scratch):
    """Return stock left/right eye vertex centroids in native FNV head-bone space."""
    fnv_data, fnvtool = (Path(p).resolve(strict=True) for p in (fnv_data, fnvtool))
    scratch = Path(scratch).absolute()
    if (not scratch.is_dir() or scratch.resolve() != scratch or scratch.is_relative_to(fnv_data.parent)
            or any((p/".git").exists() for p in (scratch, *scratch.parents))):
        raise ValueError("Eye donor scratch must be outside the FNV installation and Git trees")
    archive = fnv_data/"Fallout - Meshes.bsa"
    if not (fnv_data/"FalloutNV.esm").is_file() or not archive.is_file():
        raise ValueError("Select the original Fallout New Vegas Data directory")
    result = []
    with TemporaryDirectory(prefix="f4pa-owned-eyes-", dir=scratch) as temp:
        for name, expected_sha256 in _EYES:
            basename = name.lower()+".nif"
            path = Path(temp)/basename
            subprocess.run([fnvtool, "bsa", "extract", archive,
                            "meshes/characters/head/"+basename, path],
                           check=True, capture_output=True, timeout=60)
            if not 0 < path.stat().st_size <= 32*1024:
                raise ValueError(f"Unexpected stock {name} NIF size")
            if sha256(path.read_bytes()).hexdigest() != expected_sha256:
                raise ValueError(f"Unsupported installed male {name} NIF")
            document = json.loads(subprocess.check_output(
                [fnvtool, "nif", "decode", "--schema", fnvtool.parent/"schemas/nif", path],
                timeout=60))
            result.append(_eye_local_center(document, name))
    return _eye_pair(result)


def _eye_pair(eyes):
    if not isinstance(eyes, (tuple, list)) or len(eyes) != 2:
        raise ValueError("Expected two native FNV eye landmarks")
    left, right = map(_point, eyes)
    if not 0.25 < dist(left, right) < 20.:
        raise ValueError("Native FNV eye landmarks are not a distinct pair")
    return left, right


def eye_line_height(world_head, eyes):
    head = _checked_matrix(world_head, "FNV facial group pose", 256.)
    left, right = (_point_in(head, p) for p in _eye_pair(eyes))
    return (left[2]+right[2])/2.


def _validated_eye_shift(z):
    if type(z) not in (int, float) or not -12. < z < 12. or not isfinite(z):
        raise ValueError("World-Z eye-line adjustment is non-finite or out of bounds")
    return float(z)


def eye_line_shift(transition_head_252, unshifted_worn_head_253, eyes):
    """Compute world Z from the two eye lines, never from an approved offset."""
    return _validated_eye_shift(eye_line_height(transition_head_252, eyes)
                                - eye_line_height(unshifted_worn_head_253, eyes))


def apply_worn_eye_line(unshifted_worn_head, z):
    """Shift the entire closed group without changing X, Y, rotation, or animation."""
    head = _checked_matrix(unshifted_worn_head, "Unshifted worn head pose", 256.)
    delta = _validated_eye_shift(z)
    shifted = (*head[:2], (*head[2][:3], head[2][3]+delta), head[3])
    return _checked_matrix(shifted, "Aligned worn head pose", 256.)


def bind_worn_head_eye_line(native_fo4_head, unshifted_local_attachment, z):
    """Bind first, then apply the same world Z used throughout closed motion."""
    return apply_worn_eye_line(bind_worn_head(native_fo4_head, unshifted_local_attachment), z)
