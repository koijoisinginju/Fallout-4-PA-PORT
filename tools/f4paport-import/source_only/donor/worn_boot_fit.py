"""Authored v57 right boot and sleeve fit, isolated from runtime assets."""
from importlib import import_module
import struct
from mathutils import Vector,Quaternion,Matrix
from paired_v35 import glob,qxy,serialize

def flat(v):
    v=v.copy()
    v.z=0
    return v.normalized()

def joints(g,fh,p):
    def world(r):
        result={}
        for n,(parent,t,q,*_) in g["bones"].items():
            P,Q=result.get(parent,(Vector(),Quaternion()))
            if n in r:
                t,q=Vector(r[n][0]),Quaternion(r[n][1])
            result[n]=(P+Q@t,Q@q)
        return result
    def row(c,i):
        return {n:(tuple(v[0]),tuple(qxy(v[1]))) for n,v in zip(p["pilot_bones"],c["pilot_preview"][i])}
    def local(c,i):
        frame=glob(fh,{n:(Vector(v[0]),qxy(v[1])) for n,v in zip(p["bones"],c["frames"][i])})
        return world(row(c,i)),frame
    return world,row,local

def apply_57(g,fh,p,out):
    _,_,local=joints(g,fh,p)
    _,F0=local(p["clips"]["armor_idle"],0)
    foot="T45_RLeg_Foot"
    human_foot="Bip01 R Foot"
    forward=flat(F0["T45_RLeg_Toe1"][0]-F0[foot][0])
    outward=Vector((forward.y,-forward.x,0))
    local_shift=F0[foot][1].inverted()@(outward*-1.5)
    j=p["pilot_bones"].index(human_foot)
    for c in p["clips"].values():
        for i,stored in enumerate(c["pilot_preview"]):
            H,F=local(c,i)
            disp=F[foot][1]@local_shift
            disp.z=0
            R=H[g["bones"][human_foot][0]][1]
            t,q=stored[j]
            stored[j]=[list(Vector(t)+R.inverted()@disp),q]

def shapes(f,keep=None):
 res=[]
 for sh in f.shapes:
  if keep and sh.name!=keep:continue
  vv=[Vector(v) for v in sh.verts]
  tri=[tuple(t) for t in sh.tris]
  ib={}
  for n,we in sh.bone_weights.items():
   buf=sh.get_shape_skin_to_bone(n)
   if buf is None: continue
   t,q,sc=buf.read()
   M=Matrix.Translation(Vector(t))@Matrix(q).to_4x4()
   ib[n]=(M,we)
  if ib:res.append((sh.name,vv,tri,ib))
 return res
def skin(sh,tr):
 nn,vv,tri,ib=sh
 out=[Vector() for v in vv]
 wt=[0.]*len(out)
 for n,(inv,weights) in ib.items():
  if n not in tr:continue
  P,Q=tr[n];f=Matrix.Translation(P)@Q.to_matrix().to_4x4()@inv
  for i,u in weights:
   out[i]+=(f@vv[i])*u;wt[i]+=u
 ok=[t for t in tri if all(wt[i]>.95 for i in t)]
 return nn,out,ok

def sleeve_57(g,fh,p,source,target):
    _,_,local=joints(g,fh,p)
    H0,F0=local(p['clips']['armor_idle'],0)
    N=import_module('_t45_local_decoder.pyn.pynifly')
    Fskin,=shapes(N.NifFile(str(source)),'T45Frame')
    es=flat(F0['T45_RArm_UpperArm'][0]-F0['T45_LArm_UpperArm'][0]);ef=Vector((-es.y,es.x,0))
    _,verts,_=skin(Fskin,F0)
    name,original,tr,ib=Fskin
    v2=[V.copy() for V in original]
    Vw={}
    for n,(inv,ww) in ib.items():
     for i,u in ww:
      Vw.setdefault(i,[]).append((n,inv,u))
    def ramp(q):
     x=max(0.,min(1.,q));return x*x*(3.-2.*x)
    changed_nodes={}
    for S in 'LR':
     tag=f'T45_{S}Arm_UpperArm'
     A=H0[f'Bip01 {S} UpperArm'][0]; B=H0[f'Bip01 {S} Forearm'][0]
     U=(B-A).normalized(); L=(B-A).length
     area=[]
     for j,x in ib[tag][1]:
      if x<.32:continue
      c=verts[j]-A; dep=c.dot(ef); long=c.dot(U)
      envelope=ramp((dep-.0)/1.8)*ramp((long+1.5)/3.8)*ramp((L+2.2-long)/3.8)*ramp((x-.32)/.48)
      if envelope<=.00001:continue
      X=Matrix([[0.,0.,0.],[0.,0.,0.],[0.,0.,0.]])
      for n,inv,wt in Vw[j]:
       if n in F0:
        m=F0[n][1].to_matrix()@inv.to_3x3()
        for a in range(3):
         for col in range(3): X[a][col]+=m[a][col]*wt
      if abs(X.determinant())<.6:continue
      direction=ef*(6.1 if S=='L' else 5.0)+es*((.8 if S=='R' else -.6))
      v2[j]+=X.inverted()@(direction*envelope)
      area.append(j)
     changed_nodes[S]=area
     print('front struts only',S,len(area),flush=True)

    raw=source.read_bytes()
    def pack(rows): return b"".join(struct.pack("<3f",*v) for v in rows)
    sig=pack(original)
    if raw.count(sig)!=1:
        raise ValueError("unnamed v57 vertex buffer or nonunique occurrence")
    with target.open("xb") as f: f.write(raw.replace(sig,pack(v2)))
    return {k:len(v) for k,v in changed_nodes.items()}
