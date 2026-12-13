"""Approved seated fit, v76 through v87. All input geometry is local stock."""
from copy import deepcopy
import math, subprocess
from importlib import import_module
from mathutils import Vector,Quaternion,Matrix
from paired_v35 import glob,qxy,serialize
from worn_boot_fit import joints,shapes,skin
from stock_pose_audit import decode,load_rig
from worn_fit_v87 import digit,fit_bind,fit_poses

def extract_mesh(tool,fnv,out,entry,name):
    dest=out/name
    subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",entry,dest],check=True)
    return dest

def write_rig(N,Struct,rig,target):
    nf=N.NifFile()
    nf.initialize("FO3",str(target),"NiNode","Scene Root")
    made={"Scene Root":nf.root}
    for n,(parent,t,q,scale) in rig.items():
        if n=="Scene Root":continue
        tr=Struct.TransformBuf()
        tr.store(t,q if isinstance(q,Matrix) else q.to_matrix(),(scale,)*3)
        made[n]=nf.add_node(n,tr,made[parent])
    nf.save()

def extend_fit(g,fh,p,emit,fnv,tool,out):
    b=g["bones"]
    world,row,localW=joints(g,fh,p)
    def frame_pose(samples):
        return glob(fh,{n:(Vector(x[0]),qxy(x[1])) for n,x in zip(p["bones"],samples)})
    def basis(P,mid,idx,pinky):
        X=(mid-P).normalized();Y=idx-pinky;Y=(Y-X*X.dot(Y)).normalized()
        return Matrix((X,Y,X.cross(Y))).transposed().to_quaternion()
    def framebasis(F,s):
        n=f"T45_{s}Arm_"
        return basis(F[n+"Hand"][0],F[n+"Finger31"][0],F[n+"Finger21"][0],F[n+"Finger51"][0])
    names=p["pilot_bones"];idle=p["clips"]["armor_idle"]
    opt={"L-shoulder":(2.2,-.7),"L-hand":(-2,.8,1.6),"R-shoulder":(2.2,-.7),"R-hand":(-1,0,-1.6)}
    def setjoint(r,n,G,P=None,Q=None):
     A,B=G[b[n][0]];t,q=r[n]
     r[n]=(tuple(B.inverted()@(P-A)) if P is not None else t,tuple((B.inverted()@Q).normalized()) if Q is not None else q)
    def chain(r,names3,G,deltaA,deltaC,Rend=None):
     a,m,c=names3
     A,Q=G[a]; B,R=G[m]; C,S=G[c]
     l=(B-A).length;k=(C-B).length
     tgt=A+deltaA;end=C+deltaC
     D=end-tgt; d=D.length
     if min(l,k,d)<.01 or d>l+k-.02 or d<abs(l-k)+.02:return False
     ax=D/d;pole=(B-tgt)-ax*(B-tgt).dot(ax)
     if pole.length<.05:return False
     sl=(d*d+l*l-k*k)/(2*d)
     knee=tgt+ax*sl+pole.normalized()*math.sqrt(max(0,l*l-sl*sl))
     setjoint(r,a,G,tgt,(B-A).rotation_difference(knee-tgt)@Q)
     W=world(r);setjoint(r,m,W,None,(C-B).rotation_difference(end-knee)@R)
     W=world(r);setjoint(r,c,W,None,S if Rend is None else Rend)
     W=world(r)
     assert (W[c][0]-end).length<.004
     assert abs((W[m][0]-W[a][0]).length-l)<.003 and abs((W[c][0]-W[m][0]).length-k)<.003
     return True
    def axes(F,s):
     u=(F['T45_RArm_Collarbone'][0]-F['T45_LArm_Collarbone'][0])
     u.z=0;u.normalize()
     forward=Vector((-u.y,u.x,0))
     if forward.y<0:forward=-forward
     return (u if s=='R' else -u),forward
    def Wt(sh,subset):
     out={}
     for n,(_,pairs) in sh[3].items():
      if subset(n):
       for i,v in pairs:out[i]=out.get(i,0)+v
     return out
    Hneutral=world(row(idle,0))
    Fneutral=frame_pose(idle['frames'][0])
    def anchored_shoulder(r,s,F,amount):
     n=f'Bip01 {s} ';m=f'T45_{s}Arm_UpperArm'
     G=world(r); A,Q=G[n+'UpperArm']; E,P=G[n+'Forearm']; hand=G[n+'Hand']
     out,fwd=axes(Fneutral,s); a,v=opt[s+'-shoulder']
     local=Fneutral[m][1].inverted()@(a*out+v*fwd)
     d=F[m][1]@local*amount
     length=(A-E).length
     D=(A+d-E).normalized()*length+E
     turn=(E-A).rotation_difference(E-D)
     setjoint(r,n+'UpperArm',G,D,turn@Q)
     W=world(r);setjoint(r,n+'Forearm',W,None,P)
     W=world(r)
     assert (W[n+'Forearm'][0]-E).length<.004 and (W[n+'Hand'][0]-hand[0]).length<.004
    def norm_blend(T):
     T=max(0.,min(1.,T)); return T*T*(3-2*T)
    def full(k,i):
     c=p['clips'][k];r=row(c,i);F=frame_pose(c['frames'][i])
     t=i/max(1,len(c['frames'])-1)
     u=1. if k in ('crouch_idle','crouch_walk') else 0.
     if k in ('crouch_in','crouch_out'):u=norm_blend(t if k=='crouch_in' else 1-t)
     for s in 'LR':
      a,v=opt[s+'-shoulder'];out,forward=axes(F,s);n=f'Bip01 {s} '
      if k in ('jump_up','fall_loop','land','hard_land'):
       # In the air do not move elbow or wrist relative to the metal rig.
       anchored_shoulder(r,s,F,1.)
       if k=='land' and t>.54:
        q=row(c,i);ys=norm_blend((t-.54)/.46);G=world(q)
        for k1 in (1.,.75,.5,.25):
         if chain(q,tuple(n+x for x in ('UpperArm','Forearm','Hand')),G,(out*a+forward*v)*k1,Vector()):break
        for nn in (n+'UpperArm',n+'Forearm',n+'Hand'):
         x,g=r[nn];y,h0=q[nn]
         r[nn]=(tuple(Vector(x).lerp(Vector(y),ys)),tuple(Quaternion(g).slerp(Quaternion(h0),ys)))
      else:
       shift=framebasis(F,s)@Vector(opt[s+'-hand'])*u
       G=world(r)
       for k1 in (1.,.75,.5,.25):
        if chain(r,tuple(n+x for x in ('UpperArm','Forearm','Hand')),G,(out*a+forward*v)*k1,shift*k1):break
     n='Bip01 L Thigh';knee='Bip01 L Calf';G=world(r)
     A,Q=G[n];B,R=G[knee]
     child=(B-A).normalized()
     setjoint(r,n,G,None,Quaternion(child,math.radians(10-16*u))@Q)
     H=world(r);setjoint(r,knee,H,None,R)
     return r


    target={f'Bip01 {s} {a}' for s in 'LR' for a in ('UpperArm','Forearm','Hand')}|{'Bip01 L Thigh','Bip01 L Calf','Bip01 L Foot'}
    for k,c in p['clips'].items():
     for i,y in enumerate(c['pilot_preview']):
      before=row(c,i); H=world(before); r=full(k,i);Z=world(r)
      assert (H['Bip01 Pelvis'][0]-Z['Bip01 Pelvis'][0]).length<.002
      for s in 'LR':assert (H[f'Bip01 {s} Foot'][0]-Z[f'Bip01 {s} Foot'][0]).length<.004
      for n in target:
       t,q=r[n];y[names.index(n)]=serialize((Vector(t),Quaternion(q)))
    p['clips']['land']['pilot_preview'][-1]=deepcopy(idle['pilot_preview'][0])
    emit(76,p)

    N=import_module("_t45_local_decoder.pyn.pynifly")
    Struct=import_module("_t45_local_decoder.pyn.structs")
    stock_path=extract_mesh(tool,fnv,out,"meshes/characters/_male/skeleton.nif","stock-pilot.local.nif")
    stock=load_rig(decode(tool,stock_path))
    suit=extract_mesh(tool,fnv,out,"meshes/armor/vaultsuit/m/outfit.nif","stock-suit.local.nif")
    outfit=[s for s in shapes(N.NifFile(str(suit))) if "cap" not in s[0].lower() and "meat" not in s[0].lower()]
    fs,=shapes(N.NifFile(str(out/"frame-donor.nif")),"T45Frame")
    choice={"R":(-2.,-2.7,-18.,.85),"L":(-2.,-3.5,18.,.85),"T":(1.,-1.8,12.,.86)}
    prior=choice
    by_suffix={"UpperArm":.90,"Forearm":.93,"Hand":.76,"ForeTwist":.89,"UpArmTwistBone":.90}
    profile={}
    for name,(parent,*_) in stock.items():
        profile[name]=by_suffix.get(name.split()[-1],profile.get(parent,1.))
    profile={n:x for n,x in profile.items() if abs(x-1.)>.001}
    profile["Bip01 L Thigh"]=profile["Bip01 L ThighTwist"]=choice["T"][3]
    basepose=p['clips']['armor_idle']
    F0=frame_pose(basepose['frames'][0])
    parts={
    'R': ('Bip01 R UpperArm','Bip01 R Forearm','Bip01 R Hand','T45_RArm_UpperArm'),
    'L': ('Bip01 L UpperArm','Bip01 L Forearm','Bip01 L Hand','T45_LArm_UpperArm'),
    'T': ('Bip01 L Thigh','Bip01 L Calf','Bip01 L Foot','T45_LLeg_Thigh')}
    def mutate(r,G,F,side,par):
     a,m,e,fn=parts[side]; A,Q=G[a];E,R=G[m];H,U=G[e]
     xo,xf=axes(F0,'L' if side=='T' else side)
     f=F[fn][1]@F0[fn][1].inverted()
     delta=f@(xo*par[0]+xf*par[1])
     roll=Quaternion((E-A).normalized(),math.radians(par[2]))
     if side=='T':
      if delta.length>.001:
       if not chain(r,(a,m,e),G,delta,Vector()):return False
       G=world(r); A,Q=G[a];E,R=G[m]
       roll=Quaternion((E-A).normalized(),math.radians(par[2]))
      setjoint(r,a,G,None,roll@Q)
      setjoint(r,m,world(r),None,R)
     else:
      Eaxis=(E-A).normalized()
      B=E+(A+delta-E).normalized()*(A-E).length
      Qnew=(E-A).rotation_difference(E-B)@roll@Q
      setjoint(r,a,G,B,Qnew)
      setjoint(r,m,world(r),None,R)
     return True
    run0=mutate
    def rotate_knee(r,deg):
     a,m,e,_=parts['T'];G=world(r)
     A,Q=G[a];E,R=G[m];H,U=G[e]
     axis=(H-A).normalized()
     Rk=Quaternion(axis,math.radians(deg))
     K=A+Rk@(E-A)
     setjoint(r,a,G,None,(E-A).rotation_difference(K-A)@Q)
     W=world(r)
     setjoint(r,m,W,None,(H-E).rotation_difference(H-K)@R)
     setjoint(r,e,world(r),None,U)
     assert (world(r)[e][0]-H).length<.004
    def setup(k,t):
     c=p['clips'][k];i=round((len(c['frames'])-1)*t);F=frame_pose(c['frames'][i])
     r=row(c,i)
     run0(r,world(r),F,'T',prior['T'])
     A=F['T45_LLeg_Thigh'][0];B=F['T45_LLeg_Calf'][0]
     D=(B-A);L=D.length;D.normalize()
     out=axes(F,'L')[0]
     X=(out-D*D.dot(out)).normalized()
     _,fv,_=skin(fs,F)
     fm=Wt(fs,lambda n: n.startswith('T45_LLeg_Thigh'))
     sm=[]
     bins=12
     for j in range(bins):
      lo,hi=(j-.8)*L/bins,(j+1.8)*L/bins
      select=[(v-A).dot(X) for i,v in enumerate(fv) if fm.get(i,0)>.46 and lo<=(v-A).dot(D)<=hi]
      sm.append((min(select),max(select)) if select else None)
     rr=[]
     for sh in outfit:
      m=Wt(sh,lambda n:n.startswith('Bip01 L Thigh'))
      pts=sorted(i for i,y in m.items() if y>.6)[::2]
      if not pts:continue
      contributions={}
      S=set(pts)
      for n,(mat,weights) in sh[3].items():
       if n in b:
        for q,s in weights:
         if q in S:contributions.setdefault(q,[]).append((n,mat@sh[1][q],s))
      rr.extend(v for v in contributions.values() if sum(vv[2] for vv in v)>.95)
     return r, A,D,L,X,sm,rr
    def test(z,rp):
     r0,A,D,L,X,sm,rr=rp
     r=dict(r0); rotate_knee(r,z)
     G=world(r);x=0;bad=0;n=0
     for v in rr:
      P=Vector()
      for bn,point,u in v:
       T,Q=G[bn];P+=(T+Q@(point*profile.get(bn,1.)))*u
      along=(P-A).dot(D)/L
      if .19<along<.88:
       i=math.floor(along*len(sm)); y=sm[i]
       if y is not None:
        vy=(P-A).dot(X)
        m=max(0.,y[0]-vy-.36)+2.*max(0.,vy-y[1]-.36)
        x+=m*m;bad+=m>.35;n+=1
     return round(x,3),bad,n
    train1=[setup(k,t) for k,t in [('crouch_idle',.2),('crouch_idle',.6),('crouch_walk',.12),('crouch_walk',.62)]];hold1=[setup(k,t) for k,t in [('crouch_idle',.8),('crouch_walk',.35),('crouch_walk',.82)]]
    def total(v,l):
     zz=[test(v,rp) for rp in l]
     return round(sum(q[0] for q in zz),4),sum(q[1] for q in zz),sum(q[2] for q in zz)
    best=[]
    h0=total(0,hold1)
    for k in range(-14,9,2):
     a1=total(k,train1);b1=total(k,hold1)
     print('MEDIAL THIGH',k,a1,b1,flush=True)
     if b1[0]<=h0[0]+.02:best.append((a1[0]+.75*b1[0]+.015*k*k,k))
    angle=min(best)[1]
    print('SELECTED KNEE',angle,flush=True)
    choice=prior
    crouch_weight=0.
    def mutate(r,G,F,s,o):
     fail=not run0(r,G,F,s,o)
     if not fail and s=='T' and angle and crouch_weight:rotate_knee(r,angle*crouch_weight)
     return not fail

    for side in "LR":
        profile[f"Bip01 {side} UpperArm"]=choice[side][3]
        profile[f"Bip01 {side}UpArmTwistBone"]=choice[side][3]
    S={None:1.}
    fitted={}
    original=N.NifFile(str(stock_path))
    for n,node in original.nodes.items():
        parent=node.parent.name if node.parent else None
        t,q,_=node.transform.read()
        t=Vector(t); Q=Matrix(q)
        curr=profile.get(n,S[parent]);S[n]=curr
        fitted[n]=(parent,t if digit(n) else t/S[parent],Q,curr/S[parent])
    target=out/"pilot-v82.local.nif"
    write_rig(N,Struct,fitted,target)
    for key,c in p['clips'].items():
     if key in ('entry','exit','enter','closed','open'): continue
     for i,y in enumerate(c['pilot_preview']):
      r=row(c,i);G=world(r);F=frame_pose(c['frames'][i])
      t=i/max(1,len(c['pilot_preview'])-1)
      crouch_weight=1. if key in ('crouch_idle','crouch_walk') else 0.
      if key=='crouch_in':crouch_weight=t*t*(3-2*t)
      if key=='crouch_out':crouch_weight=(1-t)*(1-t)*(1+2*t)
      for s,o in choice.items():
       for k in (1.,.8,.6,.4,.2,0.):
        if mutate(r,world(r),F,s,(o[0]*k,o[1]*k,o[2],o[3])):break
       else:raise AssertionError((s,key,i))
      W=world(r)
      for n in ['Bip01 L Foot','Bip01 R Foot','Bip01 L Hand','Bip01 R Hand','Bip01 Head','Bip01 Pelvis']:
       assert (G[n][0]-W[n][0]).length<.006,(key,i,n)
      for j,n in enumerate(names):
       pt,q=r[n];last=n.split()[-1]
       if not last.startswith(('Finger','Thumb')):pt=Vector(pt)/S.get(b[n][0],1.)
       y[j]=serialize((Vector(pt),Quaternion(q)))
    p['clips']['land']['pilot_preview'][-1]=deepcopy(p['clips']['armor_idle']['pilot_preview'][0])
    emit(82,p)

    # v85 read scale back from the saved NIF before applying the crouch pass.
    readback=load_rig(decode(tool,target))
    S={None:1.}
    for n,(parent,t,q,scale) in readback.items():S[n]=S[parent]*scale
    NAMES=p["pilot_bones"]
    a,m,e=("Bip01 L Thigh","Bip01 L Calf","Bip01 L Foot")
    best=(4.5,0.,18.,-15.)
    def unscaled(c,i):
     r=row(c,i)
     for n,(t,q) in r.items():
      if not n.split()[-1].startswith(('Finger','Thumb')):r[n]=(tuple(Vector(t)*S.get(b[n][0],1.)),q)
     return r
    def change(r,F,o,u):
     xa,ya,roll,sw=o
     R=world(r)
     A,Q=R[a]; E,Qe=R[m]; H,Qh=R[e]
     T=F['T45_LLeg_Thigh'][0];K=F['T45_LLeg_Calf'][0];side=T-F['T45_RLeg_Thigh'][0];axis=(K-T).normalized()
     V=(side-axis*side.dot(axis)).normalized()
     Z=V.cross(axis).normalized()
     if Z.z<0:Z=-Z
     d=(V*xa-Z*ya)*u
     if not chain(r,(a,m,e),R,d,Vector()):return False
     R=world(r); A,Q=R[a]; E,Qe=R[m]; H,Qh=R[e]
     # Bias knee to the inside of the stock mechanical knee plane, with
     # unchanged ankle and joint lengths; no limb scaling or reskinning.
     M=Quaternion((H-A).normalized(),math.radians(sw*u))
     J=A+M@(E-A)
     setjoint(r,a,R,None,((E-A).rotation_difference(J-A)@Quaternion((E-A).normalized(),math.radians(roll*u))@Q).normalized())
     setjoint(r,m,world(r),None,(H-E).rotation_difference(H-J)@Qe)
     setjoint(r,e,world(r),None,Qh)
     G=world(r)
     assert (G[e][0]-H).length<.003
     return True
    changed=0
    for k,c in p['clips'].items():
     if k not in ('crouch_idle','crouch_walk','crouch_in','crouch_out'):continue
     for i,y in enumerate(c['pilot_preview']):
      t=i/max(1,len(c['pilot_preview'])-1)
      x=t if k=='crouch_in' else 1-t if k=='crouch_out' else 1.
      u=x*x*(3-2*x)
      if u<.001:continue
      r=unscaled(c,i);G=world(r);F=frame_pose(c['frames'][i])
      if not any(change(r,F,best,u*gain) for gain in (1.,.8,.6,.4,.2,0.)):raise AssertionError((k,i))
      W=world(r)
      for n in ('Bip01 L Foot','Bip01 R Foot','Bip01 Pelvis','Bip01 Head','Bip01 L Hand','Bip01 R Hand'):
       assert (G[n][0]-W[n][0]).length<.006,(k,i,n)
      for n in (a,m,e):
       t,q=r[n]; y[NAMES.index(n)]=serialize((Vector(t)/S.get(b[n][0],1.),Quaternion(q)))
      changed+=1
    assert changed

    emit(85,p)
    fitted87,old_scale,new_scale=fit_bind(readback)
    fitted87={n:(parent,t,fitted[n][2],scale) for n,(parent,t,q,scale) in fitted87.items()}
    write_rig(N,Struct,fitted87,out/"pilot-v87.local.nif")
    corrected=fit_poses(p,stock,old_scale,new_scale)
    emit(87,corrected)
    return corrected
