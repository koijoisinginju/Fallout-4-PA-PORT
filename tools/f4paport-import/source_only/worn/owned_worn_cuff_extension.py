"""Owned-game forearm cuff trim. No private scene or sampled mesh data input.

Copyright (C) 2026 F4PAPORT contributors
SPDX-License-Identifier: GPL-3.0-or-later
"""
from math import isfinite, sqrt

# Authoring dimension: leave this much distal ForeArm1 axis before the elbow.
# This mirrored nominal cut approximates the older approved manual trim; it is
# not the current f253 numerical gate, a saved mesh, or a new clothing layer.
ELBOW_INSET = 7.5


def _unit(vector):
    length = sqrt(sum(x * x for x in vector))
    if not isfinite(length) or length < 1e-9:
        raise ValueError("Degenerate native cuff normal")
    return tuple(x / length for x in vector)


def extend_stock_cuffs(stock, *, indices, vertices, faces, uv, normals, weights, upper_binds):
    """Clip only the adjoining stock faces; keep all native stock triangles."""
    positions, tex, nr, skin = map(list, (stock["positions"], stock["uv"],
                                        stock["normals"], stock["weights"]))
    triangles = list(stock["triangles"])
    polygons = list(triangles)
    binds = dict(stock["skin_to_bone"])
    if len(indices) != 72 or len(set(indices)) != 72:
        raise ValueError("Expected the verified native cuff source indices")
    stock_remap = {i: j for j, i in enumerate(indices)}
    for rail in stock["skin_to_bone"]:
        upper = rail.replace("ForeArm1", "UpperArm")
        binds[upper] = upper_binds[upper]
        start_vertices, start_faces = len(positions), len(triangles)
        original = {i for i in indices if weights[i].get(rail) == 1.0}
        original_faces = [f for f in faces if set(f) <= original]
        edge_use = {}
        for f in original_faces:
            for a, b in zip(f, f[1:] + f[:1]):
                key = tuple(sorted((a, b)))
                edge_use[key] = edge_use.get(key, 0) + 1
        boundary = {i for e, used in edge_use.items() if used == 1 for i in e}
        neighbours = []
        for f in faces:
            a = set(f) & original
            b = set(f) - original
            if (a and b and a <= boundary
                    and all({j for j, w in weights[i].items() if w} == {rail, upper}
                            for i in b)):
                neighbours.append(f)
        if len(neighbours) != 16:
            raise ValueError(f"Unexpected authentic elbow cuff flank for {rail}")
        t, r, s = binds[rail]

        def signed(i):
            return t[0] + s * sum(x * y for x, y in zip(r[0], vertices[i])) - ELBOW_INSET

        edge_points = {}

        def split(a, b):
            if (signed(a) > 0) == (signed(b) > 0):
                raise ValueError("Native cuff cut does not cross the intended edge")
            key = tuple(sorted((a, b)))
            if key not in edge_points:
                a, b = key
                u = signed(a) / (signed(a) - signed(b))
                def lerp(vals):
                    return tuple((1 - u) * x + u * y for x, y in zip(vals[a], vals[b]))
                edge_points[key] = len(positions)
                positions.append(lerp(vertices))
                v = lerp(uv)
                tex.append((v[0], 1.0 - v[1]))
                nr.append(_unit(lerp(normals)))
                w = tuple((j, (1-u)*weights[a].get(j,0.)+u*weights[b].get(j,0.))
                          for j in (rail, upper))
                total = sum(v for _, v in w)
                if not .99 <= total <= 1.01 or any(not 0 < v < 1 for _,v in w):
                    raise ValueError(f"Invalid interpolated cuff skin for {rail}")
                skin.append(tuple((j, v/total) for j,v in w))
            return edge_points[key]

        for triangle in neighbours:
            if any((signed(i) > 0) != (i in original) or abs(signed(i)) <= .001
                   for i in triangle):
                raise ValueError(f"Cuff cut misses the authentic elbow-side boundary for {rail}")
            contour = []
            for a, b in zip(triangle[-1:] + triangle[:-1], triangle):
                if (a in original) != (b in original):
                    contour.append(split(a, b))
                if b in original:
                    contour.append(stock_remap[b])
            if len(contour) not in (3, 4) or len(set(contour)) != len(contour):
                raise ValueError("Degenerate clipped cuff face")
            if len(contour) == 4:
                # Triangulate the clipped face with the closing diagonal
                # (second to fourth vertex on its original winding).
                contour = contour[1:] + contour[:1]
            polygons.append(tuple(contour))
            triangles.extend(tuple((contour[0],contour[k],contour[k+1]))
                             for k in range(1,len(contour)-1))
        if (len(positions) - start_vertices, len(triangles) - start_faces) != (17,24):
            raise ValueError(f"Unexpected clipped cuff topology for {rail}")
    return dict(stock, name="native forearm cuff with trimmed elbow ends",
                positions=tuple(positions), triangles=tuple(triangles),
                polygons=tuple(polygons), uv=tuple(tex),
                normals=tuple(nr), weights=tuple(skin), skin_to_bone=binds)

