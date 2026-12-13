"""Procedural FNV bare-hand transition preview; never produces a playable package.

The stock human donor supplies wrist/phalange timing; transition_motion solves
the wheel contact and fixed arm lengths. Only the explicitly authored left-thumb
opposition window is added here. All rig, mesh and donor data come from installed
games. No approved cache, scene or sampled poses are inputs to this driver.
"""
from dataclasses import dataclass
from importlib import import_module
from math import acos, degrees, isfinite, radians
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from mathutils import Matrix, Vector
import numpy as np

from armor_donors import exterior_surfaces, furniture_mounts
from export_frame_donor import export
from transition_glove_fixture import _skin
from transition_motion import recover
from verify_donors import load_decoder

_HANDS = {"L": ("lefthand", "LeftHand:0"), "R": ("righthand", "RightHand:0")}
# Authored grip constraints, not sampled transforms. Ramp to the settled
# thumb spread at the checked contact, then release before the next gesture.
_THUMB = ((137, 150, 165, 33.), (541, 543, 551, 32.2))
_THUMB_MAX_CORRECTION = radians(18.)
_LEFT = "Bip01 L "
_CHAIN = tuple(_LEFT + "Thumb" + j for j in ("1","11","12"))


def ownership(frame):
    """(body phase, hand phase, donor phase/sample); no baked pose at handoff."""
    if not isfinite(frame) or not 1 <= frame <= 580:
        raise ValueError("Transition preview is limited to timeline frames 1вЂ“580")
    if frame <= 252.5:
        return "entry", "native" if frame == 252.5 else "fnv", min(frame - 1, 251.)
    if frame < 253:
        return "entry", "native", 251.
    if frame < 460:
        return "worn", "native", None
    return "exit", "fnv", frame - 460


def _smooth(u):
    u=max(0.,min(1.,u))
    return u*u*u*(10.+u*(-15.+6.*u))


def _grip(frame):
    for start,mid,end,target in _THUMB:
        if start<frame<end:
            a=_smooth((frame-start)/(mid-start)) if frame<mid else _smooth((end-frame)/(end-mid))
            return a,radians(target)
    return 0.,0.


def _rays(pose):
    thumb=pose[_CHAIN[1]].translation-pose[_CHAIN[0]].translation
    index=pose[_LEFT+"Finger11"].translation-pose[_LEFT+"Finger1"].translation
    if min(thumb.length,index.length)<1e-4:
        raise ValueError("Degenerate proximal grip directions")
    return thumb.normalized(), index.normalized()


def spread_degrees(pose):
    a,b=_rays(pose)
    return degrees(acos(max(-1.,min(1.,a.dot(b)))))


def oppose_thumb(pose, frame):
    """Preserve the wrist, thumb base and all local digit translations/lengths."""
    strength,target=_grip(frame)
    if not strength:
        return pose
    thumb,index=_rays(pose)
    angle=acos(max(-1.,min(1.,thumb.dot(index))))
    amount=strength*min(_THUMB_MAX_CORRECTION,max(0.,angle-target))
    axis=thumb.cross(index)
    if amount<=1e-7 or axis.length<=1e-6:
        return pose
    pivot=pose[_CHAIN[0]].translation
    turn=Matrix.Translation(pivot)@Matrix.Rotation(amount,4,axis)@Matrix.Translation(-pivot)
    corrected=pose.copy()
    for joint in _CHAIN:
        corrected[joint]=turn@pose[joint]
    return corrected


@dataclass(frozen=True)
class Hand:
    vertices: np.ndarray
    triangles: np.ndarray
    skin: tuple


def _load_hands(fnv, tool, addon, temp):
    load_decoder(addon)
    nif=import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon/"NiflyDLL.dll"))
    hands={}
    for side,(file,expected) in _HANDS.items():
        path=temp/(side+".nif")
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                        f"meshes/characters/_male/{file}.nif",path],check=True)
        with nif.NifFile(str(path)) as model:
            shape,=(x for x in model.shapes if x.name==expected)
            xyz=np.asarray(shape.verts,dtype=np.float64)
            tris=np.asarray(shape.tris,dtype=np.intp)
            if xyz.shape!=(780,3) or not np.isfinite(xyz).all() or tris.shape[1:]!=(3,):
                raise ValueError(f"Unsupported stock hand topology: {side}")
            skin=[]
            for joint,weights in shape.bone_weights.items():
                if not weights:
                    continue
                ids,w=zip(*weights)
                ids,w=np.asarray(ids),np.asarray(w,dtype=np.float64)
                if (not np.isfinite(w).all() or (w<0).any()
                    or ids.min()<0 or ids.max()>=len(xyz) or len(set(ids))!=len(ids)):
                    raise ValueError(f"Unexpected hand skin weights: {joint}")
                x=shape.get_shape_skin_to_bone(joint)
                inv=np.eye(4)
                inv[:3,:3]=np.asarray(x.rotation,dtype=np.float64)*x.scale
                inv[:3,3]=x.translation
                if not np.isfinite(inv).all(): raise ValueError(f"Invalid hand bind: {joint}")
                skin.append((joint, inv, ids, w))
            hands[side]=Hand(xyz,tris,tuple(skin))
    return hands


def _load_transition_body(fnv,tool,addon,temp):
    from owned_worn_body import _read_shapes
    load_decoder(addon)
    nif=import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon/"NiflyDLL.dll"))
    source=temp/"transition-upperbody.nif"
    subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                    "meshes/characters/_male/upperbody.nif",source],check=True)
    records=_read_shapes(nif,source,("Arms:0","Arms:1"),needs_bind=True)
    parts={}
    for record,count in zip(records,(602,650),strict=True):
        xyz=record["v"]
        if xyz.shape!=(count,3):
            raise ValueError("Unsupported original FNV transition body")
        skin=[]
        for joint,rows in record["w"].items():
            ids,weights=zip(*rows)
            ids=np.asarray(ids,dtype=np.intp)
            weights=np.asarray(weights,dtype=np.float64)
            if (not np.isfinite(weights).all() or (weights<0).any() or
                    ids.min()<0 or ids.max()>=count or len(set(ids))!=len(ids)):
                raise ValueError(f"Malformed transition body weights: {joint}")
            skin.append((joint,np.asarray(record["ib"][joint],dtype=np.float64),ids,weights))
        parts[record["name"]]=Hand(xyz,record["f"],tuple(skin))
    return parts


def _source_rules():
    import runpy
    here=Path(__file__).resolve().parent
    return runpy.run_path(str(here.parent/"f4paport-corrections"/"transition.py"))


def _seam_masks(body,hands,rules):
    masks={}
    for side in "LR":
        prefix="Bip01 "+side+" "
        channels={prefix+suffix for suffix in ("Forearm","ForeTwist","Hand")}
        weights=np.zeros(len(body.vertices))
        for joint,_,indices,w in body.skin:
            if joint in channels:
                weights[indices]+=w
        masks[side]=rules["entry_forearm_mask"](body.vertices,hands[side].vertices,weights)
    return masks


def _seam_at(frame,rules,masks):
    a=int(frame); b=min(a+1,252); u=frame-a
    inner={}; palm={}
    for side in "LR":
        x,v=rules["entry_palm_delta"](a,side,masks[side])
        y,w=rules["entry_palm_delta"](b,side,masks[side])
        inner[side]=x+(y-x)*u
        palm[side]=v+(w-v)*u
    return inner["L"]+inner["R"],palm


def _evaluate_hand(hand, first, last, fraction, ground):
    seen,_=_skin(hand.vertices,hand.skin,[first,last])
    result=seen[0]+(seen[1]-seen[0])*fraction
    result[:,2]-=ground
    return result


def evaluate(fnv, fo4, tool, addon, scratch, frames, *, guide_exit=False, include_torso=False, apply_entry_seam=False, include_pipboy=False, include_head=False, left_entry_controls=None):
    """Return compared bare-hand poses in the existing frame fixture basis.

    Null geometry in the native phase is intentional: this driver owns only
    FNV transition hands; a missing native-wear recipe is not replaced by stock.
    The optional Pip-Boy preview keeps the stock two-piece glove and device separate.
    Native shape/face overlap is outside this hand driver.
    """
    if apply_entry_seam and not include_torso:
        raise ValueError("Apply the forearm and palm correction together")
    frames=tuple(dict.fromkeys(frames))
    phases={f:ownership(f) for f in frames}
    scratch=scratch.absolute()
    if (not scratch.is_dir() or scratch.resolve()!=scratch or
            any(scratch.is_relative_to(p.parent) for p in (fnv,fo4)) or
            any((p/".git").exists() for p in (scratch,*scratch.parents))):
        raise ValueError("Use local scratch outside both games and Git worktrees")
    with TemporaryDirectory(prefix=".transition-preview-",dir=scratch) as directory:
        tmp=Path(directory)
        entry,exit,info=recover(fo4,fnv,tool,addon,tmp,guide_exit=guide_exit,
                                left_entry_controls=left_entry_controls)
        if (len(entry),len(exit))!=(252,121):
            raise ValueError("Unsupported Courier donor clocks")
        inputs=tmp/"inputs"
        inputs.mkdir()
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                        "meshes/furniture/stool01.nif",inputs/"template.nif"],check=True)
        surfaces=exterior_surfaces(fo4,addon,tmp)
        mounts=furniture_mounts(fo4,addon,surfaces)
        start=entry[0]["Bip01"].translation
        ground=export(fo4,addon,tmp,tool,include_inset=False,extra_bones={a for a,_ in mounts.values()},
                      unit_scale=1.,basis_yaw=radians(info["yaw_deg"]),entry_marker=(start.x,start.y,0.))
        hands=_load_hands(fnv,tool,addon,tmp)
        pipboy = None
        if include_pipboy:
            from owned_transition_pipboy import load_owned, pose_assembly
            pipboy = load_owned(fnv,tool,addon,tmp)
        torso=_load_transition_body(fnv,tool,addon,tmp) if include_torso else {}
        rules=_source_rules() if apply_entry_seam else None
        masks=_seam_masks(torso["Arms:1"],hands,rules) if rules else None
        out={}
        for frame,(phase,actor,sample) in phases.items():
            if phase=="worn" or (actor=="native" and not include_torso):
                out[frame]={"phase":phase,"actor":actor}
                continue
            rows,offset=(entry,1) if phase=="entry" else (exit,460)
            i=int(sample); j=min(i+1,len(rows)-1)
            first,last=rows[i],rows[j]
            tweak=[oppose_thumb(m,s+offset) for m,s in ((first,i),(last,j))]
            meshes={}
            seam,palms=_seam_at(min(frame,252.),rules,masks) if rules and phase=="entry" else (None,{})
            if actor=="fnv":
                for side,h in hands.items():
                    baseline=_evaluate_hand(h,first,last,sample-i,ground)
                    candidate=_evaluate_hand(h,*tweak,sample-i,ground) if side=="L" else baseline
                    if side in palms:
                        candidate=candidate+palms[side]
                    meshes[side]=(baseline,candidate)
            for name,h in torso.items():
                baseline=_evaluate_hand(h,first,last,sample-i,ground)
                meshes[name]=(baseline,baseline+seam if seam is not None and name=="Arms:1" else baseline)
            out[frame]={"phase":phase,"actor":actor,"meshes":meshes,"ground":ground,
                        "stock_spread":spread_degrees(first),"recipe_spread":spread_degrees(tweak[0])}
            if include_head:
                a=first["Bip01 Head"]; b=last["Bip01 Head"]
                u=sample-i
                p=a.translation.lerp(b.translation,u)
                p.z-=ground
                p_l=first["Bip01 L UpperArm"].translation.x
                p_r=first["Bip01 R UpperArm"].translation.x
                out[frame]["preview_anchors"]={"fixture_yaw":info["yaw_deg"],"shoulder_x":(p_l,p_r)}
                out[frame]["head_pose"]=Matrix.LocRotScale(
                    p,a.to_quaternion().slerp(b.to_quaternion(),u).normalized(),None)
            if pipboy is not None and actor=="fnv":
                out[frame]["pipboy_preview"]=pose_assembly(
                    pipboy,*tweak,sample-i,ground,palm_delta=palms.get("L"))
        return out,{side:h.triangles for side,h in {**hands,**torso}.items()}

