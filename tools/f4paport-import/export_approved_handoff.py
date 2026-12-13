import json, hashlib, tempfile
from pathlib import Path
import bpy
import numpy as np

def capture_handoffs(scene, meshes, evaluate):
    if bpy.context.window.scene != scene:
        raise ValueError('F4PAPORT input scene not active')
    orig=scene.frame_current,scene.frame_subframe
    out={}
    try:
        for edge in (252,459):
            end=edge+1; before=np.nextafter(np.float32(end),np.float32(edge))
            tracks={}
            for key,d in meshes.items():
                early=d['asset_id']=='BaseMaleHands_reduced:0'
                if not (d['role']=='courier-worn' if edge==459 else d['role']=='courier-transition' or early): continue
                frames=np.linspace(edge,end,129,dtype='f4'); frames[-1]=before
                if edge==252 and early: frames[0]=np.nextafter(frames[0],frames[-1])
                o=scene.objects[d['name']]; rows=[]
                for f in frames:
                    scene.frame_set(int(f),subframe=float(f-int(f))); deps=bpy.context.evaluated_depsgraph_get(); oc=o.evaluated_get(deps)
                    if oc.hide_render: raise ValueError(f'Unexpected hidden {key} at {f}')
                    m=oc.to_mesh(depsgraph=deps)
                    try:
                        a=evaluate(oc,m)
                        if a.shape!=(d['vertex_count'],6) or not np.isfinite(a).all(): raise ValueError(f'Invalid sample {key} at {f}')
                        rows.append(a)
                    finally:
                        oc.to_mesh_clear()
                a=np.asarray(rows,dtype='<f4'); mid=(a[::2][1:]+a[::2][:-1])/2
                p=float(np.linalg.norm(mid[:,:,:3]-a[1::2,:,:3],axis=2).max()); midn=mid[:,:,3:]; midn/=np.maximum(np.linalg.norm(midn,axis=2,keepdims=True),1e-8)
                n=float(np.linalg.norm(midn-a[1::2,:,3:],axis=2).max())
                if p>0.002 or n>0.005: raise ValueError(f'Interpolation tolerance exceeded for {key} at {edge}')
                tracks[key]=(a[::2].copy(),p,n)
            if len(tracks)!=(12 if edge==252 else 10): raise ValueError('Unexpected F4PAPORT handoff roster')
            out[str(edge)]=tracks
    finally:
        scene.frame_set(orig[0],subframe=orig[1])
    return out

def save_local(out, capture, scene_sha256, base_sha256):
    out=Path(out)
    if out.exists(): raise ValueError('Use an unused F4PAPORT handoff output directory')
    sha=lambda b: hashlib.sha256(b).hexdigest(); tmp=Path(tempfile.mkdtemp(prefix='f4paport-handoff-',dir=out.parent))
    doc={'schema':'F4PAPORT.handoffs/v1','base_cache_sha256':base_sha256,'scene_sha256':scene_sha256,'samples_per_frame':64,'handoffs':{}}
    for f,tracks in capture.items():
        items={}
        for key,(rows,p,n) in tracks.items():
            filename=f'f{f}-{key}.p6'; data=rows.tobytes(order='C'); path=tmp/filename; path.write_bytes(data)
            if sha(path.read_bytes())!=sha(data): raise ValueError(f'Unexpected bytes: {filename}')
            items[key]={'path':filename,'sha256':sha(data),'bytes':len(data),'vertices':rows.shape[1],'rows':rows.shape[0], 'max_midpoint_position_error':p,'max_midpoint_normal_error':n}
        doc['handoffs'][f]=items
    (tmp/'approved-handoffs.json').write_text(json.dumps(doc,indent=2)+'\n',encoding='utf-8'); tmp.rename(out)
    return doc
