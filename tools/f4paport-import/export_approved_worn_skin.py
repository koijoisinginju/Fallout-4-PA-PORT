"""Recover exact bind-space worn corrections for the selected local v2 Blender scene.

The produced positions/binds are locally generated asset data, never public source.
The package consumer must use live original PowerArmorRace bones and synchronized
phase control; these shapes are not a replacement animation and not a readiness flag.
"""
import bpy
import numpy as np


def build_worn_skin(scene, courier_meshes, cache, rows, report):
    if bpy.context.scene != scene:
        raise ValueError('expected v2 active scene')
    start=(scene.frame_current,scene.frame_subframe)
    controls={}; parts=[]
    for o in courier_meshes:
        arm=[m for m in o.modifiers if m.type=='ARMATURE']
        if len(arm)!=1:raise ValueError('expected exactly one native armature per worn carrier')
        arm=arm[0];rig=arm.object
        if arm.use_deform_preserve_volume or arm.use_bone_envelopes or not arm.use_vertex_groups:
            raise ValueError(f'{o.name}: expected original native linear blend skinning')
        groups=sorted({g.group for v in o.data.vertices for g in v.groups if g.weight>1e-10})
        bones=[o.vertex_groups[g].name for g in groups]; ids={g:i for i,g in enumerate(groups)}
        weights=np.zeros((len(o.data.vertices),len(bones)),dtype='f8')
        for i,v in enumerate(o.data.vertices):
            for g in v.groups:
                if g.group in ids:weights[i,ids[g.group]]=g.weight
        if float(weights.sum(1).min())<=1e-8: raise ValueError('unbound vertex in native mesh')
        weights/=weights.sum(1,keepdims=True)
        inv=np.asarray([np.linalg.inv(np.asarray(rig.data.bones[name].matrix_local,dtype='f8')) for name in bones]);
        asset=next(k for k,v in cache['meshes'].items() if v['name']==o.name and v['role']=='courier-worn')
        parts.append((o,rig,asset,bones,inv,weights))
        controls[asset]={'name':o.name,'weights':weights.astype('<f4'),'bones':bones,'inverse':inv.astype('<f4'),
                         'ticks':[], 'bind_rows': [],'max_eval_error':0.,'max_condition':0.}
    try:
        for t in range(503,918):
            scene.frame_set(1+t//2,subframe=0.5*(t%2));deps=bpy.context.evaluated_depsgraph_get()
            for o,rig,asset,bones,inv,weights in parts:
                if (asset,t) not in rows: continue
                ev=rig.evaluated_get(deps);rig_world=np.asarray(ev.matrix_world,dtype='f8')
                mesh_world=np.asarray(o.evaluated_get(deps).matrix_world,dtype='f8')
                poses=np.asarray([np.asarray(ev.pose.bones[name].matrix,dtype='f8') for name in bones])
                maps=rig_world@poses@inv@np.linalg.inv(rig_world)@mesh_world
                skin=np.einsum('ij,jkl->ikl',weights,maps)
                wp=np.asarray(rows[asset,t][:,:3],dtype='f8')
                linear=skin[:,:3,:3]; tr=skin[:,:3,3]
                cond=np.linalg.cond(linear)
                if not np.isfinite(cond).all() or cond.max()>8:
                    raise ValueError(f'{o.name}: noninvertible skin deformation at {t}')
                bound=np.linalg.solve(linear,(wp-tr)[...,None])[...,0].astype('<f4')
                # Verify geometry exactly as a float32 game asset before retaining it.
                result=np.einsum('ijk,ik->ij',linear,bound.astype('f8'))+tr
                err=float(np.linalg.norm(wp-result,axis=1).max())
                if err>2e-5:raise ValueError(f'{o.name}: bind-space reconstruction exceeds tolerance at {t}: {err}')
                out=controls[asset];out['ticks'].append(t);out['bind_rows'].append(bound)
                out['max_eval_error']=max(out['max_eval_error'],err);out['max_condition']=max(out['max_condition'],float(cond.max()))
    finally:
        scene.frame_set(start[0],subframe=start[1])
    for asset,res in controls.items():
        res['bind_rows']=np.asarray(res['bind_rows'],dtype='<f4')
        if res['ticks']!=cache['meshes'][asset]['ticks']:raise ValueError('worn bind tracks have partial coverage')
        q=res['bind_rows'];res['max_rest_departure']=float(np.linalg.norm(q-q[0],axis=2).max())
        # Caller can use a single base row only after passing this measurable bound.
        res['static_under_5e-5']=bool(res['max_rest_departure']<5e-5)
        report(asset,res['name'],len(res['ticks']),len(res['bones']),res['max_eval_error'],res['max_rest_departure'])
    return controls
