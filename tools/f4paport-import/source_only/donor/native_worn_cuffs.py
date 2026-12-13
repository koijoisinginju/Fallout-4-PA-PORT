"""Recover only the stock components of the bare Courier's forearm cuffs.

Default output is the verified 72-vertex subset. A separate opt-in recipe
extends the original cuff without using a private pose oracle or full garment.
Copyright (C) 2026 F4PAPORT contributors
SPDX-License-Identifier: GPL-3.0-or-later
"""
from hashlib import sha256
from importlib import import_module
from math import isfinite
from pathlib import Path
from tempfile import TemporaryDirectory

FRAME = "meshes/actors/powerarmor/characterassets/frame.nif"
LINER = "basesuit_reduced:0"
RAILS = ("LArm_ForeArm1", "RArm_ForeArm1")


def _rows(rows, count, width):
    result = tuple(tuple(float(v) for v in row) for row in rows)
    if (len(result) != count or any(len(row) != width or not all(map(isfinite, row))
                                       for row in result)):
        raise ValueError(f"{LINER}: invalid source coordinate, UV or normal table")
    return result


def select_source_cuffs(name, vertices, triangles, uv, normals, bone_weights, skin_to_bone, *, elbow_extension=False):
    """Return the existing two skin strips; preserve source order and winding."""
    if name != LINER:
        raise ValueError("Expected the original reduced FO4 under-suit carrier")
    vertices = _rows(vertices, 862, 3)
    uv = _rows(uv, 862, 2)
    normals = _rows(normals, 862, 3)
    faces = tuple(map(tuple, triangles))
    if len(faces) != 1214 or any(
        len(face) != 3 or len(set(face)) != 3 or
        any(not isinstance(i, int) or not 0 <= i < len(vertices) for i in face)
        for face in faces
    ):
        raise ValueError(f"{LINER}: unsupported original triangle topology")

    weights = [dict() for _ in vertices]
    for bone, entries in bone_weights.items():
        for i, value in entries:
            if not isinstance(i, int) or not 0 <= i < len(vertices) or not (
                isfinite(value) and 0 <= value <= 1
            ):
                raise ValueError(f"{LINER}: invalid stock skin weight")
            if bone in weights[i]:
                raise ValueError(f"{LINER}: ambiguous stock skin weight")
            weights[i][bone] = value

    by_bone = {}
    for bone in RAILS:
        pure = {i for i, row in enumerate(weights)
                if row.get(bone) == 1.0 and not any(v for k, v in row.items() if k != bone)}
        subset = tuple(face for face in faces if all(i in pure for i in face))
        indices = {i for face in subset for i in face}
        if len(subset) != 48 or len(indices) != 36:
            raise ValueError(f"{LINER}: unsupported {bone} cuff topology")
        by_bone[bone] = (subset, indices)
    if by_bone[RAILS[0]][1] & by_bone[RAILS[1]][1]:
        raise ValueError(f"{LINER}: overlapping left and right cuffs")

    retained = sorted(by_bone[RAILS[0]][1] | by_bone[RAILS[1]][1])
    keep_faces = set(by_bone[RAILS[0]][0] + by_bone[RAILS[1]][0])
    remap = {old: new for new, old in enumerate(retained)}
    binds = {}
    for bone in RAILS:
        translation, rotation, scale = skin_to_bone[bone]
        t, = _rows([translation], 1, 3)
        r = _rows(rotation, 3, 3)
        if not (isfinite(scale) and scale > 0):
            raise ValueError(f"{LINER}: invalid original inverse-bind scale")
        binds[bone] = (t, r, float(scale))
    stock = {
        "name": "native forearm cuff source subsection",
        "positions": tuple(vertices[i] for i in retained),
        "triangles": tuple(tuple(remap[i] for i in face) for face in faces if face in keep_faces),
        "uv": tuple((uv[i][0], 1.0 - uv[i][1]) for i in retained),
        "normals": tuple(normals[i] for i in retained),
        "weights": tuple(((RAILS[0] if i in by_bone[RAILS[0]][1] else RAILS[1], 1.0),)
                         for i in retained),
        "skin_to_bone": binds,
    }


    if not elbow_extension:
        return stock
    from owned_worn_cuff_extension import extend_stock_cuffs
    upper_binds = {}
    for rail in RAILS:
        bone = rail.replace("ForeArm1", "UpperArm")
        translation, rotation, scale = skin_to_bone[bone]
        t, = _rows([translation], 1, 3)
        r = _rows(rotation, 3, 3)
        if not (isfinite(scale) and scale > 0):
            raise ValueError(f"{LINER}: invalid adjoining inverse-bind scale")
        upper_binds[bone] = (t, r, float(scale))
    return extend_stock_cuffs(stock, indices=retained, vertices=vertices, faces=faces,
                              uv=uv, normals=normals, weights=weights, upper_binds=upper_binds)


def load_native_cuff_inputs(fo4_data, addon, scratch, *, elbow_extension=False):
    """Read owned FO4 Frame.nif, and discard the temporary extraction on return."""
    from prepare_inputs import read_gnrl
    from verify_donors import load_decoder

    fo4_data, addon, scratch = map(Path, (fo4_data, addon, scratch))
    if not (scratch.is_dir() and scratch.absolute() == scratch.resolve()) or (
        scratch.resolve().is_relative_to(fo4_data.resolve().parent)
        or any((p / ".git").exists() for p in (scratch.resolve(), *scratch.resolve().parents))
    ):
        raise ValueError("Cuff scratch must be local and outside the game and Git tree")
    archive = fo4_data / "Fallout4 - Meshes.ba2"
    key, blob = next(read_gnrl(archive, [FRAME]))
    load_decoder(addon)
    nif = import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon / "NiflyDLL.dll"))
    with TemporaryDirectory(prefix="f4pa-cuffs-", dir=scratch) as stage:
        donor = Path(stage) / "frame.nif"
        donor.write_bytes(blob)
        with nif.NifFile(str(donor)) as model:
            shape, = (shape for shape in model.shapes if shape.name == LINER)
            binds = {}
            names = RAILS + (tuple(n.replace("ForeArm1", "UpperArm") for n in RAILS)
                             if elbow_extension else ())
            for name in names:
                inv = shape.get_shape_skin_to_bone(name)
                binds[name] = (tuple(inv.translation), tuple(tuple(row) for row in inv.rotation),
                               float(inv.scale))
            cuffs = select_source_cuffs(shape.name, shape.verts, shape.tris, shape.uvs, shape.normals,
                                        shape.bone_weights, binds, elbow_extension=elbow_extension)
    return cuffs, {"archive": archive.name, "member": key, "length": len(blob),
                   "sha256": sha256(blob).hexdigest(), "source_shape": LINER}

