'''Run in Blender against the one exact, locally selected F4PAPORT scene. This
process emits local assets only. Runtime shaders, hook and Prepare receipt
must be validated by the caller; these outputs alone do not activate the port.
'''
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import sys

import bpy
import numpy as np

SOURCE_SHA='private approved-scene migration disabled in the source-only fork'


def sha(blob):
    return hashlib.sha256(blob).hexdigest()


def sha_file(path):
    with Path(path).open('rb') as f:
        return hashlib.file_digest(f,'sha256').hexdigest()


def emit(scene, out, reporter=print):
    out=Path(out)
    if not out.is_dir() or any(out.iterdir()):
        raise ValueError('F4PAPORT needs an empty local staging directory')
    here=Path(__file__).resolve().parent
    base=runpy.run_path(str(here/'export_approved_blend.py'))
    hand=runpy.run_path(str(here/'export_approved_handoff.py'))
    skin=runpy.run_path(str(here/'export_approved_worn_skin.py'))
    fs=out/'mesh-cache'; fs.mkdir()
    doc,_=base['capture'](scene,SOURCE_SHA,output=fs)
    docsha=sha_file(fs/'approved-v2-cache.json')
    hand['save_local'](out/'handoffs',hand['capture_handoffs'](scene,doc['meshes'],base['world_geometry']),SOURCE_SHA,docsha)
    names=['FO4 | BaseMaleBody | Courier underwear','FO4 frame | BaseMaleHands_reduced:0','FO4 | native cuff strips from frame.nif']
    selected={a:d for a,d in doc['meshes'].items() if d['name'] in names and d['role']=='courier-worn'}
    if len(selected)!=3:
        raise ValueError('F4PAPORT worn skin roster mismatch')
    raw_maps=[]; sample_map={}
    for a,d in selected.items():
        slab=np.memmap(fs/d['samples'],dtype='<f4',mode='r',shape=(len(d['ticks']),d['vertex_count'],6)); raw_maps.append(slab)
        sample_map.update({(a,t):row for t,row in zip(d['ticks'],slab,strict=True)})
    tracks=skin['build_worn_skin'](scene,[scene.objects[n] for n in names],doc,sample_map,reporter)
    sample_map.clear(); raw_maps.clear(); del slab
    bd=out/'armored-bind'; bd.mkdir(); files={}; result={}
    for a,v in sorted(tracks.items()):
        weight=np.asarray(v['weights'],dtype='<f4'); inv=np.asarray(v['inverse'],dtype='<f4'); pos=np.asarray(v['bind_rows'],dtype='<f4'); p=pos[:1] if v['static_under_5e-5'] else pos
        if not (np.isfinite(weight).all() and np.isfinite(inv).all() and np.isfinite(p).all() and np.allclose(weight.sum(1),1,atol=3e-7)):
            raise ValueError('Invalid F4PAPORT native bind data')
        d={'weight_file':a+'.w32','inverse_bind_file':a+'.ib32','position_file':a+'.bp32','nvert':weight.shape[0], 'nbone':weight.shape[1],'ticks':v['ticks'],'bones':v['bones'],'stored_rows':len(p),'observed_rest_departure':v['max_rest_departure'],'max_reconstruction_error':v['max_eval_error']}
        for key,array in [('weight_file',weight),('inverse_bind_file',inv),('position_file',p)]:
            name=d[key]; blob=array.tobytes(order='C'); (bd/name).write_bytes(blob); h=sha(blob)
            if sha_file(bd/name)!=h: raise ValueError(f'Short F4PAPORT bind write: {name}')
            files[name]={'sha256':h,'bytes':len(blob)}
        result[a]=d
    bind={'schema':'F4PAPORT.approved-worn-bind/v1','approved_scene_sha256':SOURCE_SHA,'approved_base_sha256':docsha,'source_code_sha256':sha((here/'export_approved_worn_skin.py').read_text(encoding='utf-8').encode()), 'basis':'Blender native PowerArmorRace armature rest, XYZ; 4x4 row-major matrices; identity mesh-to-rig and rig-to-scene checked at reference 253/315/363/459','tracks':result,'files':files}
    (bd/'approved-worn-bind.json').write_bytes((json.dumps(bind,sort_keys=True,indent=2)+'\n').encode('utf-8'))
    p=['mesh-cache/approved-v2-cache.json','handoffs/approved-handoffs.json','armored-bind/approved-worn-bind.json']
    index={'schema':'F4PAPORT.local-scene/v1','source_sha256':SOURCE_SHA,'purpose':'local-scene-data-not-activation','descriptors':{n:sha_file(out/n) for n in p}}
    (out/'approved-f4paport-scene.json').write_text(json.dumps(index,sort_keys=True,indent=2)+'\n',encoding='utf-8'); return index


def main(argv):
    p=argparse.ArgumentParser(); p.add_argument('--expected-sha256',required=True); p.add_argument('--output',required=True,type=Path); a=p.parse_args(argv)
    if bpy.context.preferences.filepaths.use_scripts_auto_execute:
        raise ValueError('Disable Blender scene script auto execution before loading the selection')
    scene=bpy.context.scene; src=Path(bpy.data.filepath)
    if a.expected_sha256.lower()!=SOURCE_SHA or not src.is_file() or sha_file(src)!=SOURCE_SHA or bpy.data.libraries or scene.name!='Courier | Native FO4 armor cycle':
        raise ValueError('Load the exact previously approved F4PAPORT file, active scene and no libraries')
    emit(scene,a.output)

if __name__=='__main__':
    main(sys.argv[sys.argv.index('--')+1:])
