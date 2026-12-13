"""Build the raw articulated frame donor, before later geometry/placement corrections.

Run with Blender's Python for mathutils. Requires local PyNifly 30.3.0.
Only the named stock mesh/HKX files and previously generated stock FNV template are inputs.
The staged frame is intentionally not written at the runtime's T45StockFrame.nif path.
"""
import argparse
import json
import struct
import subprocess
from collections import defaultdict
from importlib import import_module
from pathlib import Path
from tempfile import NamedTemporaryFile
import sys

sys.dont_write_bytecode = True

from mathutils import Matrix, Quaternion, Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare_inputs import FURN, HUMAN, read_gnrl
from verify_donors import load_decoder

MESH = f"{FURN}/characterassets/powerarmorfurniture.nif"
RIG = f"{FURN}/characterassets/skeleton.hkx"
FORWARD = f"{FURN}/animations/enterfromstand.hkx"
BACKWARD = f"{FURN}/animations/exittostand.hkx"
FIT = 0.9214

def pose(clip, rig, frame):
    binding = dict(zip(clip.track_to_bone_indices, clip.tracks))
    for i, rest in enumerate(rig.reference_pose):
        if t := binding.get(i):
            yield t.translations[frame], t.rotations[frame], t.scales[frame]
        else:
            yield rest.translation, rest.rotation, rest.scale

def export(fo4, addon, out, fnvtool, *, include_inset=True, extra_bones=(),
           unit_scale=FIT, basis_yaw=0.0, entry_marker=None):
    decoder = load_decoder(addon)
    N = import_module("_t45_local_decoder.pyn.pynifly")
    N.NifFile.Load(str(addon / "NiflyDLL.dll"))
    A = import_module("_t45_local_decoder.pyn.blocks.anim")
    X = import_module("_t45_local_decoder.pyn.blocks.extradata")
    F = import_module("_t45_local_decoder.pyn.nifdefs")
    P = import_module("_t45_local_decoder.pyn.structs")
    donor_entry = f"{HUMAN}/animations/furniture/powerarmor/neutral/enterfromstand.hkx"
    hkx = dict(read_gnrl(fo4 / "Fallout4 - Animations.ba2", [RIG,FORWARD,BACKWARD,donor_entry]))
    rig = decoder._parse_skeleton_hkx(hkx[RIG])
    enters, exits = (decoder._parse_animation_hkx(hkx[k]) for k in (FORWARD,BACKWARD))
    if not rig or not enters or not exits:
        raise ValueError("FO4 furniture rig/clip decode failed")
    for clip in (enters,exits):
        if (clip.blend_hint != 0 or clip.num_frames < 2 or clip.duration <= 0
            or len(clip.track_to_bone_indices) != len(clip.tracks)):
            raise ValueError("invalid furniture animation")
    names = {n.casefold(): i for i,n in enumerate(rig.bones)}
    def tbuf(t,q,s=(1.0,1.0,1.0)):
        buf = P.TransformBuf()
        buf.store(t,q.to_matrix(),s)
        return buf
    path = out / "frame-donor.nif"
    if path.exists():
        raise FileExistsError(path)
    _, blob = next(read_gnrl(fo4 / "Fallout4 - Meshes.ba2", [MESH]))
    tmp = NamedTemporaryFile(prefix="stock-frame-", suffix=".nif", dir=out, delete=False)
    try:
        with tmp:
            tmp.write(blob)
        with N.NifFile(tmp.name) as nif:
            meshes = [sh for sh in nif.shapes if sh.name.startswith("PAFrame") and "_DECAL" not in sh.name]
            if len(meshes) != 1:
                raise ValueError(f"expected one stock frame mesh, got {[s.name for s in meshes]}")
            source = meshes[0]
            pts = [Vector(x)*unit_scale for x in source.verts]
            uv, normals, triangles = list(source.uvs), list(source.normals), list(source.tris)
            inverse, by_vertex = {}, [[] for _ in pts]
            for name in source.bone_names:
                i = names[name.casefold()]
                t = source.get_shape_skin_to_bone(name)
                mat = Matrix([[t.rotation[r][c]*t.scale for c in range(3)]+[t.translation[r]] for r in range(3)]+[[0,0,0,1]])
                mat.translation *= unit_scale
                inverse[i] = mat
                for j,w in source.bone_weights[name]:
                    if w > 0:
                        by_vertex[j].append((i,w))
    finally:
        Path(tmp.name).unlink()
    weights = defaultdict(list)
    for j,weighted in enumerate(by_vertex):
        if not 1 <= len(weighted) <= 4:
            raise ValueError("invalid vertex skin influence count")
        total = sum(w for _,w in weighted)
        for i,w in weighted:
            normalized = w/total
            if normalized > 1e-7:
                weights[i].append((j,normalized))
    unknown = {name for name in extra_bones if name.casefold() not in names}
    if unknown:
        raise ValueError(f"Missing original furniture bone(s): {', '.join(sorted(unknown))}")
    used = set(inverse) | {names[name.casefold()] for name in extra_bones}
    for i in tuple(used):
        while (i := rig.parents[i]) >= 0:
            used.add(i)
    used = sorted(used)
    if not {"wheel","back_armor"} <= {rig.bones[i].casefold() for i in used}:
        raise ValueError("frame is missing wheel/back articulation")
    initial = list(pose(enters,rig,0))
    basis = Quaternion((0,0,1), basis_yaw)
    def local(i, sample, ground=0.0):
        t, q, s = sample[i]
        t = Vector(t)*unit_scale
        q = Quaternion((q[3],*q[:3])).normalized()
        if rig.parents[i] < 0:
            t = basis @ t
            t.z -= ground
            q = (basis @ q).normalized()
        return t, q, s
    world = {}
    for i in used:
        t,q,s = local(i,initial)
        mat = Matrix.LocRotScale(t,q,Vector(s))
        parent = rig.parents[i]
        world[i] = world[parent]@mat if parent >= 0 else mat
    floors = [0.0]*len(pts)
    for i,weighted in weights.items():
        mat = world[i]@inverse[i]
        for j,w in weighted:
            floors[j] += w*(mat@pts[j]).z
    ground = min(floors)
    frame = N.NifFile(str(out/"inputs"/"template.nif"))
    for sh in frame.shapes:
        hidden = sh.transform
        hidden.scale = 0.0001
        sh.transform = hidden
    node = {}
    label = lambda i: "T45_"+rig.bones[i]
    for i in used:
        node[i] = frame.add_node(label(i),tbuf(*local(i,initial,ground)),node.get(rig.parents[i],frame.root))
    surface = frame.createShapeFromData("T45Frame",list(map(tuple,pts)),triangles,uv,normals)
    surface.skin()
    surface.demote_skin_instance()
    surface.set_global_to_skin(P.TransformBuf())
    for i in weights:
        parent = node.get(rig.parents[i],frame.root)
        surface.add_bone(label(i), tbuf(*local(i,initial,ground)), parent.name)
    for i,weighted in weights.items():
        surface.set_skin_to_bone_xform(label(i), tbuf(*inverse[i].decompose()))
        surface.setShapeWeights(label(i),weighted)
    for slot,s in ((0,"d"),(1,"n")):
        N.nifly.setShaderTextureSlot(frame._handle,surface._handle,slot,fr"textures\T45StockProbe\frame_{s}.dds".encode())
    manager = A.NiControllerManager.New(frame,F.TimeControllerFlags(manager_controlled=True),parent=frame.root)
    frame.root.controller = manager
    for name, clip in (("Forward",enters),("Backward",exits)):
        text = X.NiTextKeyExtraData.New(frame,keys=[(0.0,"start"),(clip.duration,"end")])
        seq = A.NiControllerSequence.New(frame,name,accum_root_name=frame.root.name,start_time=0.0,stop_time=clip.duration,text_key_data=text,parent=manager)
        rows = [list(pose(clip,rig,j)) for j in range(clip.num_frames)]
        for i in used:
            keys = A.NiTransformData.New(frame)
            previous = None
            for j,row in enumerate(rows):
                pos,rot,_ = local(i,row,ground)
                if previous is not None and rot.dot(previous)<0:
                    rot.negate()
                timestamp = j*clip.duration/(len(rows)-1)
                keys.add_translation_key(timestamp,tuple(pos))
                keys.add_qrotation_key(timestamp,tuple(rot))
                previous = rot
            pos,rot,_ = local(i,rows[0],ground)
            interp = A.NiTransformInterpolator.New(frame,translation=tuple(pos),rotation=tuple(rot),data_block=keys)
            seq.add_controlled_block(label(i),interpolator=interp,priority=95,controller_type="NiTransformController")
    if include_inset:
        # Fit only the two thigh shells, as in build_t45_frame_fit_49 and the v74
        # restoration of every other original mechanical skin transform.
        closed = list(pose(enters,rig,enters.num_frames-1))
        facing = {}
        for i in used:
            _,q,_ = local(i,closed)
            facing[i] = facing.get(rig.parents[i],Quaternion()) @ q
        for side in "LR":
            i = names[f"{side}Leg_Thigh_Armor".casefold()]
            part = surface.get_shape_skin_to_bone(label(i))
            inset = facing[i].inverted() @ Vector((0.0,-6.0,0.0))
            for axis in range(3):
                part.translation[axis] += inset[axis]
            surface.set_skin_to_bone_xform(label(i),part)
    frame.filepath = str(path)
    frame.save()
    schema = fnvtool.parent/"schemas"/"nif"
    doc = json.loads(subprocess.check_output([fnvtool,"nif","decode","--schema",schema,path]))
    marker, = [b["fields"]["positions"][0] for b in doc["blocks"] if b["type"] == "BSFurnitureMarker"]
    old = struct.pack("<3fH2B",*marker["offset"],marker["orientation"],marker["position_ref_1"],marker["position_ref_2"])
    human = decoder._parse_animation_hkx(hkx[donor_entry])
    x,y,*_ = human.root_motion[-1]
    marker_position = (-x*unit_scale,-y*unit_scale,0.0) if entry_marker is None else entry_marker
    new = struct.pack("<3fH2B",*marker_position,0,93,93)
    raw = path.read_bytes()
    if raw.count(old) != 1:
        raise ValueError("generated furniture marker is not unique")
    path.write_bytes(raw.replace(old,new))
    print(f"{path.name}: {len(pts)} vertices, {len(used)} controlled joints, {enters.num_frames}/{exits.num_frames} entry/exit frames")

    return ground

if __name__ == "__main__":
    a = argparse.ArgumentParser(description=__doc__)
    for k in ("fo4_data","pynifly_addon","prepared_output","fnvtool"):
        a.add_argument(k,type=Path)
    argv = sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else None
    args = a.parse_args(argv)
    fo4,addon,out = (p.resolve(strict=True) for p in (args.fo4_data,args.pynifly_addon,args.prepared_output))
    if out.is_relative_to(fo4.parent) or not (out/"inputs-report.json").is_file():
        a.error("use an isolated prepare_inputs output directory")
    export(fo4,addon,out,args.fnvtool.resolve(strict=True))
