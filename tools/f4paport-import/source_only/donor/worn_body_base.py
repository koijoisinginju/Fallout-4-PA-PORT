"""Generate the pre-correction, bare PowerArmorRace pilot from owned FO4 assets.

Copyright (C) 2026 F4PAPORT contributors
SPDX-License-Identifier: GPL-3.0-or-later

The caller decodes the original male body NIF and both original rest skeletons.
This stage contains no authored-scene data, textures or later pose correctives.
"""

import bmesh
import numpy as np
from mathutils import Matrix


def bind_body(vertices, native_weights, native_names, inverse_binds,
              human_rest, human_parents, armor_rest, root_to_output=None):
    """Rebase the native skin helpers onto their PowerArmorRace drivers."""
    vertices = np.asarray(vertices, dtype=np.float64)
    weights = np.asarray(native_weights, dtype=np.float64)
    if (vertices.shape != (1523, 3) or weights.shape != (1523, len(native_names))
            or not np.isfinite(vertices).all() or not np.isfinite(weights).all()
            or np.any(weights < 0) or not np.allclose(weights.sum(1), 1, rtol=0, atol=5e-4)):
        raise ValueError("expected normalized skinning from the stock male FO4 body")
    human = {name.lower(): name for name in human_rest}
    armor = {name.lower(): name for name in armor_rest}
    root = Matrix.Identity(4) if root_to_output is None else root_to_output

    def armor_driver(name):
        key = name.lower()
        for candidate in (key, key.removesuffix("_skin"),
                          key.replace("_low_skin", ""), key.replace("_fat_skin", "")):
            if candidate in armor:
                return armor[candidate]
        while key in human:
            parent = human_parents.get(human[key])
            if parent is None:
                break
            key = parent.lower()
            if key in armor:
                return armor[key]
        return armor["pelvis"]

    positions = np.zeros_like(vertices)
    reduced = {}
    for name, weight in zip(native_names, weights.T):
        if not np.any(weight):
            continue
        driver = armor_driver(name)
        source = human_rest[human[name.lower()]]
        anchor = human_rest[human[driver.lower()]] if driver.lower() in human else source
        m = np.array(root @ armor_rest[driver] @ anchor.inverted() @ source @ inverse_binds[name])
        positions += weight[:, None] * (vertices @ m[:3, :3].T + m[:3, 3])
        reduced.setdefault(driver, np.zeros(len(vertices)))[:] += weight
    summed = weights.sum(1)
    return positions / summed[:, None], list(reduced), np.column_stack(tuple(reduced.values())) / summed[:, None]


def trim_native_cuffs(vertices, triangles, raw_uv, weight_names, weights, armor_rest,
                      root_to_output=None):
    """Cut only the worn cuff surface; keep the cut quads and skin interpolation."""
    vertices, triangles = np.asarray(vertices), np.asarray(triangles)
    raw_uv, weights = np.asarray(raw_uv), np.asarray(weights)
    if (vertices.shape != (1523, 3) or triangles.shape != (2698, 3)
            or raw_uv.shape != (1523, 2) or weights.shape != (1523, len(weight_names))):
        raise ValueError("unexpected native FO4 pilot topology")
    mesh = bmesh.new()
    try:
        bind = mesh.verts.layers.deform.verify()
        uv = mesh.loops.layers.uv.verify()
        verts = [mesh.verts.new(v) for v in vertices]
        for i, vertex in enumerate(verts):
            for j in np.flatnonzero(weights[i] > 0):
                vertex[bind][int(j)] = weights[i, j]
        for tri in triangles:
            face = mesh.faces.new([verts[i] for i in tri])
            for corner, i in zip(face.loops, tri):
                u, v = raw_uv[i]
                corner[uv].uv = (u, 1 - v)
        root = Matrix.Identity(4) if root_to_output is None else root_to_output
        for side in ("L", "R"):
            hand = side + "Arm_Hand"
            wrist = (root @ armor_rest[hand]).translation
            upper = (root @ armor_rest[side + "Arm_ForeArm1"]).translation
            normal = (root @ armor_rest[side + "Arm_ForeArm3"]).to_3x3().col[0].normalized()
            if normal.dot(wrist - upper) < 0:
                normal.negate()
            channels = {i for i, name in enumerate(weight_names)
                        if name.startswith(side + "Arm_ForeArm") or name == hand}
            watch = [v for v in mesh.verts if sum(v[bind].get(i, 0) for i in channels) > .05]
            watch_set = set(watch)
            edges = [e for e in mesh.edges if all(v in watch_set for v in e.verts)]
            faces = [f for f in mesh.faces if all(v in watch_set for v in f.verts)]
            bmesh.ops.bisect_plane(mesh, geom=watch + edges + faces, dist=1e-5,
                                  plane_co=wrist - 18 * normal, plane_no=normal,
                                  clear_inner=False, clear_outer=True)
        mesh.verts.index_update()
        out_v = np.array([tuple(vertex.co) for vertex in mesh.verts])
        out_f = [tuple(vertex.index for vertex in face.verts) for face in mesh.faces]
        out_uv = [tuple(tuple(corner[uv].uv) for corner in face.loops) for face in mesh.faces]
        out_w = np.array([[vertex[bind].get(i, 0) for i in range(len(weight_names))]
                          for vertex in mesh.verts])
        if out_v.shape != (1529, 3) or len(out_f) != 2662 or sum(len(f) == 4 for f in out_f) != 26:
            raise ValueError("unexpected cuff trim result for the approved body topology")
        return out_v, out_f, out_uv, out_w
    finally:
        mesh.free()
