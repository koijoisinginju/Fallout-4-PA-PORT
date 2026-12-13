"""Read the stock exterior F4PAPORT donor skins from the player's FO4 BA2.

Returns only in-memory meshes in the source NIF coordinate system. This is
the donor stage, not the fitted runtime exporter or the scene comparator.
"""
from importlib import import_module
from pathlib import Path
from tempfile import TemporaryDirectory

from prepare_inputs import read_gnrl
from verify_donors import load_decoder

PARTS = ("body", "helmet", "larm", "lleg", "rarm", "rleg")
ROOT = "meshes/actors/powerarmor/characterassets/mods"


def exterior_surfaces(fo4_data, addon, scratch, *, inner=False):
    """Recover stock topology, skin influences, and inverse binds without a cache."""
    load_decoder(addon)
    nif = import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon / "NiflyDLL.dll"))
    archive = fo4_data / "Fallout4 - Meshes.ba2"
    names = ({f"{ROOT.removesuffix('/mods')}/frame.nif": "frame",
              "meshes/furniture/powerarmor/characterassets/powerarmorfurniture.nif": "furniture"}
             if inner else {f"{ROOT}/pa_t45_{part}.nif": part for part in PARTS})
    result = {}
    with TemporaryDirectory(prefix="f4pa-shell-", dir=scratch) as directory:
        temporary = Path(directory) / "donor.nif"
        for entry, data in read_gnrl(archive, names):
            temporary.write_bytes(data)
            with nif.NifFile(str(temporary)) as model:
                shapes = []
                for shape in model.shapes:
                    if "_DECAL" in shape.name.upper() or (inner and not shape.name.startswith("PAFrame")):
                        continue
                    points = tuple(map(tuple, shape.verts))
                    triangles = tuple(map(tuple, shape.tris))
                    bones = tuple(shape.bone_names)
                    if not points or not triangles or not bones:
                        raise ValueError(f"{entry}: incomplete exterior skin {shape.name}")
                    weights = [[] for _ in points]
                    bind = {}
                    for bone in bones:
                        inverse = shape.get_shape_skin_to_bone(bone)
                        bind[bone] = (tuple(inverse.translation),
                                      tuple(tuple(row) for row in inverse.rotation), float(inverse.scale))
                        for index, weight in shape.bone_weights[bone]:
                            if weight > 0:
                                weights[index].append((bone, weight))
                    total = tuple(sum(weight for _, weight in point) for point in weights)
                    if any(not 1 <= len(influences) <= 4 or not value > 0
                           for influences, value in zip(weights, total)):
                        raise ValueError(f"{entry}: invalid influences on {shape.name}")
                    shapes.append({
                        "name": shape.name, "positions": points, "triangles": triangles,
                        "uv": tuple(map(tuple, shape.uvs)),
                        "normals": tuple(map(tuple, shape.normals)),
                        "skin_to_bone": bind,
                        "weights": tuple(tuple((bone, weight / value) for bone, weight in row)
                                         for row, value in zip(weights, total)),
                    })
                if not shapes:
                    raise ValueError(f"{entry}: no exterior skins")
                result[names[entry]] = tuple(shapes)
    if set(result) != set(names.values()):
        raise ValueError(f"{archive}: missing exterior donors: {sorted(set(names.values()) - set(result))}")
    return result




def furniture_mounts(fo4_data, addon, surfaces, available=None):
    """Map each exterior bone to a frame anchor and a fixed local mount.

    Keep each original exterior influence separate even when two bones
    share an anchor. The runtime exporter must retain the mount as a child
    so differing inverse binds are not flattened into one influence.
    """
    from mathutils import Matrix, Quaternion, Vector
    from prepare_inputs import FURN, PA

    entries = [f"{branch}/characterassets/skeleton.hkx" for branch in (FURN, PA)]
    assets = dict(read_gnrl(fo4_data / "Fallout4 - Animations.ba2", entries))
    hk = load_decoder(addon)
    rigs = [hk._parse_skeleton_hkx(assets[entry]) for entry in entries]
    if any(rig is None for rig in rigs):
        raise ValueError("F4PAPORT donor skeleton could not be decoded")

    def rest_world(rig):
        parents = dict(zip(map(str.casefold, rig.bones), rig.parents))
        locals_ = {}
        for name, pose in zip(rig.bones, rig.reference_pose):
            x, y, z, w = pose.rotation
            locals_[name.casefold()] = Matrix.LocRotScale(
                Vector(pose.translation), Quaternion((w, x, y, z)), Vector(pose.scale))
        world = {}

        def visit(name):
            if name not in world:
                i = parents[name]
                world[name] = visit(rig.bones[i].casefold()) @ locals_[name] if i >= 0 else locals_[name]
            return world[name]

        return {name: visit(name) for name in locals_}, parents

    (frame, _), (armor, parents) = map(rest_world, rigs)
    influences = {bone.casefold() for shapes in surfaces.values()
                  for shape in shapes for bone in shape["skin_to_bone"]}
    exported = set(frame) if available is None else {name.casefold() for name in available}
    anchors = {}
    for bone in sorted(influences):
        if bone not in armor:
            raise ValueError(f"Exterior armor bone {bone} has no original armor bind")
        ancestor = bone
        while ancestor not in frame or ancestor not in exported:
            parent = parents[ancestor]
            if parent < 0:
                raise ValueError(f"Exterior armor bone {bone} has no furniture anchor")
            ancestor = rigs[1].bones[parent].casefold()
        anchors[bone] = (ancestor, frame[ancestor].inverted() @ armor[bone])
    return anchors




def append_exterior_geometry(frame_path, output, surfaces, mounts, scale, *, texture_dir=None):
    """Export the stock mounted skins to a new NIF; do not replace the input.

    This is the geometry stage. Texture material conversion and the approved
    seat/idle/unseat corrective tracks are separate from this operation.
    """
    from mathutils import Matrix, Vector

    if output.exists() or output.resolve() == frame_path.resolve():
        raise ValueError("The exterior geometry output must be a new file")
    nif = import_module("_t45_local_decoder.pyn.pynifly")
    structs = import_module("_t45_local_decoder.pyn.structs")

    def buffer(matrix):
        t, q, xyz = matrix.decompose()
        buf = structs.TransformBuf()
        buf.store(t * scale, q.to_matrix(), xyz)
        return buf

    with nif.NifFile(str(frame_path)) as frame:
        parents = {name[4:].casefold(): node for name, node in frame.nodes.items()
                   if name.startswith("T45_")}
        mounted = {}
        for name, (anchor, pose) in mounts.items():
            if anchor not in parents:
                raise ValueError(f"Missing frame anchor {anchor} for exterior mount {name}")
            mounted[name] = frame.add_node(f"NVFPA_Mount_{name}", buffer(pose), parents[anchor])
        for part, shapes in surfaces.items():
            for source in shapes:
                shape = frame.createShapeFromData(source["name"],
                    [tuple(Vector(p) * scale) for p in source["positions"]],
                    source["triangles"], source["uv"], source["normals"])
                shape.skin()
                shape.demote_skin_instance()
                shape.set_global_to_skin(structs.TransformBuf())
                if texture_dir is not None and source["name"] != "HelmetNeck001:0":
                    role = ("leg" if part.endswith("leg") or source["name"] == "PA_T45_Helmet:2"
                            else "arm" if part.endswith("arm") else part)
                    for slot, kind in ((0, "d"), (1, "n")):
                        filename = f"{role}_{kind}.dds"
                        if not (texture_dir / filename).is_file():
                            raise ValueError(f"Missing converted F4PAPORT material: {filename}")
                        nif.nifly.setShaderTextureSlot(frame._handle, shape._handle, slot,
                            f"textures/F4PAPORT/armor/{filename}".encode("ascii"))
                by_bone = {name: [] for name in source["skin_to_bone"]}
                for i, influences in enumerate(source["weights"]):
                    for bone, weight in influences:
                        by_bone[bone].append((i, weight))
                # Creating or extending NiSkinData resets previously written vertex
                # weights. Bind every bone first, then write all matrices and weights.
                for bone, weighted in by_bone.items():
                    if weighted:
                        mount = mounted[bone.casefold()]
                        shape.add_bone(mount.name, mount.transform, mount.parent.name)
                for bone, (xyz, rot, stretch) in source["skin_to_bone"].items():
                    mount = mounted[bone.casefold()]
                    if not by_bone[bone]:
                        continue
                    inv = Matrix(rot).to_4x4()
                    inv.translation = Vector(xyz)
                    for row in range(3):
                        for column in range(3):
                            inv[row][column] *= stretch
                    shape.set_skin_to_bone_xform(mount.name, buffer(inv))
                    shape.setShapeWeights(mount.name, by_bone[bone])
        frame.filepath = str(output)
        frame.save()
    # Read the emitted skin again. A mesh block and bone list can survive
    # serialization even when all but the final bone weights were dropped.
    expected = {source["name"]: source for shapes in surfaces.values() for source in shapes}
    with nif.NifFile(str(output)) as reloaded:
        for shape in reloaded.shapes:
            if shape.name not in expected:
                continue
            source = expected.pop(shape.name)
            weights = [{} for _ in source["weights"]]
            for bone in shape.bone_names:
                if not bone.startswith("NVFPA_Mount_"):
                    raise ValueError(f"{shape.name}: wrong exterior bone {bone}")
                key = bone.removeprefix("NVFPA_Mount_").casefold()
                for index, value in shape.bone_weights[bone]:
                    if value > 0:
                        if not 0 <= index < len(weights):
                            raise ValueError(f"{shape.name}: exterior weight index {index} out of range")
                        weights[index][key] = value
            for i, (observed, row) in enumerate(zip(weights, source["weights"])):
                want = {bone.casefold(): value for bone, value in row}
                if (observed.keys() != want.keys()
                        or any(abs(observed[k]-value) > 2e-6 for k, value in want.items())):
                    raise ValueError(f"{shape.name}: changed exterior skin weights at vertex {i}")
        if expected:
            raise ValueError(f"Missing exterior meshes after export: {', '.join(sorted(expected))}")
