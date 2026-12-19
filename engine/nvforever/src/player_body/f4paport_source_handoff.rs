//! Source /2 third-person render transaction. The shipped mount capability
//! stays disabled; an observer with a fresh typed /2 is required to arm it.
use bevy::{asset::RenderAssetUsages, camera::visibility::{NoFrustumCulling,RenderLayers},
    diagnostic::FrameCount, math::Mat4, mesh::{PrimitiveTopology,skinning::SkinnedMesh}, prelude::*};
use fnv_actor::resolve::Appearance;
use nvf_assets::{actor::{ActorCtx,SpawnedActor},NifMaterial};
use super::{PlayerBody, f4paport_head_ecs::{ObservedFace,Observer,camera_draws},
    f4paport_source_handoff_rules::{self as rules, Phase, Use},
    f4paport_source_raider_draw as draw};

// /2 only: never pose the real player's bones a second time, or change
// inventory to change a draw. A supported equipped torso receives its own
// non-drawing skin palette. Its live PartUse materials (including TXST) stay.
const MAP:[(&str,usize,usize);27]=[
    ("Bip01 Pelvis",2,0),("Bip01 Spine",9,0),("Bip01 Spine1",10,1),
    ("Bip01 Spine2",11,2),("Bip01 Neck",12,3),("Bip01 Neck1",12,4),("Bip01 Head",13,5),
    ("Bip01 L Clavicle",14,4),("Bip01 L UpperArm",15,7),("Bip01 LUpArmTwistBone",42,8),
    ("Bip01 L Forearm",16,8),("Bip01 L ForeTwist",18,10),("Bip01 L Hand",19,10),
    ("Bip01 L Thigh",3,0),("Bip01 L Calf",4,13),("Bip01 L Foot",5,14),("Bip01 L Toe0",46,15),
    ("Bip01 R Clavicle",20,4),("Bip01 R UpperArm",21,17),("Bip01 RUpArmTwistBone",44,18),
    ("Bip01 R Forearm",22,18),("Bip01 R ForeTwist",24,20),("Bip01 R Hand",26,20),
    ("Bip01 R Thigh",6,0),("Bip01 R Calf",7,23),("Bip01 R Foot",8,24),("Bip01 R Toe0",47,25),
];
type SuitPose=[Mat4;27];
fn usable(m:Mat4)->bool { m.is_finite() && (m.determinant()-1.).abs()<0.001 }
fn position(m:Mat4)->Vec3 { m.w_axis.truncate() }

/// Calibrate the actor-to-frame relationship from this admission's real
/// transition endpoint. No old outfit, path to Blender, or preview pose.
fn dressed_anchor(clip:&nvf_assets::anim_play::Clip)->Option<SuitPose>{
    let mut out=[Mat4::IDENTITY;27];
    let end=clip.stop;
    if !end.is_finite() || (end-251./30.).abs()>0.002 {return None;}
    let local=|n:&str| {
        let (_,track)=clip.tracks.iter().find(|(name,_)|name==n)?;
        let t=Vec3::from_array(track.translation.sample(end)?);
        let [w,x,y,z]=track.rotation_at(end)?;
        let m=Mat4::from_rotation_translation(Quat::from_xyzw(x,y,z,w).normalize(),t);
        usable(m).then_some(m)
    };
    let nonaccum=local("Bip01")?*local("Bip01 NonAccum")?;
    for (i,(name,_,parent)) in MAP.into_iter().enumerate(){
        out[i]=if i<2 { nonaccum }else{out[parent]}*local(name)?;
        if !usable(out[i]){return None;}
    }
    Some(out)
}

// Mesh 18 has one open rim per pilot forearm. Weld UV/normal splits by
// position only for measuring these rings; never edit the prepared geometry.
#[derive(Clone,Copy)]
struct Rim { point:Vec3, radius:f32 }
fn pilot_rims(input:&fnv_install::fo4_port::source_contract::fitted::FittedMesh)->Option<[Rim;2]> {
    use std::collections::{BTreeMap,BTreeSet};
    if input.id!=18 || input.joints!=[22,16] || input.inverse.len()!=2
        || input.weights.len()!=2*input.vertices {return None;}
    let mut keys=BTreeMap::new();
    let mut nodes=Vec::new();
    let mut src=Vec::new();
    for (row,p) in input.bind_row(504)?.enumerate() {
        let p=Vec3::from(p);
        if !p.is_finite(){return None;}
        let own=match input.weights.get(2*row..2*row+2)? {
            [a,b] if *a==1. && *b==0.=>0usize,
            [a,b] if *a==0. && *b==1.=>1usize,
            _=>return None
        };
        let id=*keys.entry((own,(p*1000.).round().as_ivec3().to_array())).or_insert_with(||{
            nodes.push((own,p));nodes.len()-1
        });
        src.push(id);
    }
    if src.len()!=input.vertices{return None;}
    let mut edges=BTreeMap::<(usize,usize),usize>::new();
    for f in &input.faces {
        for k in 0..3 {
            let a=*src.get(f[k] as usize)?;
            let b=*src.get(f[(k+1)%3] as usize)?;
            if a==b || nodes[a].0!=nodes[b].0{return None;}
            *edges.entry((a.min(b),a.max(b))).or_default()+=1;
        }
    }
    let mut links=BTreeMap::<usize,Vec<usize>>::new();
    for ((a,b),count) in edges {
        if count==2{continue;}
        if count!=1{return None;}
        links.entry(a).or_default().push(b);
        links.entry(b).or_default().push(a);
    }
    let measure=|side:usize|->Option<Rim> {
        let mut ids=BTreeSet::new();
        let mut todo=vec![*links.keys().find(|&&i|nodes[i].0==side)?];
        while let Some(i)=todo.pop() {
            if !ids.insert(i){continue;}
            let near=links.get(&i)?;
            if near.len()!=2{return None;}
            todo.extend(near.iter().copied());
        }
        if ids.len()<6 || ids.len()!=links.keys().filter(|&&i|nodes[i].0==side).count(){return None;}
        let center=ids.iter().map(|&i|nodes[i].1).sum::<Vec3>()/ids.len() as f32;
        let radius=ids.iter().map(|&i|nodes[i].1.distance(center)).sum::<f32>()/ids.len() as f32;
        let m=Mat4::from_cols_array(&input.inverse[side]).transpose();
        if !usable(m) || !radius.is_finite() || radius<=0. {return None;}
        Some(Rim{point:m.transform_point3(center),radius})
    };
    // Input order is right/left. Garment order is left/right.
    Some([measure(1)?,measure(0)?])
}

#[derive(Default)]
struct Sleeve { ends:[f32;8] }
impl Sleeve {
    // The FNV forearm and twist share a longitudinal +X axis. A robust
    // circumference quantile rejects a belt, flap or spike in one sector.
    fn sample(&mut self, p:Vec3, rim:Rim) {
        let radial=p.y.hypot(p.z);
        if p.x<rim.point.length()*0.8 || p.x>rim.point.length()*2.
            || radial<rim.radius*0.45 || radial>rim.radius*1.65 {return;}
        let i=((p.y.atan2(p.z)+std::f32::consts::PI)*4./std::f32::consts::PI) as usize%8;
        self.ends[i]=self.ends[i].max(p.x);
    }
    fn station(self)->Option<f32>{
        let mut ends=self.ends;
        ends.sort_by(f32::total_cmp);
        let n=ends.iter().filter(|&&x|x>0.).count();
        if n<6{return None;}
        let s=ends[8-n+n/4];
        (s.is_finite() && ends[8-n+3*n/4]<s*1.45).then_some(s)
    }
}

// Retarget only the garment's render guides. Do not change the wearer or
// frame skeleton. Preserve cross-sections, never lengthen an arm to fit.
fn sleeve_segment(a:Vec3,b:Vec3,c:Vec3,d:Vec3)->Option<Mat4>{
    let axis=(b-a).try_normalize()?;
    let target=(d-c).try_normalize()?;
    let f=(d-c).length()/(b-a).length();
    if !(0.90..=1.0001).contains(&f) || axis.dot(target)< -0.999{return None;}
    let orient=Quat::from_rotation_arc(axis,target);
    let map=|v:Vec3|orient*(v+axis*((f-1.)*v.dot(axis)));
    Some(Mat4::from_cols(map(Vec3::X).extend(0.),map(Vec3::Y).extend(0.),
        map(Vec3::Z).extend(0.),(c-map(a)).extend(1.)))
}

// These are the 15 Raider_Body skin owners, NOT the external hands/feet
// of the chassis. Retain the original NIF's multiple weighted guides on a
// shared owner where it has more twist, toe or neck bones than the pilot.
const RIDER_SLOT:[usize;27]=[
    2,9,10,11,12,12,12,
    14,15,15,16,16,16,3,4,4,4,
    20,21,21,22,22,22,6,7,7,7,
];

fn fit_suit(closed:&SuitPose,base:&SuitPose,native:&SuitPose,rims:&[Rim;2])->Option<SuitPose>{
    // Use the untouched entry endpoint ONLY as a rest calibration. No
    // walking FNV skeleton, per-frame length solver or independent IK.
    let mut out=*closed;
    for (side,b) in [8,18].into_iter().enumerate(){
        let shoulder=position(closed[b]);
        let old=position(closed[b+2]);
        let elbow=position(base[b+2]);
        let end=base[b+2].transform_point3(rims[side].point);
        let fore=(position(closed[b+4])-old).try_normalize()?;
        let cut=old+fore*elbow.distance(end);
        let up=sleeve_segment(shoulder,old,shoulder,elbow)?;
        let down=sleeve_segment(old,cut,elbow,end)?;
        for k in [b,b+1]{out[k]=up*out[k];}
        for k in [b+2,b+3,b+4]{out[k]=down*out[k];}
    }
    for i in 0..out.len(){
        if !usable(base[i]) || !usable(native[i]) || !usable(closed[i]) {return None;}
        // Same as (T_now * IB_raider) * inverse(T_253 * IB_raider).
        // Keep the garment's original per-piece NIF inverse bind in SkinnedMesh.
        out[i]=native[i]*base[i].inverse()*out[i];
        if !out[i].is_finite() || out[i].determinant()<=0. {return None;}
    }
    Some(out)
}

// Clip the WORN draw alone. The original intact asset stays on its stock
// owner for entry, exit and all non-rider states. Keep all UVs, per-corner
// normals, vertex colours, tangents and skin weights on either side of a cut.
fn trimmed(s:&nvf_assets::actor::PartShape, guide:&[usize], bind:&[Mat4], rims:&[Rim;2])
    ->Option<Option<Mesh>> {
    use bevy::mesh::{Indices,VertexAttributeValues as A};
    let src=&s.cpu;
    let A::Float32x3(v)=src.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()? else{return None;};
    let (j,w)=nvf_assets::actor::skin_weights(src)?;
    let mut dist=vec![f32::NEG_INFINITY;v.len()];
    for (side,b) in [10,20].into_iter().enumerate(){
        let Some(arm)=guide.iter().position(|&k|k==b)
            .or_else(||guide.iter().position(|&k|k==b+1)) else{
            if guide.contains(&(b+2)){return None;}
            continue;
        };
        // Small overlap *inside* the reduced hand, in measured rim units.
        let plane=rims[side].point.length()+rims[side].radius*0.10;
        for (i,p) in v.iter().enumerate(){
            let mut fore=0.;
            for (&idx,&wt) in j[i].iter().zip(&w[i]){
                if wt>0. && (b..=b+2).contains(guide.get(idx as usize)?){fore+=wt;}
            }
            if fore>0.22 {
                if dist[i].is_finite(){return None;}
                dist[i]=bind[arm].transform_point3(Vec3::from(*p)).x-plane;
            }
        }
    }
    if dist.iter().all(|&d|d<=0.){return Some(None);}
    let mut mesh=nvf_assets::actor::dismember_mesh(src,&s.partitions,|p| !p.cap);
    // A self-contained rigid trim outside the cut is still part of the
    // outfit. Preserve its width, triangles, paint and the same skin owner:
    // slide the whole narrow piece to the pilot wrist in forearm bind space.
    // Never reinterpret a multi-owner shape or an entire arm as a bracelet.
    if dist.iter().all(|&d|d>0.){
        let owner=(0..v.len()).find_map(|i|j[i].iter().zip(&w[i]).find(|(_,p)|**p>0.).map(|(i,_)|*i))?;
        if !(0..v.len()).all(|i|j[i].iter().zip(&w[i]).all(|(&k,&g)|g==0. || k==owner)){return None;}
        let id=owner as usize;
        let side=match guide[id]{10|11=>0,20|21=>1,_=>return None};
        let hi=dist.iter().copied().fold(0.,f32::max);
        let lo=dist.iter().copied().fold(f32::INFINITY,f32::min);
        let r=rims[side];
        if hi-lo>r.point.length()*0.5 || hi>r.point.length(){return None;}
        let slide=bind[id].inverse().transform_vector3(Vec3::X*(hi+r.radius*0.10));
        if !slide.is_finite(){return None;}
        let moved=v.iter().map(|p|(Vec3::from(*p)-slide).to_array()).collect::<Vec<_>>();
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION,moved);
        return Some(Some(mesh));
    }
    let index=mesh.try_indices().ok()?.iter().collect::<Vec<_>>();
    let mut add=Vec::<(usize,usize,f32)>::new();
    let mut out=Vec::with_capacity(index.len());
    for tri in index.chunks_exact(3){
        let mut ring=[0;4];
        let mut n=0usize;
        for k in 0..3{
            let (a,b)=(tri[k],tri[(k+1)%3]);
            let (da,db)=(*dist.get(a)?,*dist.get(b)?);
            if da<=0. {ring[n]=a as u32;n+=1;}
            if (da>0.)!=(db>0.) && da!=0. && db!=0. {
                if !da.is_finite() || !db.is_finite() {return None;}
                ring[n]=u32::try_from(v.len()+add.len()).ok()?;n+=1;
                add.push((a,b,da/(da-db)));
            }
        }
        for k in 2..n{out.extend([ring[0],ring[k-1],ring[k]]);}
    }
    if out.is_empty(){return None;}
    let mut joint=Vec::with_capacity(add.len());
    let mut weight=Vec::with_capacity(add.len());
    for &(a,b,t) in &add{
        let mut links=Vec::<(u16,f32)>::new();
        for (x,g) in [(a,1.-t),(b,t)]{
            for (&key,&influence) in j[x].iter().zip(&w[x]){
                if influence==0.{continue;}
                if let Some(z)=links.iter_mut().find(|z|z.0==key){z.1+=influence*g;}
                else{links.push((key,influence*g));}
            }
        }
        links.sort_by(|a,b|b.1.total_cmp(&a.1));
        links.truncate(4);
        let sum=links.iter().map(|p|p.1).sum::<f32>();
        if !(sum>0. && sum.is_finite()){return None;}
        let mut q=[0u16;4];let mut w=[0.;4];
        for (k,(key,part)) in links.into_iter().enumerate(){q[k]=key;w[k]=part/sum;}
        joint.push(q);weight.push(w);
    }
    for (kind,attr) in mesh.try_attributes_mut().ok()? {
        if attr.len()!=v.len(){return None;}
        match attr {
            A::Uint16x4(p) if kind.id==Mesh::ATTRIBUTE_JOINT_INDEX.id=>p.extend_from_slice(&joint),
            A::Float32x4(p) if kind.id==Mesh::ATTRIBUTE_JOINT_WEIGHT.id=>p.extend_from_slice(&weight),
            A::Float32x2(p)=>for &(a,b,t) in &add{p.push(Vec2::from(p[a]).lerp(Vec2::from(p[b]),t).to_array());},
            A::Float32x3(p)=>for &(a,b,t) in &add{
                let mut q=Vec3::from(p[a]).lerp(Vec3::from(p[b]),t);
                if kind.id==Mesh::ATTRIBUTE_NORMAL.id{q=q.try_normalize()?;}
                p.push(q.to_array());
            },
            A::Float32x4(p)=>for &(a,b,t) in &add{
                let mut q=Vec4::from(p[a]).lerp(Vec4::from(p[b]),t);
                if kind.id==Mesh::ATTRIBUTE_TANGENT.id{
                    q=q.truncate().try_normalize()?.extend(if q.w<0.{-1.}else{1.});
                }
                p.push(q.to_array());
            },
            _=>return None,
        }
    }
    mesh.insert_indices(Indices::U32(out));
    Some(Some(mesh))
}

struct Clothing {
    rims:[Rim;2],
    guides:[Entity;27],
    draws:Vec<(Entity,Handle<Mesh>,Handle<NifMaterial>,SkinnedMesh)>,
}

/// An actor mesh may already have moved to the render world. Only access the
/// intentional CPU copy. A replacement mesh has no proof of the same skin.
fn inspect_piece(s:&nvf_assets::actor::PartShape, inds:&[usize], binds:&[Mat4],
    rims:&[Rim;2], cuts:&mut [Sleeve;2], essential:&mut [bool;7])->Option<usize>{
    use bevy::mesh::VertexAttributeValues as Attr;
    let mesh=&s.cpu;
    let Attr::Float32x3(pos)=mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()? else{return None;};
    let Attr::Float32x2(uv)=mesh.try_attribute(Mesh::ATTRIBUTE_UV_0).ok()? else{return None;};
    let Attr::Uint16x4(indices)=mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_INDEX).ok()? else{return None;};
    let Attr::Float32x4(weights)=mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).ok()? else{return None;};
    let n=pos.len();
    if n==0 || [uv.len(),indices.len(),weights.len()].iter().any(|&x|x!=n)
       || inds.is_empty() || inds.len()!=binds.len()
       || binds.iter().any(|m|!m.is_finite() || m.determinant().abs()<1e-7) {return None;}
    let tris=mesh.try_indices().ok()?;
    if tris.is_empty() || tris.len()%3!=0 || tris.iter().any(|i|i>=n){return None;}
    if !s.partitions.is_empty() && !s.partitions.iter().any(|p|!p.cap && !p.indices.is_empty()) {return None;}
    for i in 0..n {
        let v=Vec3::from(pos[i]);
        if !v.is_finite() || !Vec2::from(uv[i]).is_finite()
            || (weights[i].iter().sum::<f32>()-1.).abs()>0.002 {return None;}
        for (&id,&w) in indices[i].iter().zip(&weights[i]){
            if !w.is_finite() || !(0.0..=1.001).contains(&w){return None;}
            if w==0.{continue;}
            let j=usize::from(id);
            let bone=*inds.get(j)?;
            if w<=0.22 {continue;}
            match bone {
                0=>essential[0]=true,
                1..=3=>essential[1]=true,
                8..=9=>essential[2]=true,
                18..=19=>essential[3]=true,
                13..=16=>essential[4]=true,
                23..=26=>essential[5]=true,
                10|11|20|21=>{
                    let side=usize::from(bone>=20);
                    let p=binds[j].transform_point3(v);
                    if !p.is_finite(){return None;}
                    cuts[side].sample(p,rims[side]);
                    essential[6]=true;
                }
                _=>{}
            }
        }
    }
    Some(n)
}

// A few stock files repeat a complete non-device left sleeve. Deduplicate
// only the same named geometry, skin, UVs and original appearance. Never
// merge separate pieces by name, vertex count or material alone.
fn duplicate_sleeve(ctx:&ActorCtx,u:&nvf_assets::actor::PartUse,i:usize,k:usize)->bool{
    let (a,b)=(&u.part.shapes[i],&u.part.shapes[k]);
    if a.name!=b.name || a.base_texture()!=b.base_texture() || a.base_texture().is_none()
        || a.name.as_deref().and_then(fnv_actor::mesh::pipboy_sleeve)!=Some(false)
        || u.materials.get(i)!=Some(&a.material) || u.materials.get(k)!=Some(&b.material) {return false;}
    let (Some((ia,na)),Some((ib,nb)))=(&a.skin,&b.skin) else{return false;};
    let (Some(va),Some(vb))=(ctx.models.bindposes.get(ia),ctx.models.bindposes.get(ib))else{return false;};
    let (Some(ma),Some(mb))=(ctx.models.materials.get(&a.material),ctx.models.materials.get(&b.material))else{return false;};
    if na!=nb || va[..]!=vb[..] || ma.base.base_color_texture!=mb.base.base_color_texture
        || ma.base.normal_map_texture!=mb.base.normal_map_texture || ma.base.base_color!=mb.base.base_color
        || ma.base.alpha_mode!=mb.base.alpha_mode || ma.base.double_sided!=mb.base.double_sided {return false;}
    let (Ok(x),Ok(y))=(a.cpu.try_indices(),b.cpu.try_indices())else{return false;};
    x.iter().eq(y.iter()) && [Mesh::ATTRIBUTE_POSITION, Mesh::ATTRIBUTE_UV_0, Mesh::ATTRIBUTE_NORMAL,
        Mesh::ATTRIBUTE_JOINT_INDEX, Mesh::ATTRIBUTE_JOINT_WEIGHT, Mesh::ATTRIBUTE_COLOR,
        Mesh::ATTRIBUTE_TANGENT].into_iter().all(|attr|
           a.cpu.try_attribute(attr.clone()).ok()==b.cpu.try_attribute(attr).ok())
}

fn attach_clothes(commands:&mut Commands,ctx:&mut ActorCtx,world:&crate::actors::ActorWorld,
    a:&Appearance, root:Entity, unsplit: &[(usize,nvf_assets::actor::PartUse)],
    input:&fnv_install::fo4_port::source_contract::fitted::FittedMesh)->Option<Clothing>{
    use fnv_actor::{mesh::{hidden_for_pipboy,pipboy_sleeve},resolve::slot};
    let mut torsos=a.parts.iter().enumerate().filter(|(_,p)|p.role=="armor" &&
        world.actors.armors.get(&p.form).is_some_and(|ar|ar.slots&slot::UPPER_BODY!=0));
    let (idx,part)=torsos.next()?;
    if torsos.next().is_some() || a.female {
        warn!("F4PAPORT /2 incompatible body or multiple torsos: retained Raider");return None;
    }
    let (_,u)=unsplit.iter().find(|(i,_)|*i==idx)?;
    let rims=pilot_rims(input)?;
    let mut cuts=[Sleeve::default(),Sleeve::default()];
    let mut essential=[false;7];
    let mut selected=Vec::new();
    let mut parts=Vec::new();
    let mut size=0usize;
    for (i,s) in u.part.shapes.iter().enumerate(){
        let name=s.name.as_deref().unwrap_or_default();
        if s.cap || hidden_for_pipboy(name,false){continue;}
        if u.layers.get(i).is_some_and(Option::is_some) || u.meshes.get(i).is_some_and(Option::is_some)
            || (pipboy_sleeve(name)!=Some(false) && u.hidden_shapes.iter().any(|n|n.eq_ignore_ascii_case(name))) {
            warn!("F4PAPORT /2 torso {} unproved mesh override {i} {name}: retained Raider",part.form);return None;
        }
        let Some((ib,names))=s.skin.as_ref() else{
            warn!("F4PAPORT /2 torso {} rigid draw {i} {name}: retained Raider",part.form);return None;
        };
        let Some(inds)=names.iter().map(|n|MAP.iter().position(|x|x.0==n.as_str())).collect::<Option<Vec<_>>>()else{
            warn!("F4PAPORT /2 torso {} unsupported joint {i} {name}: retained Raider",part.form);return None;
        };
        let binds=ctx.models.bindposes.get(ib)?;
        let Some(n)=inspect_piece(s,&inds,binds,&rims,&mut cuts,&mut essential)else{
            warn!("F4PAPORT /2 torso {} invalid CPU data {i} {name}: retained Raider",part.form);return None;
        };
        if selected.iter().any(|&k|duplicate_sleeve(ctx,u,i,k)){continue;}
        selected.push(i);
        let mat=u.materials.get(i)?.clone();
        ctx.models.meshes.get(&s.mesh)?;
        ctx.models.materials.get(&mat)?;
        size+=n;
        let Some(cut)=trimmed(s,&inds,binds,&rims) else{
            warn!("F4PAPORT /2 torso {} unverified sleeve boundary {i} {name}: retained Raider",part.form);return None;
        };
        let mesh=cut.map(|m|ctx.models.meshes.add(m)).unwrap_or_else(||s.mesh.clone());
        parts.push((mesh,mat,ib.clone(),inds));
    }
    let [left,right]=cuts;
    let (Some(l),Some(r))=(left.station(),right.station())else{
        warn!("F4PAPORT /2 torso {} missing wrist coverage: retained Raider",part.form);return None;
    };
    if !essential.into_iter().all(|x|x) || parts.is_empty(){
        warn!("F4PAPORT /2 torso {} incomplete skin {essential:?}: retained Raider",part.form);return None;
    }
    let depth=[l,r];
    if rims.iter().zip(depth).any(|(r,d)|d<r.point.length()){
        warn!("F4PAPORT /2 torso {} stops before wrist: retained Raider",part.form);return None;
    }
    let count=parts.len();
    let guides=std::array::from_fn(|i|commands.spawn((Name::new(MAP[i].0),Transform::IDENTITY,ChildOf(root))).id());
    let draws=parts.into_iter().map(|(mesh,material,inverse_bindposes,inds)|{
        let skin=SkinnedMesh{inverse_bindposes,joints:inds.into_iter().map(|i|guides[i]).collect()};
        let e=commands.spawn((Name::new("Source /2 equipped torso"),Mesh3d(mesh.clone()),
            MeshMaterial3d::<NifMaterial>(material.clone()),Transform::IDENTITY,Visibility::Hidden,
            skin.clone(),RenderLayers::default(),NoFrustumCulling,ChildOf(root))).id();
        (e,mesh,material,skin)
    }).collect();
    info!("F4PAPORT /2 staged equipped torso {} pieces={count} vertices={size} cuffs={depth:?}",part.form);
    Some(Clothing{rims,guides,draws})
}
impl Clothing {
    fn pose(&self,world:&World,root:Entity,carrier:&GlobalTransform,source:&Observer,
        pair:&crate::t45_wear::PosePair,first:bool)->Option<Vec<(Entity,GlobalTransform)>> {
        let clip=world.get_resource::<crate::furniture::PlayerUse>()?.source_entry_anchor()?;
        let closed=dressed_anchor(clip)?;
        let (basis,base,current)=source.dress_palette(pair,first)?;
        let mut b=[Mat4::IDENTITY;27];
        let mut n=b;
        let pilot=source.render_package()?.closed_raider_liner();
        for (i,slot) in RIDER_SLOT.into_iter().enumerate(){
            if !pilot.joints.iter().any(|j| j.native_slot as usize==slot){return None;}
            b[i]=basis*base[slot]?;
            n[i]=basis*current[slot]?;
        }
        let q=fit_suit(&closed,&b,&n,&self.rims)?;
        for (e,mesh,mat,skin) in &self.draws {
            let bound=world.get::<SkinnedMesh>(*e)?;
            if world.get::<ChildOf>(*e)?.parent()!=root
                || *world.get::<Visibility>(*e)?!=Visibility::Hidden
                || world.get::<RenderLayers>(*e).is_none()
                || world.get::<Mesh3d>(*e)?.0.id()!=mesh.id()
                || world.get::<MeshMaterial3d<NifMaterial>>(*e)?.0.id()!=mat.id()
                || bound.joints!=skin.joints || bound.inverse_bindposes.id()!=skin.inverse_bindposes.id()
                || world.get_resource::<Assets<Mesh>>()?.get(mesh).is_none()
                || world.get_resource::<Assets<NifMaterial>>()?.get(mat).is_none(){return None;}
        }
        let frame=Mat4::from(carrier.affine());
        self.guides.into_iter().zip(q).map(|(e,m)| {
            let p=frame*m;
            if !p.is_finite() || p.determinant()<=1e-7 || world.get::<ChildOf>(e)?.parent()!=root
                || world.get::<GlobalTransform>(e).is_none(){return None;}
            Some((e,GlobalTransform::from(p)))
        }).collect()
    }
}


#[derive(Component)]
struct Mount {
    clothing:Option<Clothing>,
    stock:Vec<Entity>,
    pipboy:Vec<Entity>,
    body:[Entity;2],
    assets:[Handle<Mesh>;2],
    material:[Handle<NifMaterial>;2],
    guides:[Entity;5],
}
fn bits(x:&[Entity])->Vec<u64>{x.iter().map(|e|e.to_bits()).collect()}

/// This attaches only hidden draws and non-drawing skin joints. The original
/// face, clothing, Pip-Boy model, inventory and first-person rig are unaltered.
pub(super) fn attach(commands:&mut Commands, ctx:&mut ActorCtx, world:&crate::actors::ActorWorld,
    a:&Appearance, source:&Observer, actor:&SpawnedActor, part_index:&[usize], face:&[bool], unsplit:&[(usize,nvf_assets::actor::PartUse)]) {
    let Some(package)=source.render_package() else{return;};
    let (mut stock,mut pipboy)=(Vec::new(),Vec::new());
    for (&e,&part) in actor.drawn.iter().zip(&actor.part_of){
        let Some(part_info)=part_index.get(part).and_then(|i|a.parts.get(*i)) else{return;};
        let Some(is_face)=face.get(part) else{return;};
        if *is_face {continue;}
        let model=fnv_vfs::normalize(&part_info.model);
        // Only the device is exempt. A split left glove is still a hand.
        if model.starts_with(r"meshes\pipboy3000\") ||
            world.actors.armors.get(&part_info.form).and_then(|x|x.edid.as_deref())
                .is_some_and(|s|s.eq_ignore_ascii_case("PipBoy")) {
            pipboy.push(e);
        } else { stock.push(e); }
    }
    if stock.is_empty(){return;}
    let Ok([hand_offset,..])=super::f4paport_source_fitted_spawn::skin_offsets(
        &package.fitted_spawn_inputs().tint,source,a,world,ctx) else{warn!("F4PAPORT /2 reject: skin tint");return;};
    let Ok(hand)=draw::hand_material(package,ctx.models,hand_offset) else{warn!("F4PAPORT /2 reject: hand material");return;};
    let Ok(liner)=draw::material(package,ctx.models) else{warn!("F4PAPORT /2 reject: liner material");return;};
    let material=[hand,liner];
    let assets=std::array::from_fn(|_|ctx.models.meshes.add(Mesh::new(
        PrimitiveTopology::TriangleList,RenderAssetUsages::MAIN_WORLD|RenderAssetUsages::RENDER_WORLD)));
    let body=std::array::from_fn(|i|commands.spawn((Name::new("Source /2 Raider body draw"),Mesh3d(assets[i].clone()),
        MeshMaterial3d::<NifMaterial>(material[i].clone()),Transform::IDENTITY,Visibility::Hidden,
        RenderLayers::default(),NoFrustumCulling,ChildOf(actor.root))).id());
    let guides=std::array::from_fn(|_|commands.spawn((Name::new("Source /2 FaceGen skin guide"),
        Transform::IDENTITY,ChildOf(actor.root))).id());
    let clothing=attach_clothes(commands,ctx,world,a,actor.root,unsplit,&package.fitted_spawn_inputs().meshes[0]);
    commands.entity(actor.root).insert(Mount{stock,pipboy,body,assets,material,guides,clothing});
}

#[derive(Clone,Copy)]
struct Held {
    clock:Use,
    carrier:Entity,
    appearance:[u8;32],
    target:[Mat4;6],
}
#[derive(Default,Resource)]
pub(super) struct Journal {
    vis:Vec<(Entity,Visibility)>,
    layers:Vec<(Entity,RenderLayers)>,
    pub(super) result:Option<(Use,Phase,&'static str,bool)>,
    pub(super) draw:Option<(Entity,Entity)>,
    world:Vec<(Entity,GlobalTransform)>,
    original_skin:Option<(Entity,SkinnedMesh)>,
    reported:Option<(u32,u32,&'static str,&'static str)>,
    last_native:Option<Held>,
    exit_seed:Option<Held>,
}
pub(super) fn restore(world:&mut World){
    world.resource_scope(|world,mut x:Mut<Journal>| {
        x.result=None; x.draw=None;
        for (e,l) in x.layers.drain(..){ if let Some(mut old)=world.get_mut::<RenderLayers>(e){*old=l;} }
        for (e,v) in x.vis.drain(..){ if let Some(mut old)=world.get_mut::<Visibility>(e){*old=v;} }
        for (e,t) in x.world.drain(..){ if let Some(mut old)=world.get_mut::<GlobalTransform>(e){*old=t;} }
        if let Some((e,skin))=x.original_skin.take(){if let Some(mut old)=world.get_mut::<SkinnedMesh>(e){*old=skin;}}
    });
}
fn mix(a:Mat4,b:Mat4,t:f32,rigid:bool)->Mat4{
    if !rigid{return Mat4::from_cols_array(&std::array::from_fn(|i|
        a.to_cols_array()[i]+(b.to_cols_array()[i]-a.to_cols_array()[i])*t));}
    let (_,ra,ta)=a.to_scale_rotation_translation();
    let (_,rb,tb)=b.to_scale_rotation_translation();
    Mat4::from_rotation_translation(ra.slerp(rb,t).normalize(),ta.lerp(tb,t))
}
#[derive(Resource)]
pub(crate) struct CommittedArmorWear {
    pub(crate) frame:u32,
    pub(crate) root:Entity,
    pub(crate) tick:u32,
    pub(crate) serial:u64,
    pub(crate) palette:std::collections::BTreeMap<String,Mat4>,
    pub(crate) layers: RenderLayers,
    pub(crate) startup:bool,
}
#[derive(Resource)]
pub(crate) struct CommittedFrameArticulation {
    pub(crate) stamp:Use,
    pub(crate) phase:Phase,
    pub(crate) root:Entity,
}

struct Frame {
    armor_wear:Option<CommittedArmorWear>,
    articulated:Option<CommittedFrameArticulation>,
    mechanical:Option<crate::t45_wear::inner_skin::SourceDraw>,
    device:Vec<Entity>,
    body:Option<[Mesh;2]>,
    assets:[Handle<Mesh>;2],
    hidden:Vec<Entity>,
    shown:Vec<Entity>,
    layers:RenderLayers,
    targets:Vec<(Entity,GlobalTransform)>,
    face:Option<(Entity,SkinnedMesh)>,
    native:Option<Held>,
    exit_seed:Option<Held>,
}
#[derive(Default)]
struct Check {
    step:&'static str,
    clock:Option<(Use,Phase,bool)>,
    trim:usize,
    wardrobe:Option<&'static str>,
}
impl Check {
    fn report(&self,j:&mut Journal,committed:bool,hidden:usize,shown:usize,bound:bool) {
        let Some((stamp,phase,closed))=self.clock else {j.reported=None;return;};
        let edge=match phase{
            Phase::Entry(f) if f>=252.=>"entry-edge",
            Phase::Entry(_)=>"entry",
            Phase::Worn if closed=>"close",
            Phase::Worn=>"worn",
            Phase::Exit(f) if f<=466.=>"exit-edge",
            Phase::Exit(_)=>"exit",
        };
        let result=if committed{self.wardrobe.unwrap_or("commit")}else{self.step};
        let mark=(stamp.frame,stamp.serial,edge,result);
        if j.reported==Some(mark){return;}
        j.reported=Some(mark);
        if committed {
            let (stock_hidden,raider_shown)=if phase.rider(){(hidden,shown.min(2))}else{(0,0)};
            let (raider_shown,clothes)=if self.wardrobe==Some("equipped") && shown>1 && phase.rider(){(1,shown-1)}else{(raider_shown,0)};
            if let Some(kind)=self.wardrobe {
                info!("F4PAPORT /2 wardrobe={kind} pieces={clothes} tick={}",stamp.tick);
            }
            info!("F4PAPORT /2 commit edge={edge} phase={phase:?} tick={} serial={} stock_hidden={stock_hidden} raider_shown={raider_shown} face_bound={bound} trim_draws={} paired_frame={}",
                stamp.tick,stamp.serial,self.trim,phase.rider());
        } else {
            warn!("F4PAPORT /2 reject edge={edge} phase={phase:?} tick={} serial={} first={result}",
                stamp.tick,stamp.serial);
        }
    }
}
fn verified_frame(world:&World,check:&mut Check)->Option<Frame> {
    let observer=world.get_resource::<Observer>()?;
    let package=observer.render_package()?;
    let current=world.get_resource::<FrameCount>()?.0;
    let (stamp,phase,just_closed,pose)=world.get_resource::<crate::furniture::PlayerUse>()?.source_draw_clock(current)?;
    check.clock=Some((stamp,phase,just_closed));
    check.step="player-root";
    let player=world.get_resource::<PlayerBody>()?;
    let root=player.body.as_ref()?.third.root;
    check.step="mount";
    let mount=world.get::<Mount>(root)?;
    let actor=world.get::<GlobalTransform>(root)?;
    // The indexed entity query matches the exact
    // active reference and rejects multiple live copies of the same furniture.
    check.step="frame-or-hidden-root";
    let physical=world.get_resource::<ResolvedFrame>()?;
    if physical.stamp!=Some(stamp) || world.get::<Visibility>(root)==Some(&Visibility::Hidden){return None;}
    let carrier=physical.entity?;
    let mechanical=world.get::<GlobalTransform>(carrier)?;
    check.step=if world.get::<super::f4paport_head_ecs::CapturedFace>(root).is_some(){
        "invalid-live-face"
    }else{"missing-face-capture"};
    let face:ObservedFace=observer.current_face(world,root)?;
    check.trim=face.trim.len();
    check.step="head-attachment-overlap";
    if face.trim.iter().any(|(e,_)|mount.stock.contains(e)||mount.body.contains(e)||mount.pipboy.contains(e)) {
        return None;
    }
    check.step="head-guides";
    if mount.guides.iter().any(|&e|world.get::<GlobalTransform>(e).is_none() ||
        world.get::<ChildOf>(e).is_none_or(|p|p.parent()!=root)){return None;}
    let journal=world.get_resource::<Journal>()?;
    let roster=rules::Body{stock:&bits(&mount.stock),raider:mount.body.map(Entity::to_bits),
        face:face.draws.map(Entity::to_bits),pipboy:&bits(&mount.pipboy)};
    // This consumes the *same* checked phase helper tested in isolation.
    check.step="draw-roster";
    let (hide,show)=rules::body_edit(phase,stamp,physical.stamp?,
        observer.matches_source(&package.manifest_digest),roster).ok()?;
    let match_bits=|id|mount.stock.iter().chain(&mount.body).copied().find(|e|e.to_bits()==id);
    let hidden=hide.into_iter().map(match_bits).collect::<Option<Vec<_>>>()?;
    let mut shown=show.into_iter().map(match_bits).collect::<Option<Vec<_>>>()?;
    if hidden.iter().chain(&shown).any(|&e|world.get::<Visibility>(e).is_none()){return None;}
    // Eligibility is an ownership and pose proof, not a viewport test.
    // No active camera, a shadow-only layer or the local mask must not break
    // the private worn -> opening seed.
    check.step="invalid-stock-owner";
    if !actor.to_matrix().is_finite() || !mechanical.to_matrix().is_finite() ||
        mount.stock.is_empty() || mount.stock.iter().any(|&e|{
            world.get::<Visibility>(e).is_none() || world.get::<Mesh3d>(e).is_none() ||
            world.get::<GlobalTransform>(e).is_none_or(|t|!t.to_matrix().is_finite()) ||
            !belongs_to_courier(world,e,root)
        }) {return None;}
    let layers=super::Seen::layer(player.body.as_ref()?.third.seen.is_some_and(|s|s.body));
    // Shared pre-skin pose for this owner only. Entry, close anchor and
    // exit keep their exact source samples, as does a rejected action.
    let pose=if phase.rider() && !just_closed {
        super::f4paport_view::posed_pair(world,stamp,root,carrier).or(pose)
    }else{pose};
    check.step="source-pose";
    let (body,face_target)=match phase {
        Phase::Worn=>{
            let (mesh,target)=observer.stage_live_worn(pose?,just_closed,actor,mechanical)?;
            // Matrices and meshes share the actual selected owner lane.
            (Some(mesh),Some(target))
        }
        Phase::Entry(f)=>(None,observer.stage_live_transition(f,mechanical)),
        Phase::Exit(f)=>(None,observer.stage_live_transition(f,mechanical)),
    };
    check.step="exit-seed";
    let mut exit_seed=None;
    let mut target=face_target;
    if let Phase::Exit(at)=phase {
        if at<466. {
            let next=target?;
            let prior=journal.exit_seed.filter(|x|x.clock.serial==stamp.serial && x.clock.tick.checked_add(1)==Some(stamp.tick))
                .or_else(||journal.last_native.filter(|x|rules::next_exit(x.clock,stamp,
                    x.carrier==carrier,x.appearance==face.identity)))?;
            if prior.clock.frame!=stamp.frame || prior.carrier!=carrier || prior.appearance!=face.identity {return None;}
            let mut p=prior;
            p.clock=stamp;
            exit_seed=Some(p);
            let t=((at-460.)/6.).clamp(0.,1.);
            let t=t*t*(3.-2.*t);
            let actual=observer.model_target_to_world(prior.target,mechanical)?;
            if next[0].w_axis.truncate().distance(actual[0].w_axis.truncate())>12. {return None;}
            target=Some(std::array::from_fn(|i|mix(actual[i],next[i],t,i==0)));
        }
    }
    // One commit, one carrier, same selected pose including the first seated
    // sample. Invisible-frame mode owns RenderLayers on both mechanical draws.
    check.step="native-mechanical-surface";
    let frame_draw=if phase.rider(){
        Some(crate::t45_wear::inner_skin::stage_surface(world,carrier,stamp.frame,pose?)?)
    }else{None};
    // Only the 3P wrist device: the worn pilot has no stock ForeTwist. Preserve
    // the equipped item, first-person UI and original wrist on entry and exit.
    let device=if phase.rider(){mount.pipboy.clone()}else{Vec::new()};
    if device.iter().any(|&e|world.get::<Visibility>(e).is_none()){return None;}
    check.step="draw-assets";
    if body.is_some() && (shown.as_slice()!=mount.body.as_slice() || mount.body.iter().enumerate().any(|(i,&e)|{
        world.get::<Mesh3d>(e).is_none_or(|m|m.0.id()!=mount.assets[i].id()) ||
          world.get::<MeshMaterial3d<NifMaterial>>(e).is_none_or(|m|m.0.id()!=mount.material[i].id()) ||
          world.get::<RenderLayers>(e).is_none() ||
          world.get_resource::<Assets<Mesh>>().is_none_or(|m|m.get(&mount.assets[i]).is_none())
    })){return None;}
    check.step="head-target";
    let model_target=if phase.rider(){Some(observer.world_target_to_model(target?,mechanical)?)} else{None};
    let native=model_target.map(|target|Held{clock:stamp,carrier,appearance:face.identity,target});
    check.step="face-application";
    let (mut targets,skin)=if let Some(m)=target {
        let edits=face.apply_targets(m,mount.guides,world)?;
        // When the stock torso is still visible, it owns BOTH sides of the
        // lower neck seam. The rigid face and the weighted Head use one guide;
        // only a closed pilot needs the full five-guide replacement palette.
        let joints=if phase.rider() {mount.guides.to_vec()}else{
            let mut joints=face.live_skin.joints.clone();
            if joints.len()!=5 || joints.iter().any(|&e|world.get::<GlobalTransform>(e).is_none()) {return None;}
            joints[3]=mount.guides[3];
            joints
        };
        let skin=SkinnedMesh{inverse_bindposes:face.live_skin.inverse_bindposes.clone(),joints};
        (edits,Some((face.draws[0],skin)))
    }else{(Vec::new(),None)};
    // After the complete original draw/face admission. All or nothing:
    // never substitute the native hand draw, never partially expose stock.
    if let Some(outfit)=mount.clothing.as_ref().filter(|_|phase.rider()) {
        if let Some(joints)=outfit.pose(world,root,mechanical,observer,pose?,just_closed){
            shown.retain(|e|*e!=mount.body[1]);
            shown.extend(outfit.draws.iter().map(|row|row.0));
            targets.extend(joints);
            check.wardrobe=Some("equipped");
        }else{
            check.wardrobe=Some("rejected: retained Raider");
        }
    }
    let armor_wear=if matches!(phase,Phase::Worn) && frame_draw.is_some() {
        pose.and_then(|p|{
            let startup=crate::t45_wear::inner_skin::fitted_armor_startup_sample(p).is_some();
            if just_closed&&!startup {return None;}
            let palette=crate::t45_wear::inner_skin::fitted_armor_worn_palette(p)?;
            Some(CommittedArmorWear {frame:stamp.frame,root:carrier,tick:stamp.tick,
                serial:u64::from(stamp.serial),palette,layers:layers.clone(),startup})
        })
    } else {None};
    let articulated=(!phase.rider()).then_some(CommittedFrameArticulation{stamp,phase,root:carrier});
    Some(Frame{armor_wear,articulated,mechanical:frame_draw,device,body,assets:mount.assets.clone(),hidden,shown,layers,targets,face:skin,native,exit_seed,
    })
}

// Opt in for a single clean QA. Observe only the committed draw, after all
// handoff writes; never use these values to pose or admit a candidate.
fn trace_courier(world:&World,stamp:Use,phase:Phase,bound:bool)->Option<()> {
    use bevy::mesh::{VertexAttributeValues as Attr,skinning::SkinnedMeshInverseBindposes};
    static ENABLED:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
    if !*ENABLED.get_or_init(||std::env::var("F4PAPORT_TRACE_COURIER").as_deref()==Ok("1")) {return Some(());}
    let want=match phase {
        Phase::Entry(t)|Phase::Exit(t)=>[1.,7.,9.,23.,121.,150.,174.,252.,460.,466.,475.,507.,580.]
            .iter().any(|&f|(t-f).abs()<=1.6),
        Phase::Worn=>true,
    };
    if !want {return Some(());}
    // The first bounded observation is enough for a jump and a short walk.
    static SAMPLES:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
    if SAMPLES.fetch_add(1,std::sync::atomic::Ordering::Relaxed)>=1800 {return Some(());}
    let (root,rig)=world.get_resource::<PlayerBody>()?.third_rig()?;
    let mount=world.get::<Mount>(root)?;
    let carrier=world.get_resource::<ResolvedFrame>()?.entity?;
    let inv=Mat4::from(world.get::<GlobalTransform>(carrier)?.affine()).inverse();
    let rel=|e|world.get::<GlobalTransform>(e).map(|g|inv*Mat4::from(g.affine()));
    let visible=|e|camera_draws(world.get::<Visibility>(e).unwrap_or(&Visibility::Hidden),world.get::<RenderLayers>(e));
    let mut joints=Vec::new();
    let mut markers=Vec::new();
    let meshes=world.get_resource::<Assets<Mesh>>()?;
    let binds=world.get_resource::<Assets<SkinnedMeshInverseBindposes>>()?;
    let pip:Vec<_>=mount.pipboy.iter().filter(|&&e|visible(e)).filter_map(|&e|rel(e).map(|m|m.w_axis.truncate().to_array())).collect();
    if phase.rider() {
        // Worn hands and liner are expanded, nonindexed CPU draws. Stock
        // skeleton joints are hidden and are NOT evidence of pilot movement.
        for (part,&e) in mount.body.iter().enumerate() {
            if !visible(e){continue;}
            let mesh=meshes.get(&world.get::<Mesh3d>(e)?.0)?;
            let Attr::Float32x3(v)=mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()? else{return None;};
            let m=rel(e)?;
            for i in [0,v.len()/4,v.len()/2,3*v.len()/4] {
                markers.push((part,v.len(),i,m.transform_point3(Vec3::from(*v.get(i)?)).to_array()));
            }
        }
    }
    let garment=mount.clothing.as_ref().filter(|a|phase.rider() && a.draws.iter().any(|x|visible(x.0)));
    if !phase.rider() || garment.is_some(){
        // Reconstruct a real skinned landmark from the current asset, IB and
        // actual ECS skin joints, not a wrist pivot or an authored target.
        let mut selected=Vec::new();
        for n in ["Bip01 Pelvis","Bip01 Spine2","Bip01 Neck1","Bip01 Head",
            "Bip01 L Clavicle","Bip01 R Clavicle","Bip01 L UpperArm","Bip01 R UpperArm",
            "Bip01 L Forearm","Bip01 R Forearm","Bip01 L ForeTwist","Bip01 R ForeTwist",
            "Bip01 L Hand","Bip01 R Hand","Bip01 L Thigh","Bip01 R Thigh",
            "Bip01 L Calf","Bip01 R Calf","Bip01 L Foot","Bip01 R Foot"] {
            let e=if let Some(c)=garment {c.guides[MAP.iter().position(|row|row.0==n)?]}
                else{*rig.nodes.get(*rig.skel.by_name.get(n)?)?};
            let m=rel(e)?;
            if !m.is_finite(){return None;}
            joints.push((n,m.to_cols_array()));
            if n.ends_with(" Forearm") || n.ends_with(" Calf") || n.ends_with(" ForeTwist") {
                selected.push(e);
            }
        }
        let wardrobe=garment.into_iter().flat_map(|c| c.draws.iter().map(|row|row.0));
        for (part,e) in mount.stock.iter().copied().chain(wardrobe).enumerate() {
            if !visible(e) {continue;}
            let Some(skin)=world.get::<SkinnedMesh>(e) else{continue;};
            let mesh=meshes.get(&world.get::<Mesh3d>(e)?.0)?;
            let Ok(Attr::Float32x3(v))=mesh.try_attribute(Mesh::ATTRIBUTE_POSITION) else{continue;};
            let Ok(Attr::Uint16x4(ii))=mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_INDEX) else{continue;};
            let Ok(Attr::Float32x4(ww))=mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT) else{continue;};
            let ib=binds.get(&skin.inverse_bindposes)?;
            for target in &selected {
                let Some(p)=skin.joints.iter().position(|e|e==target) else{continue;};
                let Some(i)=ii.iter().zip(ww).position(|(ids,w)|(0..4).any(|k|ids[k] as usize==p&&w[k]>0.6)) else{continue;};
                let mut q=Vec3::ZERO;
                for k in 0..4 {
                    if ww[i][k]==0. {continue;}
                    let b=ii[i][k] as usize;
                    q+=(rel(*skin.joints.get(b)?)? * *ib.get(b)?).transform_point3(Vec3::from(*v.get(i)?))*ww[i][k];
                }
                if !q.is_finite(){return None;}
                markers.push((part,v.len(),i,q.to_array()));
            }
        }
    }
    let head=if bound {Some(rel(mount.guides[3])?.to_cols_array())}else{None};
    info!("F4PAPORT courier-readback tick={} serial={} phase={phase:?} basis=carrier-local-cols root={:?} joints={joints:?} vertices={markers:?} head_guide={head:?} pip_visible_origins={pip:?}",
        stamp.tick,stamp.serial,rel(root)?.to_cols_array());
    Some(())
}

#[derive(Resource,Default)]
pub(super) struct ResolvedFrame { pub(super) stamp:Option<Use>, pub(super) entity:Option<Entity> }
impl Journal {
    pub(super) fn seed(&self)->Option<Use> { self.last_native.or(self.exit_seed).map(|s|s.clock) }
}
pub(super) fn device(world:&World,root:Entity,draw:Entity)->bool{
    world.get::<Mount>(root).is_some_and(|m|m.pipboy.contains(&draw))
}
pub(super) fn resolve_frame(mut out:ResMut<ResolvedFrame>,frame:Res<FrameCount>,
    uses:Res<crate::furniture::PlayerUse>,q:Query<(Entity,&crate::object_anims::GroupRig)>) {
    *out=ResolvedFrame::default();
    let Some((stamp,_,_,_))=uses.source_draw_clock(frame.0) else{return;};
    let mut found=q.iter().filter(|(_,r)|r.form_id==stamp.frame && crate::fo4_port::is_t45_frame(r.source()));
    let Some((e,_))=found.next() else{return;};
    if found.next().is_some(){return;}
    *out=ResolvedFrame{stamp:Some(stamp),entity:Some(e)};
}
fn belongs_to_courier(world: &World, mut entity: Entity, root: Entity) -> bool {
    for _ in 0..128 {
        if entity == root { return true; }
        let Some(parent) = world.get::<ChildOf>(entity) else { return false; };
        entity = parent.parent();
    }
    false
}

pub(super) fn pose(world:&mut World){
    world.remove_resource::<CommittedArmorWear>(); // one exact commit, never stale
    world.remove_resource::<CommittedFrameArticulation>();
    let mut check=Check::default();
    let frame=verified_frame(world,&mut check);
    world.resource_scope(|world,mut j:Mut<Journal>| {
        j.result=check.clock.map(|(stamp,phase,_)|(stamp,phase,check.step,frame.is_some()));
        j.draw=None;
        let Some(mut frame)=frame else{
            check.report(&mut j,false,0,0,false);
            j.last_native=None;j.exit_seed=None;return;
        };
        // Exclusive system: prevalidation and the commit share one world,
        // before any render visibility propagation/extraction performs reads.
        if let Some(m)=frame.mechanical.as_mut() {
            let mut meshes=world.resource_mut::<Assets<Mesh>>();
            let written=meshes.get_mut(&m.asset).is_some_and(|mut mesh|
                mesh.try_insert_attribute(Mesh::ATTRIBUTE_POSITION,std::mem::take(&mut m.positions)).is_ok());
            if !written {
                check.step="native-mechanical-mesh-write";
                j.result=check.clock.map(|(stamp,phase,_)|(stamp,phase,check.step,false));
                check.report(&mut j,false,0,0,false);
                j.last_native=None;j.exit_seed=None;return;
            }
        }
        let counts=(frame.hidden.len(),frame.shown.len(),frame.face.is_some());
        if let Some(pair)=frame.body {
            let mut meshes=world.resource_mut::<Assets<Mesh>>();
            for (handle,mesh) in frame.assets.iter().zip(pair){
                *meshes.get_mut(handle).expect("validated source mesh in same transaction")=mesh;
            }
        }
        if let Some((entity,skin))=frame.face{
            let mut current=world.get_mut::<SkinnedMesh>(entity).expect("validated current player's FaceGen");
            let old=std::mem::replace(&mut *current,skin);
            j.original_skin=Some((entity,old));
        }
        for (e,t) in frame.targets {
            let mut value=world.get_mut::<GlobalTransform>(e).expect("validated source skin/face transform");
            let old=std::mem::replace(&mut *value,t);
            j.world.push((e,old));
        }
        if let Some(m)=frame.mechanical {
            j.draw=Some((m.original,m.surface));
            for (e,v) in [(m.original,Visibility::Hidden),(m.surface,Visibility::Inherited)] {
                let mut current=world.get_mut::<Visibility>(e).expect("checked source frame visibility");
                let old=std::mem::replace(&mut *current,v);
                j.vis.push((e,old));
            }
        }
        for e in frame.hidden.into_iter().chain(frame.device) {
            let mut now=world.get_mut::<Visibility>(e).expect("validated stock/candidate draw");
            let old=std::mem::replace(&mut *now,Visibility::Hidden);
            j.vis.push((e,old));
        }
        for e in frame.shown {
            let mut now=world.get_mut::<Visibility>(e).expect("validated source draw");
            let old=std::mem::replace(&mut *now,Visibility::Inherited);
            j.vis.push((e,old));
            let mut layers=world.get_mut::<RenderLayers>(e).expect("validated source render layers");
            j.layers.push((e,std::mem::replace(&mut *layers,frame.layers.clone())));
        }
        if let Some(articulated)=frame.articulated {
            world.insert_resource(articulated);
        }
        if let Some(wear)=frame.armor_wear {
            // Published only after the same verified Worn base, wardrobe and
            // face draw transaction. This contains poses, never meshes or visibility.
            world.insert_resource(wear);
        }
        check.report(&mut j,true,counts.0,counts.1,counts.2);
        if let Some((stamp,phase,_))=check.clock {
            if trace_courier(world,stamp,phase,counts.2).is_none() {
                warn!("F4PAPORT courier-readback unavailable tick={} phase={phase:?}",stamp.tick);
            }
        }
        j.last_native=frame.native;
        j.exit_seed=frame.exit_seed;
    });
}