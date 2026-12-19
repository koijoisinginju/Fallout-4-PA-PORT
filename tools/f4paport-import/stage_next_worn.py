"""Join regenerated native worn data onto the freshly generated pilot clips."""
import json
from pathlib import Path
import sys, subprocess
from tempfile import TemporaryDirectory
sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parent))
from armor_inner_skin import export
from armor_outer_skin import export as export_outer
from native_wear_tracks import add_native_tracks
from native_wearer_rig import build as build_wearer
from native_wearer_tracks import tracks as pilot_tracks
from stock_pose_audit import at,curves,decode
from paired_v35 import hierarchy
import shutil


def viewmodel(fo4, addon, scratch):
    """Two mechanical surfaces only. No human arms, liner, exterior duplication or saved scene."""
    from importlib import import_module
    from hashlib import sha256
    from mathutils import Matrix
    from math import pi
    from prepare_inputs import read_gnrl, PA, HUMAN
    from armor_seated_geometry import _world
    from verify_donors import load_decoder
    hk = load_decoder(addon)
    nif = import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon/"NiflyDLL.dll"))
    fp, common = (root+"/_1stperson" for root in (PA, HUMAN))
    skeleton = "/characterassets/skeleton.hkx"
    # The shared first-person rig is byte-identical in the supported install.
    # Use its generic actions only where PowerArmor provides no specific donor.
    sources = {
        "run": (fp, "runforward"), "power": (fp, "attackpowerstanding"),
        "impact": (fp, "jumpimpactland"), "attack_run": (fp, "attacksprinting"),
        **{k:(common,k) for k in ("equip","unequip","idle","block","attacka","attackb","sprintforward")}
    }
    names = {k:root+"/animations/h2h/"+clip+".hkx" for k,(root,clip) in sources.items()}
    paths = [fp+skeleton, common+skeleton, *names.values()]
    raw = dict(read_gnrl(fo4/"Fallout4 - Animations.ba2", paths))
    if raw[fp+skeleton] != raw[common+skeleton]:
        raise ValueError("F4PAPORT: first-person donor skeletons differ; refusing incompatible fallback")
    rig = hk._parse_skeleton_hkx(raw[fp+skeleton])
    order = [n.casefold() for n in rig.bones]
    rest = _world(rig)
    suffix = {"upperarm", "forearm1", "forearm2", "forearm3", "hand"}
    bones = [n for n in order if n.startswith(("larm_","rarm_")) and
             (n[5:] in suffix or n[5:].startswith("finger"))]
    if len(order) != 94 or len(bones) != 40 or len(set(bones)) != 40:
        raise ValueError("F4PAPORT: unrecognized first-person skeleton")
    parents = []
    for i, name in enumerate(bones):
        parent = order[rig.parents[order.index(name)]]
        if name.endswith("upperarm"):
            parents.append(-1)
        elif parent in bones[:i]:
            parents.append(bones.index(parent))
        else:
            raise ValueError("F4PAPORT: invalid first-person parent: "+name)

    def numbers(row):
        return [round(float(x),7) for x in row]

    def rows(m):
        return [numbers(v) for v in m]

    relative = [rest[b] if p < 0 else rest[bones[p]].inverted() @ rest[b]
                for b,p in zip(bones,parents)]
    to_actor = Matrix.Rotation(pi/2,4,"X")
    clips = {}
    for k,path in names.items():
        ch = hk._parse_animation_hkx(raw[path])
        if not 2 <= ch.num_frames <= 600 or not 0 < ch.duration <= 20:
            raise ValueError("F4PAPORT: invalid first-person animation: "+path)
        poses = []
        for i in range(ch.num_frames):
            w = _world(rig,ch,i)
            view = to_actor @ w["camera"].inverted()
            frame = []
            for b,p,bind in zip(bones,parents,relative):
                m = view @ w[b] if p < 0 else w[bones[p]].inverted() @ w[b]
                if p >= 0 and (m.translation - bind.translation).length > 0.02:
                    raise ValueError("F4PAPORT: animated segment changed length: "+b)
                quat = m.to_quaternion().normalized()
                # Root position + rotation; child rotations only. Fixed rest translations.
                if p < 0:
                    frame.extend(numbers(m.translation))
                frame.extend(numbers((quat.x,quat.y,quat.z,quat.w)))
            poses.append(frame)
        hit = next((a.time for a in ch.annotations if a.text == "HitFrame"), None)
        clips[k] = {"duration":ch.duration, "hit":hit, "frames":poses}

    model = PA+"/characterassets/1stpersonpowerarmor.nif"
    raw.update(read_gnrl(fo4/"Fallout4 - Meshes.ba2",[model]))
    out = {"schema":1, "bones":bones, "parents":parents, "bind_world":[rows(rest[n]) for n in bones],
           "clips":clips, "native_sha256":{k:sha256(v).hexdigest() for k,v in raw.items()},
           "uv":[], "weights":[], "triangles":[]}
    with TemporaryDirectory(dir=scratch) as tmp:
        file = Path(tmp)/"mechanical-view.nif"
        file.write_bytes(raw[model])
        with nif.NifFile(str(file)) as mesh:
            for slot, label in enumerate(("PAFrame:0","PAFrameArm01:0")):
                (part,) = [s for s in mesh.shapes if s.name == label]
                base = len(out["uv"])
                vs, ns, uvs = part.verts, part.normals, part.uvs
                if not 0 < len(vs) == len(ns) == len(uvs) <= 20000:
                    raise ValueError("F4PAPORT: invalid first-person vertex count")
                weights = [[] for _ in vs]
                for name in part.bone_names:
                    ix = bones.index(name.casefold())
                    t = part.get_shape_skin_to_bone(name)
                    inv = Matrix([tuple(row) for row in t.rotation]).to_4x4() @ Matrix.Scale(float(t.scale),4)
                    inv.translation = tuple(t.translation)
                    for j,value in part.bone_weights[name]:
                        if value>0:
                            weights[j].append((ix, float(value), inv))
                from mathutils import Vector
                for v,n,uv,ww in zip(vs,ns,uvs,weights):
                    if not 0 < len(ww) <= 4:
                        raise ValueError("F4PAPORT: invalid mechanical influences")
                    total = sum(w for _,w,_ in ww)
                    # Preserve individual inverse binds, even when the second mesh uses a different skin space.
                    out["weights"].append([[i,round(w/total,8),numbers(inv @ Vector(v)),
                                           numbers((inv.to_3x3() @ Vector(n)).normalized())] for i,w,inv in ww])
                    out["uv"].append(numbers(((uv[0]+slot)*0.5,uv[1])))
                out["triangles"].extend([[base+int(i) for i in tri] for tri in part.tris])
    return out


fo4,fnv,tool,addon,fixture,package=map(Path,sys.argv[-6:])
skin=export(fo4,addon,fixture)
outer=None if '--frame-only' in sys.argv[sys.argv.index('--')+1:-6] else export_outer(fo4,addon,fixture)
skin["model_basis"]=json.loads((fixture/"frame-coordinate.json").read_text())
skin["first"]=viewmodel(fo4,addon,fixture)
path=package/"paired-poses.json"
paired=json.loads(path.read_text(encoding="utf-8"))
add_native_tracks(fo4,addon,skin,paired,outer,
                  local_fitted_wearer="--local-fitted-wearer" in sys.argv[sys.argv.index("--")+1:-6])
target=fixture/"wearer"
target.mkdir()
build_wearer(fo4,fnv,tool,addon,target)
shutil.copyfile(target/"f4paport-worn-native.nif",package/"meshes/t45worn/f4paport-worn-native.nif")
dur,curve=curves(decode(tool,fixture/"NVFT45Enter01.kf"),"NVFT45Enter01")
end=at(curve,dur)["Bip01"][0]
with TemporaryDirectory(dir=fixture) as d:
    skeleton=Path(d)/"stock.nif"
    subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                    "meshes/characters/_male/skeleton.nif",skeleton],check=True)
    parents=hierarchy(decode(tool,skeleton),"Bip01")
    local=pilot_tracks(fo4,addon,parents,paired,(-end.x,-end.y,skin["model_basis"][2][3]))
paired["native_pilot_bones"]=local["bones"]
for name,frames in local["clips"].items():
    paired["clips"][name]["native_pilot"]=frames
for destination,doc in ((path,paired),(package/"inner-worn-skin.json",skin),(package/"outer-worn-skins.json",outer)):
    if doc is None:
        continue
    destination.write_text(json.dumps(doc,separators=(",",":"),allow_nan=False),encoding="utf-8")
print("Native frame tracks and skin staged",len(paired["clips"]),skin["vertex_count"],flush=True)
