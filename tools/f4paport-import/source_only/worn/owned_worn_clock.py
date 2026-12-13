"""Source-driven PowerArmorRace clock for the local Courier worn preview.

Donors are decoded from the player's installed animations. Authored inputs are
only phase markers and a short blend at the closing-to-step transition. This
does not provide the independently authored closed wear and facial corrections.
"""
from math import floor,isfinite,sqrt
from mathutils import Matrix,Quaternion,Vector

from armor_seated_geometry import _world
from prepare_inputs import FURN,read_gnrl
from verify_donors import load_decoder
from worn_source import read_worn

CLOSED=253
WALK_START=261
WALK_LOOP=315
WALK_STOP=387
EXIT_BLEND=452
EXIT=460
SWING_BEGIN=256
SWING_JOIN=267
# Forward derivative from the native starting step; interval measured in frames.
_TANGENT_INTERVAL=0.0625


def _matrix(row):
    t,q,s=row
    x,y,z,w=q
    return Matrix.LocRotScale(Vector(t),Quaternion((w,x,y,z)),Vector(s))


def _blend(a,b,w):
    if w<=0.:return a
    if w>=1.:return b
    at,aq,ast=a.decompose();bt,bq,bst=b.decompose()
    return Matrix.LocRotScale(at.lerp(bt,w),aq.slerp(bq,w),ast.lerp(bst,w))


def _ease(u):
    u=max(0.,min(1.,u))
    return u*u*u*(10.+u*(-15.+6.*u))


class OwnedWornClock:
    def __init__(self,fo4,addon,*,first_step_swing=False):
        self.first_step_swing=first_step_swing
        self._right_swing=None
        data=read_worn(fo4,addon)
        ar=data["armor"]
        self.names=tuple(n.casefold() for n in ar["bones"])
        self.parents=tuple(ar["parents"])
        if len(set(self.names))!=len(self.names) or len(self.names)!=110:
            raise ValueError("Unsupported native PowerArmorRace skeleton")
        self.motion={key:tuple(tuple(_matrix(local) for local in row)
                     for row in data["clips"][key]["frames"])
                     for key in ("armor_start","armor_walk","armor_stop")}
        self.rest=tuple(_matrix(r) for r in ar["rest"])
        key=(FURN+"/characterassets/skeleton.hkx",FURN+"/animations/enterfromstand.hkx",
             FURN+"/animations/exittostand.hkx")
        raw=dict(read_gnrl(fo4/"Fallout4 - Animations.ba2",key))
        codec=load_decoder(addon)
        f=codec._parse_skeleton_hkx(raw[key[0]])
        opening=codec._parse_animation_hkx(raw[key[1]])
        if opening.num_frames!=252:
            raise ValueError("Unexpected furniture closing clock")
        source=_world(f,opening,opening.num_frames-1)
        required={"pelvis","head","larm_forearm1","rarm_forearm1","larm_hand","rarm_hand"}
        if not required<=source.keys() or not required<=set(self.names):
            raise ValueError("Missing shared furniture/PowerArmorRace handoff drivers")
        # Place genuine shared furniture drivers in native order while preserving
        # the original rest-local link for every native-only bone.
        active=[]
        for i,(name,pa) in enumerate(zip(self.names,self.parents,strict=True)):
            parent=active[pa] if pa>=0 else Matrix.Identity(4)
            active.append(source[name] if name in source else parent@self.rest[i])
        self.closed=tuple((active[pa].inverted() if pa>=0 else Matrix.Identity(4))@active[i]
                          for i,pa in enumerate(self.parents))

        # After the last native stop sample, the wearer converges into
        # furniture's first original exit pose. The transition still owns
        # the first exit frame (460); native wearer never owns that frame.
        exiting=codec._parse_animation_hkx(raw[key[2]])
        native_stop=self.motion["armor_stop"]
        if exiting.num_frames!=121 or WALK_STOP+len(native_stop)-1!=EXIT_BLEND:
            raise ValueError("Unexpected native stop or furniture exit clock")
        exit_world=_world(f,exiting,0)
        if not required<=exit_world.keys():
            raise ValueError("Missing shared native furniture exit drivers")
        active=[]
        local=[]
        for name,pa,previous in zip(self.names,self.parents,native_stop[-1],strict=True):
            parent=active[pa] if pa>=0 else Matrix.Identity(4)
            spot=exit_world[name] if name in exit_world else parent@previous
            active.append(spot)
            local.append(parent.inverted()@spot)
        self.preexit=tuple(local)

    @staticmethod
    def _at(phase,frame):
        index=max(0.,min(float(len(phase)-1),frame))
        a=floor(index)
        b=min(a+1,len(phase)-1)
        return tuple(_blend(p,q,index-a) for p,q in zip(phase[a],phase[b],strict=True))

    def _world(self,poses):
        world=[]
        for pa,m in zip(self.parents,poses,strict=True):
            world.append(world[pa]@m if pa>=0 else m.copy())
        return world

    def _right_first_swing(self,poses,world,frame):
        """Fixed-length right swing through f257–266 from native motion only.

        Its projected Y should not lurch into the step before the foot lift.
        At f256 velocity is zero; at f267 match the stock position and forward
        velocity. The pelvis, left leg, foot orientation and later gait stay
        on the existing clock. Missing, singular or unreachable input is
        rejected, not forced into a stretched leg.
        """
        if self._right_swing is None:
            chain=tuple(self.names.index(name)
                        for name in ("rleg_thigh","rleg_calf","rleg_foot"))
            a,b,c=chain
            if self.parents[b]!=a or self.parents[c]!=b:
                raise ValueError("Right first swing requires the native direct leg chain")
            initial=self._world(self.closed)[c].translation
            start=self.motion["armor_start"]
            end=SWING_JOIN-WALK_START
            terminal=self._world(self._at(start,end))[c].translation
            later=self._world(self._at(start,end+_TANGENT_INTERVAL))[c].translation
            self._right_swing=(chain,initial,terminal,(later-terminal)/_TANGENT_INTERVAL)
        (hip,knee,foot),start,end,velocity=self._right_swing
        span=SWING_JOIN-SWING_BEGIN
        t=(frame-SWING_BEGIN)/span
        q1=t*t*(3.-2.*t)
        goal=start.lerp(end,q1)+(t*t*(t-1.)*span)*velocity

        root,old_knee,old_foot=(world[i].translation for i in (hip,knee,foot))
        upper=old_knee-root
        lower=old_foot-old_knee
        a,b,d=upper.length,lower.length,(goal-root).length
        if min(a,b,d)<1e-6 or not abs(a-b)<d<a+b:
            raise ValueError("Original leg lengths cannot reach the first-swing foot path")
        axis=(goal-root)/d
        tangent=upper-axis*upper.dot(axis)
        if tangent.length<1.e-5:
            raise ValueError("Singular bend plane for native first-step swing")
        x=(d*d+a*a-b*b)/(2*d)
        c=sqrt(max(a*a-x*x,0.))
        target_knee=root+x*axis+c*tangent.normalized()
        hq=upper.rotation_difference(target_knee-root)
        kq=lower.rotation_difference(goal-target_knee)
        driven={hip:hq.to_matrix().to_4x4()@world[hip],
                knee:kq.to_matrix().to_4x4()@world[knee],
                foot:world[foot].copy()}
        for i,position in ((hip,root),(knee,target_knee),(foot,goal)):
            driven[i].translation=position
        solved=[]
        for i,(pa,m) in enumerate(zip(self.parents,poses,strict=True)):
            solved.append(driven.get(i) if i in driven else
                          solved[pa]@m if pa>=0 else m.copy())
        return solved

    def sample(self,frame):
        if not isfinite(frame) or not CLOSED<=frame<EXIT:
            raise ValueError("The native wearer owns only frames 253 .. <460")
        if frame<WALK_LOOP:
            step=self._at(self.motion["armor_start"],frame-WALK_START)
            mix=_ease((frame-(WALK_START-4))/10.)
            poses=tuple(_blend(a,b,mix) for a,b in zip(self.closed,step,strict=True))
        elif frame<WALK_STOP:
            track=self.motion["armor_walk"]
            poses=self._at(track,(frame-WALK_LOOP)%(len(track)-1))
        else:
            poses=self._at(self.motion["armor_stop"],frame-WALK_STOP)
            if frame>EXIT_BLEND:
                u=(frame-EXIT_BLEND)/(EXIT-EXIT_BLEND)
                w=u*u*(3.-2.*u)
                poses=tuple(_blend(a,b,w) for a,b in zip(poses,self.preexit,strict=True))
        world=self._world(poses)
        if self.first_step_swing and SWING_BEGIN<frame<SWING_JOIN:
            world=self._right_first_swing(poses,world,frame)
        return dict(zip(self.names,world,strict=True))

