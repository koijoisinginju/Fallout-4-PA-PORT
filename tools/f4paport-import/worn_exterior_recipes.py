"""Private draft authored guide rules. Not a complete Prepare producer."""
import math
from mathutils import Quaternion as Q, Vector as V
import worn_exterior_native as n

ACTIONS={
    'R02454':('l',69,105,'bridge',25.,4,1.), 'R01790':('l',117,133,'plane',55,6,1.),
    'R01287':('r',8,22,'bridge',15.,2,1.), 'R01979':('r',29,52,'pole',-.3,3,.65),
    'R01985':('r',29,52,'pole',-.3,3,.65), 'R01963':('r',42,52,'outside',15.,1,.65),
    'R01969':('r',42,52,'outside',15.,1,.65), 'R01284':('r',7,21,'plane',-60,2,1.),
    'R01281':('r',12,21,'outside',11.,3,1.),
    'R03025':('r',0,4,'plane',20,1,1.), 'R03640':('r',0,4,'plane',20,1,1.),
    'R02427':('r',73,86,'outside',4.,1,1.), 'R02433':('r',73,86,'outside',4.,1,1.),
    'R03471':('l',39,52,'plane',20,3,1.), 'R03474':('l',39,52,'plane',20,3,1.),
    'R03477':('l',42,52,'pole',.25,1,1.), 'R03480':('l',42,52,'pole',.25,1,1.),
}
CLONES={'R01322':'R01287','R01319':'R01284','R01316':'R01281'}

def e(i,a,d):
    return n.ease((i-a)/d)
def out(i,b,d):
    return n.ease((b-i)/d)
def section(i,a,b,enter,exit,strength):
    return strength*e(i,a,enter)*out(i,b,exit)
def window(a,b,enter,exit,strength):
    return lambda i:section(i,a,b,enter,exit,strength)

# All angles below are author-selected rotations about the native shoulder–
# wrist axis. A side correction never edits joint translations, stock tracks,
# stock action clocks or dispatch events.
TRANS={
    'R01272':('l',-30,lambda i:round(.6*e(i,3,9),7)*e(i,0,8)*out(i,19,8)*out(i,25,9)),
    'R01273':('l',-35,lambda i:section(i,0,26,10,9,.6)*e(i,1,2)+section(i,36,63,9,10,.6)),
    'R01307':('l',-42,lambda i:round(.51*e(i,5,8),7)*e(i,4,6)*out(i,15,6)),
    'R01308':('l',-28,window(17,33,8,8,.52)),
    'R01739':('r',55,lambda i:round(.68*e(i,2,11),7)*e(i,0,13)*out(i,26,13)*out(i,35,11)),
    'R01756':('r',36,window(35,60,10,10,.49)),
    'R01757':('l',-35,lambda i:section(i,0,53,10,10,.5)*e(i,0,10)*out(i,60,10)),
    'R01958':('r',67,window(2,60,18,18,.52)),
    'R01959':('r',67,window(0,56,18,18,.52)),
    'R01974':('r',67,window(0,60,18,18,.52)),
    'R01975':('r',67,window(0,54,18,18,.52)),
    'R02218':('r',55,window(0,60,12,12,.54)),
    'R02219':('r',55,window(0,60,12,12,.54)),
    'R02234':('r',55,window(3,60,12,12,.54)),
    'R02235':('r',55,lambda i:section(i,0,37,12,10,.54)*e(i,0,10)*out(i,41,12)),
    'R00610':('r',60,lambda i:round(.5*out(i,67,16),7)*e(i,0,12)*e(i,6,16)*out(i,62,12)),
    'R00611':('r',60,lambda i:section(i,10,17,9,8,.5)*e(i,0,16)+section(i,35,64,8,16,.5)),
    'R00645':('r',60,window(4,72,12,12,.5)),
    'R00646':('r',60,lambda i:section(i,10,17,9,8,.5)*e(i,0,12)+section(i,35,72,8,12,.5)),
    'R00840':('r',49,window(3,15,6,6,.5)),
    'R00841':('r',49,window(0,28,6,6,.54)),
    'R00858':('r',49,lambda i:.39*n.ease(min((i-2)/7,(12-i)/7))*e(i,0,4)),
    'R00859':('r',49,window(4,25,9,9,.5)),
    'R02406':('r',52,window(32,60,10,10,.5)),
    'R02407':('r',0,window(10,27,10,6,.52)),
    'R00370':('r',40,window(12,24,6,6,.45)),
    'R00371':('r',40,window(0,22,6,6,.6)),
}

# v4: chosen size-specific guard corridor for distinct stock primary geometry.
V4={
    'R01542':(-9.,74.,63,9), 'R01560':(-9.,74.,59,13),
    'R01542@clear':(10.,88.,52,9), 'R01560@clear':(10.,88.,54,7),
}
EARLY={
    'R01753':('l',[12.,12.,7.2,5.,10.,12.,9.,5.,3.,0.]),
    'R03170':('l',[12.,14.,12.6,5.,10.,12.,9.,5.,3.,0.]),
    'R01771':('l',[12.,14.,4.2,5.,7.,9.,8.,6.,4.,0.]),
    'R02515':('r',[-6.,-6.,1.,1.,0.,0.]),
}
SPIN=[28,43,34,31,38,53,77,195,275,294,303,312,320,334,350,360]
LATE_A=[None,None,6,16,24,21,11,None,None]
LATE_A_CLEAR=[None,None,None,None,None,2,4,None,None]

# Sleeve variants derived from two stock pose anchors with parallel transport.
SLEEVES={
    'R03237':(103,110,-91), 'R03240':(103,110,-91),
    'R03243':(102,110,20), 'R03246':(102,110,20),
    'R03489':(16,40,-50), 'R03492':(16,40,-50),
    'R03495':(16,40,50), 'R03498':(16,40,50),
    'R03585':(0,12,50), 'R03588':(0,12,50),
    'R03591':(5,12,1), 'R03594':(5,12,1),
}

def sleeve(route):
    a,b,extra=SLEEVES[route]
    F=n.sample_path(route,'r')
    B=n.basis.to_3x3()
    raw=[B@f['transverse'] for f in F]
    shaft=[B@f['shaft'] for f in F]
    path=[raw[a]]
    for p,c in zip(shaft[a:b],shaft[a+1:b+1]):
        path.append(p.rotation_difference(c)@path[-1])
    start=n.ang(path[0],raw[a],shaft[a])
    end=n.ang(path[-1],raw[b],shaft[b])
    C=[(v,0.)for v in raw]
    for i in range(a+1,b):
        u=(i-a)/(b-a)
        theta=start+n.angle(end-start)*n.ease(u)+extra*math.sin(math.pi*u)**2
        C[i]=(Q(shaft[i],math.radians(theta))@path[i-a],1.)
    return C

def rows(C):
    return [tuple(round(float(z),7) for z in (*v,w)) for v,w in C]
def trans_vector(f,side,a):
    axis=(f['wr']-f['sh']).normalized()
    v=n.project(V((-1. if side=='l' else 1.,0.,0.)),axis)
    return Q(axis,math.radians(a))@v if a else v
def known_recipes():
    return set(n.ROLL)|{'R01738','R02748','R02751'}|TRANS.keys()|V4.keys()|EARLY.keys()|ACTIONS.keys()|CLONES.keys()|SLEEVES.keys()|{'R00616','R00616@clear','R00651','R00651@clear'}
def sample(r):
    route=r.partition('@')[0]
    if route in n.ROLL:
        C=n.curves(route,n.sample_path(route,'r'))
        if route=='R01066':C=[(v,w if i<38 else 0.)for i,(v,w) in enumerate(C)]
        elif route=='R01067':C=[(v,round(w,7)*e(i,5,6))for i,(v,w) in enumerate(C)]
        elif route=='R02700':C=[(v,w if i>=5 else 0.)for i,(v,w) in enumerate(C)]
        return 'RightSleeve',rows(C)
    if route in SLEEVES:
        return 'RightSleeve', rows(sleeve(route))
    if route=='R01738':
        return 'LeftElbow',rows(n.curves(route,n.sample_path(route,'l')))
    if r in TRANS:
        s,a,w=TRANS[r]
        return ('LeftElbow' if s=='l'else'RightElbow'),rows([(trans_vector(f,s,a),w(i))for i,f in enumerate(n.sample_path(route,s))])
    if r in V4:
        first,last,k,step=V4[r]
        C=[((n.basis.to_3x3()@trans_vector(f,'r',first+(last-first)*e(i,k,step))).normalized(), section(i,53,77,3,4,1.))for i,f in enumerate(n.sample_path(route,'r'))]
        return 'RightElbow',rows(C)
    if r in ACTIONS or r in CLONES:
        # Alias path/digest plus role and duration must still match live catalog,
        # even though historical authoring chose the same guide for both.
        k=CLONES.get(r,r)
        if r!=k:
            need=(n.RT[r]['path'],n.RT[r]['dig'],n.RT[r]['role'],n.RT[r]['duration'])
            if need!=(n.RT[k]['path'],n.RT[k]['dig'],n.RT[k]['role'],n.RT[k]['duration']):
                raise ValueError(f"unsupported exterior native alias: {r}/{k}")
        s,*spec,gain=ACTIONS[k]
        C=n.writecurve(k,n.sample_path(k,s),s,*spec)
        return ('LeftElbow' if s=='l'else'RightElbow'),rows([(v,w*gain)for v,w in C])
    if r in EARLY:
        s,angles=EARLY[r]
        F=n.sample_path(route,s)
        return ('LeftElbow' if s=='l'else'RightElbow'),rows(n.early_curve(route,s,F,0,angles))
    if route in ('R02748','R02751'):
        F=n.sample_path(route,'r')
        return 'RightElbow',rows([(n.twist(f,SPIN[i-37] if 37<=i<=52 else 0.),1. if 41<=i<=51 else 0.)for i,f in enumerate(F)])
    if route in ('R00616','R00651'):
        return 'LeftElbow',[tuple(q)for q in n.profile(route,'l',31,LATE_A_CLEAR if '@'in r else LATE_A)]
    raise ValueError(f"No authored exterior recipe: {r}")
