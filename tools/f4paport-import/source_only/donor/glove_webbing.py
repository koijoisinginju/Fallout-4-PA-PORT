"""Authored exit-only Pip-Boy glove webbing correction.

The caller supplies newly evaluated glove positions and transition joints in
the reference actor's coordinate system. No approved vertex positions are data.
"""
from mathutils import Vector
import numpy as np

# Scene indices before the 116-sample walk insert. Runtime time is relative
# to the start of the active transition, not to the Blender scene.
SCENE_EXIT_START = 342
ACTIVE_START = 357 - SCENE_EXIT_START
CURL_ON = 373 - SCENE_EXIT_START
CURL_OFF = 409 - SCENE_EXIT_START
PATCH = ((48, 49, 50, .31), (249, 141, 17, .32))
TRIANGLES = ((48, 49, 50), (249, 251, 141))


def _ease(value):
    t = max(0, min(1, value))
    return t*t*(3-2*t)


def _curl(joints):
    angles = []
    for i in (1, 2, 3):
        a, b, c = (joints[f"Bip01 L Finger{i}{j}"] for j in ("", "1", "2"))
        angles.append((b-a).angle(c-b))
    return sum(angles)/len(angles)


def exit_webbing(positions, joints, hands, triangles):
    """Return sparse posed offsets indexed by exit sample and glove vertex."""
    topology = {frozenset(t) for t in triangles}
    if not all(frozenset(t) in topology for t in TRIANGLES):
        raise ValueError("Left pip-boy glove topology differs from the approved stock glove")
    on, off = _curl(joints[CURL_ON]), _curl(joints[CURL_OFF])
    if on <= off+.03:
        raise ValueError("Glove curl reference is not the approved exit motion")
    inside = hands[CURL_ON].inverted() @ Vector((1, .18, -.08)).normalized()
    rows = {}
    for frame in range(ACTIVE_START+1, CURL_OFF):
        u = (_ease((_curl(joints[frame])-off)/(on-off)) *
             _ease((frame-ACTIVE_START)/9) * _ease((CURL_OFF-frame)/14))
        if u <= 1e-6:
            continue
        recess = hands[frame] @ inside
        vtx = positions[frame]
        edits = {}
        for i, p, q, depth in PATCH:
            towards = ((Vector(vtx[p])+Vector(vtx[q]))*.5-Vector(vtx[i])).normalized()
            edit = (recess*depth+towards*1.15)*u
            edits[i] = tuple(edit)
        rows[frame] = edits
    return rows


def bind_space_offsets(posed_offsets, weighted_skin_matrices):
    """Convert each posed XYZ correction into pre-skin geometry space.

    A skinned GPU mesh receives this delta before skinning, so a world-space
    direction cannot be written directly into a NIF morph vector.
    """
    result = {}
    for sample, offsets in posed_offsets.items():
        local = {}
        for vertex, d in offsets.items():
            matrix = np.asarray(weighted_skin_matrices[sample][vertex], dtype=np.float64)
            bound = np.linalg.solve(matrix[:3, :3], d)
            if not np.allclose(matrix[:3, :3]@bound, d, rtol=0, atol=1e-8):
                raise ValueError(f"Unstable glove inverse skin at {sample}:{vertex}")
            local[vertex] = tuple(map(float, bound))
        result[sample] = local
    return result
