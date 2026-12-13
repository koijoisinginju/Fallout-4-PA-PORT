"""Historical worn-only local fit steps from v58 through v70."""
from copy import deepcopy
import math
from mathutils import Vector,Quaternion,Matrix
from paired_v35 import glob, qxy, serialize
from worn_boot_fit import joints,flat

def extend(g,fh,p,emit):
    b=g["bones"]
    world,row,localW=joints(g,fh,p)
    def frame_pose(samples):
        return glob(fh,{n:(Vector(x[0]),qxy(x[1])) for n,x in zip(p["bones"],samples)})
    a,b0,z,yaw=-4.,-1.5,1.3,9.
    bfoot="T45_RLeg_Foot"
    right='Bip01 R Foot'
    pb=p['pilot_bones']; j=pb.index(right)
    _,stable=localW(p['clips']['armor_idle'],0)
    up_in_boot=stable[bfoot][1].inverted()@Vector((0,0,1))
    for name,c in p['clips'].items():
     for i,d0 in enumerate(c['pilot_preview']):
      H,F=localW(c,i);P,Q=H[right]
      A=F[bfoot][0]; up=(F[bfoot][1]@up_in_boot).normalized()
      to=F['T45_RLeg_Toe1'][0]-A; fw=(to-up*to.dot(up)).normalized()
      outward=fw.cross(up).normalized()
      disp=fw*a+outward*b0+up*z
      S,R=H[b[right][0]]
      t,k=d0[j]
      local=(R.inverted()@(Quaternion(up,math.radians(yaw))@Q)).normalized()
      d0[j]=serialize((Vector(t)+R.inverted()@disp,local))
    emit(58,p)
    H0,F0=localW(p['clips']['armor_idle'],0)
    fit={'L':(1.65,-.45,1.3),'R':(1.65,.9,1.)}
    def edit(row,n,H,position=None,rotation=None):
     P,Q=H[b[n][0]];t,q=row[n]
     row[n]=(tuple(Q.inverted()@(position-P)) if position is not None else t,tuple((Q.inverted()@rotation).normalized()) if rotation is not None else q)
    def arm(row,H,F,s,dx,dy):
     n=f'Bip01 {s} '; a=n+'UpperArm'; e=n+'Forearm'; k=n+'Hand'
     A,QA=H[a]; E,QE=H[e]; K,QK=H[k]
     f=f'T45_{s}Arm_'
     R=F[f+'ForeArm1'][1]
     disp=R@(arm_basis[s][0]*dx+arm_basis[s][1]*dy)
     # Move the elbow inside the armor while retaining the original hand world transform.
     goal=E+disp
     Q1=(E-A).rotation_difference(goal-A)@QA
     Q2=(K-E).rotation_difference(K-goal)@QE
     edit(row,a,H,rotation=Q1)
     J=world(row)
     edit(row,e,J,position=goal,rotation=Q2)
     J=world(row)
     edit(row,k,J,position=K,rotation=QK)
     assert (world(row)[k][0]-K).length<.001
     return row
    X=flat(F0['T45_RArm_UpperArm'][0]-F0['T45_LArm_UpperArm'][0])
    Y=Vector((-X.y,X.x,0))
    arm_basis={}
    for s in 'LR':
     r=F0[f'T45_{s}Arm_ForeArm1'][1].inverted()
     arm_basis[s]=(r@(X*(1 if s=='R' else -1)),r@Y)
    assert set(fit)==set('LR')
    pb=p['pilot_bones']
    focus={f'Bip01 {s} {n}' for s in 'LR' for n in ('UpperArm','Forearm','Hand','Foot')}
    ups={s:F0[f'T45_{s}Leg_Foot'][1].inverted()@Vector((0,0,1)) for s in 'LR'}
    for name,c in p['clips'].items():
     for i,stored in enumerate(c['pilot_preview']):
      r=row(c,i);H,F=localW(c,i)
      for s,(x,y,z) in fit.items():
       if x or y:arm(r,H,F,s,x,y)
       n=f'Bip01 {s} Foot'
       up=F[f'T45_{s}Leg_Foot'][1]@ups[s]
       edit(r,n,H,position=H[n][0]+up*z)
      for n in focus:
       stored[pb.index(n)]=serialize((Vector(r[n][0]),Quaternion(r[n][1])))
      new=world(row(c,i))
      for s in 'LR':
       n=f'Bip01 {s} Hand'
       assert (new[n][0]-H[n][0]).length<.001 and abs(new[n][1].dot(H[n][1]))>.99999,(name,i,n)
    emit(59,p)
    a,x,z,roll=-.9,.95,1.4,2
    i0=p['clips']['armor_idle']; H0,F0=localW(i0,0)
    pr='Bip01 Pelvis';fr='T45_Pelvis';rf='Bip01 R Foot';bf='T45_RLeg_Foot'
    Hp,_=H0[pr];Fp,Fq=F0[fr]; seat=Fq.inverted()@(Hp-Fp)
    boot_up=F0[bf][1].inverted()@Vector((0,0,1))
    pb=p['pilot_bones']
    active={'armor_walk','armor_run','armor_sprint','crouch_idle','crouch_walk','jump_up','fall_loop','land'}
    max_fit=0.
    for k,c in p['clips'].items():
     for i,y in enumerate(c['pilot_preview']):
      r=row(c,i);H,F=localW(c,i)
      A,Q=F[bf];P,R=H[rf]
      up=(Q@boot_up).normalized()
      fw=F['T45_RLeg_Toe1'][0]-A
      fw=(fw-up*fw.dot(up)).normalized(); out=fw.cross(up)
      edit(r,rf,H,position=P+fw*a+out*x+up*z,rotation=Quaternion(fw,math.radians(roll))@R)
      changed={rf}
      if k in active:
       A,Q=F[fr];P,_=H[pr]; D=A+Q@seat-P
       if D.length>0.25:
        # Match the seated pelvis fit without dragging either leg or the torso.
        D=D.normalized()*(D.length-.25)
        D=D.normalized()*min(D.length,2.25)
        edit(r,pr,H,position=P+D)
        G=world(r)
        for s in 'LR':
         n=f'Bip01 {s} Thigh'; edit(r,n,G,position=H[n][0]);changed.add(n)
        changed.add(pr);max_fit=max(max_fit,D.length)
      for n in changed:
       t,q=r[n];y[pb.index(n)]=serialize((Vector(t),Quaternion(q)))
      if k in active:
       G=world(row(c,i))
       for n in ('Bip01 L Foot','Bip01 L Hand','Bip01 R Hand'):
        assert (G[n][0]-H[n][0]).length<.002
    def mix(a,b,u):
     return serialize((Vector(a[0]).lerp(Vector(b[0]),u),qxy(a[1]).slerp(qxy(b[1]),u).normalized()))
    land=p['clips']['land']
    for track in ('frames','pilot_preview'):
     first=i0[track][0]
     for i,at in enumerate(land[track]):
      t=i/(len(land[track])-1)
      v=max(0.,min(1.,(t-.48)/.52))
      u=v*v*v*(v*(6*v-15)+10)
      if u>0.: land[track][i]=[mix(r,s,u) for r,s in zip(at,first)] if u<1 else deepcopy(first)
     assert land[track][-1]==i0[track][0]
    emit(61,p)
    def basis(P,mid,idx,pinky):
     X=(mid-P).normalized();Y=idx-pinky;Y=(Y-X*X.dot(Y)).normalized()
     return Matrix((X,Y,X.cross(Y))).transposed().to_quaternion()
    def framebasis(F,side):
     n=f'T45_{side}Arm_'
     return basis(F[n+'Hand'][0],F[n+'Finger31'][0],F[n+'Finger21'][0],F[n+'Finger51'][0])
    local={}
    W=world({})
    for side in 'LR':
     n=f'Bip01 {side} '; P,Q=W[n+'Hand']
     local[side]=Q.inverted()@basis(P,W[n+'Finger2'][0],W[n+'Finger1'][0],W[n+'Finger4'][0])
    out={'L':(-1,1,1),'R':(-1,1,-1)}
    pb=p['pilot_bones']; fset={n for n in pb if (' Finger' in n or ' Thumb' in n) and n in b}
    focus=fset|{f'Bip01 {s} Hand' for s in 'LR'}
    assert len(fset)>=20,len(fset)
    def limit(q,goal,deg):
     q=Quaternion(q).normalized(); goal=Quaternion(goal).normalized()
     ang=math.degrees(q.rotation_difference(goal).angle)
     ang=min(ang,360-ang)
     if ang>deg: return q.slerp(goal,deg/ang).normalized()
     return goal
    def pose(r,F,s,adjust):
     n=f'Bip01 {s} '; name=n+'Hand'
     G=world(r); P,Q0=G[name]; E=G[n+'Forearm'][0]
     A,R=G[b[name][0]]
     # Natural stock local orientation, with the glove's approach, not a forced finger-twist.
     native=R@Quaternion(b[name][2])
     Q=limit(native,Q0,20)
     X=P+framebasis(F,s)@Vector(adjust)
     along=(X-E).normalized()
     palm=(Q@local[s])@Vector((1,0,0))
     angle=math.degrees(palm.angle(along,0.))
     if angle>10:
      turn=palm.rotation_difference(along)
      Q=Quaternion().slerp(turn,(angle-10)/angle)@Q
     u=dict(r)
     u[name]=(tuple(R.inverted()@(X-A)),tuple((R.inverted()@Q).normalized()))
     for key in fset:
      if not key.startswith(n):continue
      _,stock_t,stock_q,*_=b[key]
      q=u[key][1]
      max_deg=12 if 'Thumb' in key else 18
      u[key]=(tuple(stock_t),tuple(limit(stock_q,q,max_deg)))
     return u
    for k,c in p['clips'].items():
     for i,y in enumerate(c['pilot_preview']):
      r=row(c,i); F=frame_pose(c['frames'][i])
      for s in 'LR':r=pose(r,F,s,out[s])
      for n in focus:
       t,q=r[n];y[pb.index(n)]=serialize((Vector(t),Quaternion(q)))
    emit(65,p)
    opt={'L':(0.,0.,2.),'R':(-.5,0.,-1.5)}
    maxangle=0.
    for k,c in p['clips'].items():
     for i,y in enumerate(c['pilot_preview']):
      r=row(c,i); G=world(r);F=frame_pose(c['frames'][i])
      for s in 'LR':
       name=f'Bip01 {s} Hand';P,Q=G[name];E=G[f'Bip01 {s} Forearm'][0]
       A,R=G[b[name][0]]
       shift=framebasis(F,s)@Vector(opt[s])
       old=P-E
       while abs((P+shift-E).length-old.length)>.95:shift*=.75
       v=P+shift
       t=(R.inverted()@(v-A))
       angle=math.degrees((v-E).angle((Q@local[s])@Vector((1,0,0))))
       maxangle=max(maxangle,angle)
       y[pb.index(name)]=[list(t),y[pb.index(name)][1]]
    idle=p['clips']['armor_idle']
    assert p['clips']['land']['pilot_preview'][-1]==idle['pilot_preview'][0]
    assert maxangle<21,maxangle
    emit(66,p)
    names=p['pilot_bones']; n='Bip01 Spine2'
    wards=('Bip01 LPauldron','Bip01 RPauldron')
    clav=('Bip01 L Clavicle','Bip01 R Clavicle')
    target={n,*wards,*clav}; shifts={}
    for name,c in p['clips'].items():
     span=[]
     for i,y in enumerate(c['pilot_preview']):
      H=world(row(c,i));F=frame_pose(c['frames'][i])
      a=F['T45_LArm_Collarbone'][0]; b0=F['T45_RArm_Collarbone'][0]
      X=(b0-a).normalized(); C=(a+b0)*.5
      pos=H['Bip01 Neck'][0]
      err=(pos-C).dot(X); assert abs(err)<2.0,(name,i,err)
      disp=-X*err
      parent=H[b[n][0]][1]
      idx=names.index(n);t,q=y[idx]
      y[idx]=[list(Vector(t)+parent.inverted()@disp),q]
      for k in wards:
       if k not in names:continue
       assert b[k][0]==n
       j=names.index(k);t,q=y[j]
       y[j]=[list(Vector(t)-H[n][1].inverted()@disp),q]
      J=world(row(c,i))
      for k in clav:
       if (J[k][0]-H[k][0]).length>.0001:
        j=names.index(k);t,q=y[j]
        R=J[b[k][0]][1]
        y[j]=[list(Vector(t)+R.inverted()@(H[k][0]-J[k][0])),q]
      J=world(row(c,i))
      assert abs((J['Bip01 Neck'][0]-C).dot(X))<.002
      for k in ('Bip01 L Hand','Bip01 R Hand','Bip01 L Foot','Bip01 R Foot','Bip01 L UpperArm','Bip01 R UpperArm',*(x for x in wards if x in names)):
       assert (H[k][0]-J[k][0]).length<.001,(name,i,k)
      span.append(err)
     shifts[name]=[min(span),max(span)]
    idle=p['clips']['armor_idle']
    # Both inputs are exactly the same final pose; the corrected seam must stay exact.
    assert p['clips']['land']['pilot_preview'][-1]==idle['pilot_preview'][0]
    emit(69,p)

    # v70's selected angles: right boot only on all four ground travel clips.
    _, F0=localW(p["clips"]["armor_idle"],0)
    boot="T45_RLeg_Foot"; foot="Bip01 R Foot"
    guide=F0[boot][1].inverted()@Vector((0,0,1))
    for key in ("armor_walk","armor_run","armor_sprint","crouch_walk"):
        c=p["clips"][key]
        for i,y in enumerate(c["pilot_preview"]):
            H,F=localW(c,i);r=row(c,i)
            q=Quaternion(F[boot][1]@guide,math.radians(16.))
            edit(r,foot,H,rotation=q@H[foot][1])
            t,u=r[foot]
            y[p["pilot_bones"].index(foot)]=serialize((Vector(t),Quaternion(u)))
    emit(70,p)
