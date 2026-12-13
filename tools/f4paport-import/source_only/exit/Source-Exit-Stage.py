
"""Private product of locally installed game data. Source code only is public-eligible.
This QA generator never writes a ready/install marker and never reads a .blend or cache.
Copyright 2026 F4PAPORT contributors; SPDX-License-Identifier: GPL-3.0-or-later
"""
from pathlib import Path
from tempfile import TemporaryDirectory
from functools import lru_cache
from collections import Counter,defaultdict
from hashlib import sha256
from math import sqrt, radians, degrees, acos
import json, sys, subprocess
import numpy as np
from mathutils import Matrix, Quaternion, Vector
from mathutils.bvhtree import BVHTree
src, out, fo4, fnv, tool, addon, visual = map(Path, sys.argv[sys.argv.index("--")+1:])
sys.dont_write_bytecode = True
sys.path[:0] = [str(src), str(visual)]
# Record actual game members consumed by this run (including source dependencies).
# Do not expose install paths, caches, or scratch files in the clean stage manifest.
import prepare_inputs
_seen={}
def _record(game,archive,key,blob):
    sig=(str(game),Path(archive).name,str(key).casefold()); h=sha256(blob).hexdigest()
    previous=_seen.setdefault(sig,h)
    if previous!=h:raise ValueError("An installed member changed during exit generation")
_read=prepare_inputs.read_gnrl
def _traced_read(archive,names,*a,**kw):
    for key,data in _read(archive,names,*a,**kw):
        _record("fo4",archive,key,data)
        yield key,data
prepare_inputs.read_gnrl=_traced_read
_run=subprocess.run
def _traced_run(*a,**kw):
    r=_run(*a,**kw)
    if a and isinstance(a[0],(tuple,list)) and len(a[0])==6:
        exe,x,y,archive,member,dst=a[0]
        if (x,y)==("bsa","extract") and r.returncode==0:
            _record("fnv",archive,member,Path(dst).read_bytes())
    return r
subprocess.run=_traced_run
from transition_motion import recover
from transition_rig import transition_rig
from stock_pose_audit import decode
from paired_v35 import hierarchy, glob
from transition_arms import foreframe, continuous_pole, palm
from verify_donors import load_decoder
from prepare_inputs import FURN,HUMAN,read_gnrl
from armor_donors import exterior_surfaces,furniture_mounts
from armor_seated_geometry import _world,_rows,_binds,_skin
from owned_worn_clock import OwnedWornClock
from owned_worn_hand_pose_preview import read_owned_hands
from courier_transition_driver import _load_hands,_load_transition_body
from owned_joint_collar_visibility import visible_crossings
from transition_kf_fixture import _local_rows, _verify_roundtrip
from transition_donors import generate

def tf(x):
    return tuple(tuple(map(int,r)) for r in x)
def mat(q,x):
    return Matrix.LocRotScale(x,q.normalized(),None)
def lenq(q):
    return min(q.angle,abs(6.283185307179586-q.angle))
def capped(q,maxdeg):
    a=lenq(q)
    return q if a<radians(maxdeg) else Quaternion().slerp(q,radians(maxdeg)/a)
def S(a,b,t):
    u=max(0.,min(1.,(t-a)/(b-a)))
    return u**3*(10+u*(-15+6*u))
def tree(v,f):
    return BVHTree.FromPolygons(v.tolist(),f,all_triangles=True)
def sk(h,P):
    r=np.zeros_like(h.vertices,dtype=np.float64)
    for n,ib,ids,w in h.skin:
        v=np.asarray(P[n],dtype=float)@ib
        r[ids]+=w[:,None]*(h.vertices[ids]@v[:3,:3].T+v[:3,3])
    return r
def skin_worn(h,P):
    v=np.empty_like(h.xyz)
    for n,ids,ib in h.skin:
        q=np.asarray(P[n.lower()]@ib)
        v[ids]=h.xyz[ids]@q[:3,:3].T+q[:3,3]
    return v
def rim_indices(v,faces,target,ids=None):
    u,old,ix=np.unique(v.round(3),axis=0,return_index=True,return_inverse=True)
    e=Counter(tuple(sorted((int(a),int(b)))) for i,j,k in ix[np.asarray(faces)] for a,b in ((i,j),(j,k),(k,i)) if a!=b)
    adj=defaultdict(set)
    for (a,b),n in e.items():
        if n==1:adj[a].add(b); adj[b].add(a)
    rem=set(adj); options=[]
    while rem:
        q=rem.pop(); group=[q]
        for i in group:
            for j in adj[i]&rem: rem.remove(j); group.append(j)
        if not 8<=len(group)<=32 or any(len(adj[i])!=2 for i in group):continue
        ii=old[group]
        if ids is not None and not set(ii)<=ids:continue
        x=v[ii]; c=x.mean(0); _,_,R=np.linalg.svd(x-c,full_matrices=False)
        span=np.ptp((x-c)@R.T,axis=0)
        if 1.5<span[0]<10. and 1.3<span[1]<7. and span[2]<.65:
            options.append(((Vector(c)-target).length,ii))
    if not options:raise ValueError("Expected source skin has no matching physical wrist circumference")
    return min(options,key=lambda v:v[0])[1]
def rim(v,ids,hint):
    x=v[ids];c=x.mean(0); _,_,m=np.linalg.svd(x-c,full_matrices=False); n=Vector(m[-1])
    if n.dot(hint)<0:n.negate()
    return Vector(c), n
def summarize(a,b):
    return (float((a[0]-b[0]).length),degrees(acos(min(1.,abs(a[1].dot(b[1]))))))
def world_rows(rest,at):
    return {k:mat(q,t) for k,(t,q) in glob(rest,at).items()}

if not out.is_dir() or any(out.iterdir()) or any(out.is_relative_to(p.parent) for p in (fo4,fnv)):
    raise ValueError("Need empty scratch outside both installed games")
with TemporaryDirectory(dir=out,prefix="source-") as u:
    tmp=Path(u)
    paths=[HUMAN+"/animations/furniture/powerarmor/neutral/exittostand.hkx",FURN+"/characterassets/skeleton.hkx",FURN+"/animations/exittostand.hkx"]
    authored=dict(read_gnrl(fo4/"Fallout4 - Animations.ba2",paths))
    codec=load_decoder(addon)
    rigs=codec._parse_skeleton_hkx(authored[paths[1]])
    clip=codec._parse_animation_hkx(authored[paths[2]])
    source_actor=codec._parse_animation_hkx(authored[paths[0]])
    if (source_actor.num_frames,clip.num_frames)!=(106,121): raise ValueError("Original exit clip clocks differ")
    stock=tmp/"skeleton.nif"
    subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa","meshes/characters/_male/skeleton.nif",stock],check=True)
    adapted=tmp/"f4paport-transition.nif"
    axes=transition_rig(fo4,addon,tool,stock,adapted)
    rest=hierarchy(decode(tool,stock),"Bip01")
    layout=hierarchy(decode(tool,adapted),"Bip01")
    R=world_rows(rest,{})
    _, stock_exit, meta=recover(fo4,fnv,tool,addon,tmp,guide_exit=False)
    _, guide_exit, _=recover(fo4,fnv,tool,addon,tmp,guide_exit=True)
    H=_load_hands(fnv,tool,addon,tmp)
    Body=_load_transition_body(fnv,tool,addon,tmp)
    worn_hands,hinfo=read_owned_hands(fo4,addon,tmp)
    carrier=exterior_surfaces(fo4,addon,tmp,inner=True)["furniture"][0]
    outer=exterior_surfaces(fo4,addon,tmp)
    mounts=furniture_mounts(fo4,addon,outer)
    # Explicitly chosen NVForever clock, not an assertion of Bethesda source graph timing.
    yaw=Matrix.Rotation(radians(meta["yaw_deg"]),4,"Z")
    native=OwnedWornClock(fo4,addon).sample(float(np.nextafter(np.float32(460),np.float32(459))))
    native={n:yaw@p for n,p in native.items()}
    WN=skin_worn(worn_hands,native)
    parts={k:x for k in ("body","helmet","larm","rarm","lleg","rleg") for x in outer[k] for k in (x["name"],)}
    parts["mechanical"]=carrier
    geo={n:(np.asarray(m["positions"]),_rows(m),_binds(m),tf(m["triangles"])) for n,m in parts.items()}
    verts,weights,_,faces=geo["mechanical"]
    dom=np.full(len(verts),"",object);mx=np.zeros(len(verts))
    for n,(ii,w) in weights.items():
        j=w>mx[ii];dom[ii[j]]=n;mx[ii[j]]=w[j]
    waist=[t for t in faces if sum(any(k in str(dom[j]).lower() for k in ("spine","pelvis","chest","torso")) for j in t)>=2]
    assert len(waist)>50

    @lru_cache(maxsize=160)
    def metal(i):
        a=int(i); b=min(a+1,clip.num_frames-1); u=i-a
        M,N=_world(rigs,clip,a),_world(rigs,clip,b)
        W={k:yaw@mat(x.to_quaternion().slerp(N[k].to_quaternion(),u),x.translation.lerp(N[k].translation,u)) for k,x in M.items()}
        F={}
        for n,(v,row,ib,ts) in geo.items():
            pos={b:(W[b] if n=="mechanical" else W[mounts[b][0]]@mounts[b][1]) for b in row}
            F[n]=(_skin(v,row,{b:np.asarray(pos[b])@ib[b] for b in row}),ts)
        return W,F

    Ns,Ts,Ws,basering,g0={},{},{},{},{}
    lengths={}
    for s in "LR":
        pref="Bip01 "+s+" "
        U,E,W,T=[pref+x for x in ("UpperArm","Forearm","Hand","ForeTwist")]
        Ns[s]=(U,E,W,T)
        WNnames=s.lower()+"arm_"
        f0=guide_exit[0];w0=sk(H[s],f0)
        ix=set(int(j) for n,ii,_ in worn_hands.skin if n.casefold().startswith(s.lower()) for j in ii)
        Ni=rim_indices(WN,[q for q in worn_hands.triangles if set(q)<=ix], native[WNnames+"hand"].translation,ix)
        Fi=rim_indices(w0,H[s].triangles,f0[W].translation)
        dn=(native[WNnames+"hand"].translation-native[WNnames+"forearm1"].translation).normalized()
        target=rim(WN,Ni,dn)
        start=rim(w0,Fi,dn)
        M0,_=metal(0.)
        guard=WNnames+"forearm1"
        G=M0[guard]
        Ts[s]=guard
        Ws[s]=(G.inverted()@target[0],G.to_quaternion().inverted()@target[1])
        basering[s]=(Ni,Fi,target,dn)
        rn=set(map(int,Fi))
        wt={n:sum(float(w) for j,w in zip(ids,ww) if int(j) in rn)/len(rn) for n,_,ids,ww in H[s].skin if any(int(j) in rn for j in ids)}
        print("BOUND_RING",s,len(Ni),len(Fi),wt,summarize(start,target),flush=True)
        lengths[s]=((R[E].translation-R[U].translation).length,(R[W].translation-R[E].translation).length)
        # An actual palmar patch, not a guide marker: sample original palm-skin
        # vertices with dominant hand binding before any grip fit.
        F=R["Bip01 "+s+" Hand"]; Q=palm(R,pref+"Hand",pref+"Finger1",pref+"Finger4")
        Z=sk(H[s],R); dz=(Z-np.asarray(F.translation))@np.asarray(Q.to_matrix())
        alpha=np.zeros(len(Z))
        for n,_,ii,w in H[s].skin:
            if n==W: alpha[ii]+=w
        select=np.flatnonzero((alpha>.75)&(dz[:,0]>1.2)&(dz[:,0]<4.6)&(abs(dz[:,1])<2.4))
        if len(select)<8:raise ValueError("Need unambiguous source palm marker mesh")
        # Do not choose a side with a hand-model naming rule: two sides are tested
        # against opposing convex palm support directions and plate occlusion.
        g0[s]=(select, dz[select,2])

    def pose_at(rows,f):
        i=int(f);u=f-i;j=min(i+1,len(rows)-1);A,B=rows[i],rows[j]
        P={}
        for n,(p,_) in rest.items():
            a=A[p].inverted()@A[n] if p else A[n]
            b=B[p].inverted()@B[n] if p else B[n]
            q=a.to_quaternion().slerp(b.to_quaternion(),u)
            t=(R[p].inverted()@R[n]).translation if p else a.translation.lerp(b.translation,u)
            P[n]=(P[p]@mat(q,t)) if p else mat(q,t)
        return P

    def ik(P,s,desired,lever_world=None,delta_roll=None):
        U,E,W,T=Ns[s];a,b,c=[P[n].translation for n in (U,E,W)]
        r=desired-a;target_distance=r.length; r.normalize()
        l1,l2=lengths[s]
        d=max(abs(l1-l2)+.02,min(l1+l2-.02,target_distance))
        axis=(c-a).normalized()
        dotload=(b-a)-axis*(b-a).dot(axis)
        pc=(axis.rotation_difference(r)@dotload) if lever_world is None else lever_world-a
        pc=pc-r*pc.dot(r)
        if pc.length<1e-6:pc=r.orthogonal()
        pc.normalize()
        z=(l1*l1-l2*l2+d*d)/(2*d)
        newEl=a+r*z+pc*sqrt(max(0.,l1*l1-z*z));newWr=a+r*d
        u=P[U].to_quaternion()
        ue=(b-a).rotation_difference(newEl-a)@u
        e=(c-b).rotation_difference(newWr-newEl)@P[E].to_quaternion()
        w=P[W].to_quaternion() if delta_roll is None else delta_roll@P[W].to_quaternion()
        Q={}; locks={U:mat(ue,a), E:mat(e,newEl), W:mat(w,newWr)}
        affected=set()
        for n,(p,_) in rest.items():
            if n in locks:
                Q[n]=locks[n];affected.add(n)
            elif p in affected:
                Q[n]=Q[p]@P[p].inverted()@P[n];affected.add(n)
            else:Q[n]=P[n]
        return Q,abs(target_distance-d)
    def near(P,s,tri,i):
        ids,_=g0[s]
        V=sk(H[s],P)
        point=Vector(V[ids].mean(0))
        x=tri.find_nearest(point)
        if x[2] is None:return None
        return point,x
    contact={}
    for s in "LR":
        candidates=[]
        for i in range(35,73,2):
            M,F=metal(float(i));A=guide_exit[i]
            V,_=F["mechanical"]
            bvh=tree(V,waist)
            p,(q,n,j,d)=near(A,s,bvh,i)
            sr=A[Ns[s][0]].translation-A["Bip01 Spine2"].translation
            if (q-A["Bip01 Pelvis"].translation).dot(sr.normalized())<1.0 or d>12.:continue
            sv=M["pelvis"].inverted()@q
            # Keep the same actual skinned face and barycentric coordinates.
            tri=waist[j];x=V[list(tri)]
            b=np.linalg.lstsq(np.column_stack((x[1]-x[0],x[2]-x[0])),np.asarray(q)-x[0],rcond=None)[0]
            b=np.array([1-sum(b),*b])
            if min(b)<-.001:continue
            speed=[]
            for z in (-2,2):
                W0,F0=metal(float(i+z))
                q0=b@F0["mechanical"][0][list(tri)]
                p0=sk(H[s],guide_exit[i+z])[g0[s][0]].mean(0)
                speed.append(np.asarray(p0)-q0)
            v=float(np.linalg.norm(speed[1]-speed[0])/4.)
            # Prioritize a stationary moving waist contact; source palms are not
            # assumed to touch the equipment under our paired preview clock.
            candidates.append((d+9*v,i,tri,b,d,v))
        if not candidates:raise ValueError(f"No reachable {s} source waist contact face")
        _,j,tri,b,d,v=min(candidates,key=lambda x:x[0])
        contact[s]=(j,tri,b)
        print("WAIST_SOURCE_FACE",s,460+j,tri,b.tolist(),d,v,flush=True)
    def fit(s,P,i,M,F):
        U,E,W,T=Ns[s]
        Ni,Fi,target,dn=basering[s]
        mesh=H[s]
        guard=M[Ts[s]]
        def live_rim(Q):return rim(sk(mesh,Q),Fi,guard.to_quaternion()@Ws[s][1])
        a=(1.-S(0.,8.,i))*(.25 if s=="L" else 1.)
        j,tri,b=contact[s]
        hold=S(j-9,j-4,i)* (1-S(j+4,j+11,i))
        A=sk(mesh,P)
        request=P[W].translation.copy()
        planevel=Vector()
        desired=guard@Ws[s][0]
        goal_n=guard.to_quaternion()@Ws[s][1]
        if a:
            c,n=live_rim(P)
            request+=(desired-c)*a
        qturn=Quaternion()
        if hold:
            V=F["mechanical"][0]; vs=V[list(tri)]
            surface=b@vs
            n=np.cross(vs[1]-vs[0],vs[2]-vs[0]);n/=max(1e-9,np.linalg.norm(n))
            ids,restd=g0[s]; XX=A[ids]; centre=XX.mean(0)
            if n@(centre-surface)<0:n=-n
            # Use a small outer skin clearance so real thenar contact does not require
            # driving the palm center itself inside the sharp edge.
            signed=(XX-surface)@n
            group=np.argsort(signed)[:min(6,len(ids))]
            skin_p=XX[group].mean(0)
            raw=Vector(surface+.12*n-skin_p)
            if raw.length>6.4:raw=raw.normalized()*6.4
            request+=hold*raw
        Q,reach=ik(P,s,request,delta_roll=qturn)
        # ForeTwist owns the surface, not Hand. Couple a measured plane correction
        # and a pivot-aware positional correction to ForeTwist, and let the elbow
        # move with the wrist under the unchanged physical length constraint.
        # Limit off-axis roll and avoid preserving a legacy whole-arm transform.
        if a:
            for _ in range(2):
                c,n=live_rim(Q)
                bend=capped(n.rotation_difference(goal_n),21.0)
                dd=Quaternion().slerp(bend,a)
                T0=Q[T].translation
                d=(desired-(T0+dd@(c-T0)))*a
                if d.length>1.4:d=d.normalized()*1.4
                Q2,reach=ik(Q,s,Q[W].translation+d)
                Q2[T]=mat((dd@Q2[T].to_quaternion()).normalized(),Q2[T].translation)
                Q=Q2
        return Q,reach,hold

    def fitted(i):
        base=pose_at(guide_exit,i)
        M,F=metal(i)
        P=base
        for s in "LR":P,_,_=fit(s,P,i,M,F)
        return P

    probe=sorted(set([float(i) for i in range(121)]+[i*.25 for i in range(33)]+[25.25,26.75,28.5,29.25,30.5,41.5,43.25,46.5,53.5,60.5,69.5,82.5]))
    dense={i:fitted(i) for i in probe}
    focus=[0.,.5,1.5,3.5,5.5,8.,15.,25.25,26.75,28.5,29.25,30.5,41.5,43.25,46.5,53.5,60.5,69.5,82.5]
    for j,*_ in contact.values():
        focus.extend(float(j+k) for k in (-4,0,4))
    check_frames=sorted(set(focus))
    scope_mesh={"L":H["L"],"R":H["R"],"torso":Body["Arms:1"]}
    comps={k:tf(v.triangles) for k,v in scope_mesh.items()}
    summary={}
    for i in probe:
        M,F=metal(i)
        ft=tree(*F["mechanical"])
        ply={n:tree(*a) for n,a in F.items() if n!="mechanical"}
        P=dense[i]
        guides=pose_at(guide_exit,i)
        origin=M["rarm_forearm1"].translation
        row={}
        for name,Q in (("SOURCE_GUIDE",guides),("EDIT",P)):
            here={}
            for s,shape in scope_mesh.items():
                vv=sk(shape,Q);tt=comps[s]
                bt=tree(vv,tt)
                rs={"raw_frame_pairs":len(bt.overlap(ft)),"raw_plate_pairs":sum(len(bt.overlap(t)) for t in ply.values())}
                if s in "LR" and len(s)==1:
                    Ni,Fi,target,dn=basering[s]
                    g=M[Ts[s]];live=(g@Ws[s][0],g.to_quaternion()@Ws[s][1])
                    rs["closed_ring_compared_to_moving_glove"]=summarize(rim(vv,Fi,live[1]),live)
                    j,tri,b=contact[s]
                    if j-4<=i<=j+4:
                        V=F["mechanical"][0];vf=V[list(tri)]; t=tree(vf,((0,1,2),))
                        ids,_=g0[s]
                        d=np.array([t.find_nearest(Vector(x))[3] for x in vv[ids]])
                        rs["palm_gap_to_selected_face_u"]=[float(np.min(d)),float(np.mean(np.partition(d,5)[:6]))]
                here[s]=rs
            row[name]=here
        summary[str(i)]=row
        if i in check_frames:
            print("EXIT_PHYSICAL_SAMPLES",460+i,json.dumps(row),flush=True)
            if i in {0.,1.5,5.5,28.5,*[float(j) for j,*_ in contact.values()]}:
                for label,Q in (("SOURCE_GUIDE",guides),("EDIT",P)):
                    shapes={s:(sk(h,Q),comps[s]) for s,h in scope_mesh.items()}
                    witness={}
                    for s,(v,ts) in shapes.items():
                        other=[p for k,p in shapes.items() if k!=s]
                        vs=np.concatenate([x for x,_ in other]);ff=[];n=0
                        for x,t in other:
                            ff.extend(tuple(n+j for j in face) for face in t);n+=len(x)
                        ids=list(range(len(ts)))
                        if s=="torso":
                            al=set(int(z) for k,_,di,ws in Body["Arms:1"].skin
                                    if k.startswith(("Bip01 R ","Bip01 L ")) for z,w in zip(di,ws) if w>.25)
                            ids=[j for j,t in enumerate(ts) if len(set(t)&al)>=2]
                        for mode,met in (("frame",{"mechanical":F["mechanical"]}),("plates",F)):
                            _,w=visible_crossings(v,ts,ids,vs,tuple(ff),met)
                            per={}
                            for (m,*_), r in w.items():
                                h=per.setdefault(m,[0,0.])
                                h[0]+=1;h[1]=max(h[1],r[0])
                            witness[s+"/"+mode]=per
                    print("EXIT_EXT_WITNESS",460+i,label,json.dumps(witness),flush=True)

    art=np.array([float((dense[i][Ns["R"][2]].translation-dense[i-.25][Ns["R"][2]].translation).length) for i in np.arange(.25,8.25,.25)])
    errors=max((abs((P[k].translation-P[parent].translation).length-(R[k].translation-R[parent].translation).length),i,k)
              for i,P in dense.items() for k,(parent,_) in rest.items() if parent is not None)
    error=errors[0]
    if error>.001:raise ValueError(f"Source fixed skeleton length shifted {errors}")
    # Build a local diagnostic KF only, with no active package path or marker.
    w=generate(fo4,fnv,tool,addon,tmp)
    w["order"][:]=list(layout)
    rows=list(_local_rows([dense[float(i)] for i in range(121)],layout,axes))
    w["save"]("NVFT45Exit01",rows,meta["exit_duration"])
    f=tmp/"NVFT45Exit01.kf"
    _verify_roundtrip(tool,f,"NVFT45Exit01",meta["exit_duration"],rows,layout)
    out_path=out/"NOT_INSTALLABLE-exit.nvqa"
    out_path.write_bytes(f.read_bytes())
    state={"source_members":{k:sha256(v).hexdigest() for k,v in authored.items()},"fs_scope":"installed games and original code only",
           "frame_clock":460,"source_frames":source_actor.num_frames,"mechanical_frames":clip.num_frames,
           "measured_rows":len(probe),"bone_error_u":error,
           "right_early_quarter_max_step_u":float(art.max()),"mountable":False,"visual_acceptance":False,
           "contacts":{s:{"frame":460+j,"face":a,"weights":b.tolist()} for s,(j,a,b) in contact.items()},
           "frames":summary}
    (out/"transition-rig.NOT_INSTALLABLE.nvqa").write_bytes(adapted.read_bytes())
    clean=out.name=="prepare-exit-stage"
    diag=(out.parent/"PREPARE-EXIT-STAGE-LOCAL-DIAGNOSTICS.json") if clean else (out/"EXIT_STAGE_QA.json")
    diag.write_text(json.dumps(state,indent=2),encoding="utf-8")
    if clean:
        sources=[dict(game=g,archive=a,member=m,sha256=h) for (g,a,m),h in sorted(_seen.items())]
        outputs=[]
        for x in (out_path,out/"transition-rig.NOT_INSTALLABLE.nvqa"):
            outputs.append(dict(path=x.name,sha256=sha256(x.read_bytes()).hexdigest(),bytes=x.stat().st_size))
        obj=dict(schema="f4paport.source-action-stage/1",stage="exit",mountable=False,
                 sources=sources,actions={"exit":dict(duration_seconds=4.,samples=241,
                   source_indices=list(range(len(sources))),outputs=outputs)},
                 acceptance=dict(geometry="failed",continuity="pending",contacts="failed"))
        if sum(p["game"]=="fnv" for p in sources)!=4:raise ValueError("Missing direct FNV skeleton or skin BSA provenance")
        (out/"stage.json").write_text(json.dumps(obj,indent=2,sort_keys=True)+"\n",encoding="utf-8")
        print("CLEAN_STAGE_MANIFEST_WRITTEN","exit",len(sources),flush=True)
    print("EXIT_STAGE_LOCAL_KF_DONE",state["measured_rows"],error,out_path,flush=True)

