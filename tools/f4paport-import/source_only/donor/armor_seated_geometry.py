"""Offline F4PAPORT seated-surface reconstruction from installed donor assets.

This generates evaluated armor-space geometry for comparison and for a future
animated runtime representation. It does not edit a prepared package.
"""
from mathutils import Matrix, Quaternion, Vector
from mathutils.kdtree import KDTree
import numpy as np

from armor_donors import exterior_surfaces, furniture_mounts
from prepare_inputs import FURN, PA, read_gnrl
from verify_donors import load_decoder


def _world(rig, clip=None, index=0):
    tracks = dict(zip(clip.track_to_bone_indices, clip.tracks)) if clip else {}
    worlds = []
    for i, ref in enumerate(rig.reference_pose):
        if i in tracks:
            t, q, s = (getattr(tracks[i], name)[index]
                       for name in ("translations", "rotations", "scales"))
        else:
            t, q, s = ref.translation, ref.rotation, ref.scale
        x, y, z, w = q
        matrix = Matrix.LocRotScale(Vector(t), Quaternion((w, x, y, z)), Vector(s))
        parent = rig.parents[i]
        worlds.append(worlds[parent] @ matrix if parent >= 0 else matrix)
    return dict(zip(map(str.casefold, rig.bones), worlds))


def _rows(shape):
    groups = {bone.casefold(): ([], []) for bone in shape["skin_to_bone"]}
    for i, weights in enumerate(shape["weights"]):
        for bone, weight in weights:
            ids, vals = groups[bone.casefold()]
            ids.append(i)
            vals.append(weight)
    return {bone: (np.array(ids, dtype=np.intp), np.array(vals, dtype=np.float64))
            for bone, (ids, vals) in groups.items()}


def _binds(shape):
    result = {}
    for bone, (t, r, s) in shape["skin_to_bone"].items():
        mat = np.eye(4)
        mat[:3, :3] = np.asarray(r)*s
        mat[:3, 3] = t
        result[bone.casefold()] = mat
    return result


def _skin(points, rows, matrices):
    out = np.zeros_like(points, dtype=np.float64)
    for bone, (ids, w) in rows.items():
        m = matrices[bone]
        out[ids] += ((points[ids] @ m[:3, :3].T) + m[:3, 3])*w[:, None]
    return out


def _weight(shape, bone):
    return np.asarray([sum(value for name, value in row if name.casefold() == bone)
                       for row in shape["weights"]])


def _rigid(reference, current):
    a, b = reference.mean(0), current.mean(0)
    u, _, vt = np.linalg.svd((reference-a).T @ (current-b))
    if np.linalg.det(u @ vt) < 0:
        vt[-1] *= -1
    return a, b, u @ vt


def _frame_map(furniture, worn):
    tree = KDTree(len(worn["positions"]))
    for i, point in enumerate(worn["positions"]):
        tree.insert(Vector(point), i)
    tree.balance()
    uv, ns = np.array(worn["uv"]), np.array(worn["normals"])
    result, errors = [], []
    for i, point in enumerate(furniture["positions"]):
        hits = tree.find_range(Vector(point), .003) or [tree.find(Vector(point))]
        match = min(hits, key=lambda h: h[2] +
                    .09*np.linalg.norm(np.asarray(furniture["uv"][i])-uv[h[1]]) +
                    .035*np.linalg.norm(np.asarray(furniture["normals"][i])-ns[h[1]]))
        result.append(match[1])
        errors.append(match[2])
    if np.percentile(errors, 99) >= .02:
        raise ValueError(f"Stock inner-frame correspondence changed: p99={np.percentile(errors, 99):.3f}")
    return np.array(result, dtype=np.intp)


def seated_surfaces(fo4_data, addon, scratch, idle_indices, *, preview_cycle=False):
    """Reconstruct closed-entry geometry and the approved seated armor-only mount."""
    outside = exterior_surfaces(fo4_data, addon, scratch)
    inner = exterior_surfaces(fo4_data, addon, scratch, inner=True)
    worn, = inner["frame"]
    furniture, = inner["furniture"]
    mapping = _frame_map(furniture, worn)
    paths = [f"{FURN}/characterassets/skeleton.hkx", f"{PA}/characterassets/skeleton.hkx",
             f"{FURN}/animations/enterfromstand.hkx", f"{PA}/animations/mt/idle.hkx"]
    if preview_cycle:
        paths += [f"{FURN}/animations/exittostand.hkx", f"{PA}/animations/mt/walkforward.hkx"]
    assets = dict(read_gnrl(fo4_data / "Fallout4 - Animations.ba2", paths))
    hk = load_decoder(addon)
    fr, ar = [hk._parse_skeleton_hkx(assets[name]) for name in paths[:2]]
    entry, idle = [hk._parse_animation_hkx(assets[name]) for name in paths[2:4]]
    f_close = _world(fr, entry, entry.num_frames-1)
    rest = _world(ar)
    idle0 = _world(ar, idle, 0)
    native_mounts = furniture_mounts(fo4_data, addon, outside)
    authored_rear_local = f_close["pelvis"].inverted() @ f_close["pelvis_armor"]
    closed, rebased = {}, {}
    all_outer = [shape for shapes in outside.values() for shape in shapes]
    for shape in [*all_outer, worn, furniture]:
        is_furniture = shape is furniture
        label = "Furniture" if is_furniture else "Worn frame" if shape is worn else shape["name"]
        v = np.asarray(shape["positions"])
        rows, bind = _rows(shape), _binds(shape)
        if shape is not worn:
            source = ({bone: f_close[bone] for bone in rows} if is_furniture
                      else {bone: f_close[native_mounts[bone][0]] @ native_mounts[bone][1] for bone in rows})
            closed[label] = _skin(v, rows, {b: np.asarray(source[b]) @ bind[b] for b in rows})
        if not is_furniture:
            pose = _skin(v, rows, {b: np.asarray(idle0[b]) @ bind[b] for b in rows})
            skin_matrix = np.zeros((len(v), 4, 4))
            for b, (ix, w) in rows.items():
                skin_matrix[ix] += w[:, None, None]*np.asarray(idle0[b] @ rest[b].inverted())
            rebound = np.linalg.solve(skin_matrix[:, :3, :3],
                                      (pose-skin_matrix[:, :3, 3])[..., None])[..., 0]
            rebased[label] = (rebound, rows)
    frame0 = closed["Furniture"]
    correction_strength = np.zeros(len(frame0))
    for side in ("l", "r"):
        h = np.clip((frame0[:, 2]-56)/12, 0, 1)
        correction_strength += (_weight(furniture, side+"leg_thigh")
                              + _weight(furniture, side+"leg_calf") * h*h*(3-2*h))
    correction_strength = np.clip(correction_strength, 0, 1)
    body = next(shape for shape in all_outer if shape["name"] == "PA_T45_Body:0")
    pelvis_mask = _weight(body, "pelvis_armor") > .98
    lower = {}
    for side in ("l", "r"):
        name = f"PA_T45_{side.upper()}Leg:2"
        skin = next(shape for shape in all_outer if shape["name"] == name)
        lower[name] = _weight(skin, side+"leg_thigh") > .98
        if lower[name].sum() != 130:
            raise ValueError(f"{name}: cannot identify the closed plate's rigid island")
    # Restore the earlier right outer mount for seam vertices that are weighted
    # to the thigh but are not in the pure 130-vertex rigid correction island.
    right = next(shape for shape in all_outer if shape["name"] == "PA_T45_RLeg:2")
    right_name = right["name"]
    right_thigh = _weight(right, "rleg_thigh")
    # The kneecaps use the earlier f258 reference against each calf, independently
    # of the exterior plate and the interior thigh corrections.
    f258 = _world(fr, entry, 242)
    knees = {}
    for side in ("l", "r"):
        name = f"PA_T45_{side.upper()}Leg:2"
        shape = next(shape for shape in all_outer if shape["name"] == name)
        calf = _weight(shape, side+"leg_calf") > .98
        cap = _weight(shape, side+"leg_calf_armor2")
        mounts = {n: np.asarray(f258[native_mounts[n][0]] @ native_mounts[n][1]) @ inv
                  for n, inv in _binds(shape).items()}
        ref = _skin(np.asarray(shape["positions"]), _rows(shape), mounts)
        knees[name] = (calf, cap, ref)

    def evaluate(world):
        matrices = {b: np.asarray(world[b] @ rest[b].inverted()) for b in rest}
        geo = {name: _skin(v, rows, matrices) for name, (v, rows) in rebased.items()}
        geo["Furniture"] = geo.pop("Worn frame")[mapping]
        return geo

    def ease(t):
        t = min(1., max(0., t))
        return t*t*(3.-2.*t)

    def blend(a, b, t):
        return {name: v+(b[name]-v)*t for name, v in a.items()}

    def correct_knees(geo, strength):
        for name, (calf, cap, ref) in knees.items():
            skin = geo[name]
            ca, cb, cr = _rigid(ref[calf], skin[calf])
            guide = (ref-ca)@cr+cb
            cap_pure = cap > .98
            ka,kb,kr = _rigid(skin[cap_pure],guide[cap_pure])
            q = Quaternion().slerp(Matrix(kr.T.tolist()).to_quaternion(),strength)
            chosen = cap > 0
            skin[chosen] += (((skin[chosen]-ka)@np.array(q.to_matrix()).T+ka+
                             strength*(kb-ka))-skin[chosen])*cap[chosen,None]
        return geo

    def correct_mounts(geo, strength):
        a, b, rot = _rigid(closed[body["name"]][pelvis_mask], geo[body["name"]][pelvis_mask])
        frame = geo["Furniture"]
        frame += ((frame0-a)@rot+b-frame)*correction_strength[:,None]*strength
        for name, mask in lower.items():
            points = geo[name][mask]
            goal = (closed[name][mask]-a)@rot+b
            c, d, rt = _rigid(points,goal)
            q = Quaternion().slerp(Matrix(rt.T.tolist()).to_quaternion(),strength)
            geo[name][mask] = ((points-c)@np.array(q.to_matrix()).T+c+
                               strength*(d-c)) if strength < 1 else goal
        return geo

    def old_corrections(geo,t):
        a,b,rot = _rigid(closed[body["name"]][pelvis_mask],geo[body["name"]][pelvis_mask])
        source = geo[right_name]
        c,d,rt = _rigid(closed[right_name][lower[right_name]],source[lower[right_name]])
        cor = Quaternion().slerp(Matrix((rt.T@rot).T.tolist()).to_quaternion(),t)
        dest = (c-a)@rot+b
        has_thigh = right_thigh > 0
        source[has_thigh] += (((source[has_thigh]-d)@np.array(cor.to_matrix()).T+d+
                              t*(dest-d))-source[has_thigh])*right_thigh[has_thigh,None]
        return correct_knees(geo,t)

    if preview_cycle:
        exit_clip, walk = [hk._parse_animation_hkx(assets[name]) for name in paths[4:]]
        if walk.num_frames != 49:
            raise ValueError(f"Unexpected stock walk sample count: {walk.num_frames}")
        open_world = _world(fr, exit_clip)
        open_pose = {}
        for shape in [*all_outer,furniture]:
            is_frame = shape is furniture
            rows, bind = _rows(shape), _binds(shape)
            world = (open_world if is_frame else
                {n: open_world[native_mounts[n][0]]@native_mounts[n][1] for n in rows})
            open_pose["Furniture" if is_frame else shape["name"]] = _skin(
                np.asarray(shape["positions"]), rows, {n: np.asarray(world[n])@bind[n] for n in rows})

        def idle_at(i):
            world = _world(ar,idle,min(i,idle.num_frames-1))
            world["pelvis_armor"] = world["pelvis"]@authored_rear_local
            return evaluate(world)

        settle = idle_at(13)
        last = idle_at(61)
        root = ar.bones[0].casefold()
        drift = _world(ar,walk,48)[root].translation - _world(ar,walk,0)[root].translation
        drift.z = 0

        def walking(i):
            world = _world(ar,walk,i)
            for mat in world.values():
                mat.translation -= drift*(i/48)
            return correct_knees(evaluate(world),1.)

        frames = {}
        for f in idle_indices:
            if f == 267:
                geo = blend(closed,closed,0.)
            elif 268 <= f <= 328:
                geo = blend(closed,settle,ease((f-267)/13)) if f <= 280 else idle_at(f-267)
                geo = old_corrections(geo,ease((f-267)/13)*ease((342-f)/13))
            elif 329 <= f <= 338:
                geo = blend(old_corrections(idle_at(61),1.), walking(0),ease((f-328)/10))
            elif 339 <= f <= 434:
                geo = walking((f-339)%48)
            elif 435 <= f <= 444:
                geo = blend(walking(47),old_corrections(idle_at(61),1.),ease((f-434)/10))
            elif 445 <= f <= 457:
                geo = blend(last,open_pose,ease((f-444)/13))
                geo = old_corrections(geo,ease((f-383)/13)*ease((458-f)/13))
            elif f == 458:
                geo = open_pose
            else:
                raise ValueError(f"Unsupported closed armor preview frame {f}")
            strength = (ease((f-267)/8)*ease((338-f)/10) if 268 <= f < 338 else
                        ease((f-434)/8)*ease((457-f)/12) if 435 <= f < 457 else 0.)
            frames[f] = correct_mounts(geo,strength) if strength else geo
        return closed, frames, lower, correction_strength

    frames = {}
    for index in idle_indices:
        world = _world(ar, idle, min(index, idle.num_frames-1))
        world["pelvis_armor"] = world["pelvis"] @ authored_rear_local
        frames[index] = correct_mounts(old_corrections(evaluate(world),1.),1.)
    return closed, frames, lower, correction_strength
