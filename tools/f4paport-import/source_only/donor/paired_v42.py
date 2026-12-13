"""Historical v42 seated calibration and armor-driven local motion replay."""
from copy import deepcopy
from mathutils import Vector, Quaternion, Matrix
import math
from paired_v35 import glob, qxy, serialize

def drive_paired(g,fh,p,stage=42):
    b=g["bones"]
    base=g["out"][-1]["Bip01"][0]
    offset=Vector((base[0],base[1],0))
    def world(row):
     d={}
     for k,(p,t,q,_,_) in b.items():
      if k in row: t,q=Vector(row[k][0]),Quaternion(row[k][1])
      P,Q=d.get(p,(Vector(),Quaternion()))
      d[k]=(P+Q@t,Q@q)
     return d
    def put(row,n,q):
     p=b[n][0]; row[n]=(row[n][0],tuple((world(row)[p][1].inverted()@q).normalized()))
    def sm(x):
     x=max(0,min(1,x));return x*x*(3-2*x)
    def solve(row,s,target,orientation,u):
     a,bn,c=(f'Bip01 {s} {n}' for n in ('UpperArm','Forearm','Hand'))
     G=world(row);A,X=G[a];B,Y=G[bn];C,Z=G[c]
     b1=(B-A).length;b2=(C-B).length
     want=C.lerp(target,u)
     clav=f'Bip01 {s} Clavicle'
     P,K=G[clav]
     if (want-A).length>b1+b2-.1 and (A-P).length>.1 and (want-P).length>.1:
      d=(A-P).rotation_difference(want-P)
      put(row,clav,Quaternion().slerp(d,min(u,math.radians(23.)/max(d.angle,.001)))@K)
      G=world(row);A,X=G[a];B,Y=G[bn];C,Z=G[c]
     v=want-A
     if v.length<1e-5: return
     axis=v.normalized()
     r=max(abs(b1-b2)+.02,min(b1+b2-.075,v.length))
     pole=B-A-axis*(B-A).dot(axis)
     if pole.length<.01:pole=axis.cross(Vector((1,0,0)))
     x=(b1*b1-b2*b2+r*r)/(2*r)
     E=A+axis*x+pole.normalized()*math.sqrt(max(0,b1*b1-x*x))
     W=A+axis*r
     put(row,a,(B-A).rotation_difference(E-A)@X)
     put(row,bn,(C-B).rotation_difference(W-E)@Y)
     put(row,c,Z.slerp(orientation,u))
    def cuff(fg,s,withdraw=0.):
     F,K=fg['T45_'+s+'Arm_Hand']
     E=fg['T45_'+s+'Arm_ForeArm1'][0]
     margin=Vector((-.7,-1.4,.65 if s=='L' else -.65))
     return F+offset+K@margin+(E-F).normalized()*(7.5+withdraw),K
    def aim(row,s,K):
     n='Bip01 '+s+' '
     d=world(row); C,Q=d[n+'Hand']
     ref=(d[n+'Finger2'][0]-C)
     if ref.length<1e-5:return Q
     turn=ref.rotation_difference(K@Vector((1,0,0)))
     return (Quaternion().slerp(turn,min(1.,math.radians(50.)/max(.001,turn.angle)))@Q).normalized()
    def pair(row,s,P,K,u):
     if u>1e-6:solve(row,s,P,aim(row,s,K),u)
    def leg(row,s,target,u):
     n='Bip01 '+s+' ';a,bn,c=[n+k for k in ('Thigh','Calf','Foot')]
     G=world(row);A,X=G[a];B,Y=G[bn];C,Z=G[c]
     l1=(B-A).length;l2=(C-B).length
     v=C.lerp(target,u)-A
     if v.length<1e-5:return
     d=v.normalized();r=min(l1+l2-.1,max(abs(l1-l2)+.1,v.length))
     pole=B-A-d*(B-A).dot(d)
     if pole.length<.01:
      natural=Vector((-.05 if s=='L' else .05,1.,-.05))
      pole=natural-d*natural.dot(d)
     if pole.length<.01:return
     i=(l1*l1-l2*l2+r*r)/(2*r)
     E=A+d*i+pole.normalized()*math.sqrt(max(0,l1*l1-i*i));W=A+d*r
     put(row,a,(B-A).rotation_difference(E-A)@X)
     put(row,bn,(C-B).rotation_difference(W-E)@Y)
     put(row,c,Z)
    def read_row(names,arr):
     return {k:(tuple(x[0]),tuple(qxy(x[1]))) for k,x in zip(names,arr)}
    def feet(row,fg,u):
     for s in 'LR':
      target=fg['T45_'+s+'Leg_Foot'][0]+offset
      leg(row,s,target,u)
    # Preserve the FO4 idle motion and solve each sample against the live counterpart.
    pc=p['clips']['armor_idle']; pb=p['pilot_bones']; mb=p['bones']

    # The v39 shared seat uses the first sample; knee pole history is empty here.
    row=read_row(pb,pc['pilot_preview'][0])
    row['Bip01']=g['out'][-1]['Bip01']
    frame=glob(fh,{k:(Vector(x[0]),qxy(x[1])) for k,x in zip(mb,pc['frames'][0])})
    feet(row,frame,1)
    for s in 'LR':
     P,K=cuff(frame,s)
     pair(row,s,P,K,1)
    common=row
    roles={
     'Bip01 Pelvis':'T45_Pelvis','Bip01 Spine':'T45_Spine1',
     'Bip01 Spine1':'T45_Spine2','Bip01 Spine2':'T45_Chest',
     'Bip01 Neck':'T45_Neck'
    }
    for side in 'LR':
     for p0,f0 in [('Clavicle','Arm_Collarbone'),('UpperArm','Arm_UpperArm'),
     ('Forearm','Arm_ForeArm1'),('Hand','Arm_Hand'),('Thigh','Leg_Thigh'),
     ('Calf','Leg_Calf'),('Foot','Leg_Foot'),('Toe0','Leg_Toe1')]:
      roles[f'Bip01 {side} {p0}']=f'T45_{side}{f0}'
    roles={k:v for k,v in roles.items() if k in b and v in fh}
    oldp=deepcopy(p)
    mb=oldp['bones']; pb=oldp['pilot_bones']
    def fg_row(row):
     return glob(fh,{k:(Vector(x[0]),qxy(x[1])) for k,x in zip(mb,row)})
    fref=fg_row(oldp['clips']['armor_idle']['frames'][0])
    human_ref=world(common)
    # Preserve anatomical axis orientation and hand grip rotation at the
    # fitted FO4 frame's idle reference. Motion uses only frame transforms.
    cal={}
    for name,src0 in roles.items():
     P,Q=fref[src0]
     pos,rot=human_ref[name]
     target=P+offset
     if name.endswith(' Hand'):
      target=cuff(fref,name.split()[1])[0]
     elif name.endswith((' Pelvis',' Spine',' Spine1',' Spine2',' Neck')):
      # Keep the stock torso and head fit. Carry their rest offsets rigidly
      # relative to matching armor nodes instead of changing appearance.
      target=pos
     elif name.endswith(' Clavicle'):
      target=pos
     elif name.endswith(' Toe0'):
      target=pos
     cal[name]=(Q.inverted()@(target-(P+offset)),(Q.inverted()@rot).normalized())
    def drive(fg,human):
     baseline=read_row(pb,human)
     world_new={}
     row={}
     for k,(parent,t,q,_,_) in b.items():
      if k in baseline:
       t,q=Vector(baseline[k][0]),Quaternion(baseline[k][1])
      P,Q=world_new.get(parent,(Vector(),Quaternion()))
      if k=='Bip01':
       t,q=Vector(base),Quaternion()
      if k in cal:
       F,K=fg[roles[k]]; shift,rotation=cal[k]
       t=Q.inverted()@(F+offset+K@shift-P)
       q=(Q.inverted()@K@rotation).normalized()
      world_new[k]=(P+Q@t,Q@q)
      if k in pb:row[k]=(tuple(Vector() if k=="Bip01" else t),tuple(q.normalized()))
     return row
    def packed(r):
     return [serialize((Vector(r[k][0]),Quaternion(r[k][1]))) for k in pb]
    for k,c in oldp['clips'].items():
     c['pilot_preview']=[packed(drive(fg_row(f),r)) for f,r in zip(c['frames'],c['pilot_preview'])]
    if stage >= 44:
        pelvis='Bip01 Pelvis'; chest='Bip01 Spine2'; head='Bip01 Head'
        def set_world(r,n,p,q):
         parent=b[n][0]
         P,Q=world(r)[parent]
         r[n]=(tuple(Q.inverted()@(p-P)),tuple((Q.inverted()@q).normalized()))
        def facing(n,q):
         return q@(b[n][4].inverted()@Vector((0,1,0)))
        def center(r,fg,u):
         if u<=1e-8:return
         root=Vector(r['Bip01'][0])
         G=world(r)
         left=fg['T45_LArm_UpperArm'][0]+root
         right=fg['T45_RArm_UpperArm'][0]+root
         ex=right-left;ex.z=0;ex.normalize()
         ef=Vector((-ex.y,ex.x,0))
         def align(n,q):
          f=facing(n,q); angle=math.atan2(f.dot(ex),f.dot(ef))
          return (Quaternion((0,0,1),angle*u)@q).normalized()
         P,Q=G[pelvis]; F=fg['T45_Pelvis'][0]+root
         shift=(F-P).dot(ex)
         set_world(r,pelvis,P+ex*shift*u,Q)
         P,Q=G[chest]; F=fg['T45_Chest'][0]+root
         shift=(F-P).dot(ex)
         set_world(r,chest,P+ex*shift*u,align(chest,Q))
         # Preserve whole arm and leg chains in the same sockets while centring the body.
         for side in 'LR':
          for bone in ('Clavicle','Thigh'):
           n=f'Bip01 {side} {bone}'
           set_world(r,n,*G[n])
         # Centre head with its collar. Apply yaw independently of chest yaw.
         gg=world(r); P,Q=gg[head]; F=gg[chest][0]
         set_world(r,head,P+ex*(F-P).dot(ex)*u,align(head,Q))
         now=world(r)
         for side in 'LR':
          for bone in ('Hand','Foot'):
           n=f'Bip01 {side} {bone}'
           assert (now[n][0]-G[n][0]).length<.0003,(n,now[n][0],G[n][0])
           assert abs(now[n][1].dot(G[n][1]))>.99999
         if u==1:
          assert abs((now[pelvis][0]-(fg['T45_Pelvis'][0]+root)).dot(ex))<.0003
          assert abs((now[chest][0]-(fg['T45_Chest'][0]+root)).dot(ex))<.0003
          assert abs(facing(head,now[head][1]).dot(ex))<.0003
        idle=oldp['clips']['armor_idle']
        for i,human in enumerate(idle['pilot_preview']):
         rr=read_row(pb,human)
         center(rr,fg_row(idle['frames'][i]),1)
         idle['pilot_preview'][i]=packed(rr)
    if stage >= 46:
        def thigh_clearance(r,u):
         if u<=1e-8:return
         W=world(r)
         for side,angle in [('R',-4),('L',8)]:
          n='Bip01 '+side+' '
          start=n+'Thigh'; knee=n+'Calf'; ankle=n+'Foot'
          H,Q=W[start]; K,R=W[knee]
          axis=(K-H).normalized()
          put(r,start,Quaternion(axis,math.radians(angle*u))@Q)
          put(r,knee,R)
         # Swivel the right knee about hip-to-boot, preserving the boot world pose.
         n='Bip01 R '
         H,Q=world(r)[n+'Thigh']
         F,U=W[n+'Foot']
         put(r,n+'Thigh',Quaternion((F-H).normalized(),math.radians(-10*u))@Q)
         put(r,n+'Foot',U)
         latest=world(r)
         assert (latest[n+'Calf'][0]-W[n+'Calf'][0]).length<1.1
         for side in 'LR':
          for part in (('Calf','Foot','Hand') if side=='L' else ('Foot','Hand')):
           n=f'Bip01 {side} {part}'
           assert (latest[n][0]-W[n][0]).length<.0003
           assert abs(latest[n][1].dot(W[n][1]))>.99999
        idle=oldp['clips']['armor_idle']
        for i,x in enumerate(idle['pilot_preview']):
         r=read_row(pb,x)
         thigh_clearance(r,1.)
         idle['pilot_preview'][i]=packed(r)
    if stage >= 50:
        def body_fit(r,fg,u,arms=True):
         if u<=1e-8:return
         G=world(r)
         la='T45_LArm_UpperArm'; ra='T45_RArm_UpperArm'
         wa=fg[ra][0]-fg[la][0]; wa.z=0; wa.normalize()
         for side,sgn in [('L',-1),('R',1)]:
          p='Bip01 '+side+' '; t=p+'Toe0'; c=p+'Clavicle'; a=p+'UpperArm'; k=p+'Forearm'; f=p+'Hand'
          tr,rot=r[t]; ref=Vector(b[t][1])
          r[t]=(tuple(Vector(tr).lerp(ref,u)),rot)
          if not arms:continue
          # Restore the natural, mirrored clavicle anchors without moving the frame's shoulder pins.
          tr,rot=r[c]
          r[c]=(tuple(Vector(tr).lerp(Vector(b[c][1]),u)),rot)
          set_world(r,a,*G[a])
          P,Q=G[f]
          solve(r,side,P+wa*(sgn*1.30*u),Q,1.)
         now=world(r)
         for side in 'LR':
          for name in ('Calf','Foot'):
           n='Bip01 '+side+' '+name
           assert (now[n][0]-G[n][0]).length<.0003
           assert abs(now[n][1].dot(G[n][1]))>.99999
          for n in ('Pelvis','Spine2','Head'):
           n='Bip01 '+n
           assert (now[n][0]-G[n][0]).length<.0003
         if arms and u==1:
          for side in 'LR':
           n='Bip01 '+side+' Hand'
           print_value=(now[n][0]-G[n][0]).dot(wa)
           assert abs(print_value*({'L':-1,'R':1}[side])-1.30)<.18,print_value
        for name,c in oldp['clips'].items():
         for i,x in enumerate(c['pilot_preview']):
          r=read_row(pb,x)
          if name=='armor_idle':
           body_fit(r,fg_row(c['frames'][i]),1)
          else:
           for z in 'LR':
            t='Bip01 '+z+' Toe0'
            r[t]=(tuple(b[t][1]),r[t][1])
          c['pilot_preview'][i]=packed(r)
    if stage >= 53:
        p=oldp
        pb=p["pilot_bones"]; fb=p["bones"]
        def read(data):return {n:(tuple(v[0]),tuple(qxy(v[1]))) for n,v in zip(pb,data)}
        def ser(r):return [serialize((Vector(r[n][0]),Quaternion(r[n][1]))) for n in pb]
        def fw(data):return glob(fh,{n:(Vector(v[0]),qxy(v[1])) for n,v in zip(fb,data)})
        def basis(P,mid,idx,pinky):
         x=(mid-P).normalized()
         y=idx-pinky;y=(y-x*x.dot(y)).normalized()
         z=x.cross(y).normalized()
         return Matrix((x,y,z)).transposed().to_quaternion()
        local_basis={}
        stock=world({})
        for sid in 'LR':
         n=f'Bip01 {sid} '
         H,Q=stock[n+'Hand']
         local_basis[sid]=Q.inverted()@basis(H,stock[n+'Finger2'][0],stock[n+'Finger1'][0],stock[n+'Finger4'][0])
        def align_palm(F,side):
         n=f'T45_{side}Arm_'
         p,q=F[n+'Hand']
         return basis(p,F[n+'Finger31'][0],F[n+'Finger21'][0],F[n+'Finger51'][0])@local_basis[side].inverted()
        def wrist_target(F,side):
         n=f'T45_{side}Arm_'
         wrist,Q=F[n+'Hand']; elbow,_=F[n+'ForeArm1']
         # Put the wrist inside the opening, not upstream under the forearm plate.
         return wrist+(elbow-wrist).normalized()*2.0
        before={};after={}; limit={}; shifts={}
        for name,c in p['clips'].items():
         err0=[];err1=[];maxshift=[]
         for i,(m,y) in enumerate(zip(c['frames'],c['pilot_preview'])):
          r=read(y); F=fw(m); W=world(r)
          for sid in 'LR':
           prefix=f'Bip01 {sid} '; palm=prefix+'Hand'
           target=wrist_target(F,sid); q=align_palm(F,sid)
           if name=='armor_idle':
            ex=F['T45_RArm_UpperArm'][0]-F['T45_LArm_UpperArm'][0]
            ex.z=0;ex.normalize()
            # Preserve a little additional clearance between each inner cuff and the body.
            target+=ex*(2.8 if sid=='R' else -2.8)
           P,Q=W[palm]
           assert (target-P).length<18
           E,V=W[prefix+'Forearm']; Q0=W[palm][1]
           delta=target-P
           max_delta=min(4.6,(P-E).length*.26)
           fitted_pos=P+delta.normalized()*min(delta.length,max_delta) if delta.length>1e-7 else P
           parent=b[palm][0]
           P0,Qp=W[parent]
           r[palm]=(tuple(Qp.inverted()@(fitted_pos-P0)),r[palm][1])
           # Cap palm roll; preserve shoulder, elbow and forearm cover from the known baseline.
           turn=Q0.rotation_difference(q)
           put(r,palm,Q0.slerp(q,min(1.,math.radians(18)/max(.001,turn.angle))))
           H=world(r)
           err0.append((W[palm][0]-target).length);err1.append((H[palm][0]-target).length);maxshift.append((H[palm][0]-P).length)
           for part in ('UpperArm','Forearm'):
            assert (H[prefix+part][0]-W[prefix+part][0]).length<.0001
            assert abs(H[prefix+part][1].dot(W[prefix+part][1]))>.99999
           assert abs((H[palm][0]-W[palm][0]).length)<=max_delta+.0001
          for n in ('Bip01 Head','Bip01 Pelvis','Bip01 L Foot','Bip01 R Foot'):
           assert (world(r)[n][0]-W[n][0]).length<.0003
          c['pilot_preview'][i]=ser(r)
         before[name]=(sum(err0)/len(err0),max(err0));after[name]=(sum(err1)/len(err1),max(err1));shifts[name]=max(maxshift)
         print(name,'RMSish',before[name],after[name],'shift',shifts[name],flush=True)
    if stage >= 54:
        # Final accepted axial offsets; the old coarse search was followed by a manual fit.
        palm_offsets={"L_idle":(-1.,0.,-1.5,0.),"L_active":(0.,0.,-3.75,0.),
                      "R_idle":(1.,0.,2.25,0.),"R_active":(0.,0.,3.75,0.)}
        for tag,c in oldp["clips"].items():
            phase="idle" if tag=="armor_idle" else "active"
            for i,z in enumerate(c["pilot_preview"]):
                r=read(z); G=world(r); F=fw(c["frames"][i]); new=list(z)
                for side in "LR":
                    o=palm_offsets[side+"_"+phase]
                    n=f"Bip01 {side} Hand"
                    pn=f"T45_{side}Arm_"
                    M=basis(F[pn+"Hand"][0],F[pn+"Finger31"][0],F[pn+"Finger21"][0],F[pn+"Finger51"][0])
                    P,Q=G[n]; A,B=G[b[n][0]]
                    r[n]=(tuple(B.inverted()@(P+M@Vector(o[:3])-A)),r[n][1])
                    put(r,n,Q.slerp(M@local_basis[side].inverted(),o[3]))
                    new[pb.index(n)]=serialize((Vector(r[n][0]),Quaternion(r[n][1])))
                c["pilot_preview"][i]=new
    if stage >= 56:
        opt={"L_idle":(.85,0,0),"L_active":(.5,.55,0),"R_idle":(.5,0,1.),"R_active":(.5,.55,0)}
        def fit_thumb(c,i,s,opt):
         r=read(c['pilot_preview'][i]); n=f'Bip01 {s} '
         G=world(r);pal=G[n+'Hand'][0]
         mid=G[n+'Finger2'][0];base=G[n+'Thumb1'][0]
         tuck,flex,offset=opt
         if offset:
          P,Q=G[b[n+'Thumb1'][0]]
          D=(mid-base).normalized()*offset
          t,q=r[n+'Thumb1'];r[n+'Thumb1']=(tuple(Vector(t)+Q.inverted()@D),q)
         for a,child,mix,to in [('Thumb1','Thumb11',tuck,mid),('Thumb11','Thumb12',flex,pal.lerp(mid,.85))]:
          if not mix:continue
          G=world(r);U,V=G[n+a];E=G[n+child][0];disp=to-U
          if min((E-U).length,disp.length)<.001:continue
          turn=(E-U).normalized().rotation_difference(disp.normalized())
          put(r,n+a,Quaternion().slerp(turn,min(mix,math.radians(48)/max(.001,turn.angle)))@V)
         data=list(c['pilot_preview'][i])
         for a in ('Thumb1','Thumb11','Thumb12'):
          j=p['pilot_bones'].index(n+a)
          data[j]=serialize((Vector(r[n+a][0]),Quaternion(r[n+a][1])))
         return data


        for tag,c in p['clips'].items():
         for i,z in enumerate(c['pilot_preview']):
          phase='idle' if tag=='armor_idle' else 'active'
          for sid in 'LR':
           c['pilot_preview'][i]=fit_thumb(c,i,sid,opt[sid+'_'+phase])
        # Worn profile only: move the wrist along the gauntlet and the feet along the boot's vertical.
        ref=fw(p['clips']['armor_idle']['frames'][0])
        sole={}
        for side,inset in [('L',.19),('R',.22)]:
         n='T45_'+side+'Leg_Foot'
         sole[side]=ref[n][1].inverted()@Vector((0,0,-inset))
        total={}
        for tag,c in p['clips'].items():
         values=[]
         for i,y in enumerate(c['pilot_preview']):
          r=read(c['pilot_preview'][i]); F=fw(c['frames'][i]); G=world(r)
          for side in 'LR':
           leg='T45_'+side+'Leg_Foot'
           glove='T45_'+side+'Arm_Hand'; E=F['T45_'+side+'Arm_ForeArm1'][0]
           position=F[glove][0]; axis=(position-E).normalized()
           pose='Bip01 '+side+' '
           current=G[pose+'Hand'][0]
           remaining=(position-current).dot(axis)-2.0
           extension=max(0.,min(remaining,2.6))
           values.append(extension)
           for suffix,dP in [('Hand',axis*extension),('Foot',F[leg][1]@sole[side])]:
            n=pose+suffix; parent,orient=G[b[n][0]]
            t,q=r[n]; t=Vector(t)+orient.inverted()@dP
            j=p['pilot_bones'].index(n)
            y[j]=serialize((t,Quaternion(q)))
         total[tag]=[min(values),sum(values)/len(values),max(values)]
         print('WORN HAND EXTENSION',tag,total[tag],flush=True)
    return oldp
