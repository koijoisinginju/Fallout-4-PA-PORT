"""Blender-side adapter. Call from a locally regenerated worn-pilot build."""
import numpy as np
from mathutils.bvhtree import BVHTree
from elbow import ElbowFillet, ElbowRig

KEY = "Worn Courier | rounded elbow transition"
FITS = (253, 293, 315, 350, 372, 409, 459)
# The accepted v2 needed a single, very local clearance guard around frame 402.5.
# Use a full external collision check before accepting any regenerated animation.
GUARD = tuple(t / 4 for t in range(399 * 4, 406 * 4 + 1))


def _points(mesh):
    raw = np.empty(len(mesh.vertices) * 3, dtype=np.float32)
    mesh.vertices.foreach_get("co", raw)
    return raw.reshape(-1, 3)


def _triangles(mesh):
    mesh.calc_loop_triangles()
    raw = np.empty(len(mesh.loop_triangles) * 3, dtype=np.int32)
    mesh.loop_triangles.foreach_get("vertices", raw)
    return raw.reshape(-1, 3)


def _world_points(obj):
    m = np.array(obj.matrix_world)
    return _points(obj.data) @ m[:3, :3].T + m[:3, 3]


def build_delta(scene, view_layer, body, armature, colliders, *, fit_frames=FITS, guard_frames=GUARD):
    """Compute, but do not install, the accepted relative-key recipe.

    Expect normalized mesh/armature local-space binds with the same root mapping
    as the accepted sequence and linear skinning. Colliders are caller-selected
    objects (inner frame, L/R forearm plates, body plate), not baked geometries.
    The caller must provide the actual worn clip and exact handoff frame mapping.
    """
    import bpy

    if len(colliders) != 4:
        raise ValueError("Pass the four original elbow collision objects")
    skin = [m for m in body.modifiers if m.type == "ARMATURE" and m.object == armature]
    if len(skin) != 1 or skin[0].use_deform_preserve_volume:
        raise ValueError("Expected one native linear armature modifier")
    if not np.allclose(np.array(body.matrix_world), np.array(armature.matrix_world), atol=1e-6):
        raise ValueError("Normalize relative mesh/armature transforms first")
    if body.data.shape_keys and KEY in body.data.shape_keys.key_blocks:
        raise ValueError("Use the uncorrected worn body for generation")
    verts = _points(body.data)
    names = [g.name for g in body.vertex_groups]
    deform = [name for name in names if armature.pose.bones.get(name)]
    cols = {name: i for i, name in enumerate(deform)}
    weights = np.zeros((len(verts), len(deform)))
    sums = np.zeros((len(verts), 2))
    for v in body.data.vertices:
        for group in v.groups:
            name = names[group.group]
            if name in cols:
                weights[v.index, cols[name]] = group.weight
            for side, prefix in enumerate(("LArm_", "RArm_")):
                if name.startswith(prefix) and ("Upper" in name or "Fore" in name):
                    sums[v.index, side] += group.weight
    pivots = np.array([armature.data.bones[side + "Arm_ForeArm1"].head_local[:]
                       for side in ("L", "R")])
    rest = [armature.data.bones[name].matrix_local.inverted() for name in deform]
    rig = ElbowRig(verts, np.asarray([e.vertices[:] for e in body.data.edges]), _triangles(body.data),
                   weights, sums, pivots)
    fillet = ElbowFillet(rig)

    def sample(frame, add_colliders):
        scene.frame_set(int(frame), subframe=frame - int(frame))
        view_layer.update()
        depsgraph = bpy.context.evaluated_depsgraph_get()
        coords = _world_points(body.evaluated_get(depsgraph))
        wr = np.array(body.matrix_world)[:3, :3]
        matrix = np.array([wr @ np.array((armature.pose.bones[n].matrix @ r).to_3x3())
                           for n, r in zip(deform, rest)])
        parts = []
        if add_colliders:
            for part in colliders:
                obj = part.evaluated_get(depsgraph)
                parts.append(BVHTree.FromPolygons(_world_points(obj), _triangles(obj.data), all_triangles=True))
        return frame, coords, matrix, parts

    def contacts(points, triangles, parts):
        body_tree = BVHTree.FromPolygons(points, triangles, all_triangles=True)
        return [set(body_tree.overlap(part)) for part in parts]

    orig_frame, subframe = scene.frame_current, scene.frame_subframe
    try:
        return fillet.build((sample(f, False) for f in fit_frames),
                            (sample(f, True) for f in guard_frames), contacts)
    finally:
        scene.frame_set(orig_frame, subframe=subframe)
        view_layer.update()


def install_shape_key(body, delta, *, times=(252.5, 259., 453., 459.5)):
    """Install on a working copy only; this is not a game mesh export."""
    if tuple(sorted(set(times))) != tuple(times) or len(times) != 4:
        raise ValueError("Expected strictly ordered blend up/down times")
    if delta.shape != (len(body.data.vertices), 3) or not np.isfinite(delta).all():
        raise ValueError("Delta topology does not match bind")
    keys = body.data.shape_keys
    if not keys:
        body.shape_key_add(name="Basis", from_mix=False)
        keys = body.data.shape_keys
    if not keys.use_relative or KEY in keys.key_blocks:
        raise ValueError("Cannot install in this shape-key collection")
    key = body.shape_key_add(name=KEY, from_mix=False)
    key.relative_key = keys.reference_key
    key.slider_min = 0.
    key.slider_max = 1.
    buf = np.empty(delta.size, dtype=np.float32)
    keys.reference_key.data.foreach_get("co", buf)
    key.data.foreach_set("co", (buf.reshape(-1, 3) + delta).astype(np.float32).ravel())
    for frame, value in zip(times, (0., 1., 1., 0.)):
        key.value = value
        key.keyframe_insert(data_path="value", frame=frame, group="Worn Courier elbow fillet")
    for layer in keys.animation_data.action.layers:
        for strip in layer.strips:
            for bag in strip.channelbags:
                for curve in bag.fcurves:
                    if curve.data_path == key.path_from_id("value"):
                        curve.extrapolation = "CONSTANT"
                        for point in curve.keyframe_points:
                            point.interpolation = "BEZIER"
                            point.handle_left_type = point.handle_right_type = "AUTO_CLAMPED"
    return key
