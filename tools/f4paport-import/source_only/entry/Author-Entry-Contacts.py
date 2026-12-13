
"""Constrained f120-137 hand grips. No authored poses/KF/cache recovered."""
from pathlib import Path
base=Path(__file__).with_name("Source-Entry-Stage.py")
exec(compile(base.read_text(encoding="utf-8-sig"),str(base),"exec"),globals())
sys.path.insert(0,str(stage.parent/"procedural-worn-joint-collar-v1"))
from owned_joint_collar_visibility import visible_crossings

# Each hold's physical substrate is the original moving frame. On the right
# the original outer plate is a second real blocking surface, never the grip goal.
roles={
 "L":{"aperture":("lleg_thigh","lleg_thigh_armor"),"bbox":(119.,123.,128.,134.),"event":125.,"max_shift":.64},
 "R":{"aperture":("rarm_upperarm","rarm_upperarm_armor"),"bbox":(121.5,125.,128.,136.),"event":125.,"max_shift":1.52}}
limbo=("Finger12","Finger22","Finger32")
stage_props=tuple(device[1])
leg_rest=R
parents={n:p for n,(p,_) in nlayout.items()}
def S(s,k):return f"Bip01 {s} {k}"
weights={}
for side in "LR":
    labels=("Hand",*limbo,"Finger42","Thumb12")
    parts=(tuple(device[0].values()) if side=="L" else (hands[side],))
    for n in labels:
        all_=[],0
        ids,offset=all_
        for part in parts:
            w=np.zeros(len(part.vertices))
            for n0,_m,i,t in part.skin:
                if n0==S(side,n):w[i]+=t
            ids += [int(i+offset) for i in np.flatnonzero(w>.63)]
            offset+=len(part.vertices)
        weights[side,n]=np.asarray(ids,dtype=int)
        if len(ids)<6:raise ValueError("Missing actual hand-group skin vertices")
def get(s,P):
    if s=="R":return skin_shape(hands[s],P),tuple(map(tuple,hands[s].triangles))
    hv={n:skin_shape(k,P) for n,k in device[0].items()}
    points=np.concatenate(tuple(hv.values()));faces=[]
    off=0
    for n,k in device[0].items():
        faces.extend(tuple(map(int,t+off)) for t in k.triangles);off+=len(hv[n])
    return points,tuple(faces)
def env(f,b):
    a,c,d,e=b
    t=min(1.,max(0.,(f-a)/(c-a)))*min(1.,max(0.,(e-f)/(e-d)))
    return t**3*(10+t*(-15+6*t))
@lru_cache(maxsize=20)
def site(f,side):
    v,tf=surfaces(f)["Frame"]
    return mt(v,tuple(t for i,t in enumerate(tf) if frame_tags[i] in roles[side]["aperture"]))
def near(f,s,x):
    t=site(f,s)
    q,n,i,d=t.find_nearest(Vector(x))
    return Vector(q), n,float(d)
def clamped(v,lim):
    return v if v.length<=lim else v.normalized()*lim
def pose_ch(s,P,w):
    U,E,W=(S(s,k) for k in ("UpperArm","Forearm","Hand"))
    ss,ee,hh=(P[n].translation for n in (U,E,W))
    v=w-ss;l=v.length
    a=(R[E].translation-R[U].translation).length;b=(R[W].translation-R[E].translation).length
    vr=v.normalized();l2=max(abs(a-b)+.0001,min(a+b-.0001,l))
    p=ee-ss-vr*((ee-ss).dot(vr))
    if p.length<.001: raise ValueError("Donor elbow pole became degenerate")
    z=(a*a-b*b+l2*l2)/(2*l2)
    E0=ss+vr*z+p.normalized()*sqrt(max(0.,a*a-z*z))
    W0=ss+vr*l2
    qU=(ee-ss).rotation_difference(E0-ss)@P[U].to_quaternion()
    qE=(hh-ee).rotation_difference(W0-E0)@P[E].to_quaternion()
    C=P.copy()
    C[U]=Matrix.LocRotScale(ss,qU,None)
    C[E]=Matrix.LocRotScale(E0,qE,None)
    C[W]=Matrix.LocRotScale(W0,P[W].to_quaternion(),None)
    re={U,E,W}
    for n,k in parents.items():
        if n not in re and k in re:
            loc=P[k].inverted()@P[n];loc.translation=(R[k].inverted()@R[n]).translation
            C[n]=C[k]@loc;re.add(n)
    return C,float(abs(l2-l))
def taps(f,s,verts,label,threshold=10.0):
    take=[]
    for j in weights[s,label]:
        x=Vector(verts[j]);q,n,d=near(f,s,x);normal=(x-q).dot(n)
        if d<threshold and normal>=-.06:take.append((d,int(j),q,n))
    return sorted(take,key=lambda v:v[0])
def initial_contacts(s):
    i=roles[s]["event"];O=get(s,stock(i))[0]
    opts=taps(i,s,O,"Hand")
    if not opts: raise ValueError(("No reachable named solid support",s))
    G=carrier(i)[roles[s]["aperture"][0]]
    picked=[]
    for d,j,q,n in opts:
        if not all((q-v[1]).length>.32 for v in picked):continue
        picked.append((j,q,n))
        if len(picked)>=5:break
    return [(j,G.inverted()@q,G.to_quaternion().inverted()@n) for j,q,n in picked]
binding={s:initial_contacts(s) for s in "LR"}
def curl(f,s,P,group,w):
    chain=group[:-1]+"1"
    p=S(s,chain);child=S(s,group)
    V=get(s,P)[0];obs=taps(f,s,V,group,3.0)
    # Keep existing close contact. A badly misplaced finger is not masked by over-flex.
    if not obs or obs[0][0]<.30:return P
    d,i,Q,n=obs[0]
    piv=P[p].translation
    x=Vector(V[i])-piv;y=Q+n*.10-piv
    if x.length<1.e-3 or y.length<1.e-3:return P
    normal=x.rotation_difference(y)
    if normal.angle>np.pi:normal.negate()
    q=Quaternion(normal.axis,min(np.deg2rad(12.),normal.angle*.78)*w)
    D=Matrix.Translation(piv)@q.to_matrix().to_4x4()@Matrix.Translation(-piv)
    O=P.copy()
    O[p]=D@P[p];O[child]=D@P[child]
    return O
def edit(f):
    A=stock(f);P=A;deficit={}
    for s,d in roles.items():
        w=env(f,d["bbox"])
        if w==0.:continue
        X=get(s,P)[0]
        G=carrier(f)[d["aperture"][0]]
        residual=[m(G@q+(G.to_quaternion()@n)*.14-Vector(X[i])) for i,q,n in binding[s]]
        dx=clamped(Vector(np.median(residual,axis=0)),d["max_shift"])*w
        P,loss=pose_ch(s,P,P[S(s,"Hand")].translation+dx)
        for group in limbo:
            P=curl(f,s,P,group,w)
        deficit[s]=loss
    return P,deficit
def world_distance(x,p):
    return (x-p).length
def report_contact(f,s,V):
    res={}
    for n in ("Hand",*limbo,"Finger42","Thumb12"):
        rr=taps(f,s,V,n,50.)
        ds=sorted([near(f,s,V[j])[2] for j in weights[s,n]])
        res[n]={"near_clear_side":sum(t[0]<=.50 for t in rr),"p5mean_u":float(np.mean(ds[:5]))}
    return res
def scene_actor(s,P):
    V,F=get(s,P)
    x=list(V);t=list(F);i=tuple(range(len(F)))
    all_v=np.concatenate([skin_shape(z,P) for z in bodies.values()])
    all_f=[];ofs=0
    for z in bodies.values():
        all_f.extend(tuple(map(int,v+ofs)) for v in z.triangles);ofs+=len(z.vertices)
    return np.asarray(x),tuple(t),i,all_v,tuple(all_f)
def visible(f,s,P):
    v,t,idx,b,bt=scene_actor(s,P)
    metal=surfaces(f)
    A={}
    for label,geo in (("frame",{"Frame":metal["Frame"]}),("plates",metal)):
        r,w=visible_crossings(v,t,idx,b,bt,geo)
        S={}
        for k,dep in w.items():
            n=k[0]
            if n not in S:S[n]=[0,0.]
            val=S[n]
            val[0]+=1;val[1]=max(val[1],dep[0])
        A[label]=S
    return A

if __name__=="__main__":
    frames=sorted(set([float(t) for t in np.arange(118.,137.01,.5)]+[121.25,122.75,124.75,126.25,127.75,131.25,133.25,135.75,195.,219.,244.,252.]))
    measure={}
    by_side={"L":{}, "R":{}}
    same=0;proved=[]
    min_lim=0.
    for f in frames:
        A=stock(f);B,loss=edit(f)
        if all(env(f,d["bbox"])==0 for d in roles.values()):
            assert all(B[k]==A[k] for k in A);same+=1
        min_lim=max(min_lim,*loss.values()) if loss else min_lim
        for s in "LR":
            V=get(s,A)[0];W=get(s,B)[0]
            for h,j in (("UpperArm","Forearm"),("Forearm","Hand"),("Hand","Finger1"),("Finger1","Finger11"),("Finger11","Finger12")):
                a=world_distance(A[S(s,h)].translation,A[S(s,j)].translation)
                b=world_distance(B[S(s,h)].translation,B[S(s,j)].translation)
                reference=world_distance(R[S(s,h)].translation,R[S(s,j)].translation) if env(f,roles[s]["bbox"]) else a
                if abs(reference-b)>0.00025:raise ValueError(("Pose changed original bone length",s,f,h,abs(reference-b)))
            report={"A":report_contact(f,s,V),"B":report_contact(f,s,W),"max_mesh_travel_u":float(np.max(np.linalg.norm(W-V,axis=1)))}
            if f in (120.,122.5,124.75,125.,126.25,128.,131.25,132.,134.,136.):
                report["visualA"]=visible(f,s,A);report["visualB"]=visible(f,s,B)
            measure.setdefault(f,{})[s]=report
            if f in (122.5,124.75,125.,126.25,128.,131.25,132.):
                print("ENTRY_GRIP_QA",f,s,json.dumps(report,separators=(",",":")),flush=True)
    
    # Device/arm collision check covers actual rigid props as well as both physical left glove halves.
    def apparatus(f,P):
        g=surfaces(f)
        pp=left_parts(P)
        A={}
        for kind,parts in zip(("glove","device"),device,strict=True):
            for n,part in parts.items():
                t=mt(pp[kind][n],tuple(map(tuple,part.triangles)))
                A[n]={k:len(t.overlap(mt(v,tf))) for k,(v,tf) in g.items() if k in ("Frame","PA_T45_LArm:1","PA_T45_Body:0","PA_T45_LLeg:2")}
        return A
    hardware={}
    for f in (120.,122.5,124.75,125.,126.25,128.,131.25,195.,219.,244.,252.):
        A,B=stock(f),edit(f)[0]
        a,b=apparatus(f,A),apparatus(f,B)
        hardware[f]={"A":a,"B":b}
        print("ENTRY_PIPBOY_RAW",f,json.dumps(hardware[f],separators=(",",":")),flush=True)
    print("SOURCE_ENTRY_GRIP_SUMMARY",json.dumps({"frames":len(frames),"exact_guards":same,"max_unreachable_u":min_lim,
     "no_mount":True,"terminal_pose_changed":False,"hold_contact":False}),flush=True)
    (stage/"ENTRY-CONTACT-CANDIDATE-CHECKS.json").write_text(json.dumps({"grip":measure,"apparatus":hardware,
     "inputs":game_inputs,"recipe":roles,"integrated":False},indent=2),encoding="utf-8")
    
