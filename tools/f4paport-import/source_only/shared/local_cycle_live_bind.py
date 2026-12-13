
"""Original local authoring helper, not a game asset or Prepare dependency."""
import bpy,numpy as np
from mathutils import Matrix,Vector
def create_rig(collection,name,rest,parents,visible=True):
    data=bpy.data.armatures.new(name)
    rig=bpy.data.objects.new(name,data);collection.objects.link(rig)
    bpy.context.view_layer.objects.active=rig;rig.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    em={}
    for n,R in rest.items():
        b=data.edit_bones.new(n)
        b.head=R.translation
        b.tail=R.translation+R.to_quaternion()@Vector((0.,1.,0.))
        b.matrix=R
        b.use_deform=not visible
        em[n]=b
    for n,parent in parents.items():
        if n in em and parent in em:em[n].parent=em[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    rig.select_set(False)
    if visible:
        rig.show_in_front=True
        data.display_type="STICK"
    else:
        rig.display_type="WIRE"
    return rig

def key_pose_bones(rig,rest,parents,pose,f):
    for n,P in pose.items():
        if n not in rest:continue
        A=rest[n]
        parent=parents.get(n)
        if parent in rest:
            A=rest[parent].inverted()@A
            P=pose[parent].inverted()@P
        D=A.inverted()@P
        t,q,s=D.decompose()
        b=rig.pose.bones[n]
        b.rotation_mode="QUATERNION"
        if b.rotation_quaternion.dot(q)<0:q.negate()
        b.location=t;b.rotation_quaternion=q;b.scale=s
        for p in ("location","rotation_quaternion","scale"):
            b.keyframe_insert(data_path=p,frame=f,group=n)

def bound_live_mesh(coll,name,xyz,faces,skin,driver,aux=None):
    """Compensate actual per-shape inverse binds with driven deform bones."""
    aux=coll if aux is None else aux
    R={n:Matrix(np.asarray(inv).tolist()).inverted() for n,inv,indices,weights in skin if len(indices)}
    rig=create_rig(aux,name+" | exact native bind groups",R,{},False)
    for n in R:
        if n not in driver.pose.bones:
            raise ValueError(f"Original driver absent: {n}")
        c=rig.pose.bones[n].constraints.new("COPY_TRANSFORMS")
        c.name="Editable native joint controller"
        c.target=driver;c.subtarget=n;c.target_space="POSE";c.owner_space="POSE"
    mesh=bpy.data.meshes.new(name);mesh.from_pydata(xyz.tolist(),[],faces);mesh.update()
    o=bpy.data.objects.new(name,mesh);coll.objects.link(o)
    for n,M,ids,w in skin:
        if not len(ids):continue
        G=o.vertex_groups.new(name=n)
        for i,a in zip(ids,w):G.add([int(i)],float(a),"REPLACE")
    mod=o.modifiers.new("Live weights + native bind transforms","ARMATURE")
    mod.object=rig
    return o,rig
