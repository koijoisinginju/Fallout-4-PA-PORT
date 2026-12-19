"""Read-only local FO4 armor roster, before archive/appearance conversion.

Select only installed supported masters. No writes, generated assets, grants,
private input paths, data from an earlier run, or fallback on absent content.
The raw records are returned only for the next checked importer stage.
"""
from pathlib import Path
import mmap, zlib, struct, hashlib
from collections import defaultdict


def h(b):
    return hashlib.sha256(b).hexdigest()


def filehash(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


types=set(b'ARMO ARMA OMOD KYWD FURN RACE MSWP LVLI INNR COBJ OTFT FLST'.split())
def fields(b):
    i=big=0
    while i<len(b):
        t,n=struct.unpack_from('<4sH',b,i);i+=6;n=big or n;big=0
        v=b[i:i+n];i+=n
        if t==b'XXXX':big=int.from_bytes(v,'little')
        else:yield t.decode(),v
    assert i==len(b)
def text(v):return v.rstrip(b'\0').decode('utf8','replace')
def scan(f):
    with f.open('rb') as fd,mmap.mmap(fd.fileno(),0,access=mmap.ACCESS_READ) as m:
        i=0
        while i<len(m):
            sig,n,flag,fid=struct.unpack_from('<4sIII',m,i)
            if sig==b'GRUP':
                assert n>=24
                i+=24 if m[i+8:i+12] in types else n
                continue
            b=m[i+24:i+24+n];i+=24+n
            if flag&0x40000:
                size=struct.unpack_from('<I',b)[0];b=zlib.decompress(b[4:]);assert len(b)==size
            yield sig.decode(),fid,b,flag
        assert i==len(m)
def u(v):return int.from_bytes(v,'little')
allowed=set('Fallout4.esm DLCRobot.esm DLCCoast.esm DLCNukaWorld.esm DLCworkshop01.esm DLCworkshop02.esm DLCworkshop03.esm ccBGSFO4044-HellfirePowerArmor.esl ccBGSFO4046-TesCan.esl ccBGSFO4096-AS_Enclave.esl ccBGSFO4110-WS_Enclave.esl ccBGSFO4115-X02.esl ccBGSFO4116-HeavyFlamer.esl ccFSVFO4007-Halloween.esl ccOTMFO4001-Remnants.esl ccSBJFO4003-Grenade.esl'.split())


def read_roster(data, selected=None):
    """Return source metadata and parsed records; select a subset only explicitly."""
    if not __debug__:
        raise RuntimeError("Enable armor source assertions")
    data=Path(data)
    if not data.is_absolute() or data.is_symlink() or data.is_junction() or data.resolve(strict=True)!=data:
        raise ValueError("Expected an explicit ordinary FO4 Data directory")
    if not data.is_dir():
        raise ValueError("Expected FO4 Data directory")
    entries = {f.name.casefold():f for f in data.iterdir() if f.is_file() and f.name in allowed}
    if selected is not None:
        want = {name.casefold() for name in selected}
        if "fallout4.esm" not in want or not want <= entries.keys():
            raise ValueError("Missing or unsupported explicit armor-source master")
        entries = {name:f for name,f in entries.items() if name in want}
    if "fallout4.esm" not in entries:
        raise ValueError("Missing required original Fallout4.esm")
    plugins=sorted(entries.values(),key=lambda f:(f.name!='Fallout4.esm',f.suffix.lower()=='.esl',f.name))
    db=defaultdict(dict);sources={};overrides=defaultdict(list)
    def key(master,id):return master+':'+format(id&0xffffff,'06X')
    def ref(p,v):
        i=v if isinstance(v,int)else u(v)
        names=sources[p]['masters']+[p]
        return key(names[i>>24],i) if i and i>>24<len(names)else format(i,'08X')
    for f in plugins:
        if f.is_symlink() or f.is_junction() or f.resolve(strict=True)!=f:
            raise ValueError("Redirected master is outside the explicit source folder")
        p=f.name;it=scan(f)
        header=next(it)
        if header[0]!="TES4" or header[1]!=0:
            raise ValueError("Invalid installed master header")
        masters=[text(v) for t,v in fields(header[2]) if t=='MAST']
        if any(name.casefold() not in entries for name in masters):
            raise ValueError("Missing master dependency for "+p)
        sources[p]=dict(masters=masters,sha256=filehash(f),bytes=f.stat().st_size)
        for t,i,b,flag in it:
            k=ref(p,i); fs=defaultdict(list)
            for x,v in fields(b):fs[x].append(v)
            ed=text(fs.get('EDID',[b''])[0])
            if k in db[t]:overrides[t,k].append((p,ed))
            if flag&32:continue
            db[t][k]=(p,ed,fs)
    def refs(p,vs):return [ref(p,v[i:i+4]) for v in vs for i in range(0,len(v),4)]
    def keywords(p,fs):return [db['KYWD'].get(k,('',k))[1] for k in refs(p,fs.get('KWDA',[]))]
    def mods(p,v):
        start=18+4*v[15]
        return [ref(p,v[i:i+4]) for i in range(start,start+7*u(v[:4]),7)]
    sel={k:(p,e,f) for k,(p,e,f) in db['ARMO'].items() if 'ArmorTypePower' in keywords(p,f) or any('AA_Power_' in db['ARMA'].get(ref(p,v),('',''))[1]for v in f.get('MODL',[]))}

    def norm(path,root):
     path=path.strip(' \x00\\/').replace('\\','/').casefold()
     if not path.startswith(root+'/'):path=root+'/'+path
     assert '..' not in path and ':' not in path
     return path
    def model(s):return norm(s,'meshes')
    def mat(s):return norm(s,'materials')
    def texture(s):return norm(s,'textures')
    slots=['helmet','torso','arm_left','arm_right','leg_left','leg_right']
    tags=['Helmet','Torso','LeftArm','RightArm','LeftLeg','RightLeg']
    def slot_for(p,f):
     tags_here=keywords(p,f)
     if 'ArmorTypePower' not in tags_here:return None
     indices=[i for i,tag in enumerate(tags) if 'dn_PowerArmor_'+tag in tags_here]
     if not indices:return None
     assert len(indices)==1
     n=indices[0];mask=u(f['BOD2'][0]);assert mask in [{6225927,5177347},{2048,2112},{4096},{8192},{16384},{32768}][n]
     return n
    def identity(e):
     if 'Decapitalist_PAHelm' in e:return 'decapitalist','partial'
     if 'RaiderOverboss' in e:return 'overboss','family'
     if e.startswith('DN015'):return 'dn015_t45','special'
     if '_Tesla_' in e:return 't60_tesla','partial'
     if e.startswith('cc_Armor_Power_X01'):return 'x01_enclave','variant'
     base=e.split('Armor_Power_')[-1].split('_')[0].lower()
     assert base in ('t45','t51','t60','x01','raider','x02','hellfire'),e
     for suffix in ['Danse','Placeholder','NukaCola','Quantum','VimGreen','VimRed','Abraxo','SugarBombs']:
      if e.endswith('_'+suffix):return base+'_'+suffix.lower(),{'Danse':'npc','Placeholder':'placeholder'}.get(suffix,'variant')
     return base,'family'
    def props(p,v):
     assert len(v)%24==0
     result=[]
     for a in range(0,len(v),24):
      kind,op,prop,value=struct.unpack_from('<4I',v,a)
      if kind==4 and prop==13:
       k=ref(p,value)
       if k in db['MSWP']:result.append(dict(op=op,key=k))
     return result
    def omod(k):
     p,e,f=db['OMOD'][k];v=f['DATA'][0]
     count=u(v[4:8]);start=len(v)-count*24
     assert start==28+4*u(v[20:24])+7*u(v[:4]),(k,e,len(v),start)
     return dict(source=p,edid=e,models=[model(text(v))for v in f.get('MODL',[])],material_swaps=props(p,v[start:]),data_sha256=h(v))
    def template(p,v):
     end=18+4*v[15]+7*u(v[:4])
     assert end+24*u(v[4:8])==len(v)
     keys=mods(p,v);assert all(k in db['OMOD'] for k in keys)
     return dict(default_flag=bool(v[14]),mods=keys,material_swaps=props(p,v[end:]),sha256=h(v))
    rows=[];excluded=[];allmods=set();allmswp=set()
    race='Fallout4.esm:01D31E';assert db['RACE'][race][1]=='PowerArmorRace'
    rigs=sorted(set(model(text(z))for z in db['RACE'][race][2]['ANAM']))
    for k,(p,e,f)in sorted(sel.items()):
     slot=slot_for(p,f)
     if slot is None:
      excluded.append(dict(key=k,edid=e,reason='not a power armor part slot'));continue
     setid,kind=identity(e)
     aa,=refs(p,f['MODL']);ap,ae,af=db['ARMA'][aa]
     assert race in refs(ap,af['MODL'])
     assert u(af['BOD2'][0])==[6225927,2048,4096,8192,16384,32768][slot]
     tpl=[template(p,v)for v in f['OBTS']]
     assert [i for i,t in enumerate(tpl)if t['default_flag']]==[0]
     for t in tpl:
      allmods.update(t['mods']);allmswp.update(m['key'] for m in t['material_swaps'])
     main=[(s,m)for s in tpl[0]['mods']for m in omod(s)['models']if 'headlamp' not in m and 'jetpack' not in m]
     assert len(main)==1,(e,main)
     primary,mesh=main[0]
     rows.append(dict(key=k,source=p,local_id=k.split(':')[1],armo_edid=e,set_id=setid,kind=kind,slot=slot,slot_name=slots[slot],bod2=u(f['BOD2'][0]),arma=aa,arma_edid=ae,arma_model=[model(text(v))for v in af.get('MOD2',[])],ground_model=[model(text(v))for v in f.get('MOD2',[])],omod=primary,model=mesh,keywords=keywords(p,f),templates=tpl,eligible_source=kind not in ('npc','placeholder','special')))
    omod_table={k:omod(k)for k in sorted(allmods)}
    allmswp.update(z['key']for record in omod_table.values() for z in record['material_swaps'])
    swaps={}
    for k in sorted(allmswp):
     p,e,f=db['MSWP'][k];before=f.get('BNAM',[]);after=f.get('SNAM',[])
     assert len(before)==len(after)
     swaps[k]=dict(source=p,edid=e,pairs=[(mat(text(a)),mat(text(b)))for a,b in zip(before,after)])
    sets=defaultdict(dict)
    for r in rows:
     group=sets[r['set_id']];assert r['slot_name'] not in group
     group[r['slot_name']]=r['key']
    export=dict(format='f4paport-source-catalog/1',source_only=True,not_an_equipment_grant=True,plugins=sources,rig_race=race,rigs=rigs,slots=slots,sets=sets,parts=rows,excluded=excluded,omods=omod_table,material_swaps=swaps)
    return export, db
