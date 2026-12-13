"""Regenerate the uncorrected v33/v35 Courier transition donors, not v120/v171."""
from argparse import ArgumentParser
from importlib import import_module
from pathlib import Path
from tempfile import TemporaryDirectory
import json, math, subprocess, sys, types

sys.dont_write_bytecode = True
sys.path.insert(0,str(Path(__file__).resolve().parent))
from mathutils import Vector, Quaternion, Matrix
from prepare_inputs import HUMAN, read_gnrl
from verify_donors import load_decoder

def generate(fo4, fnv, tool, addon, dest):
    def decode(f):
        return json.loads(subprocess.check_output([tool,"nif","decode","--schema",tool.parent/"schemas/nif",f]))
    root=types.ModuleType("_t45_nif_export")
    root.__path__=[str(addon)]
    sys.modules[root.__name__]=root
    N=import_module(root.__name__+".pyn.pynifly")
    N.NifFile.Load(str(addon/"NiflyDLL.dll"))
    A=import_module(root.__name__+".pyn.blocks.anim")
    X=import_module(root.__name__+".pyn.blocks.extradata")
    hk=load_decoder(addon)
    prefix=f"{HUMAN}/animations/furniture/powerarmor/neutral"
    names=[f"{HUMAN}/characterassets/skeleton.hkx",f"{prefix}/enterfromstand.hkx",f"{prefix}/exittostand.hkx"]
    raw=dict(read_gnrl(fo4/"Fallout4 - Animations.ba2",names))
    s=hk._parse_skeleton_hkx(raw[names[0]])
    h={"bones":s.bones,"parents":s.parents,"rest":[[x.translation,x.rotation,x.scale] for x in s.reference_pose]}
    def parse(name):
        a=hk._parse_animation_hkx(raw[name])
        tm=dict(zip(a.track_to_bone_indices,a.tracks))
        assert a.blend_hint==0 and len(tm)==len(a.tracks) and all(0<=i<len(s.bones) for i in tm)
        frames=[[[t.translations[j],t.rotations[j],t.scales[j]] if (t:=tm.get(i)) else x for i,x in enumerate(h["rest"])] for j in range(a.num_frames)]
        return {"frames":frames,"root_motion":a.root_motion,"duration":a.duration}
    clip,exitclip=map(parse,names[1:])
    with TemporaryDirectory(dir=dest) as tmp:
        local=Path(tmp)/"skeleton.nif"
        subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa","meshes/characters/_male/skeleton.nif",local],check=True)
        skel=decode(local)
    def q4(x):return Quaternion((x[3],*x[:3])).normalized()
    def world(frame):
     out=[]
     for pi,(t,q,s) in zip(h['parents'],frame):
      q=q4(q);t=Vector(t)
      if pi>=0:
       P,Q=out[pi];t=P+Q@t;q=Q@q
      out.append((t,q))
     return dict(zip(h['bones'],out))
    rest=world(h['rest'])
    b={o['index']:o['fields'] for o in skel['blocks'] if 'translation' in o.get('fields',{}) and 'children' in o['fields']}
    bones={}
    def walk(i,parent,wp,wq):
     o=b[i];name=o['name'];m=o['rotation']; q=Matrix((m[:3],m[3:6],m[6:])).to_quaternion();t=Vector(o['translation'])
     w=(wp+wq@t,wq@q);bones[name]=(parent,t,q,*w)
     for j in o['children']:
      if j in b:walk(j,name,*w)
    walk(0,None,Vector(),Quaternion())
    m={'Bip01 '+t:s for t,s in zip(['Pelvis','Spine','Spine1','Spine2','Neck','Head'],['Pelvis','Spine1','Spine2','Chest','Neck','Head'])}
    for side in 'LR':
     for t,s in zip(['Clavicle','UpperArm','Forearm','Hand','Thigh','Calf','Foot','Toe0'],['Arm_Collarbone','Arm_UpperArm','Arm_ForeArm1','Arm_Hand','Leg_Thigh','Leg_Calf','Leg_Foot','Leg_Toe1']):
      m[f'Bip01 {side} {t}']=side+s
     for k in ['Thumb1','Thumb11','Thumb12']+[f'Finger{d}{seg}' for d in range(1,5) for seg in ('','1','2')]:
      n=k[-2:] if k[-2:].isdigit() else k[-1:]
      base=int(n[0]) if k.startswith('Finger') else 0
      seg=(int(n[1])+1) if len(n)==2 else 1
      m[f'Bip01 {side} {k}']=f'{side}Arm_Finger{base+1}{seg}'
    for side in 'LR':
     m[f'Bip01 {side}UpArmTwistBone']=side+'Arm_UpperTwist1'
     m[f'Bip01 {side} ForeTwist']=side+'Arm_ForeArm2'
    m={k:v for k,v in m.items() if k in bones and v in rest}
    scan={x for x in m}
    for x in tuple(scan):
     p0=bones[x][0]
     while p0 is not None:scan.add(p0);p0=bones[p0][0]
    order=[x for x in bones if x in scan and x!='Scene Root']
    scale=.9214
    def samples(clip, xy0=(0,0), entering=True):
     def smooth01(x):
      x=max(0.,min(x,1.));return x*x*(3.-2.*x)
     out=[]
     lock=world(clip['frames'][-1 if entering else 0])['Pelvis'][0]
     com_peak=0.
     for i,(frame,rm) in enumerate(zip(clip['frames'],clip['root_motion'])):
      tsec=i*clip['duration']/(len(clip['frames'])-1)
      center=(smooth01((tsec-5.4)/1.8) if entering else 1.-smooth01((tsec-.20)/2.35))
      s=world(frame); w={'Scene Root':Quaternion()}; row={}
      for n in order:
       p0,t,q,wp,wq=bones[n]; parent=w[p0]
       if n=='Bip01':
        t=Vector(rm[:3])*scale;t.x+=xy0[0];t.y+=xy0[1];t.z=0;q=Quaternion()
       elif n=='Bip01 NonAccum':
        shift=(s['Pelvis'][0]-lock)*scale
        envelope=smooth01(tsec/.40) if entering else smooth01((clip['duration']-tsec)/.55)
        t=Vector((shift.x*envelope,shift.y*envelope,bones['Bip01'][3].z+(s['Pelvis'][0].z-rest['Pelvis'][0].z+rm[2])*scale))
        com_peak=max(com_peak,math.hypot(t.x,t.y))
        q=bones['Bip01'][4]@q
       elif n=='Bip01 Neck':
        k=m[n]
        goal=(parent.inverted()@s[k][1]@rest[k][1].inverted()@wq).normalized()
        q=goal
       elif n=='Bip01 Neck1':
        parent_neck= bones['Bip01 Neck'][4]
        desired_neck=(s['Neck'][1]@rest['Neck'][1].inverted()@parent_neck).normalized()
        q=(parent.inverted()@desired_neck@q).normalized()
       elif n in m:
        k=m[n];q=(parent.inverted()@s[k][1]@rest[k][1].inverted()@wq).normalized()
       w[n]=parent@q
       row[n]=(tuple(t),tuple(q.normalized()))
      out.append(row)
     print('COM XY PEAK',entering,round(com_peak,3),flush=True)
     return out
    def save(name,rows,stop,loop=False,*,scales=None):
     f=N.NifFile()
     # Nifly's KF root factory sets the correct stream and emits the sequence itself.
     f.initialize('FO3',str(dest/(name+'.kf')),'NiControllerSequence',name)
     cs=f.root
     assert cs.blockname=='NiControllerSequence',cs.blockname
     tx=X.NiTextKeyExtraData.New(f,keys=[(0.,'start'),(stop,'end')])
     b=cs.properties
     b.frequency=1.;b.startTime=0.;b.stopTime=stop;b.cycleType=0 if loop else 2;b.textKeyID=tx.id;b.weight=1.
     b.accumRootNameID=N.nifly.addString(f._handle,b'Bip01')
     cs.properties=b
     for nm in order:
      if (loop or name=='T45StockStand') and nm=='Bip01':continue
      t,q=rows[0][nm]
      varies=any(any(abs(a-b)>1e-5 for a,b in zip(t,row[nm][0])) or any(abs(a-b)>1e-5 for a,b in zip(q,row[nm][1])) for row in rows)
      d=A.NiTransformData.New(f) if varies else None
      if varies:
       prev=None
       for i,row in enumerate(rows):
        loc,rot=row[nm];tt=i*stop/(len(rows)-1)
        if prev is not None and sum(a*b for a,b in zip(rot,prev))<0:rot=tuple(-a for a in rot)
        d.add_translation_key(tt,loc)
        d.add_qrotation_key(tt,rot);prev=rot
      if scales is None: x=A.NiTransformInterpolator.New(f,translation=t,rotation=q,data_block=d)
      else: x=A.NiTransformInterpolator.New(f,translation=t,rotation=q,scale=scales.get(nm,1.0),data_block=d)
      cs.add_controlled_block(nm,interpolator=x,priority=95,controller_type='NiTransformController')
     f.save()
     v=decode(dest/(name+'.kf'))
     seq=v['blocks'][0]['fields'];print(name,seq['stop_time'],len(seq['controlled_blocks']),v['header']['bs_version'],flush=True)
     assert abs(seq['stop_time']-stop)<.001 and len(seq['controlled_blocks'])>=58,seq
     for c in seq['controlled_blocks']:
      d=v['blocks'][c['interpolator']];assert d['status']=='ok',d
     return v
    out=samples(clip)
    out_exit=samples(exitclip,tuple(out[-1]['Bip01'][0][i]-exitclip['root_motion'][0][i]*scale for i in range(2)),entering=False)
    save("T45StockEnter",out,clip["duration"])
    save("T45StockExit",out_exit,exitclip["duration"])
    return {"bones":bones,"m":m,"order":order,"out":out,"scale":scale,"clip":clip,"exitclip":exitclip,"samples":samples,"q4":q4,"save":save,"human_rig":h}

if __name__=="__main__":
    p=ArgumentParser(description=__doc__)
    for name in ("fo4","fnv","tool","addon","out"):
        p.add_argument(name,type=Path)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    fo4,fnv,tool,addon,out=[x.resolve(strict=True) for x in (a.fo4,a.fnv,a.tool,a.addon,a.out)]
    if any(out.iterdir()) or any(out.is_relative_to(x.parent) for x in (fo4,fnv)):
        p.error("use an empty output outside the game installations")
    generate(fo4,fnv,tool,addon,out)
