"""Stock FNV transition skin writer: exact source TRI, raw UV, cache-space P6.

No animation or scene loader. The caller owns the clock, CACHE-space world
matrices, any runtime appearance mapping, and production activation. These
four slots are only the bare FNV transition body/hands, never the Pip-Boy
split glove, head/face, native worn body, or a complete manifest.
"""
from collections.abc import Mapping
from hashlib import sha256
from importlib import import_module
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
from typing import NamedTuple

import numpy as np

TRANSITION_TICKS = (*range(504), *range(918, 1159))
_SOURCE = "meshes/characters/_male/"
_ROSTER = {
    "mesh-07": ("upperbody.nif", "Arms:0",      602, 956,  "clothing"),
    "mesh-08": ("upperbody.nif", "Arms:1",      650, 1026, "live_fnv_character_skin"),
    "mesh-12": ("lefthand.nif",  "LeftHand:0",  780, 1312, "live_fnv_character_skin"),
    "mesh-14": ("righthand.nif", "RightHand:0", 780, 1312, "live_fnv_character_skin"),
}
_AFFINE_ROW = np.array((0., 0., 0., 1.))


class StockShape(NamedTuple):
    vertex_count: int
    triangle_count: int
    tri: bytes
    uv: bytes
    influences: tuple
    provenance: dict


def _readonly(a):
    a.setflags(write=False)
    return a


def _ordinary_scratch(root, fnv):
    root = Path(root).absolute()
    # Reject a child of any local game/profile or redirected directory, not
    # just a single spelling of the FNV root. Only transient extraction.
    if (not root.is_dir() or root.resolve() != root or root.is_relative_to(fnv.parent)
            or any(p.is_symlink() or getattr(p, "is_junction", lambda: False)()
                   for p in (root, *root.parents))
            or any(p.name.casefold() in {".git", "profiles", "mods", "data"}
                   for p in (root, *root.parents))):
        raise ValueError("Choose an existing ordinary scratch directory outside game/profile paths")
    return root


def _matrix4(raw, name):
    m = np.asarray(raw, dtype=np.float64)
    if (m.shape != (4, 4) or not np.isfinite(m).all()
            or np.max(np.abs(m[3] - _AFFINE_ROW)) > 2.e-6
            or abs(float(np.linalg.det(m[:3, :3]))) < 1.e-8):
        raise ValueError(f"Invalid invertible affine matrix for {name}")
    return m


def _inverse_bind(raw, name):
    out = np.eye(4, dtype=np.float64)
    out[:3, :3] = np.asarray(raw.rotation, dtype=np.float64) * float(raw.scale)
    out[:3, 3] = np.asarray(raw.translation, dtype=np.float64)
    return _matrix4(out, name)


def _native_fields(doc, name):
    if doc.get("schema") != "fnv.nif.decode/1":
        raise ValueError("Unsupported native NIF schema")
    blocks = doc["blocks"]
    if any(row["index"] != i for i, row in enumerate(blocks)):
        raise ValueError("Original NIF block index mismatch")

    def ref(i, allowed):
        if type(i) is not int or not 0 <= i < len(blocks) or blocks[i]["type"] not in allowed:
            raise ValueError(f"Malformed native shape link for {name}")
        return blocks[i]

    obj, = (b for b in blocks if b["type"] in ("NiTriShape", "NiTriStrips")
            and b["fields"].get("name") == name)
    f0 = obj["fields"]
    data = ref(f0["data"], ("NiTriShapeData", "NiTriStripsData"))["fields"]
    lighting, = (blocks[k] for k in f0["properties"] if type(k) is int and 0 <= k < len(blocks)
                 and blocks[k]["type"] == "BSShaderPPLightingProperty")
    shader = lighting["fields"]
    textures = ref(shader["texture_set"], ("BSShaderTextureSet",))["fields"]["textures"]
    if len(textures) != 6 or not textures[0] or not textures[1]:
        raise ValueError(f"No stock FNV diffuse/normal mapping for {name}")
    tex = [s.casefold().replace("\\", "/") if s else None for s in textures]
    if any(s and not re.fullmatch(r"textures/(?:[a-z0-9_]+/)*[a-z0-9_]+\.dds", s) for s in tex):
        raise ValueError(f"Invalid native material reference for {name}")
    return data, {
        "textures": tex, "nif_shader_type": shader["shader_type"],
        "nif_shader_flags": shader["shader_flags"], "nif_shader_flags2": shader["shader_flags_2"],
    }


def _stock_shape(shape, data, prov, N, T):
    xyz = np.asarray(shape.verts, dtype=np.float64)
    tri = np.asarray(shape.tris, dtype=np.int64)
    uv = np.asarray(data["uv_sets"][0], dtype="<f4")
    normal = np.asarray(data["normals"], dtype=np.float64)
    if (xyz.shape != (N, 3) or normal.shape != (N, 3) or uv.shape != (N, 2)
            or tri.shape != (T, 3) or tri.min() < 0 or tri.max() >= N
            or len(np.unique(tri)) != N or any(len(set(row)) != 3 for row in tri)
            or not all(np.isfinite(a).all() for a in (xyz, normal, uv))
            or np.max(np.abs(uv)) > 32. or np.min(np.linalg.norm(normal, axis=1)) < .25):
        raise ValueError(f"Invalid stock vertex/normal/UV/triangle contract for {shape.name}")
    total = np.zeros(N, dtype=np.float64)
    raw = []
    for joint, rows in sorted(shape.bone_weights.items()):
        if not rows:
            continue
        if not joint.startswith("Bip01"):
            raise ValueError(f"Unexpected non-Courier joint in {shape.name}: {joint}")
        i, w = zip(*rows, strict=True)
        ids = np.asarray(i, dtype=np.intp)
        weights = np.asarray(w, dtype=np.float64)
        if (ids.min() < 0 or ids.max() >= N or len(set(ids)) != len(ids)
                or not np.isfinite(weights).all() or (weights < 0.).any() or (weights > 1.0001).any()):
            raise ValueError(f"Invalid original skin weights for {shape.name}/{joint}")
        total[ids] += weights
        inv = _inverse_bind(shape.get_shape_skin_to_bone(joint), joint)
        ib3 = inv[:3, :3]
        raw.append((joint, ids, weights, xyz[ids] @ ib3.T + inv[:3, 3],
                    normal[ids] @ np.linalg.inv(ib3)))
    if not raw or np.max(np.abs(total - 1.)) > .02:
        raise ValueError(f"Original vertex weight sums changed for {shape.name}")
    skin = tuple((j, _readonly(i), _readonly(w / total[i]), _readonly(p), _readonly(n))
                 for j, i, w, p, n in raw)
    topology = np.column_stack((tri, np.arange(T * 3, dtype="<u4").reshape(T, 3),
                                np.zeros(T, dtype="<u4"))).astype("<u4")
    # Runtime transition slots use original live DDS/NIF orientation: a
    # Blender preview V flip is specifically NOT a source UV transform.
    return StockShape(N, T, topology.tobytes(), uv[tri].astype("<f4").tobytes(), skin, prov)


def load_stock_transition_shapes(fnv_data, fnvtool, addon, scratch):
    """Read the three installed FNV NIF members; return reusable stock shapes."""
    fnv = Path(fnv_data).resolve(strict=True)
    tool = Path(fnvtool).resolve(strict=True)
    addon = Path(addon).resolve(strict=True)
    scratch = _ordinary_scratch(scratch, fnv)
    archive = fnv / "Fallout - Meshes.bsa"
    schema = tool.parent / "schemas" / "nif"
    if not (archive.is_file() and tool.is_file() and schema.is_dir()):
        raise ValueError("Installed FNV and fnvtool schema are required")
    from verify_donors import load_decoder
    load_decoder(addon)
    nif = import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon / "NiflyDLL.dll"))
    out = {}
    with TemporaryDirectory(prefix="stock-fnv-transition-", dir=scratch) as tmp:
        p = Path(tmp)
        for candidate in dict.fromkeys(f[0] for f in _ROSTER.values()):
            member = _SOURCE + candidate
            asset = p / candidate
            subprocess.run([tool, "bsa", "extract", archive, member, asset], check=True,
                           capture_output=True, timeout=60)
            raw = asset.read_bytes()
            if not 0 < len(raw) <= 4 * 1024 * 1024:
                raise ValueError(f"Unexpected source asset length for {candidate}")
            ds = sha256(raw).hexdigest()
            doc = json.loads(subprocess.check_output(
                [tool, "nif", "decode", "--schema", schema, asset], timeout=60))
            with nif.NifFile(str(asset)) as model:
                for slot, (file_, name, N, T, role) in _ROSTER.items():
                    if file_ != candidate:
                        continue
                    shape, = (node for node in model.shapes if node.name == name)
                    data, material = _native_fields(doc, name)
                    provenance = {
                        "game": "fnv", "archive": archive.name, "member": member,
                        "sha256": ds, "shape": name, "material_role": role,
                        "use_live_skin_tint": role == "live_fnv_character_skin",
                        "uv_convention": "raw original FNV NIF UV as stored",
                        "material_pointers": material,
                    }
                    out[slot] = _stock_shape(shape, data, provenance, N, T)
    return out


def _check_slots(stock):
    if set(stock) != set(_ROSTER):
        raise ValueError("Expected exactly the four stock FNV transition body/hand slots")
    for slot, shape in stock.items():
        _, _, N, T, _ = _ROSTER[slot]
        if (not isinstance(shape, StockShape) or shape.vertex_count != N
                or shape.triangle_count != T or len(shape.tri) != 28 * T
                or len(shape.uv) != 24 * T or not shape.influences):
            raise ValueError(f"Wrong original ABI3 roster for {slot}")
        t = np.frombuffer(shape.tri, dtype="<u4").reshape(T, 7)
        uv = np.frombuffer(shape.uv, dtype="<f4")
        v = np.sort(t[:, :3], axis=1)
        if (int(v.max()) >= N or np.any(v[:, 1:] == v[:, :-1])
                or np.any(t[:, 6] != 0)
                or not np.array_equal(t[:, 3:6].ravel(), np.arange(T * 3, dtype="<u4"))
                or not np.isfinite(uv).all() or np.max(np.abs(uv)) > 32.):
            raise ValueError(f"Invalid stock ABI3 topology/UV for {slot}")


def _skin_one(shape, worlds):
    N = shape.vertex_count
    p = np.zeros((N, 3), dtype=np.float64)
    n = np.zeros_like(p)
    for j, i, w, bind_p, bind_n in shape.influences:
        A, invA = worlds[j]
        p[i] += w[:, None] * (bind_p @ A[:3, :3].T + A[:3, 3])
        n[i] += w[:, None] * (bind_n @ invA)
    L = np.linalg.norm(n, axis=1, keepdims=True)
    if (not np.isfinite(p).all() or not np.isfinite(L).all()
            or np.max(np.abs(p)) > 1.e4 or np.min(L) < 1.e-8):
        raise ValueError("Invalid posed cache-space vertex or skin normal")
    return np.concatenate((p, n / L), axis=1).astype("<f4")


def _worlds(row, names):
    if not isinstance(row, Mapping):
        raise ValueError("Each pose must map exact FNV joint names to cache-space world matrices")
    if not names.issubset(row):
        raise ValueError(f"Missing source joints: {sorted(names - row.keys())}")
    out = {}
    for j in sorted(names):
        A = _matrix4(row[j], j)
        out[j] = (A, np.linalg.inv(A[:3, :3]))
    return out


def serialize_transition_meshes(stock, worlds, *, insert_f252_hold=False):
    """Serialize exact ABI3 transition tick roster to two dictionaries.

    'worlds' is a one-pass iterable ordered by TRANSITION_TICKS; the matrices
    MUST already map stock FNV joint coordinates into the caller's ABI3 cache
    space. With 'insert_f252_hold=True', omit tick 503 from the input; this
    writer copies row 502 exactly into the role's held row 503. The extra row
    does not decide which hands the runtime shows. No boundary stream, package,
    texture conversion, base frame, or clock is generated here.
    """
    _check_slots(stock)
    names = {g[0] for shape in stock.values() for g in shape.influences}
    iterator = iter(worlds)
    rows = {slot: np.empty((len(TRANSITION_TICKS), s.vertex_count, 6), dtype="<f4")
            for slot, s in stock.items()}
    for at, tick in enumerate(TRANSITION_TICKS):
        if tick == 503 and insert_f252_hold:
            for base in rows.values():
                base[at] = base[at - 1]
            continue
        try:
            row = next(iterator)
        except StopIteration:
            raise ValueError(f"Missing cache-space world matrix row at transition tick {tick}") from None
        world = _worlds(row, names)
        for k, shape in stock.items():
            rows[k][at] = _skin_one(shape, world)
        if tick == 503 and any(
                base[at].tobytes() != base[at - 1].tobytes() for base in rows.values()):
            raise ValueError("Tick 503 must hold the exact tick 502 source-pose row")
    end = object()
    if next(iterator, end) is not end:
        raise ValueError("Too many cache-space transition rows")
    files, slots = {}, {}
    for slot, shape in stock.items():
        _, asset, N, T, _ = _ROSTER[slot]
        for ext, contents in (("tri", shape.tri), ("uv", shape.uv), ("p6", rows[slot].tobytes())):
            files[f"{slot}.{ext}"] = contents
        slots[slot] = {
            "name": "Courier | " + asset, "role": "courier-transition", "asset_id": asset,
            "vertex_count": N, "triangle_count": T, "uv_count": T * 3,
            "topology": f"{slot}.tri", "uv": f"{slot}.uv", "samples": f"{slot}.p6",
            "ticks": TRANSITION_TICKS, "source_material": shape.provenance,
        }
    return files, slots

