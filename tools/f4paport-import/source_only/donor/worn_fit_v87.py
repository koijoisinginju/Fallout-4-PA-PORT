"""Authored v87 worn-only proportions and left-wrist pass, after v85."""
from copy import deepcopy
from math import pi, radians
from mathutils import Quaternion, Vector
from stock_pose_audit import xy

LEFT = "Bip01 L "
HAND, ELBOW = LEFT+"Hand", LEFT+"Forearm"
PROFILE = {LEFT+"Hand": .88, LEFT+"ForeTwist": .94, LEFT+"Forearm": .96,
           "Bip01 R Hand": .81, "Bip01 R ForeTwist": .92,
           "Bip01 L Calf": .96, "Bip01 R Calf": 1.04}
KEEP = {"Bip01 L Foot", "Bip01 R Foot", "Weapon"}

def digit(n):
    return n.split()[-1].startswith(("Finger", "Thumb"))

def fit_bind(previous):
    before, after, fitted = {None: 1.}, {None: 1.}, {}
    for n, (p, t, q, scale) in previous.items():
        before[n] = before[p]*scale
        after[n] = before[n] if n in KEEP else PROFILE.get(
            n, after[p] if abs(scale-1.) < .001 else before[n])
        fitted[n] = (p, t.copy() if digit(n) else t*before[p]/after[p], q, after[n]/after[p])
    return fitted, before, after

def fit_poses(previous, neutral, before, after):
    fitted = deepcopy(previous)
    names = fitted["pilot_bones"]
    def world(row):
        result = {}
        for n, (p, t, q, _) in neutral.items():
            pt, rot = row.get(n, (t,q))
            P,Q = result.get(p, (Vector(),Quaternion()))
            result[n] = (P + Q@pt, Q@rot)
        return result
    rest = world({})
    hand, qr = rest[HAND]
    axis = (qr.inverted()@(rest[LEFT+"Finger2"][0]-hand)).normalized()
    for clip in fitted["clips"].values():
        for packed in clip["pilot_preview"]:
            r = {n:(Vector(t),Quaternion((q[3],*q[:3])).normalized()) for n,(t,q) in zip(names,packed)}
            for n,(t,q) in r.items():
                if n in neutral and not digit(n):
                    r[n] = (t*before.get(neutral[n][0],1.),q)
            g = world(r)
            P,Q = g[HAND]
            turn = (Q@axis).rotation_difference((P-g[ELBOW][0]).normalized())
            if turn.angle > radians(19):
                target = Quaternion().slerp(turn,min(.78,(turn.angle-radians(19))/turn.angle))@Q
                r[HAND] = (r[HAND][0], (g[neutral[HAND][0]][1].inverted()@target).normalized())
            for j,n in enumerate(names):
                if n not in neutral:
                    continue
                left_digit = n.startswith((LEFT+"Finger", LEFT+"Thumb"))
                parent = neutral[n][0]
                s0,s1 = before.get(parent,1.),after.get(parent,1.)
                if n != HAND and not left_digit and abs(s0-s1)<.00001:
                    continue
                t,q = r[n]
                if left_digit:
                    bind = neutral[n][2].normalized()
                    ang = q.rotation_difference(bind).angle
                    ang = min(ang,2*pi-ang)
                    alpha = min(.65,1-radians(25)/max(.001,ang)) if ang>radians(25) else .12
                    q = q.slerp(bind,max(0.,alpha)).normalized()
                packed[j] = [list(t if digit(n) else t/s1),list(xy(q))]
    return fitted