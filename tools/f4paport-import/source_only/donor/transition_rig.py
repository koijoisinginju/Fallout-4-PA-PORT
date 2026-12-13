"""Generate the approved fixed-length transition rest axes from the two games.

This writes a local rig donor only. Do not select it for play without the matching
retargeted KF, skin bind compensation, and verified transition pose handoffs.
"""
from ctypes import byref
from importlib import import_module

from mathutils import Matrix, Vector

from paired_v35 import glob, hierarchy
from prepare_inputs import HUMAN, read_gnrl
from stock_pose_audit import decode, donor_world, map_bones
from verify_donors import load_decoder


def transition_rig(fo4_data, addon, tool, stock, output):
    if output.exists() or output.resolve() == stock.resolve():
        raise ValueError("The transition skeleton must be generated as a new file")
    reader = load_decoder(addon)
    entry = f"{HUMAN}/characterassets/skeleton.hkx"
    blob, = (data for _, data in read_gnrl(fo4_data/"Fallout4 - Animations.ba2", [entry]))
    donor = reader._parse_skeleton_hkx(blob)
    source = donor_world(donor)
    bone_map = hierarchy(decode(tool, stock), "Bip01")
    rest = glob(bone_map, {})
    mapping = map_bones(rest, source)
    for side in "LR":
        for native, original in ((f"{side}UpArmTwistBone", f"{side}Arm_UpperTwist1"),
                                 (f"{side} ForeTwist", f"{side}Arm_ForeArm2")):
            name = "Bip01 " + native
            if name in rest and original in source:
                mapping[name] = original
    def matrices(poses):
        return {n: Matrix.Translation(t) @ q.to_matrix().to_4x4() for n, (t,q) in poses.items()}
    original = matrices(rest)
    desired = {n: matrix.copy() for n, matrix in original.items()}
    for n, h in mapping.items():
        desired[n] = source[h][1].to_matrix().to_4x4()
        desired[n].translation = original[n].translation
    pyn = import_module("_t45_local_decoder.pyn.pynifly")
    structs = import_module("_t45_local_decoder.pyn.structs")
    pyn.NifFile.Load(str(addon/"NiflyDLL.dll"))
    with pyn.NifFile(str(stock)) as nif:
        for name, matrix in desired.items():
            parent = bone_map[name][0]
            local = desired[parent].inverted() @ matrix if parent is not None else matrix
            t, r, s = local.decompose()
            buf = structs.TransformBuf()
            buf.store(t,r.to_matrix(),s)
            node = nif.nodes[name]
            node.transform = buf
            pyn.nifly.setBlock(nif._handle, node.id, byref(node.properties))
        nif.filepath = str(output)
        nif.save()
    new = matrices(glob(hierarchy(decode(tool, output),"Bip01"),{}))
    if new.keys() != original.keys():
        raise ValueError("Transition rig changed the stock joint identities")
    worst = max((new[n].translation-original[n].translation).length for n in new)
    if worst > 1e-4:
        raise ValueError(f"Transition rig changed a stock joint position: {worst:.6g} units")
    error = max(min(a, abs(6.283185307179586-a)) for a in
                (new[n].to_quaternion().rotation_difference(desired[n].to_quaternion()).angle for n in desired))
    if error > 1e-4:
        raise ValueError(f"Transition rig changed an authored rest axis: {error:.6g} rad")
    return {n: original[n].inverted() @ desired[n] for n in desired}



def adapt_kf_axes(stock_clip, output, tool, parents, changes):
    """Re-express an existing clip in the regenerated transition rest basis.

    Retains times, root motion and all poses as interpreted on the old rig.
    Does not invent the later approved IK pose changes.
    """
    import struct
    from mathutils import Quaternion
    from kf_linear_blocks import _header, _read_linear, _write_linear

    if output.exists() or output.resolve() == stock_clip.resolve():
        raise ValueError("Adapted clip must use a new staging path")
    blocks = decode(tool, stock_clip)
    seqs = [b["fields"] for b in blocks if b["type"] == "NiControllerSequence"]
    if len(seqs) != 1 or seqs[0]["name"] not in ("NVFT45Enter01", "NVFT45Exit01"):
        raise ValueError("Not an F4PAPORT entry or exit KF")
    raw = stock_clip.read_bytes()
    sizes = [b["size"] for b in blocks]
    _, start = _header(raw, sizes)
    offsets = []
    at = start
    for size in sizes:
        offsets.append(at)
        at += size
    payload = bytearray(raw)
    axes = {n: matrix.to_quaternion().normalized() for n, matrix in changes.items()}
    if any(matrix.translation.length > 1e-4 for matrix in changes.values()):
        raise ValueError("This adapter changes joint axes, not joint distances")
    edited = set()

    def get(index):
        return raw[offsets[index]:offsets[index]+sizes[index]]

    def put(index, data):
        if index in edited or len(data) != sizes[index]:
            raise ValueError("Shared or resized transition interpolation block")
        edited.add(index)
        payload[offsets[index]:offsets[index]+sizes[index]] = data

    for t in seqs[0]["controlled_blocks"]:
        bone = t["node_name"]
        if bone not in parents:
            continue
        before = axes.get(parents[bone], Quaternion()).inverted()
        after = axes.get(bone, Quaternion())

        def trans(x):
            return tuple(before @ Vector(x))

        def rot(q):
            return tuple((before @ Quaternion(q) @ after).normalized())

        i = t["interpolator"]
        if blocks[i]["type"] != "NiTransformInterpolator" or sizes[i] != 36:
            raise ValueError(f"Unsupported transition interpolator: {bone}")
        row = struct.unpack("<8fi", get(i))
        index = row[-1]
        put(i, struct.pack("<8fi", *trans(row[:3]), *rot(row[3:7]), row[7], index))
        if index >= 0:
            if blocks[index]["type"] != "NiTransformData":
                raise ValueError(f"Unsupported transition keys on {bone}")
            keys = _read_linear(get(index))
            keys["translation"] = [(r[0], *trans(r[1:])) for r in keys["translation"]]
            new_rot = []
            for r in keys["rotation"]:
                q = Quaternion(rot(r[1:]))
                if new_rot:
                    q.make_compatible(Quaternion(new_rot[-1][1:]))
                new_rot.append((r[0], *q))
            keys["rotation"] = new_rot
            put(index, _write_linear(keys))
    output.write_bytes(payload)
    checked = decode(tool, output)
    if any(a != b for i,(a,b) in enumerate(zip(blocks, checked, strict=True)) if i not in edited):
        raise ValueError("Adapted transition changed animation identity or an unrelated block")
