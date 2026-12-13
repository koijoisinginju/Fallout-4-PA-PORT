"""Authored three-rig transition arm rotations (pose math only)."""
import math
from mathutils import Matrix, Quaternion, Vector
from left_entry_controls import LeftEntryControls, ZERO

def unit(v):
 assert v.length>1e-7,v
 return v.normalized()
def reject(v,axis):
 return v-axis*v.dot(axis)
def frame(x,y):
 x=unit(x);y=unit(reject(y,x))
 return Matrix((x,y,x.cross(y))).transposed().to_quaternion()
def palm(G,n,i,k):
 wrist,index,little=(G[j].translation for j in (n,i,k))
 return frame((index+little)*.5-wrist,index-little)
def toward(G,a,b):
 return G[b].translation-G[a].translation
def axial(q,axis):
 return 2*math.atan2(Vector((q.x,q.y,q.z)).dot(axis),q.w)
def signed(U,V,axis):
 return math.atan2(axis.dot(U.cross(V)),U.dot(V))
def emit(q,p):
 M=q.normalized().to_matrix().to_4x4();M.translation=p
 return M
def continuous_pole(a,b,c,previous,secondary,limit=.35):
 axis=unit(c-a)
 p=reject(b-a,axis)
 if previous is not None:
  oldaxis,oldpole=previous
  prev=reject(oldaxis.rotation_difference(axis)@oldpole,axis)
 else:prev=reject(secondary,axis)
 if prev.length<1e-5:
  prev=reject(axis.orthogonal(),axis)
 prev=unit(prev)
 if p.length<limit:
  # Suppress pole noise near full extension; rejoin the measured plane smoothly.
  f=(p.length/limit)**2
  if p.length>1e-7:
   angle=signed(prev,unit(p),axis)
   if abs(abs(angle)-math.pi)<1e-4:angle=math.pi
   prev=Quaternion(axis,angle*f)@prev
  out=prev
 else:out=unit(p)
 return axis,out
def foreframe(b,c,pole):
 return frame(c-b,pole)

def solve_arms(donor, courier, *, nv, nvmat, hrrest, parentsH, mapping, start=0, grip=None, left_entry_controls=None):
    """Solve both arms with fixed rest distances; optional grip changes wrist and palm together.

    The donor and Courier matrices must already be aligned at the same scale.
    No Blender scene, cached vertex positions or animation is an input.
    """
    if left_entry_controls is not None and not isinstance(left_entry_controls, LeftEntryControls):
        raise ValueError("Use validated sparse left entry controls")
    if not donor or len(donor) != len(courier):
        raise ValueError("Arm solve requires paired donor/Courier frame samples")
    def setup(side):
     p='Bip01 '+side+' ';s=side+'Arm_'
     names=[p+x for x in ('UpperArm','Forearm','Hand','ForeTwist')]
     donors=[mapping[n] for n in names]
     nn,hh=names[2],donors[2]
     palmsN=(nn,p+'Finger1',p+'Finger4');palmsH=(hh,s+'Finger21',s+'Finger51')
     PN,PH=palm(nvmat,*palmsN),palm(hrrest,*palmsH)
     nsec=PN@Vector((0,1,0));hsec=PH@Vector((0,1,0))
     nr=[nvmat[n].translation for n in names[:3]];hrp=[hrrest[n].translation for n in donors[:3]]
     _,npole=continuous_pole(*nr,None,nsec)
     _,hpole=continuous_pole(*hrp,None,hsec)
     basisN=foreframe(nr[1],nr[2],npole);basisH=foreframe(hrp[1],hrp[2],hpole)
     digits=[]
     for stem in ('Thumb1','Finger1','Finger2','Finger3','Finger4'):
      chain=[p+stem+x for x in ('','1','2')]
      donor=[mapping[n] for n in chain]
      for i,(n,h) in enumerate(zip(chain,donor)):
       u=nv[n][0];v=parentsH[h]
       assert u in nvmat and v in hrrest
       def phalanx(G,L,P):
        j=i if i<2 else 1
        x=toward(G,L[j],L[j+1])
        y=P@Vector((0,0,1))
        if reject(y,unit(x)).length<.08:y=P@Vector((0,1,0))
        return frame(x,y)
       RN=nvmat[n].to_quaternion();RH=hrrest[h].to_quaternion()
       # Convert the source joint's rest-local rotation into the target joint's anatomical basis.
       nb=RN.inverted()@phalanx(nvmat,chain,PN)
       hb=RH.inverted()@phalanx(hrrest,donor,PH)
       digits.append((n,h,u,v,nb,hb,donor[i+1] if i<2 else None,nvmat[u].inverted()@nvmat[n]))
     return names,donors,palmsN,palmsH,PN,PH,nsec,hsec,basisN,basisH,nr,digits
    configs={s:setup(s) for s in 'LR'}
    measure={}
    def arm_clip(Hs,Ns,start,grip):
     previous={};out=[]
     for i,(H,N) in enumerate(zip(Hs,Ns)):
      G=N.copy()
      for s,(ns,hs,pn,ph,PN,PH,nsec,hsec,BN,BH,nr,ds) in configs.items():
       u,f,h,tw=ns;du,df,dh,dt=hs
       a=N[u].translation;b=N[f].translation;c=N[h].translation
       da,db,dc=[H[k].translation for k in hs[:3]]
       axis,pole=continuous_pole(da,db,dc,previous.get(s),hsec)
       previous[s]=(axis,pole)
       target_wrist, palm_turn = (dc, Quaternion()) if grip is None else grip(s, i, dc)
       # i is donor index; timeline frame 1 is i=0. 'start' is for logging.
       ctl = left_entry_controls.sample(i+1) if s == "L" and left_entry_controls is not None else ZERO
       if ctl != ZERO:
        target_wrist=target_wrist+Vector(ctl.wrist_offset_xyz)
       target=target_wrist-a;direction=unit(target)
       pole=unit(reject(axis.rotation_difference(direction)@pole,direction))
       if ctl.elbow_pole_rad:
        pole=Quaternion(direction,ctl.elbow_pole_rad)@pole
       l1=(nr[1]-nr[0]).length;l2=(nr[2]-nr[1]).length
       reach=max(abs(l1-l2)+.0001,min(l1+l2-.0001,target.length))
       bx=(l1*l1+reach*reach-l2*l2)/(2*reach)
       B=a+direction*bx+pole*math.sqrt(max(0,l1*l1-bx*bx));C=a+reach*direction
       U=(toward(N,u,f).rotation_difference(B-a)@N[u].to_quaternion()).normalized()
       G[u]=emit(U,a)
       t='Bip01 '+s+'UpArmTwistBone'
       if t in N:G[t]=G[u]@N[u].inverted()@N[t]
       F=foreframe(B,C,pole)
       D=foreframe(db,dc,previous[s][1])
       for n,k,pos in [(f,df,B),(tw,dt,None)]:
        current=D.inverted()@H[k].to_quaternion()
        rest_delta=BH.inverted()@hrrest[k].to_quaternion()
        donor_roll=axial((current@rest_delta.inverted()).normalized(),Vector((1,0,0)))
        if n == tw and ctl.foretwist_rad:
         donor_roll += ctl.foretwist_rad
        Q=F@Quaternion((1,0,0),donor_roll)@BN.inverted()@nvmat[n].to_quaternion()
        parent=nv[n][0]
        P=pos if pos is not None else G[parent]@(nvmat[parent].inverted()@nvmat[n]).translation
        G[n]=emit(Q,P)
       aim=palm_turn@palm(H,*ph)@PN.inverted()@nvmat[h].to_quaternion()
       parent=nv[h][0]
       residual=G[parent].to_quaternion().inverted()@aim
       G[h]=emit(G[parent].to_quaternion()@residual,C)
       parentN={h:palm_turn@palm(H,*ph)};parentH={dh:palm(H,*ph)}
       for n,k,p,dp,nb,hb,nextH,nv_rest in ds:
        hd=(H[k].to_quaternion()@hb).normalized()
        if nextH is not None:
         direct=unit(toward(H,k,nextH))
         hd=((hd@Vector((1,0,0))).rotation_difference(direct)@hd).normalized()
        relative=parentH[dp].inverted()@hd
        nd=(parentN[p]@relative).normalized()
        # The donor and Courier have different torsion in their glove binds.
        # Keep the transferred flex/spread but do not use an unobservable axial roll
        # of a terminal phalanx (there is no donor tip joint to calibrate that axis).
        if nextH is None:
         base=(G[p].to_quaternion()@nv_rest.to_quaternion()@nb).normalized()
         nd=((base@Vector((1,0,0))).rotation_difference(nd@Vector((1,0,0)))@base).normalized()
        G[n]=emit(nd@nb.inverted(),G[p]@nv_rest.translation)
        parentN[n]=nd;parentH[k]=hd
       changed={u,f,h,tw,t,*[row[0] for row in ds]}
       for n,(p,_) in nv.items():
        if p not in changed or n in changed:continue
        local=N[p].inverted()@N[n]
        local.translation=(nvmat[p].inverted()@nvmat[n]).translation
        G[n]=G[p]@local
        changed.add(n)
       P=palm(G,*pn);D=palm_turn@palm(H,*ph)
       q=(P.inverted()@D).normalized()
       er=(C-target_wrist).length
       measure.setdefault(s,[]).append((i+start,er,target.length,l1,l2,math.degrees(2*math.acos(min(1,abs(q.w))))))
       for n in [u,f,h,tw]+[r[0] for r in ds]:
        p=nv[n][0]
        dr=(nvmat[p].inverted()@nvmat[n]).translation
        dl=(G[p].inverted()@G[n]).translation
        assert (dl-dr).length<.00025,(i+start,n,tuple(dl),tuple(dr))
      out.append(G)
     return out

    result = arm_clip(donor, courier, start, grip)
    arms = ("UpperArm", "UpArmTwist", "Forearm", "ForeTwist", " Hand", "Thumb", "Finger")
    locked = [n for n in courier[0] if not any(word in n for word in arms)]
    if any(a[n] != b[n] for a,b in zip(courier, result) for n in locked):
        raise ValueError("Arm solve changed a non-arm matrix")
    return result, measure
