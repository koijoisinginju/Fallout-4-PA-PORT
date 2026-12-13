"""Local exterior skin bindings and panel pivots; no baked vertex-motion cache."""
import numpy as np
from armor_donors import exterior_surfaces, furniture_mounts
from armor_seated_geometry import _world, _rows, _binds, _skin, _weight, _rigid
from prepare_inputs import FURN, PA, read_gnrl
from verify_donors import load_decoder


def export(fo4,addon,scratch):
    groups=exterior_surfaces(fo4,addon,scratch)
    paths=[f"{FURN}/characterassets/skeleton.hkx",f"{FURN}/animations/enterfromstand.hkx",
           f"{PA}/characterassets/skeleton.hkx",f"{PA}/animations/mt/idle.hkx"]
    raw=dict(read_gnrl(fo4/"Fallout4 - Animations.ba2",paths))
    hk=load_decoder(addon)
    fr,pa=[hk._parse_skeleton_hkx(raw[n]) for n in paths[::2]]
    enter,idle=[hk._parse_animation_hkx(raw[n]) for n in paths[1::2]]
    ref0=_world(fr,enter,242)
    close=_world(fr,enter,enter.num_frames-1)
    idle0=_world(pa,idle,0)
    rest=_world(pa)
    mounts=furniture_mounts(fo4,addon,groups)
    shapes={}
    def fp(x):
        return np.asarray(x,np.float32).tolist()
    for parts in groups.values():
        for shape in parts:
            name=shape["name"]
            points=np.asarray(shape["positions"])
            groups0,bind=_rows(shape),_binds(shape)
            def frame_skin(at):
                matrices={b:np.asarray(at[mounts[b][0]]@mounts[b][1])@bind[b] for b in groups0}
                return _skin(points,groups0,matrices)
            idle_mesh=_skin(points,groups0,{b:np.asarray(idle0[b])@bind[b] for b in groups0})
            inverses={b:np.asarray(rest[b].inverted()) for b in groups0}
            weighted=np.zeros((len(points),4,4))
            for b,(ix,w) in groups0.items():
                weighted[ix]+=w[:,None,None]*(np.asarray(idle0[b])@inverses[b])
            rebased=np.linalg.solve(weighted[:,:3,:3],(idle_mesh-weighted[:,:3,3])[...,None])[...,0]
            names=list(groups0)
            ids={b:i for i,b in enumerate(names)}
            info=dict(bind=fp(rebased),bones=names,inverse=fp([inverses[b] for b in names]),
                      weights=[[(ids[n.casefold()],w) for n,w in row] for row in shape["weights"]])
            if name=="PA_T45_Body:0":
                info["hip_indices"]=np.flatnonzero(_weight(shape,"pelvis_armor")>.98).tolist()
                info["closed"]=fp(frame_skin(close))
            for side in "lr":
                if name==f"PA_T45_{side.upper()}Leg:2":
                    thigh=_weight(shape,side+"leg_thigh")
                    info.update(plate=np.flatnonzero(thigh>.98).tolist(),thigh=fp(thigh),
                                calf=np.flatnonzero(_weight(shape,side+"leg_calf")>.98).tolist(),
                                knee=fp(_weight(shape,side+"leg_calf_armor2")),
                                closed=fp(frame_skin(close)),cap_reference=fp(frame_skin(ref0)))
            shapes[name]=info
    return dict(schema=1,shapes=shapes)


def evaluate(doc,world,parked):
    """Model-side reference evaluator. Two leg masks leave all other panels alone."""
    from mathutils import Matrix, Quaternion
    result={}
    for name,data in doc["shapes"].items():
        v=np.asarray(data["bind"]);geo=np.zeros_like(v)
        m=np.asarray([world[n] for n in data["bones"]])@np.array(data["inverse"])
        for i,row in enumerate(data["weights"]):
            for b,w in row:
                geo[i]+=w*(m[b,:3,:3]@v[i]+m[b,:3,3])
        result[name]=geo
    chest="PA_T45_Body:0"
    body=doc["shapes"][chest]
    hip=body["hip_indices"]
    a,b,rotation=_rigid(np.asarray(body["closed"])[hip],result[chest][hip])
    for side in "LR":
        name=f"PA_T45_{side}Leg:2"
        d=doc["shapes"][name]
        v=result[name]
        closed=np.asarray(d["closed"])
        i=np.array(d["plate"])
        if side=="R" and parked:
            c,e,r=_rigid(closed[i],v[i])
            q=Quaternion().slerp(Matrix((r.T@rotation).T.tolist()).to_quaternion(),parked)
            goal=(c-a)@rotation+b
            w=np.asarray(d["thigh"])[:,None]
            v+=(((v-e)@np.array(q.to_matrix()).T+e+parked*(goal-e))-v)*w
        cap=np.asarray(d["knee"])
        calf=d["calf"]
        ref=np.asarray(d["cap_reference"])
        c,e,r=_rigid(ref[calf],v[calf])
        fix=(ref-c)@r+e
        full=cap>.98
        x,y,r=_rigid(v[full],fix[full])
        v+=(((v-x)@r+y)-v)*cap[:,None]
        if parked:
            dest=(closed[i]-a)@rotation+b
            x,y,r=_rigid(v[i],dest)
            q=Quaternion().slerp(Matrix(r.T.tolist()).to_quaternion(),parked)
            v[i]=((v[i]-x)@np.array(q.to_matrix()).T+x+parked*(y-x)) if parked<1 else dest
    return result
