"""Local qualification lane for the Raider clock. Not a Prepare entry point.

Only installed Fallout 4 tracks are inputs. Frames 257--266 still require
visual qualification; never substitute a preview for a validated phase.
"""
from math import floor, isfinite

from mathutils import Matrix, Quaternion
from armor_seated_geometry import _world
from owned_worn_clock import OwnedWornClock
from prepare_inputs import FURN, PA, read_gnrl
from verify_donors import load_decoder


def _smooth(u):
    return u*u*(3.-2.*u)


def _compatible(ref, q):
    return q if ref.dot(q) >= 0. else -q


def _nlerp(a, b, w):
    at, aq, av = a.decompose()
    bt, bq, bv = b.decompose()
    bq = _compatible(aq, bq)
    q = Quaternion(tuple(x*(1.-w)+y*w for x,y in zip(aq,bq,strict=True))).normalized()
    return Matrix.LocRotScale(at.lerp(bt,w),q,av.lerp(bv,w))


def _hermite(a, b, next_b, u, span):
    """Experimental phase, use original incoming/outgoing channel velocity."""
    at, aq, av = a.decompose()
    bt, bq, bv = b.decompose()
    ct, cq, cv = next_b.decompose()
    bq, cq = _compatible(aq,bq), _compatible(aq,cq)
    h = _smooth(u)
    tangent = span*u*u*(u-1.)
    # Limit translational pre-roll to 30 ms of the native outgoing velocity.
    # The centre and limb channels must use the same clock and cap; limiting
    # only COM changes the lower-body support relative to the pelvis.
    travel = max(tangent, -.03 * 30.)
    t = at.lerp(bt,h)+(ct-bt)*travel
    # Construct a spherical cubic with zero departure from the held pose
    # and the outgoing turning speed from the original next sample.
    delta = bq.inverted() @ cq
    if delta.w < 0.:
        delta = -delta
    handle = (bq @ Quaternion(delta.axis,-delta.angle*span/3.)).normalized()
    first = aq.slerp(handle,u).normalized()
    last = handle.slerp(bq,u).normalized()
    q = aq.slerp(first,u).normalized().slerp(first.slerp(last,u).normalized(),u)
    return Matrix.LocRotScale(t,q.normalized(),None)


def _source_rotation_only(m):
    """Canonical original source convention: this runtime stores rigid xyz/xyzw."""
    t,q,s = m.decompose()
    # The original native clip importer rejects >= .001 scale deviation.
    # Apply that original-input check before composing two skeleton bases.
    if (not all(isfinite(x) for x in (*t,*q,*s)) or
            max(abs(v-1.) for v in s)>=.001):
        raise ValueError("Nonrigid original source driver")
    return Matrix.LocRotScale(t,q.normalized(),None)


class QualifiedRaiderClock:
    """Reconstructed rest-space handoffs and native rejoin at frame 267."""

    def __init__(self, fo4, addon):
        original = self.control = OwnedWornClock(fo4,addon,first_step_swing=False)
        self.names = original.names
        self.parents = original.parents
        sk_furn = FURN+"/characterassets/skeleton.hkx"
        sk_armor = PA+"/characterassets/skeleton.hkx"
        close = FURN+"/animations/enterfromstand.hkx"
        leave = FURN+"/animations/exittostand.hkx"
        idle = PA+"/animations/mt/idle.hkx"
        paths = (sk_furn,sk_armor,close,leave,idle)
        files = dict(read_gnrl(fo4/"Fallout4 - Animations.ba2",paths))
        decoder = load_decoder(addon)
        furniture,armor = [decoder._parse_skeleton_hkx(files[k]) for k in paths[:2]]
        entering,leaving,standing = [decoder._parse_animation_hkx(files[k]) for k in paths[2:]]
        if entering.num_frames != 252 or leaving.num_frames != 121 or standing.num_frames <= 7:
            raise ValueError("Unexpected original Raider anchor clocks")
        if tuple(n.casefold() for n in armor.bones) != self.names or tuple(armor.parents) != self.parents:
            raise ValueError("Inconsistent source-native rig")
        f_rest, p_rest = ({n:_source_rotation_only(m) for n,m in _world(rig).items()}
                          for rig in (furniture,armor))
        valid = {"pelvis","head","larm_forearm1","rarm_forearm1","larm_hand",
                 "rarm_hand","lleg_foot","rleg_foot"}
        if not valid <= (f_rest.keys() & p_rest.keys()):
            raise ValueError("Missing shared vanilla handoff bones")

        def remount(pose):
            world,local = [],[]
            for i,(name,pa) in enumerate(zip(self.names,self.parents,strict=True)):
                parent = world[pa] if pa >= 0 else Matrix.Identity(4)
                if name in pose:
                    placed = _source_rotation_only(pose[name]) @ f_rest[name].inverted() @ p_rest[name]
                else:
                    placed = parent @ _source_rotation_only(original.rest[i])
                world.append(placed)
                local.append(parent.inverted() @ placed)
            return tuple(local)

        self.closed = remount(_world(furniture,entering,251))
        self.exit = remount(_world(furniture,leaving,0))
        idle_world = _world(armor,standing,7)
        idle_local = tuple((idle_world[self.names[pa]].inverted() @ idle_world[n])
                       if pa >= 0 else idle_world[n] for n,pa in
                       zip(self.names,self.parents,strict=True))
        starts = original.motion["armor_start"]
        if len(starts) <= 7 or len(original.motion["armor_stop"]) != 66:
            raise ValueError("Unexpected original stand-to-walk or walk-to-stand length")
        rigid = lambda pose:tuple(_source_rotation_only(x) for x in pose)
        self.rejoin = tuple(_nlerp(a,b,_smooth(7./8.)) for a,b in
                            zip(rigid(idle_local),rigid(starts[6]),strict=True))
        self.next_step = rigid(starts[7])
        self.terminal_stop = rigid(original.motion['armor_stop'][-1])

    def _integer(self, frame, preview):
        if 252 <= frame <= 256:
            return self.closed
        if 257 <= frame <= 266:
            if not preview:
                raise ValueError("Unqualified source-only first step at frames 257--266")
            return tuple(_hermite(a,b,c,(frame-256.)/11.,11.) for a,b,c in
                         zip(self.closed,self.rejoin,self.next_step,strict=True))
        if frame == 267:
            return self.rejoin
        if 452 <= frame <= 460:
            w = _smooth((frame-452.)/8.)
            return tuple(_nlerp(a,b,w) for a,b in
                         zip(self.terminal_stop,self.exit,strict=True))
        world = self.control.sample(frame)
        return tuple((world[self.names[pa]].inverted() @ world[name])
                     if pa >= 0 else world[name] for name,pa in
                     zip(self.names,self.parents,strict=True))

    def sample(self, frame, *, preview=False):
        if not isfinite(frame) or not 253 <= frame < 460:
            raise ValueError("The Raider wearer owns only frames 253 .. <460")
        # Do not reinterpolate unrelated poses just to change these two handoffs.
        if 268. <= frame <= 452.:
            return self.control.sample(frame)
        lo = floor(frame)
        a = self._integer(lo,preview)
        if frame == lo:
            local = a
        else:
            b = self._integer(lo+1,preview)
            local = tuple(_nlerp(x,y,frame-lo) for x,y in zip(a,b,strict=True))
        # The native bank uses f32 xyz and xyzw, with no scale field. Decode
        # the pose exactly as the reader before evaluating any current-source
        # bind or pose stream. Products of the two rest rigs already have unit
        # scale in the source; deny unrepresentable components instead of
        # injecting an unchecked rescale into the pose.
        rigid = []
        for name,m in zip(self.names,self.control._world(local),strict=True):
            t,q,s = m.decompose()
            if not all(isfinite(x) for x in (*t,*q,*s)) or max(abs(x-1.) for x in s)>2.e-5:
                raise ValueError(f'Source mount {frame} {name} is not rigid enough for XYZ/XYZW: {tuple(s)}')
            rigid.append(Matrix.LocRotScale(t,q.normalized(),None))
        return dict(zip(self.names,rigid,strict=True))


class RaiderClockQualification(QualifiedRaiderClock):
    """Name this clock distinctly: preflight QA, not production acceptance."""
    @property
    def motion(self):
        return self.control.motion

    def _world(self, poses):
        return self.control._world(poses)

    def sample(self, frame):
        return super().sample(frame,preview=True)
