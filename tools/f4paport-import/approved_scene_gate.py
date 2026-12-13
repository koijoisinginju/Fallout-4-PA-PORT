'''Validate all local scene outputs before allowing them to be retained.
This module never authorizes or publishes a runtime package.
'''
import hashlib
import json
from pathlib import Path
from approved_blend import APPROVED_SHA256, HASH, local_path, unique_object, validate_cache


def sha(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f,'sha256').hexdigest()


def ordinary(path, file):
    if not local_path(path) or (not path.is_file() if file else not path.is_dir()):
        raise ValueError(f'Invalid F4PAPORT cache path: {path.name}')
    return path


def roster(folder, expected):
    ordinary(folder,False)
    if {p.name for p in folder.iterdir()}!=set(expected):
        raise ValueError(f'Unexpected F4PAPORT content in {folder.name}')


def document(path):
    if ordinary(path,True).stat().st_size not in range(1,2*1024*1024):
        raise ValueError(f'Invalid F4PAPORT descriptor size: {path.name}')
    return json.loads(path.read_bytes(),object_pairs_hook=unique_object)


def blob(path, expected, count):
    ordinary(path,True)
    if path.stat().st_size!=count or not isinstance(expected,str) or not HASH.fullmatch(expected) or sha(path)!=expected:
        raise ValueError(f'Invalid F4PAPORT payload: {path.name}')


def validate_scene(root):
    root=Path(root)
    mname='approved-f4paport-scene.json'; bname='approved-v2-cache.json'; hname='approved-handoffs.json'; sname='approved-worn-bind.json'
    roster(root,[mname,'mesh-cache','handoffs','armored-bind'])
    descs={f'mesh-cache/{bname}',f'handoffs/{hname}',f'armored-bind/{sname}'}; index=document(root/mname)
    if (set(index)!={'schema','source_sha256','purpose','descriptors'} or index['schema']!='F4PAPORT.local-scene/v1'
        or index['source_sha256']!=APPROVED_SHA256 or index['purpose']!='local-scene-data-not-activation' or set(index['descriptors'])!=descs):
        raise ValueError('Wrong F4PAPORT scene generation or descriptor roster')
    for rel,h in index['descriptors'].items():
        if sha(ordinary(root/rel,True))!=h: raise ValueError(f'Stale F4PAPORT descriptor: {rel}')
    bg=root/'mesh-cache'; hg=root/'handoffs'; sg=root/'armored-bind'; ordinary(hg,False); ordinary(sg,False)
    m=validate_cache(bg); base=index['descriptors'][f'mesh-cache/{bname}']; shapes=m['meshes']
    hand=document(hg/hname)
    if (hand['schema']!='F4PAPORT.handoffs/v1' or hand['scene_sha256']!=APPROVED_SHA256 or hand['base_cache_sha256']!=base
        or hand['samples_per_frame']!=64 or set(hand['handoffs'])!={'252','459'}):
        raise ValueError('Wrong F4PAPORT handoff identity')
    handfiles=set()
    for f in ('252','459'):
        tracks=hand['handoffs'][f]; target={k:s for k,s in shapes.items() if (s['role']=='courier-worn' if f=='459' else s['role']=='courier-transition' or s['asset_id']=='BaseMaleHands_reduced:0')}
        if set(tracks)!=set(target): raise ValueError(f'Incomplete F4PAPORT roster at frame {f}')
        for k,s in target.items():
            d=tracks[k]; filename=f'f{f}-{k}.p6'; nv=s['vertex_count']; bytes_=nv*65*24
            if (d['path']!=filename or d['vertices']!=nv or d['rows']!=65 or d['bytes']!=bytes_ or not 0<=d['max_midpoint_position_error']<=0.002 or not 0<=d['max_midpoint_normal_error']<=0.005):
                raise ValueError(f'Wrong eyelid/body/hand layout at {f}:{k}')
            blob(hg/filename,d['sha256'],bytes_); handfiles.add(filename)
    roster(hg,handfiles|{hname})
    bind=document(sg/sname)
    expected={'mesh-18':(2237,2,1),'mesh-19':(1529,29,414),'mesh-20':(106,4,1)}; bfiles=set()
    if bind['schema']!='F4PAPORT.approved-worn-bind/v1' or bind['approved_scene_sha256']!=APPROVED_SHA256 or bind['approved_base_sha256']!=base or set(bind['tracks'])!=set(expected):
        raise ValueError('Wrong F4PAPORT worn bind identity')
    for k,(nv,nb,rows) in expected.items():
        d=bind['tracks'][k]; ss=shapes[k]; joints=d['bones']
        if (d['nvert'],d['nbone'],d['stored_rows'])!=(nv,nb,rows) or d['ticks']!=ss['ticks'] or len(joints)!=nb or len({j.casefold() for j in joints})!=nb or not 0<=d['max_reconstruction_error']<0.00002:
            raise ValueError(f'F4PAPORT worn bind roster does not match {k}')
        for kind,ext,size in [('weight_file','w32',nv*nb*4),('inverse_bind_file','ib32',nb*64),('position_file','bp32',nv*rows*12)]:
            fn=f'{k}.{ext}'; info=bind['files'][fn]
            if d[kind]!=fn or info['bytes']!=size: raise ValueError(f'Wrong F4PAPORT native skin payload dimensions: {fn}')
            blob(sg/fn,info['sha256'],size); bfiles.add(fn)
    if set(bind['files'])!=bfiles: raise ValueError('Unexpected F4PAPORT worn bind payload')
    roster(sg,bfiles|{sname}); return index
