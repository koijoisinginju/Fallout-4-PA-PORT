"""Resolve installed armor appearances without a previous census or game profile."""
import hashlib, io, json, struct, zlib
from pathlib import Path
from collections import defaultdict


def h(value):
    return hashlib.sha256(value).hexdigest()


def filehash(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def norm(path,root):
 path=path.strip(' \x00\\/').replace('\\','/').casefold()
 if not path.startswith(root+'/'):path=root+'/'+path
 assert '..' not in path and ':' not in path
 return path
def mat(s):return norm(s,'materials')
def texture(s):return norm(s,'textures')


def scan_assets(data, inp, nif, bgsmaterial, read_gnrl, job):
    """Verify and read only declared sources. One scratch NIF in an empty job."""
    data, job = Path(data), Path(job)
    if not __debug__:
        raise RuntimeError("Enable archive validation assertions")
    if not job.is_absolute() or job.resolve(strict=True)!=job or job.is_symlink() or job.is_junction():
        raise ValueError("Require a private canonical importer work directory")
    if data in job.parents or job in data.parents or job==data or any(job.iterdir()):
        raise ValueError("Require a new empty private directory outside FO4")
    if not data.is_absolute() or data.resolve(strict=True)!=data or data.is_symlink() or data.is_junction():
        raise ValueError("Require the explicit installed FO4 Data folder")
    record_sha=h((json.dumps(inp,ensure_ascii=True,sort_keys=True,indent=2)+"\n").encode())
    for plugin, entry in inp["plugins"].items():
        if Path(plugin).name!=plugin or (data/plugin).resolve(strict=True)!=data/plugin or filehash(data/plugin)!=entry["sha256"]:
            raise ValueError("Original plugin changed since roster: "+plugin)
    file = job/"source.nif"
    idx=defaultdict(list);archives={};orphans=[]
    for path in sorted(data.glob('*.ba2')):
     if path.is_symlink() or path.is_junction() or path.resolve(strict=True)!=path:
      raise ValueError("Archive redirect is not supported")
     prefix,sep,seg=path.stem.partition(' - ')
     if not sep or seg.lower().startswith(('voices','sounds','shaders','interface','misc','nvflex')):continue
     if not any(prefix.lower()==Path(n).stem.lower()for n in inp['plugins']):
      if 'armor' in prefix.lower():orphans.append(path.name)
      continue
     with path.open('rb') as f:
      m,v,kind,n,at=struct.unpack('<4sI4sIQ',f.read(24));assert m==b'BTDX' and v in (1,7,8) and kind in (b'GNRL',b'DX10')
      if n>1000000 or not 24<=at<path.stat().st_size:
       raise ValueError("Invalid archive name table")
      f.seek(at)
      for i in range(n):
       sz=struct.unpack('<H',f.read(2))[0];raw=f.read(sz);assert len(raw)==sz
       s=raw.decode('utf-8','replace').lower().replace('\\','/')
       if s.endswith(('.nif','.bgsm','.bgem','.dds','.hkx')):idx[s].append((path.name,i))
      archives[path.name]=dict(version=v,kind=kind.decode(),count=n,bytes=path.stat().st_size)
    rigs=set(inp['rigs'])|{'meshes/actors/powerarmor/characterassets/skeleton.hkx','meshes/furniture/powerarmor/characterassets/skeleton.hkx','meshes/actors/powerarmor/characterassets/frame.nif','meshes/furniture/powerarmor/characterassets/powerarmorfurniture.nif'}
    primary={x['model']for x in inp['parts']}
    models={m for x in inp['omods'].values()for m in x['models']}
    other={m for x in inp['parts']for m in x['ground_model']+x['arma_model']}
    mats={m for x in inp['material_swaps'].values()for pair in x['pairs']for m in pair}
    tex=set();blobs=defaultdict(list);unresolved=set()
    def walk(names):
     groups=defaultdict(set)
     for n in sorted(names):
      if not idx.get(n):unresolved.add(n);continue
      for path,i in idx[n]:groups[path].add(n)
     for path,names in sorted(groups.items()):
      assert archives[path]['kind']=='GNRL'
      for n,b in read_gnrl(data/path,names):
       row=dict(archive=path,bytes=len(b),sha256=h(b))
       blobs[n].append(row);yield n,b,row
    with file.open('xb'):
        pass
    try:
     for n,b,row in walk(models|other|rigs):
      if n not in models:continue
      with file.open('wb') as transient: transient.write(b)
      shapes=[]
      with nif.NifFile(str(file)) as doc:
       for shape in doc.shapes:
        name=shape.shader.name or ''
        material=mat(name) if name.lower().endswith(('.bgsm','.bgem')) else None
        if material:mats.add(material)
        embedded={k:texture(v)for k,v in shape.shader.textures.items()if v.lower().endswith('.dds')} if not material else {}
        tex.update(embedded.values())
        bones=sorted(shape.bone_names)
        verts=len(shape.verts);tris=len(shape.tris)
        shapes.append(dict(name=shape.name,material=material,embedded=embedded,vertices=verts,triangles=tris,bones=bones,skin=shape.skin_instance_name,alpha=bool(shape.has_alpha_property)))
       row.update(shapes=shapes)
    finally:
     if file.is_file():file.unlink()
    for n,b,row in walk(mats):
     assert b[:4] in (b'BGSM',b'BGEM')
     m=bgsmaterial.BGSMaterial() if b[:4]==b'BGSM'else bgsmaterial.BGEMaterial()
     m._read(io.BytesIO(b))
     maps={k:texture(v) for k,v in m.textures.items() if v.lower().endswith('.dds')}
     row.update(maps=maps);tex.update(maps.values())
    dx=defaultdict(dict)
    for n in sorted(tex):
     if n not in idx:unresolved.add(n);continue
     for path,i in idx[n]:dx[path][i]=n
    def exact(f,n):
     b=f.read(n);assert len(b)==n
     return b
    for path,want in sorted(dx.items()):
     if archives[path]['kind']=='GNRL':
      for n,blob in read_gnrl(data/path,want.values()):blobs[n].append(dict(archive=path,bytes=len(blob),sha256=h(blob)))
      continue
     with (data/path).open('rb')as f:
      m,v,kind,n,at=struct.unpack('<4sI4sIQ',exact(f,24))
      requested={}
      for i in range(n):
       _,chunks,header,height,width,mips,fmt,flags,tile=struct.unpack('<12xBBHHHBBBB',exact(f,24));assert chunks and header==24
       if i not in want:f.seek(24*chunks,1);continue
       ranges=[struct.unpack('<QIIHHI',exact(f,24)) for j in range(chunks)]
       requested[want[i]]=dict(width=width,height=height,mips=mips,dxgi=fmt,flags=flags,tile=tile,ranges=ranges)
      end=f.tell()
      for name,x in requested.items():
       payloads=[]
       for off,c,r,lo,hi,sentinel in x.pop('ranges'):
        assert end<=off<=at-(c or r) and 0<r<=64*1024**2 and (c or r)<=64*1024**2 and sentinel==0xbaadf00d
        f.seek(off);b=exact(f,c or r)
        if c:
         dec=zlib.decompressobj();b=dec.decompress(b,r+1);assert dec.eof and not dec.unconsumed_tail
        assert len(b)==r
        payloads.append(dict(first=lo,last=hi,bytes=r,sha256=h(b)))
       blobs[name].append(dict(archive=path,chunks=sorted(payloads,key=lambda a:a['first']),**x))
    result=dict(format='f4paport-archive-census/1',record_sha256=record_sha,archives=archives,orphan_armor_archives=orphans,rigs=sorted(rigs),primary=sorted(primary),models=sorted(models),auxiliary_models=sorted(other),materials=sorted(mats),textures=sorted(tex),unresolved=sorted(unresolved),members=blobs)
    return result
