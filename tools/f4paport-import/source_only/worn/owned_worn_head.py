"""Owned FNV HeadMale basis and rigid, scene-free worn-head binding.

This module only converts an independently authored head fit into the live
head-bone coordinate system. It does not generate the fit, the animation, or
a runtime descriptor. All input matrices use row storage and column vectors.
"""
from dataclasses import dataclass
from hashlib import sha256
import json
from math import hypot, isfinite
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory


STOCK_PATH = "meshes/characters/head/headhuman.nif"
STOCK_SHA256 = "b48c4ad89a78ec4819983e80d833c13f4ffe9ded3a2b13887ee371b385a05d97"
_IDENTITY = tuple(tuple(float(i == j) for j in range(4)) for i in range(4))
_EPS = 2e-5


def _dot(a, b):
    return sum(x * y for x, y in zip(a, b, strict=True))


def _checked_matrix(value, name, translation_limit):
    error = ValueError(f"{name} is not a finite, proper rigid matrix within its translation bound")
    if not isinstance(value, (tuple, list)) or len(value) != 4:
        raise error
    if any(not isinstance(row, (tuple, list)) or len(row) != 4 for row in value):
        raise error
    if any(type(v) not in (float, int) or not -translation_limit <= v <= translation_limit
           or not isfinite(v) for row in value for v in row):
        raise error
    a = tuple(tuple(map(float, row)) for row in value)
    if a[3] != _IDENTITY[3] or hypot(*(r[3] for r in a[:3])) >= translation_limit:
        raise error
    r = [row[:3] for row in a[:3]]
    if any(abs(_dot(r[i], r[j]) - (i == j)) > _EPS for i in range(3) for j in range(i, 3)):
        raise error
    det = sum(r[0][i] * (r[1][(i + 1) % 3] * r[2][(i + 2) % 3]
                        - r[1][(i + 2) % 3] * r[2][(i + 1) % 3]) for i in range(3))
    if abs(det - 1.) > _EPS:
        raise error
    return a


def _multiply(a, b):
    columns = tuple(zip(*b))
    return tuple(tuple(_dot(row, col) for col in columns) for row in a)


def _inverse(a):
    rotation = tuple(zip(*(row[:3] for row in a[:3])))
    shift = tuple(row[3] for row in a[:3])
    return tuple(tuple(row) + (-_dot(row, shift),) for row in rotation) + (_IDENTITY[3],)


def _nif_matrix(fields):
    r, t = fields["rotation"], fields["translation"]
    if fields["scale"] != 1. or len(r) != 9 or len(t) != 3:
        raise ValueError("Unexpected stock HeadMale NIF transform")
    value = tuple(tuple(r[3*i:3*i+3]) + (t[i],) for i in range(3)) + (_IDENTITY[3],)
    return _checked_matrix(value, "Stock HeadMale NIF transform", 256.)


@dataclass(frozen=True)
class OwnedHeadBasis:
    nif_sha256: str
    shape: tuple
    bone: tuple

    def __post_init__(self):
        if self.nif_sha256 != STOCK_SHA256:
            raise ValueError("Unsupported stock New Vegas HeadMale NIF")
        object.__setattr__(self, "shape", _checked_matrix(self.shape, "HeadMale stock shape", 256.))
        object.__setattr__(self, "bone", _checked_matrix(self.bone, "Bip01 Head stock bone", 256.))

    @property
    def shape_to_live_bone(self):
        return _multiply(_inverse(self.shape), self.bone)


def _parse_owned_basis(document, digest):
    if document.get("schema") != "fnv.nif.decode/1" or document.get("roots") != [0]:
        raise ValueError("Unsupported HeadMale NIF decoder format or root")
    blocks = document["blocks"]
    root = blocks[0]
    if root["type"] != "NiNode" or _nif_matrix(root["fields"]) != _IDENTITY:
        raise ValueError("HeadMale NIF root basis is not identity")
    direct = [i for i in root["fields"]["children"] if i >= 0]
    found = []
    for block_type, name in (("NiTriShape", "HeadMale"), ("NiNode", "Bip01 Head")):
        matches = [i for i in direct if blocks[i]["fields"].get("name") == name]
        if len(matches) != 1 or blocks[matches[0]]["type"] != block_type:
            raise ValueError(f"Expected one direct stock NIF child {name} ({block_type})")
        found.append(blocks[matches[0]]["fields"])
    shape, bone = found
    data_i = shape["data"]
    if type(data_i) is not int or not 0 <= data_i < len(blocks):
        raise ValueError("Invalid stock HeadMale geometry reference")
    geo = blocks[data_i]["fields"]
    indices = geo["triangles"]
    if (blocks[data_i]["type"] != "NiTriShapeData" or geo["num_vertices"] != 1211
            or len(geo["vertices"]) != 1211 or geo["num_triangles"] != 2294
            or len(indices) != 2294*3 or any(type(i) is not int or not 0 <= i < 1211 for i in indices)):
        raise ValueError("Unrecognized stock HeadMale topology")
    return OwnedHeadBasis(digest, _nif_matrix(shape), _nif_matrix(bone))


def read_owned_head_basis(fnv_data, fnvtool, scratch, *, include_source_document=False):
    """Read stock male head from the caller's installed FNV; retain no NIF."""
    fnv_data, fnvtool = (Path(p).resolve(strict=True) for p in (fnv_data, fnvtool))
    scratch = Path(scratch).absolute()
    if (not scratch.is_dir() or scratch.resolve() != scratch or scratch.is_relative_to(fnv_data.parent)
            or any((p / ".git").exists() for p in (scratch, *scratch.parents))):
        raise ValueError("Head donor scratch must be outside the FNV installation and Git trees")
    archive = fnv_data / "Fallout - Meshes.bsa"
    if not (fnv_data / "FalloutNV.esm").is_file() or not archive.is_file():
        raise ValueError("Select the original Fallout New Vegas Data directory")
    schema = fnvtool.parent / "schemas/nif"
    with TemporaryDirectory(prefix="f4pa-owned-head-", dir=scratch) as temp:
        head = Path(temp) / "headhuman.nif"
        subprocess.run([fnvtool, "bsa", "extract", archive, STOCK_PATH, head],
                       check=True, capture_output=True, timeout=60)
        if not 0 < head.stat().st_size <= 384 * 1024:
            raise ValueError("Unexpected stock HeadMale NIF size")
        digest = sha256(head.read_bytes()).hexdigest()
        if digest != STOCK_SHA256:
            raise ValueError("Installed New Vegas HeadMale NIF does not match the supported vanilla variant")
        decoded = subprocess.check_output([fnvtool, "nif", "decode", "--schema", schema, head],
                                          timeout=60)
        document = json.loads(decoded)
        basis = _parse_owned_basis(document, digest)
        return (basis, document) if include_source_document else basis


def authored_local_attachment(stock, native_fo4_head, fitted_head_shape):
    """Map a locally authored fitted HeadMale shape to the FO4 Head bone.

    Both inputs must be in the same actor-space basis and evaluated at the
    same frame. Only the validated FNV stock basis is obtained from the NIF.
    A stock head transform by itself is not a fitted head placement.
    """
    native = _checked_matrix(native_fo4_head, "Native FO4 Head pose", 256.)
    fit = _checked_matrix(fitted_head_shape, "Authored fitted HeadMale shape", 256.)
    target = _multiply(fit, stock.shape_to_live_bone)
    return _checked_matrix(_multiply(_inverse(native), target), "Authored worn head attachment", 12.)


def bind_worn_head(native_fo4_head, local_attachment):
    """Resolve one live native FNV head-bone target; no implicit fallback."""
    native = _checked_matrix(native_fo4_head, "Native FO4 Head pose", 256.)
    attachment = _checked_matrix(local_attachment, "Authored worn head attachment", 12.)
    return _checked_matrix(_multiply(native, attachment), "Fitted live head target", 256.)
