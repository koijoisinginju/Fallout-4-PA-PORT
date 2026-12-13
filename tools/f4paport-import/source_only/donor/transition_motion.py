"""Recover paired transition poses directly from installed game archives."""
from math import atan2, degrees, radians
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

import numpy as np
from mathutils import Matrix, Quaternion, Vector
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
from armor_donors import exterior_surfaces
from armor_seated_geometry import _world
from paired_v35 import glob, hierarchy
from prepare_inputs import FURN, HUMAN, PA, read_gnrl
from stock_pose_audit import decode, map_bones
from transition_arms import solve_arms
from verify_donors import load_decoder


def _clip_world(rig, clip=None, sample=0):
    posed = _world(rig, clip, sample)
    return {name: posed[name.casefold()] for name in rig.bones}


def _heading(left, right):
    v = left - right
    return atan2(v.y, v.x)


def _retarget(donor, nv, rest, donor_rest, mapping, links):
    wished = {}
    for n, h in mapping.items():
        q = (donor[h].to_quaternion() @ donor_rest[h].to_quaternion().inverted()
             @ rest[n][1]).normalized()
        if (child := links.get(n)) is not None:
            aimed = donor[mapping[child]].translation - donor[h].translation
            local = rest[n][1].inverted() @ (rest[child][0] - rest[n][0])
            if min(aimed.length, local.length) > .01:
                q = ((q @ local).rotation_difference(aimed) @ q).normalized()
        wished[n] = q
    result = {}
    for n, (p, (t, q)) in nv.items():
        P, Q = result.get(p, (Vector(), Quaternion()))
        result[n] = P + Q @ t, wished.get(n, (Q @ q).normalized())
    origin = donor["Pelvis"].translation - result["Bip01 Pelvis"][0]
    return {n: Matrix.LocRotScale(t + origin, q, None) for n, (t, q) in result.items()}


def _wheel_grip(shape, furniture, human, courier, rest, mapping):
    wheel = next(n for n in shape["skin_to_bone"] if n.casefold() == "wheel")
    t, r, s = shape["skin_to_bone"][wheel]
    inverse = Matrix(r).to_4x4()
    for i in range(3):
        for j in range(3):
            inverse[i][j] *= s
    inverse.translation = Vector(t)
    ring = np.array([list(inverse @ Vector(v)) for v, weights in zip(shape["positions"], shape["weights"])
                     if sum(w for k, w in weights if k == wheel) > .98])
    center = Vector(ring.mean(0))
    _, _, axes = np.linalg.svd(ring - ring.mean(0), full_matrices=False)
    normal = Vector(axes[2])

    def ease(u):
        u = min(1., max(0., u))
        return u*u*(3-2*u)

    def envelope(side, sample):
        a,b,c,d = (20,25,39,45) if side == "L" else (40,46,52,58)
        f = sample + 16
        return ease((f-a)/(b-a)) * ease((d-f)/(d-c))

    def shift(side, sample, wrist, deg):
        w = furniture[sample][wheel.casefold()]
        q = Quaternion(normal, radians(deg * envelope(side, sample)))
        return w @ (center + q @ (w.inverted() @ wrist - center)), (
            w.to_quaternion() @ q @ w.to_quaternion().inverted()).normalized()

    chosen = {}
    for side in "LR":
        parent, elbow, wrist = ("Bip01 " + side + " " + x for x in ("UpperArm","Forearm","Hand"))
        length = (rest[parent].translation-rest[elbow].translation).length
        length += (rest[elbow].translation-rest[wrist].translation).length
        samples = [(i, h[mapping[wrist]].translation, c[parent].translation)
                   for i, (h,c) in enumerate(zip(human,courier)) if envelope(side,i)]

        def score(angle):
            distances = [(shift(side,i,hand,angle)[0]-shoulder).length for i,hand,shoulder in samples]
            error = [max(0., d-length+.08) for d in distances]
            moved = [(shift(side,i,hand,angle)[0]-hand).length for i,hand,_ in samples]
            return max(error),sum(x*x for x in error),max(moved)

        options = [(i*.5, score(i*.5)) for i in range(-90,91)]
        feasible = [pair for pair in options if pair[1][0]<.00001]
        chosen[side] = (min(feasible,key=lambda x:abs(x[0])) if feasible
                        else min(options,key=lambda x:x[1]))[0]
    return lambda side,i,w: shift(side,i,w,chosen[side]) if envelope(side,i) else (w,Quaternion()), chosen


def recover(fo4, fnv, tool, addon, output, *, guide_exit=False, left_entry_controls=None):
    hk = load_decoder(addon)
    prefix = f"{HUMAN}/animations/furniture/powerarmor/neutral"
    entries = [f"{p}/characterassets/skeleton.hkx" for p in (HUMAN,FURN,PA)]
    entries += [f"{prefix}/{n}.hkx" for n in ("enterfromstand","exittostand")]
    entries += [f"{FURN}/animations/{n}.hkx" for n in ("enterfromstand","exittostand")]
    raw = dict(read_gnrl(fo4/"Fallout4 - Animations.ba2", entries))
    human, furniture, worn = [hk._parse_skeleton_hkx(raw[e]) for e in entries[:3]]
    enter, leave, close, opening = [hk._parse_animation_hkx(raw[e]) for e in entries[3:]]
    with TemporaryDirectory(dir=output) as tmp:
        stock = Path(tmp)/"stock.nif"
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                        "meshes/characters/_male/skeleton.nif",stock], check=True)
        nv = hierarchy(decode(tool, stock), "Bip01")
    rest = glob(nv,{})
    target = {n:Matrix.LocRotScale(t,q,None) for n,(t,q) in rest.items()}
    donor_rest = _clip_world(human)
    worn_rest = _clip_world(worn)
    mapping = map_bones(rest, donor_rest)
    for s in "LR":
        mapping["Bip01 "+s+"UpArmTwistBone"] = s+"Arm_UpperTwist1"
        mapping["Bip01 "+s+" ForeTwist"] = s+"Arm_ForeArm2"
    links = {"Bip01 "+a:"Bip01 "+b for a,b in (("Pelvis","Spine"),("Spine","Spine1"),
               ("Spine1","Spine2"),("Spine2","Neck"))}
    for s in "LR":
        p = "Bip01 "+s+" "
        links.update({p+a:p+b for a,b in (("Clavicle","UpperArm"),("UpperArm","Forearm"),
             ("Forearm","Hand"),("Thigh","Calf"),("Calf","Foot"),("Foot","Toe0"))})
        for finger in ("Thumb1","Finger1","Finger2","Finger3","Finger4"):
            links.update({p+finger:p+finger+"1",p+finger+"1":p+finger+"2"})
    links = {a:b for a,b in links.items() if a in mapping and b in mapping}
    parents = {name:human.bones[i] if i>=0 else None for name,i in zip(human.bones,human.parents)}
    yaw = _heading(rest["Bip01 L Thigh"][0],rest["Bip01 R Thigh"][0]) - _heading(
        worn_rest["LLeg_Thigh"].translation,worn_rest["RLeg_Thigh"].translation)
    aligned = Matrix.Rotation(yaw,4,"Z")
    if enter.num_frames != close.num_frames or leave.num_frames > opening.num_frames:
        raise ValueError("The installed donor timing does not match the supported paired mapping")

    def actor(clip, offset, frames):
        h = [{n:aligned @ Matrix.Translation(Vector(clip.root_motion[i][:3])-offset) @ m
              for n,m in _clip_world(human,clip,i).items()} for i in range(clip.num_frames)]
        h.extend([h[-1]]*(frames-len(h)))
        return h,[_retarget(H,nv,rest,donor_rest,mapping,links) for H in h]

    h_in,c_in = actor(enter,Vector(enter.root_motion[-1][:3]),close.num_frames)
    h_out,c_out = actor(leave,Vector(),opening.num_frames)
    shape, = exterior_surfaces(fo4,addon,output,inner=True)["furniture"]
    armor = [{n:aligned@m for n,m in _world(furniture,close,i).items()}
             for i in range(close.num_frames)]
    grip, angles = _wheel_grip(shape,armor,h_in,c_in,target,mapping)
    options = dict(nv=nv,nvmat=target,hrrest=donor_rest,parentsH=parents,mapping=mapping)
    entry, em = solve_arms(h_in,c_in,start=16,grip=grip,left_entry_controls=left_entry_controls,**options)
    exit, xm = solve_arms(h_out,c_out,start=342,**options)
    if guide_exit:
        from exit_opening_guide import guide
        moving_frame = [{n:aligned@m for n,m in _world(furniture,opening,i).items()}
                        for i in range(opening.num_frames)]
        # Reuse the identical stock arm solve. The optional callback changes the
        # wrist target before IK, not wing geometry, translations or donor keys.
        exit, xm = solve_arms(h_out,c_out,start=342,
                             grip=guide(exit,moving_frame,target,shape),**options)
    return entry,exit,dict(yaw_deg=degrees(yaw),grip_deg=angles,entry_duration=close.duration,exit_duration=opening.duration,entry=em,exit=xm)
