"""Decode the original armor rig and all worn motion inputs for v35."""
from pathlib import Path
import json
import sys
sys.dont_write_bytecode = True
from prepare_inputs import PA, worn_entries, read_gnrl
from verify_donors import load_decoder
from worn_air_pass import apply_air

def read_worn(fo4, addon, include_directional=False, include_unarmed=False):
    paths = worn_entries(include_directional, include_unarmed)
    rig_path = f"{PA}/characterassets/skeleton.hkx"
    assets = dict(read_gnrl(fo4/"Fallout4 - Animations.ba2", [rig_path, *paths.values()]))
    hk = load_decoder(addon)
    rig = hk._parse_skeleton_hkx(assets[rig_path])
    if not rig or len(rig.bones) != len(rig.parents) or len(rig.bones) != len(rig.reference_pose):
        raise ValueError("invalid armor rig")
    rest = [[x.translation,x.rotation,x.scale] for x in rig.reference_pose]
    clips = {}
    for name, path in paths.items():
        a = hk._parse_animation_hkx(assets[path])
        if not a or a.duration <= 0 or a.blend_hint != 0 or a.num_frames < 2 or len(a.root_motion) != a.num_frames:
            raise ValueError(f"{path}: unsupported source motion")
        binding = a.track_to_bone_indices
        if (len(binding) != len(a.tracks) or len(set(binding)) != len(binding)
                or not all(0 <= i < len(rest) for i in binding)):
            raise ValueError(f"{path}: invalid track binding")
        if any(len(rows) != a.num_frames for t in a.tracks
               for rows in (t.translations,t.rotations,t.scales)):
            raise ValueError(f"{path}: malformed bound track")
        tracks = dict(zip(binding,a.tracks))
        frames = [[[t.translations[j],t.rotations[j],t.scales[j]] if (t:=tracks.get(i)) else pose
                   for i,pose in enumerate(rest)] for j in range(a.num_frames)]
        clips[name] = dict(duration=a.duration,frames=frames,root_motion=a.root_motion)
        keys = {"FootLeft", "FootRight", "FootSprintLeft", "FootSprintRight",
                "FootUp", "JumpUp", "JumpDown", "PowerArmorHardLanding", "weaponSwing",
                "SoundPlay.WPNHandPowerArmorAttackA", "SoundPlay.WPNHandPowerArmorAttackB",
                "SoundPlay.WPNHandPowerArmorAttackC", "SoundPlay.WPNHandPowerArmorAttackD",
                "SoundPlay.WPNUnarmedDraw", "SoundPlay.WPNUnarmedSheathe"}
        clips[name]["audio_keys"] = sorted((m.time,m.text) for m in a.annotations
                                           if m.text in keys and 0 <= m.time <= a.duration)
        if name.startswith("fists_attack_"):
            strikes = [m.time for m in a.annotations if m.text.casefold() == "hitframe"]
            if len(strikes) != 1 or not 0 < strikes[0] < a.duration:
                raise ValueError(f"{path}: expected exactly one valid HitFrame; cannot synchronize punch")
            clips[name]["visual_hit"] = strikes[0]
    return {"armor": {"bones":rig.bones, "parents":rig.parents, "rest":rest}, "clips":clips}

def rebase_idle_plate(pack):
    """Replay the original pilot-IK idle plate reparenting before v35."""
    from math import sqrt
    def unit(q):
        d=sqrt(sum(x*x for x in q))
        return [x/d for x in q]
    def inv(q):
        return [-q[0],-q[1],-q[2],q[3]]
    def mul(q,r):
        a,b,c,d=q
        x,y,z,w=r
        return [d*x+a*w+b*z-c*y,d*y-a*z+b*w+c*x,d*z+a*y-b*x+c*w,d*w-a*x-b*y-c*z]
    def rot(q,v):
        x,y,z,w=unit(q)
        a,b,c=v
        tx,ty,tz=2*(y*c-z*b),2*(z*a-x*c),2*(x*b-y*a)
        return [a+w*tx+y*tz-z*ty,b+w*ty+z*tx-x*tz,c+w*tz+x*ty-y*tx]
    def add(a,b):
        return [x+y for x,y in zip(a,b)]
    parents=pack["armor"]["parents"]
    bones=pack["armor"]["bones"]
    hip,back,plate=[bones.index(n) for n in ("Pelvis","Back_Armor","Pelvis_Armor")]
    if parents[plate]!=hip:
        raise ValueError("unexpected idle pelvis plate parent")
    for pose in pack["clips"]["armor_idle"]["frames"]:
        world=[]
        for pa,(t,q,s) in zip(parents,pose):
            if max(abs(x-1) for x in s)>=.001:
                raise ValueError("unexpected idle bone scale")
            if pa<0:
                world.append((t,unit(q)))
            else:
                p,r=world[pa]
                world.append((add(p,rot(r,t)),unit(mul(r,q))))
        p,r=world[back]
        h,k=world[hip]
        t,q,s=pose[plate]
        delta=[x-y for x,y in zip(add(p,rot(r,t)),h)]
        pose[plate]=[rot(inv(k),delta),unit(mul(inv(k),mul(r,unit(q)))),s]

if __name__ == "__main__":
    fo4, addon, out = [Path(x).resolve(strict=True) for x in sys.argv[1:]]
    if any(out.iterdir()) or out.is_relative_to(fo4.parent):
        raise ValueError("output must be empty and outside Fallout 4")
    packed = read_worn(fo4,addon)
    rebase_idle_plate(packed)
    apply_air(packed)
    with (out/"fo4-worn-source.local.json").open("x",encoding="utf-8") as f:
        json.dump(packed,f,separators=(",",":"),allow_nan=False)