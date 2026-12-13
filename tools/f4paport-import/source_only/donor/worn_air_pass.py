"""Reconstructed pre-v35 air pass. No sampled source poses are embedded."""
from math import sqrt

IDLE_WEIGHTS = {"Arm_UpperArm":.62,"Arm_ForeArm1":.39,
                "Leg_Thigh":.31,"Leg_Calf":.28,"Leg_Foot":.20}

def nlerp(a,b,u):
    sign=-1 if sum(x*y for x,y in zip(a,b))<0 else 1
    q=[x*(1-u)+sign*y*u for x,y in zip(a,b)]
    norm=sqrt(sum(x*x for x in q))
    return [x/norm for x in q]

def lerp(a,b,u):
    return [x+(y-x)*u for x,y in zip(a,b)]

def apply_air(pack):
    bones=pack["armor"]["bones"]
    clips=pack["clips"]
    idle=clips["armor_idle"]["frames"][0]
    for key in ("jump_up","fall_loop"):
        clip=clips[key]
        frames=clip["frames"]
        for i,frame in enumerate(frames):
            t=i*clip["duration"]/(len(frames)-1)
            u=max(0.,min(1.,(t-.045)/.215)) if key=="jump_up" else 1.
            weight=u*u*(3-2*u)
            if weight==0:continue
            for side in "LR":
                for joint,w in IDLE_WEIGHTS.items():
                    j=bones.index(side+joint)
                    frame[j]=[frame[j][0],nlerp(frame[j][1],idle[j][1],weight*w),frame[j][2]]
    for key in ("land","hard_land"):
        clip=clips[key]
        frames=clip["frames"]
        dt=clip["duration"]/(len(frames)-1)
        landing=frames[:]
        for i in range(len(landing)):
            t=i*dt
            if i==0 or t>=.31:continue
            sample=i*(1-.62*(1-t/.31)**2)
            j=int(sample)
            u=sample-j
            frames[i]=[[lerp(a,d,u),nlerp(b,e,u),lerp(c,f,u)]
                       for (a,b,c),(d,e,f) in zip(landing[j],landing[j+1])]