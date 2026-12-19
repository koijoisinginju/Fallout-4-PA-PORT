"""Local appearance conversion from current, checked installed FO4 data only."""
from collections import defaultdict, Counter
import os, hashlib, ctypes, io, struct, math, zlib, tempfile
from math import sqrt, dist, isfinite
from pathlib import Path
from armor_neutral_fx import FX, inspect_local


def convert_locally(data, job, roster, records, assets, typed, parser, nif, structs, bgsmaterial,
                    image_api, dds_api, output=None, allow_neutral_fx=False):
    if not __debug__:
        raise RuntimeError("Enable source conversion checks")
    data, out=Path(data), Path(job)
    if not data.is_absolute() or not out.is_absolute() or data.resolve(strict=True)!=data or out.resolve(strict=True)!=out:
        raise ValueError("Use explicit ordinary roots")
    if data in out.parents or out in data.parents or data==out or any(out.iterdir()):
        raise ValueError("Use one empty private directory outside the installed game")
    if output is not None and not callable(output):
        raise ValueError("No checked output sink")
    j, a, catalog = roster, assets, typed
    N,T,Image = nif,structs,image_api
    _dds,BLOCK = dds_api._dds,dds_api.BLOCK
    exact,read_gnrl = parser.exact,parser.read_gnrl
    roles=a["members"]
    parts={r["key"]:r for r in j["parts"] if r["key"] in typed["parts"]}
    if not parts or len(parts)!=len(typed["parts"]):
        raise ValueError("Ambiguous or empty typed source subset")
    neutral={}
    index={}
    def h(b):return hashlib.sha256(b).hexdigest()
    def require(test, reason):
        if not test:raise ValueError(reason)
    def wire(obj):
        import json
        return (json.dumps(obj,sort_keys=True,ensure_ascii=True,separators=(",",":"))+"\n").encode()
    families='t45 t51 t60 x01 raider overboss t60_tesla t51_vimred t51_vimgreen t51_nukacola x01_quantum t51_abraxo t51_sugarbombs x01_enclave hellfire x02 decapitalist'.split()
    names=['T-45','T-51','T-60','X-01','Raider','Overboss','T-60 Tesla','T-51 Vim Red','T-51 Vim Green','T-51 Nuka-Cola','X-01 Quantum','T-51 Abraxo','T-51 Sugar Bombs','X-01 Enclave','Hellfire','X-02','De-Capitalist']
    slots='head torso arm_left arm_right leg_left leg_right'.split()
    labels=['Helmet','Torso','Left Arm','Right Arm','Left Leg','Right Leg']
    def origin(k):
     p,n=k.split(':');return dict(plugin=p.lower(),local=int(n,16))
    def key(k):
     v=catalog['parts'][k]['variant']
     return dict(source=origin(k),variant=origin(v['omod']) if v else None)
    def seed():
     db=records;fr='Fallout4.esm:17FB09';ll='Fallout4.esm:18AE42'
     p,e,f=db['FURN'][fr];assert p=='Fallout4.esm'and e=='PowerArmorFurnitureT45'
     assert [struct.unpack('<II',v)for v in f['CNTO']]==[(0x075fe4,1),(0x18ae42,1)]
     p,e,f=db['LVLI'][ll];assert p=='Fallout4.esm'and e=='LL_Armor_Power_T45_Set_A'
     assert [f[t][0]for t in ('LVLD','LVLF','LLCT')]==[b'\0',b'\x04',b'\x06']
     raw=[struct.unpack('<H2xIH2x',v)for v in f['LVLO']]
     assert raw==[(1,i,1)for i in range(0x154abd,0x154ac3)]
     k=catalog['sets']['t45']
     assert sorted(origin(x)['local']for x in k)==[v[1] for v in raw]
     assert all(parts[x]['slot']==i and parts[x]['source']=='Fallout4.esm' for i,x in enumerate(k))
     return dict(placement_local=2048,base_local=2049,initial=dict(source_furn=origin(fr),source_lvli=origin(ll),parts=[key(x)for x in k]))
    def archive(name):
     p=data/name
     require(p.resolve(strict=True)==p and p.parent==data and p.stat().st_size==a['archives'][name]['bytes'],'archive changed '+name)
     return p
    def read_members(wanted):
     buckets=defaultdict(list)
     for k in sorted(wanted):
      x,=roles[k];buckets[x['archive']].append(k)
     seen=set()
     for arc,keys in sorted(buckets.items()):
      for k,b in read_gnrl(archive(arc),keys):
       require(k in keys and k not in seen and h(b)==roles[k][0]['sha256'],'member mismatch '+k)
       seen.add(k);yield k,b
     require(seen==set(wanted),'missing GNRL role')
    # Strict BA2 index check + actual whole chunk validation before emitting top DDS.
    def index_textures(wanted):
     buckets=defaultdict(set);found={}
     for k in sorted(wanted):
      t,=roles[k];buckets[t['archive']].add(k)
     for arc,keys in sorted(buckets.items()):
      with archive(arc).open('rb') as f:
       m,v,kind,n,at=struct.unpack('<4sI4sIQ',exact(f,24))
       assert m==b'BTDX' and kind==b'DX10' and 0<n<=300000 and v==a['archives'][arc]['version']
       f.seek(at);idx={}
       for i in range(n):
        k=exact(f,int.from_bytes(exact(f,2),'little')).decode('utf-8','replace').lower().replace('\\','/')
        if k in keys:idx[i]=k
       assert len(idx)==len(keys) and set(idx.values())==keys
       f.seek(24)
       for i in range(n):
        _,count,length,height,width,mips,fmt,flags,tile=struct.unpack('<12xBBHHHBBBB',exact(f,24))
        assert count and length==24
        if i not in idx:f.seek(24*count,1);continue
        k=idx[i];r=roles[k][0]
        assert (height,width,mips,fmt,flags,tile)==tuple(r[z]for z in ('height','width','mips','dxgi','flags','tile'))
        assert fmt in (*BLOCK,87) and flags==0 and tile in (0,8) and 0<max(height,width)<=4096
        chunks=sorted([struct.unpack('<QIIHHI',exact(f,24))for _ in range(count)],key=lambda z:z[3])
        assert len(chunks)==len(r['chunks']) and chunks[0][3]==0
        found[k]=chunks
       end=f.tell()
       for k in keys:
        for chunk,r in zip(found[k],roles[k][0]['chunks']):
         off,cs,n,lo,hi,tag=chunk
         assert end<=off<=at-(cs or n) and 0<n<=64<<20 and cs<=64<<20 and tag==0xbaadf00d
         assert (lo,hi,n)==(r['first'],r['last'],r['bytes'])
     return found
    def image(k):
     r=roles[k][0];fmt=r['dxgi'];w=r['width'];height=r['height']
     with archive(r['archive']).open('rb')as f:
      for chunk,pin in zip(index[k],r['chunks']):
       off,cs,n,lo,hi,_=chunk
       f.seek(off);b=exact(f,cs or n)
       if cs:
        z=zlib.decompressobj();b=z.decompress(b,n+1)
        assert z.eof and not z.unused_data and not z.unconsumed_tail
       require(len(b)==n and h(b)==pin['sha256'],'texture chunk mismatch '+k)
       if lo==0:
        size=w*height*4 if fmt==87 else ((w+3)//4)*((height+3)//4)*BLOCK[fmt]
        assert size<=len(b)
        with Image.open(io.BytesIO(_dds(w,height,fmt,b[:size]))) as img:top=img.convert('RGBA')
     return top
    # Appearance selection. Only checked direct default OBTS with unique model.
    def swaps(r):
     t=r['templates'][0]
     ops=[op for m in t['mods']for op in j['omods'][m]['material_swaps']]+t['material_swaps']
     active=[]
     for op in ops:
      n,k=op['op'],op['key']
      if n==0:active=[k]
      elif n==1:active=[a for a in active if a!=k]
      elif n==2 and k not in active:active.append(k)
      else:assert n==2
     return {x:y for k in active for x,y in j['material_swaps'][k]['pairs']}
    # Separate opt-in from the existing (unchanged) static fallback.
    tesla_fx = os.environ.get("NVF_F4PA_EXPERIMENTAL_TESLA") == "1"
    tesla_material = 'materials/dlc01/effects/teslatilescroll.bgem'
    tesla_maps = {'Diffuse':'textures/effects/shockboltstilevertical_d.dds',
                  'Greyscale':'textures/dlc01/effects/gradients/teslaarmorshockgrad.dds'}
    tesla_pins = {
      'Diffuse':'87c341dca243666af4ab6609fdf770aa9b106b8e689eba7579bf34bb11b88269',
      'Greyscale':'afdd2181ada6177aaac1a0677b2fa27d4f2ec00cec50b032d1448ba9cb56377a'}
    def plan(r):
     ms=swaps(r);draws=[];errors=[];omit=[];effects=[]
     for s in roles[r['model']][0]['shapes']:
      if (fx := neutral.get(r['key'])) is not None and s['name'] in fx['effect_draws_omitted']:
       if not tesla_fx or r['set_id']!='t60_tesla':
        omit.append([s['name'],'explicit neutral output excludes only confirmed original effect surface']);continue
       k=ms.get(s['material'],s['material'])
       require(k==tesla_material and roles[k][0]['maps']==tesla_maps,'Unexpected Tesla BGEM binding')
       effects.append(s['name']);continue
      k=ms.get(s['material'],s['material'])
      maps=roles[k][0]['maps'] if k else s['embedded']
      if k and k.endswith(('/t60bodydecal_blank.bgsm','/t60larmdecal_blank.bgsm')) and not maps and s['alpha']:
       omit.append([s['name'],'authored blank T60 decal with no maps']);continue
      if not maps:errors.append('unresolved shader '+s['name']);continue
      if k and k.endswith('.bgem'):errors.append('effect shader unsupported '+k);continue
      invalid=sorted(x for x in maps.values() if len(roles.get(x,[]))!=1)
      if invalid:errors.append('missing or ambiguous texture: '+','.join(invalid));continue
      if 'Diffuse'not in maps:errors.append('no diffuse '+s['name']);continue
      draws.append((s['name'],k,maps))
     return dict(draws=draws,blocked=errors,omitted=omit,effects=effects)
    def dds(im):
     b=bytearray(128)
     struct.pack_into('<4s7I',b,0,b'DDS ',124,0x100f,im.height,im.width,im.width*4,0,1)
     struct.pack_into('<8I',b,76,32,0x41,0,32,0xff0000,0xff00,0xff,0xff000000)
     struct.pack_into('<I',b,108,0x1000)
     raw=bytes(b)+im.tobytes('raw','BGRA')
     # DdsRgbDecoder's Python pixel loop costs 7 s per 2K map. Validate
     # the declared masks, pitch and dimensions, then use the C BGRA decoder.
     assert struct.unpack_from('<4s5I',raw)==(b'DDS ',124,0x100f,im.height,im.width,4*im.width)
     assert struct.unpack_from('<8I',raw,76)==(32,65,0,32,0xff0000,0xff00,0xff,0xff000000)
     assert len(raw)==128+4*im.width*im.height
     assert im.tobytes()==Image.frombytes('RGBA',im.size,raw[128:],'raw','BGRA').tobytes()
     return raw
    z_lut=bytes(round(127.5*(1+sqrt(max(0,1-((2*r-255)/255)**2-((2*g-255)/255)**2))))for r in range(256)for g in range(256))
    def diffuse(maps,scale):
     d=image(maps['Diffuse'])
     if scale is not None:
      pal=image(maps['Greyscale']);assert 0<=scale<=1
      y=round(.99*scale*(pal.height-1))
      table=[pal.getpixel((round(i*(pal.width-1)/255),y))for i in range(256)]
      g=d.getchannel('G')
      d=Image.merge('RGBA',(*[g.point([px[c]for px in table])for c in range(3)],d.getchannel('A')))
     return dds(d)
    def normal(maps):
     k=maps['Normal'];n=image(k)
     if roles[k][0]['dxgi']==83:
      x,y=n.getchannel('R'),n.getchannel('G')
      z=bytes(z_lut[256*r+g]for r,g in zip(x.tobytes(),y.tobytes()))
      n=Image.merge('RGBA',(x,y,Image.frombytes('L',n.size,z),n.getchannel('A')))
     if 'Specular'in maps:
      s=image(maps['Specular'])
      if n.size!=s.size:
       assert n.size==(1024,1024) and s.size==(512,512)
       s=s.resize(n.size,resample=Image.Resampling.NEAREST)
      n.putalpha(s.getchannel('R'))
     return dds(n)
    class Sink:
     def __init__(self,write=None):
      self.data={};self.write=write
     def put(self,role,b):
      x=dict(role=role,sha256=h(b))
      assert 0<len(b)<=(32<<20 if role.endswith('.nif')else 128<<20)
      row=dict(**x,bytes=len(b))
      if role in self.data:assert self.data[role]==row
      else:
       self.data[role]=row
       if self.write:self.write(role,b)
      return x
     def texture(self,b):return self.put('textures/f4paport/parts/'+h(b)+'.dds',b)
    def materialize(plans,sink):
     nonlocal index
     mats={k for p in plans.values()for name,k,maps in p['draws'] if k}
     scales={}
     for k,b in read_members(mats):
      assert b[:4]==b'BGSM'
      m=bgsmaterial.BGSMaterial();m._read(io.BytesIO(b))
      scales[k]=float(m.grayscaleToPaletteScale) if m.grayscaleToPaletteColor else None
     needed={v for p in plans.values()for name,k,maps in p['draws']for ch,v in maps.items()if ch in ('Diffuse','Normal','Specular','Greyscale')}
     has_tesla=any(p['effects'] for p in plans.values())
     if has_tesla:
      bgem=dict(read_members([tesla_material]))[tesla_material]
      require(h(bgem)=='d85bc1142aa5c59ecd9996856d9b2f31cba54b679b92f66e4800675e65c44dd0','Unexpected Tesla BGEM contents')
      needed.update(tesla_maps.values())
     index=index_textures(needed)
     fx=[]
     if has_tesla:
      for kind,path in tesla_maps.items():
       raw=dds(image(path))
       require(h(raw)==tesla_pins[kind],'Unexpected Tesla texture payload: '+kind)
       fx.append(sink.texture(raw))
     cached={}
     for key0,p in plans.items():
      bindings={}
      for name,k,maps in p['draws']:
       dkey=('diffuse',maps['Diffuse'],maps.get('Greyscale'),scales.get(k))
       if dkey not in cached:cached[dkey]=sink.texture(diffuse(maps,scales.get(k)))
       b=[cached[dkey]]
       if 'Normal'in maps:
        nkey=('normal',maps['Normal'],maps.get('Specular'))
        if nkey not in cached:cached[nkey]=sink.texture(normal(maps))
        b.append(cached[nkey])
       bindings[name]=b
      for name in p['effects']:
       # Effect bindings are catalog dependencies, not FO3 diffuse/normal slots.
       bindings[name]=[]
      p['fx_dependencies']=fx if p['effects'] else []
      p['bindings']=bindings
     print('Textures',len(index),len(sink.data),sum(x['bytes']for x in sink.data.values()),flush=True)

    I=((0.,0.,0.),((1.,0.,0.),(0.,1.,0.),(0.,0.,1.)),1.)
    def split(x):
     t,r,s=tuple(x.translation),tuple(tuple(k) for k in x.rotation),float(x.scale)
     assert all(isfinite(k)for row in (t,*r)for k in row) and isfinite(s) and s>0
     assert max(abs(sum(r[k][i]*r[k][j]for k in range(3))-(i==j)) for i in range(3)for j in range(3))<.002
     return t,r,s
    def mv(r,p):return tuple(sum(a*b for a,b in zip(q,p))for q in r)
    def point(x,p):
     t,r,s=x;return tuple(a*s+b for a,b in zip(mv(r,p),t))
    def unit(p):
     n=math.hypot(*p);assert n>0 and isfinite(n)
     return tuple(x/n for x in p)
    def catx(a,b):
     _,r,s=a;t,u,y=b
     return point(a,t),tuple(tuple(sum(r[i][k]*u[k][j]for k in range(3))for j in range(3))for i in range(3)),s*y
    def inv(x):
     t,r,s=x;tr=tuple(zip(*r))
     return tuple(-a/s for a in mv(tr,t)),tr,1/s
    def buf(x):
     t,r,s=x;b=T.TransformBuf();b.store(t,r,[s]*3);return b
    def vectors(xs):return tuple(map(tuple,xs))
    def dx(a,b):
     return max(dist(a[0],b[0]),max(dist(x,y)for x,y in zip(a[1],b[1])),abs(a[2]-b[2]))
    def alpha(s):
     if not s.has_alpha_property:return None
     p=s.alpha_property.properties
     return int(p.flags),int(p.threshold)
    def capture(model,sh):
     raw,norm,uv,ix=(vectors(getattr(sh,k))for k in ('verts','normals','uvs','tris'))
     colors=vectors(sh.colors) if sh.shader.blockname=='BSEffectShaderProperty' else ()
     require(not colors or len(colors)==len(raw),'Tesla effect vertex colors')
     assert len(raw)==len(norm)==len(uv)>0 and ix
     assert all(len(v)==3 and all(0<=i<len(raw)for i in v) for v in ix)
     weights=[{}for _ in raw];bs={};back={}
     g=split(sh.calc_global_to_skin());ig=inv(g)
     for bone in sorted(sh.bone_names):
      for i,w in sh.bone_weights[bone]:
       assert 0<=i<len(raw) and isfinite(w) and 0<=w<=1 and bone not in weights[i]
       if w>0:weights[i][bone]=w
      if any(bone in row for row in weights):
       bs[bone]=split(model.get_node_xform_to_global(bone))
       back[bone]=catx(split(sh.get_shape_skin_to_bone(bone)),g)
     used=sorted({i for tri in ix for i in tri})
     orphan=len(raw)-len(used)
     if orphan:
      # Unreferenced FO4 padding can lack a skin lane; retain every drawn vertex.
      reindex={old:new for new,old in enumerate(used)}
      raw,norm,uv,weights=[tuple(v[i] for i in used) for v in (raw,norm,uv,weights)]
      ix=tuple(tuple(reindex[i] for i in face)for face in ix)
      if colors:colors=tuple(colors[i]for i in used)
      bs={k:v for k,v in bs.items() if any(k in row for row in weights)}
      back={k:back[k]for k in bs}
     for row in weights:
      s=sum(row.values());require(1<=len(row)<=4 and abs(1-s)<.003,'invalid donor weights '+sh.name+' '+str(s))
      for j0 in row:row[j0]/=s
     return dict(name=sh.name,orphan=orphan,verts=tuple(point(ig,v)for v in raw),normal=tuple(unit(mv(ig[1],v)) for v in norm),
                 uv=uv,tris=ix,weights=weights,B=bs,Inv=back,alpha=alpha(sh),colors=colors)
    def nifblocks(b):
     q=io.BytesIO(b);assert q.readline()==b'Gamebryo File Format, Version 20.2.0.7\n'
     def read(fmt):return struct.unpack('<'+fmt,q.read(struct.calcsize('<'+fmt)))
     def size():return read('I')[0]
     version,endian,user,total,bs=read('IBIII')
     assert (version,endian,user,bs)==(0x14020007,1,11,34) and 0<total<10000
     for _ in range(3):q.read(read('B')[0])
     types=[q.read(size()).decode('ascii')for _ in range(read('H')[0])]
     ids=read(str(total)+'H')
     sizes=read(str(total)+'I')
     count,maxlen=read('II')
     names=[q.read(size())for _ in range(count)]
     assert size()==0
     blocks=[(types[t],q.read(n))for t,n in zip(ids,sizes)]
     return names,blocks
    def wire_alpha(blocks,ident):
     # The FO3 property array, not SSE-specific alphaPropertyID.
     t,b=blocks[ident]
     assert t=='NiTriShape' and b[4:8]==bytes(4)
     n,=struct.unpack_from('<I',b,68);assert n in (1,2)
     attached=[blocks[i]for i in struct.unpack_from('<'+str(n)+'I',b,72)]
     assert attached[0][0]=='BSShaderPPLightingProperty'
     if n==1:return None
     sig,x=attached[1]
     assert sig=='NiAlphaProperty' and len(x)==15
     return struct.unpack_from('<HB',x,12)
    def convert(path,draws,bindings):
     bones={}
     with N.NifFile() as f:
      f.initialize('FO3',str(path),'NiNode','F4PAPORT_Armor')
      for d in draws:
       for k,b in d['B'].items():
        if k not in bones:
         f.add_node(k,buf(b),f.root);bones[k]=b
        else:assert dx(b,bones[k])<1e-5
      for d in draws:
       s=f.createShapeFromData(d['name'],d['verts'],d['tris'],d['uv'],d['normal'],parent=f.root)
       s.skin();s.demote_skin_instance();s.set_global_to_skin(buf(I))
       if d['colors']:s.set_colors(d['colors'])
       for slot,asset in enumerate(bindings[d['name']]):
        N.nifly.setShaderTextureSlot(f._handle,s._handle,slot,asset['role'].encode('ascii'))
       for k,b in d['B'].items():s.add_bone(k,buf(b),f.root.name)
       for k,b in d['Inv'].items():
        s.set_skin_to_bone_xform(k,buf(b))
        s.setShapeWeights(k,[(i,row[k])for i,row in enumerate(d['weights'])if k in row])
       if d['alpha']:
        s.has_alpha_property=True
        s.alpha_property.properties.flags,s.alpha_property.properties.threshold=d['alpha']
        s.save_alpha_property()
      f.save()
     _,blocks=nifblocks(path.read_bytes())
     with N.NifFile(str(path))as f:
      require(f.game in ('FO3','FONV')and len(f.shapes)==len(draws),'reloaded shape count')
      for d,s in zip(draws,f.shapes):
       assert s.name==d['name'] and vectors(s.tris)==d['tris']
       assert set(s.bone_names)==set(d['B']) and dx(split(s.global_to_skin),I)<1e-6
       assert wire_alpha(blocks,s.id)==d['alpha'],('alpha',s.name,d['alpha'])
       for actual,key0,tol in [(s.verts,'verts',.00005),(s.normals,'normal',.00005),(s.uvs,'uv',.000005)]:
        assert len(actual)==len(d[key0]) and max(dist(a1,b1)for a1,b1 in zip(actual,d[key0]))<tol,(s.name,key0)
       if d['colors']:
        require(len(s.colors)==len(d['colors']) and max(dist(a,b)for a,b in zip(s.colors,d['colors']))<1e-6,'Tesla RGBA round trip')
       for k in d['B']:
        assert dx(split(f.get_node_xform_to_global(k)),d['B'][k])<.00006
        assert dx(split(s.get_shape_skin_to_bone(k)),d['Inv'][k])<.00006
        observed=dict(s.bone_weights[k]);want={i:v[k]for i,v in enumerate(d['weights']) if k in v}
        assert observed.keys()==want.keys() and max(abs(observed[i]-v)for i,v in want.items())<2e-6
       for i0,asset in enumerate(bindings[d['name']]):
        v=ctypes.create_string_buffer(500)
        N.nifly.getShaderTextureSlot(f._handle,s._handle,i0,v,len(v))
        assert v.value.decode().replace('\\','/').lower()==asset['role'],(v.value,asset)
     return path.read_bytes()
    def generate(plans,sink):
     bypath=defaultdict(list);defs={};evidence={}
     for k,r in parts.items():bypath[r['model']].append(k)
     with tempfile.TemporaryDirectory(dir=out,prefix='local-nif-') as tmp:
      srcfile=Path(tmp)/'donor.nif';dest=Path(tmp)/'arm.nif'
      for mesh,b in read_members(bypath):
       srcfile.write_bytes(b)
       with N.NifFile(str(srcfile)) as model:
        assert model.game=='FO4' and [s.name for s in model.shapes]==[v['name']for v in roles[mesh][0]['shapes']]
        needed=set().union(*(set(plans[k]['bindings'])for k in bypath[mesh]))
        draws=[capture(model,s)for s in model.shapes if s.name in needed]
       for k in bypath[mesh]:
        r=parts[k];p=plans[k];sid=r['set_id'];family=families.index(sid);slot=r['slot'];s=slots[slot];bindings=p['bindings']
        selected=[d for d in draws if d['name'] in bindings]
        assert selected and len(selected)==len(bindings)
        raw=convert(dest,selected,bindings)
        proof=dict(model=mesh,donor=h(b),sha256=h(raw),bytes=len(raw),shapes=[d['name']for d in selected],
           unused_vertices=sum(d['orphan']for d in selected),vertices=sum(len(d['verts'])for d in selected),triangles=sum(len(d['tris'])for d in selected),
           blocked=p['blocked'],empty_decal_omissions=p['omitted'],bindings=bindings,swaps=swaps(r))
        evidence[k]=proof
        if p['blocked']:continue
        role='meshes/f4paport/parts/'+sid+'/'+s+'.nif'
        emitted=sink.put(role,raw)
        deps={asset['role']:asset for pair in [*bindings.values(),p['fx_dependencies']]for asset in pair}
        defs[k]=dict(key=key(k),set_id=sid,output_local=0x2000+6*family+slot,slot=s,
          edid='f4pa_'+sid+'_'+s,label=names[family]+' '+labels[slot],mesh=emitted,materials=[deps[k]for k in sorted(deps)])
     print('NIF',len(evidence),'structural candidates',len(defs),'distinct',len({row['mesh']['sha256']for row in defs.values()}),flush=True)
     return defs,evidence

    x2='ccBGSFO4115-X02.esl:000807'
    zmap='textures/effects/colorblackzeroalphautility.dds'
    blank='materials/creationclub/bgsfo4115/actors/powerarmor/decal_blank.bgsm'
    tesla='materials/dlc01/effects/teslatilescroll.bgem'
    def read_exact(name):return dict(read_members([name]))[name]
    def verify_x02():
     # Two BA2 candidates, identical decoded on-disk uncompressed 4-mip payload.
     startup,tex=roles[zmap]
     dds0=dict(read_gnrl(archive(startup['archive']),[zmap]))[zmap]
     require(h(dds0)==startup['sha256'] and len(dds0)==468 and dds0[:4]==b'DDS ','startup DDS')
     assert struct.unpack_from('<II',dds0,12)==(8,8) and struct.unpack_from('<I',dds0,28)[0]==4
     assert struct.unpack_from('<8I',dds0,76)==(32,65,0,32,0xff0000,0xff00,0xff,0xff000000)
     assert tex['width']==tex['height']==8 and tex['mips']==4 and tex['dxgi']==87
     with archive(tex['archive']).open('rb')as f:
      m,v,kind,n,at=struct.unpack('<4sI4sIQ',exact(f,24));f.seek(at)
      hits=[]
      for i in range(n):
       nm=exact(f,int.from_bytes(exact(f,2),'little')).decode('utf-8','replace').lower().replace('\\','/')
       if nm==zmap:hits.append(i)
      i,=hits;f.seek(24)
      for _ in range(i):
       header=exact(f,24);f.seek(header[13]*24,1)
      header=exact(f,24)
      assert struct.unpack_from('<BHHHBBBB',header,13)==(1,24,8,8,4,87,0,8)
      off,cs,n,lo,hi,tag=struct.unpack('<QIIHHI',exact(f,24))
      assert (n,lo,hi,tag)==(340,0,3,0xbaadf00d) and 0<(cs or n)<=4096 and off<=at-(cs or n)
      f.seek(off);b=exact(f,cs or n)
      if cs:
       z=zlib.decompressobj();b=z.decompress(b,n+1);assert z.eof and not z.unconsumed_tail and not z.unused_data
      assert b==dds0[128:] and h(b)==tex['chunks'][0]['sha256'] and set(b[3::4])=={0,1}
     # Pin unpainted default OBTS only (never remove the painted logo).
     row=parts[x2]
     assert row['set_id']=='x02' and row['slot']==1 and blank not in swaps(row)
     assert roles[blank][0]['maps']=={'Diffuse':zmap,'Normal':'textures/default_n.dds'}
     m=bgsmaterial.BGSMaterial();m._read(io.BytesIO(read_exact(blank)))
     assert m.decal and m.Alpha==1 and m.alphatest and m.alphatestref==128 and not m.alphblend0
     with tempfile.TemporaryDirectory(dir=out,prefix='blank-')as tmp:
      p=Path(tmp)/'torso.nif';p.write_bytes(read_exact(row['model']))
      with N.NifFile(str(p))as n:
       s,=[s for s in n.shapes if s.name=='PA_X2_Body_WithDecal:9']
       assert s.shader.name.lower().replace('\\','/')==blank and alpha(s)==(4844,128)
       assert len(s.colors)==0 and len(s.verts)==6 and len(s.tris)==4
       assert s.shader.properties.controllerID==0xffffffff
     # NiAlphaProperty 0x12ec = TEST_GREATER, 128. Max source 1 < 128 globally.
     assert max(b[3::4])<128
     return dict(source=x2,shape='PA_X2_Body_WithDecal:9',discard_only=True,reason='all 85 alpha texels from all four mips in BOTH archives <= 1/255 vs TEST_GREATER 128/255',payload_sha256=h(b),threshold=128,max_alpha=1,bgsm_sha256=roles[blank][0]['sha256'],missing_normal_is_not_substituted=True)
    def revised_plan(r):
     p=plan(r)
     if r['key']==x2:
      proof=verify_x02()
      assert p['blocked']==['missing or ambiguous texture: textures/default_n.dds,textures/effects/colorblackzeroalphautility.dds']
      assert len(p['draws'])==3
      p['blocked']=[];p['omitted'].append([proof['shape'],proof['reason']])
     return p

    if allow_neutral_fx:
        present=sorted(FX.keys() & parts.keys())
        if present:
            picks={parts[k]["model"]:k for k in present}
            with tempfile.TemporaryDirectory(dir=out,prefix="source-neutral-") as neutral_job:
                scratch=Path(neutral_job)/"only-source.nif"
                for model,raw in read_members(picks):
                    k=picks[model]
                    scratch.write_bytes(raw)
                    neutral[k]=inspect_local(k,scratch,N)
    before=seed()
    plans={k: revised_plan(r) for k,r in parts.items()}
    held={k:p["blocked"] for k,p in plans.items() if p["blocked"]}
    # The default still refuses an incomplete or undisclosed bundle.
    if held:
        raise ValueError("Incomplete checked armor conversion: "+str(held))
    sink=Sink(output)
    materialize(plans,sink)
    defs,proof=generate(plans,sink)
    require(set(defs)==set(parts),"Incomplete converted exact roster")
    used={item["role"]for row in defs.values()for item in [row["mesh"],*row["materials"]]}
    require(used==sink.data.keys(),"Unexpected or orphan generated appearance role")
    return before,defs,sink.data,proof,{k:v for k,v in neutral.items() if not plans[k]["effects"]}
