"""Archive-only reconstruction through the v35 paired-motion adapter."""
from argparse import ArgumentParser
from pathlib import Path
from mathutils import Vector, Quaternion, Matrix
import json, math, subprocess, sys
sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parent))
from worn_source import read_worn,rebase_idle_plate
from worn_air_pass import apply_air
from transition_donors import generate
from export_frame_donor import export

def pose(blocks,name,end=False):
 s=next(x['fields'] for x in blocks if x['type']=='NiControllerSequence' and x['fields']['name']==name)
 out={}
 for c in s['controlled_blocks']:
  v=blocks[c['interpolator']]['fields']
  init=v['transform'];t,q,scl=init['translation'],init['rotation'],init['scale']
  if v['data']>=0:
   d=blocks[v['data']]['fields'];k=d['translations'].get('keys',[])
   if k:t=k[-1 if end else 0]['value']
   k=d.get('quaternion_keys',[])
   if k:q=k[-1 if end else 0]['value']
  assert math.isfinite(scl);out[c['node_name']]=(Vector(t),Quaternion(q).normalized())
 return out,s['stop_time']-s['start_time']
def hierarchy(bs,prefix):
 nodes={x['index']:x['fields'] for x in bs if 'children' in x.get('fields',{}) and 'translation' in x['fields']}
 parents={i:p for p,f in nodes.items() for i in f['children'] if i in nodes}
 out={}
 def add(i):
  f=nodes[i];n=f['name']
  if n in out:return
  p=parents.get(i)
  if p in nodes and nodes[p]['name'].startswith(prefix):
   add(p);parent=nodes[p]['name']
  else:parent=None
  m=f['rotation'];q=Matrix((m[:3],m[3:6],m[6:])).to_quaternion().normalized()
  out[n]=(parent,(Vector(f['translation']),q))
 for i,f in nodes.items():
  if f['name'].startswith(prefix):add(i)
 return out
def glob(layout,local):
 g={}
 for n,(par,d) in layout.items():
  t,q=local.get(n,d);P,Q=g.get(par,(Vector(),Quaternion()))
  g[n]=(P+Q@t,Q@q)
 return g
def serialize(x):return [[*x[0]],[x[1].x,x[1].y,x[1].z,x[1].w]]
def qxy(q):return Quaternion((q[3],*q[:3])).normalized()

def build(fo4,fnv,tool,addon,out,include_directional=False,include_unarmed=False):
    def decode(path):
        return json.loads(subprocess.check_output([tool,"nif","decode","--schema",tool.parent/"schemas/nif",path]))["blocks"]
    g=generate(fo4,fnv,tool,addon,out)
    (out/"inputs").mkdir()
    subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa","meshes/furniture/stool01.nif",out/"inputs/template.nif"],check=True)
    export(fo4,addon,out,tool,include_inset=False)
    fb=decode(out/"frame-donor.nif")
    pkg=read_worn(fo4,addon,include_directional,include_unarmed)
    rebase_idle_plate(pkg)
    apply_air(pkg)
    fh=hierarchy(fb,'T45_')
    end,frame_enter=pose(fb,'Forward',True)
    fo4_data=fo4
    fo4=pkg['armor']
    names=fo4['bones'];idx={n:i for i,n in enumerate(names)}
    rig_pose0=pkg['clips']['armor_idle']['frames'][0]
    def world(row):
     out=[]
     for p,(t,q,_) in zip(fo4['parents'],row):
      P,Q=out[p] if p>=0 else (Vector(),Quaternion())
      out.append((P+Q@Vector(t),Q@qxy(q)))
     return out
    base=world(rig_pose0)
    closed_globals=glob(fh,end)
    F=g['bones'];pelvis=idx['Pelvis']
    mapping={n:idx[k] for n,k in g['m'].items() if k in idx}
    keys=g['order']
    neutral=g['out'][-1]['Bip01 NonAccum'][0]
    def pilot(s):
     row={}; qr={'Scene Root':Quaternion()}
     for n in keys:
      p,t,q,_,qrest=F[n]
      Q=qr[p]
      if n=='Bip01':
       t=Vector();q=Quaternion()
      elif n=='Bip01 NonAccum':
       t=Vector(neutral)+(s[pelvis][0]-base[pelvis][0])*g['scale']
       q=F['Bip01'][4]@q
      elif n in mapping:
       q=(Q.inverted()@s[mapping[n]][1]@worldrest[mapping[n]][1].inverted()@qrest).normalized()
      qr[n]=Q@q
      row[n]=(Vector(t),q)
     return row
    worldrest=world(fo4['rest'])
    def mech(row,s):
     qr={}; out={}
     for n,(par,_) in fh.items():
      Q=qr.get(par,Quaternion())
      t,q=end[n]
      i=idx.get(n[4:])
      if i is not None and n not in ('T45_Root','T45_Wheel','T45_Back_Armor'):
       q=(Q.inverted()@s[i][1]@base[i][1].inverted()@closed_globals[n][1]).normalized()
       if n in ('T45_COM','T45_Pelvis'):
        pi=fo4['parents'][i]
        src=base[pi][1] if pi>=0 else Quaternion()
        dst=closed_globals[par][1] if par else Quaternion()
        t=t+(dst.inverted()@src@(Vector(row[i][0])-Vector(rig_pose0[i][0])))*g['scale']
      out[n]=(t,q)
      qr[n]=Q@q
     return out
    pack={'schema':1,'bones':list(fh),'pilot_bones':keys,'clips':{}}
    for n,c in pkg['clips'].items():
     if n.startswith(('frame_','human_')):continue
     fp=[];hp=[]
     for row in c['frames']:
      s=world(row); H=pilot(s); M=mech(row,s)
      fp.append([serialize(M[k]) for k in fh])
      hp.append([serialize(H[k]) for k in keys])
     assert len(fp)==len(hp)==len(c['root_motion'])
     pack['clips'][n]={'duration':c['duration'],'frames':fp,'pilot_preview':hp,'root_motion_floor':c['root_motion']}
     pack['clips'][n]['audio_keys']=c['audio_keys']
     if 'visual_hit' in c:
      pack['clips'][n]['visual_hit']=c['visual_hit']
    # v49 applied the thigh-plate inset in world space of the first paired
    # idle frame, after the exported quaternions had been serialized and read.
    # The same armature frame is retained through v46; v74 restores all other binds.
    from importlib import import_module
    N=import_module("_t45_local_decoder.pyn.pynifly")
    fitted_frame=N.NifFile(str(out/'frame-donor.nif'))
    frame_shape=next(sh for sh in fitted_frame.shapes if sh.name=='T45Frame')
    ref=glob(fh,{n:(Vector(t),qxy(q)) for n,(t,q) in
                zip(pack['bones'],pack['clips']['armor_idle']['frames'][0])})
    for side in 'LR':
        n=f'T45_{side}Leg_Thigh_Armor'
        bind=frame_shape.get_shape_skin_to_bone(n)
        delta=ref[n][1].inverted()@Vector((0.,-6.,0.))
        for axis in range(3):
            bind.translation[axis]+=delta[axis]
        frame_shape.set_skin_to_bone_xform(n,bind)
    fitted_frame.save()
    with (out/"paired-v35.local.json").open("x",encoding="utf8") as f:
        json.dump(pack,f,separators=(",",":"),allow_nan=False)
    from paired_v42 import drive_paired
    for stage in (56,):
        with (out/f"paired-v{stage}.local.json").open("x",encoding="utf8") as f:
            fitted=drive_paired(g,fh,pack,stage)
            json.dump(fitted,f,separators=(",",":"),allow_nan=False)
    from worn_boot_fit import apply_57,sleeve_57
    sleeve_57(g,fh,fitted,out/'frame-donor.nif',out/'frame-v57.local.nif')
    apply_57(g,fh,fitted,out)
    with (out/"paired-v57.local.json").open("x",encoding="utf8") as f:
        json.dump(fitted,f,separators=(",",":"),allow_nan=False)


    from worn_chain_v70 import extend
    def emit(stage, doc):
        with (out/f"paired-v{stage}.local.json").open("x",encoding="utf8") as f:
            json.dump(doc,f,separators=(",",":"),allow_nan=False)
    extend(g,fh,fitted,emit)
    from worn_chain_v87 import extend_fit
    corrected=extend_fit(g,fh,fitted,emit,fnv,tool,out)
    # v87 exports every armor_idle frame and uses the approved worn-only rig's
    # existing interpolator scales. This does not alter that rig or the Courier.
    idle=corrected["clips"]["armor_idle"]
    scales={name: node.transform.scale for name,node in N.NifFile(str(out/"pilot-v87.local.nif")).nodes.items()}
    rows=[{name:(tuple(t),tuple(qxy(q))) for name,(t,q) in zip(corrected["pilot_bones"],frame)}
          for frame in idle["pilot_preview"]]
    g["save"]("T45StockStand",rows,idle["duration"],True,scales=scales)


if __name__=="__main__":
    p=ArgumentParser(description=__doc__)
    for n in ("fo4","fnv","tool","addon","output"):
        p.add_argument(n,type=Path)
    p.add_argument("--directional", action="store_true")
    p.add_argument("--unarmed", action="store_true")
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    fo4,fnv,tool,addon,out=[p.resolve(strict=True) for p in (a.fo4,a.fnv,a.tool,a.addon,a.output)]
    if any(out.iterdir()) or any(out.is_relative_to(p.parent) for p in (fo4,fnv)):
        raise ValueError("use an empty output outside the games")
    build(fo4,fnv,tool,addon,out,a.directional,a.unarmed)
