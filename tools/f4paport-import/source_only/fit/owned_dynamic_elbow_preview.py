"""Original closed-skin elbow angle response computed from owned geometry.

This explicitly covers the historical time-varying elbow rule, not the later
static fillet, cuff, head, or whole-body mount. No saved sample/bind arrays.
"""
import bpy
import numpy as np


def ease(x):
    x=np.clip(x,0.,1.)
    return x*x*(3.-2.*x)


class OwnedDynamicElbow:
    """Memory-only posed Corrective Smooth with verified original frame locks."""
    def __init__(self,body):
        self.bind=np.asarray(body["vertices"],dtype=float)
        self.faces=body["faces"]
        self.indices={n.casefold():i for i,n in enumerate(body["joints"])}
        self.weights=np.asarray(body["weights"],dtype=float)
        self.focus={}
        for side in "LR":
            names=[(side+"Arm_"+n).casefold() for n in
                   ("UpperArm","UpperTwist1","UpperTwist2","ForeArm1","ForeArm2","ForeArm3")]
            channels=self.weights[:,[self.indices[n] for n in names]].sum(1)
            c=np.asarray(body["armor_rest"][side+"Arm_ForeArm1"].translation)
            distance=np.linalg.norm(self.bind-c,axis=1)
            self.focus[side]=ease((8.2-distance)/4.7)*(channels>.98)
        self.total=sum(self.focus.values())
        self.active=self.total>0.
        self.indices_active=np.flatnonzero(self.active)
        _,inv=np.unique(np.round(self.bind,5),axis=0,return_inverse=True)
        self.duplicates=[np.flatnonzero((inv==i)&self.active) for i in np.unique(inv[self.active])]
        self.duplicates=[item for item in self.duplicates if len(item)>1]

        self.mesh=bpy.data.meshes.new("source only dynamic elbow bind")
        self.mesh.from_pydata(self.bind.tolist(),[],self.faces)
        self.mesh.update()
        self.obj=bpy.data.objects.new("source only dynamic elbow witness",self.mesh)
        bpy.context.scene.collection.objects.link(self.obj)
        self.mesh.calc_loop_triangles()
        self.triangles=np.asarray([tuple(t.vertices) for t in self.mesh.loop_triangles],dtype=np.intp)
        self.area0=self.areas(self.bind)
        group=self.obj.vertex_groups.new(name="source anatomical elbow support")
        for i in self.indices_active:
            group.add([int(i)],float(self.total[i]),"REPLACE")
        self.mod=self.obj.modifiers.new("original differential elbow deflection","CORRECTIVE_SMOOTH")
        self.mod.vertex_group=group.name
        self.mod.factor=.65
        self.mod.iterations=5
        self.mod.smooth_type="LENGTH_WEIGHTED"
        self.mod.rest_source="BIND"
        bpy.context.view_layer.objects.active=self.obj
        self.obj.select_set(True)
        bpy.context.view_layer.update()
        with bpy.context.temp_override(object=self.obj,active_object=self.obj):
            bpy.ops.object.correctivesmooth_bind(modifier=self.mod.name)
        if not self.mod.is_bind:
            raise ValueError("Could not bind the source-only elbow smoother")

    def close(self):
        if self.obj.name in bpy.data.objects:
            bpy.data.objects.remove(self.obj,do_unlink=True)
        if self.mesh.name in bpy.data.meshes:
            bpy.data.meshes.remove(self.mesh)

    def areas(self,points):
        v=points[self.triangles]
        return np.linalg.norm(np.cross(v[:,1]-v[:,0],v[:,2]-v[:,0]),axis=1)

    def bend_signal(self,points):
        A=self.areas(points)
        return {s:float(np.quantile(A[m]/self.area0[m],.95)) for s,w in self.focus.items()
            if (m:=(self.area0>.15)&(w[self.triangles].max(1)>0.)).any()}

    def propose(self,points,frame):
        pose=np.asarray(points,dtype=float)
        if pose.shape!=self.bind.shape or not np.isfinite(pose).all() or not 253.<=frame<=459.5:
            raise ValueError("Invalid owned pose for local elbow rule")
        strength=ease((frame-253.)/7.)*ease((459.-frame)/7.)
        signal=self.bend_signal(pose)
        if strength<=1.e-8:
            return pose.copy(),signal
        self.mesh.vertices.foreach_set("co",np.ascontiguousarray(pose,dtype=np.float32).ravel())
        self.mesh.update()
        bpy.context.view_layer.update()
        o=self.obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
        target=np.empty(len(pose)*3,dtype=np.float32)
        o.data.vertices.foreach_get("co",target)
        delta=target.reshape(-1,3).astype(float)-pose
        delta[~self.active]=0.
        for group in self.duplicates:
            delta[group]=np.mean(delta[group],axis=0)
        for side,w in self.focus.items():
            # Actual original shape response: keep it off below fold response.
            delta[w>0.]*=strength*ease((signal[side]-1.09)/.28)
        lengths=np.linalg.norm(delta,axis=1)
        delta*=np.minimum(1.,.42/np.maximum(lengths,1.e-8))[:,None]
        return pose+delta,signal