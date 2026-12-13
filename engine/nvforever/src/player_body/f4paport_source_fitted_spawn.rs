//! Source-backed fitted asset/actor inputs. Not a renderer or a mount service.
//! Head uses actual resolved player FaceGen assets, not preview/cache meshes.
use super::{f4paport_head_ecs::{Observer,CapturedFace},
    f4paport_head_source_qa::{AffineRows,Owner},
    f4paport_source_runtime::SourcePhaseRuntime, f4paport_v2_tint};
use bevy::{asset::RenderAssetUsages, image::{CompressedImageFormats,ImageSampler,ImageType},
    math::{Mat3,Mat4}, mesh::{Mesh,PrimitiveTopology,skinning::SkinnedMeshInverseBindposes}, prelude::*};
use fnv_actor::{facegen::Egt, resolve::Appearance};
use fnv_install::fo4_port::source_contract::{Candidate,fitted::{FittedInputs,NATIVE_WIDTH}};
use nvf_assets::{actor::{ActorCtx,spawn_actor},nif_material::NifSurface,NifMaterial};
use std::sync::Arc;

#[derive(serde::Deserialize)]
struct Basis { model_basis:[[f32;4];4] }
pub(super) struct SpawnInputs<'a> {
    data:&'a FittedInputs,
    basis:Mat4,
    // Frame-local pose/bind names come from the owned rig order, not FNV names.
    native:Vec<Mat4>,
    anchor_faces:[Mat4;6],
}
fn row_mat(rows:AffineRows)->Mat4 {
    let [a,b,c]=rows.0;
    Mat4::from_cols_array_2d(&[a,b,c,[0.,0.,0.,1.]]).transpose()
}
fn close(a:Mat4,b:Mat4, eps:f32)->bool {
    a.to_cols_array().into_iter().zip(b.to_cols_array()).all(|(x,y)|(x-y).abs()<=eps)
}
fn valid_basis(b:Mat4)->bool {
    let g=Mat3::from_mat4(b);
    b.is_finite() && b.w_axis.w==1. && [b.x_axis.w,b.y_axis.w,b.z_axis.w]==[0.;3]
        && (g.determinant()-1.).abs()<0.00002
        && (g.transpose()*g-Mat3::IDENTITY).to_cols_array().into_iter().all(|v|v.abs()<0.00002)
        && b.w_axis.truncate().abs().max_element()<4.
}
// F4PHSR1's weighted guides may be genuinely affine (unlike rigid Head).
// Bevy Transform cannot store the skew. Use a proper rigid joint transform,
// and carry its exact local residual in a *per-actor* inverse bind below.
fn weighted_joint_trs(t:Mat4)->Option<Mat4>{
    let x=t.x_axis.truncate().try_normalize()?;
    let v=t.y_axis.truncate();
    let y=(v-x*x.dot(v)).try_normalize()?;
    let z=x.cross(y).try_normalize()?;
    if !(z.dot(t.z_axis.truncate())>0.){return None;}
    Some(Mat4::from_rotation_translation(Quat::from_mat3(&Mat3::from_cols(x,y,z)).normalize(),
        t.w_axis.truncate()))
}
fn rigid_local(parent:Mat4,target:Mat4)->Option<Transform> {
    let m=parent.inverse()*target;
    if !m.is_finite() || m.determinant()<=1e-8{return None;}
    let local=Transform::from_matrix(m);
    close(parent*local.to_matrix(),target,0.0002).then_some(local)
}

impl<'a> SpawnInputs<'a> {
    pub(super) fn verify(package:&'a Candidate, heads:&SourcePhaseRuntime)->Result<Self,String> {
        let data=package.fitted_spawn_inputs();
        if data.input_cohort!=package.manifest_digest{return Err("mismatched fitted/FaceGen cohort".into());}
        let doc:Basis=serde_json::from_slice(&data.frame_basis_document)
            .map_err(|_|"invalid source-worn carrier basis JSON")?;
        let basis=Mat4::from_cols_array_2d(&doc.model_basis).transpose();
        if !valid_basis(basis){return Err("wrong-scale, mirrored or sheared source-worn basis".into());}
        let native=data.startup_pose(253).ok_or("missing original bind anchor")?.map(|v|
            Mat4::from_rotation_translation(Quat::from_array([v[3],v[4],v[5],v[6]]).normalize(),
                Vec3::new(v[0],v[1],v[2]))).collect::<Vec<_>>();
        if native.len()!=NATIVE_WIDTH{return Err("wrong native skeleton order".into());}
        data.verify_f253_anchor()?;
        let head=heads.row(253.,Owner::Worn)?;
        let anchor_faces=std::array::from_fn(|i|if i==0 {row_mat(head.rigid)} else {row_mat(head.joints[i-1])});
        // The head attachment is common to the rigid descendants and the
        // weighted HeadMale slot. Never make a second interpolated ghost head.
        if !close(anchor_faces[0],anchor_faces[4],0.0001){return Err("source HeadMale and rigid eye/oral targets split at f253".into());}
        Ok(Self{data,basis,native,anchor_faces})
    }

    pub(super) fn carrier_basis(&self)->bevy::math::Affine3A {bevy::math::Affine3A::from_mat4(self.basis)}

    fn material_assets(&self, ctx:&mut ActorCtx, offsets:[Handle<Image>;3]) -> Result<[Handle<NifMaterial>;4],String> {
        let decode=|b:&[u8],srgb|Image::from_buffer(b,ImageType::Extension("png"),
            CompressedImageFormats::NONE,srgb,ImageSampler::Default,
            RenderAssetUsages::MAIN_WORLD|RenderAssetUsages::RENDER_WORLD)
            .map_err(|_|"source fitted image full decode failed".to_owned());
        let [hand,body,cuff]=[decode(&self.data.diffuse[0],true)?,decode(&self.data.diffuse[1],true)?,
            decode(&self.data.diffuse[2],true)?].map(|im|ctx.models.images.add(im));
        let [hn,cn]=[decode(&self.data.normal[0],false)?,decode(&self.data.normal[1],false)?]
            .map(|im|ctx.models.images.add(im));
        Ok([(hand,Some(hn),Some(offsets[0].clone())),(body.clone(),None,Some(offsets[1].clone())),
            (body,None,Some(offsets[2].clone())),(cuff,Some(cn),None)].map(|(d,n,t)|
            ctx.models.materials.add(NifMaterial{base:StandardMaterial{base_color_texture:Some(d),
                normal_map_texture:n,perceptual_roughness:0.7,..Default::default()},
                extension:NifSurface{facegen_offset:t,..Default::default()}})))
    }

    // No upstream or public caller is authorized to invoke this by default.
    // A private legacy-fit witness demonstrates source bone/face handles.
    // It is deliberately not the /2 Raider draw path: old full mesh 19 and
    // blue cuff 20 can never stand in for the approved closed liner.
    #[allow(dead_code)]
    pub(super) fn build_hidden_legacy_fit_witness(&self, commands:&mut Commands, world:&crate::actors::ActorWorld,
        ctx:&mut ActorCtx, observer:&Observer, worn:&[fnv_sim::FormId], look:Option<&fnv_actor::Look>) -> Result<HiddenWitness,String> {
        let appearance=world.resolve_as(fnv_sim::FormId::PLAYER_BASE.0,fnv_sim::FormId::PLAYER_REF.0,Some(worn),look)?;
        let appearance = &appearance;
        if !observer.matches_source(&self.data.input_cohort) || appearance.female || !world.facegen_enabled
            || !((appearance.race_height - 1.).abs() <= 1e-6) {
            return Err("source fitted witness requires matching actual player FaceGen cohort".into());
        }
        let mut faces=observer.prepare_actual_face(appearance,world,ctx)?;
        let offsets=skin_offsets(&self.data.tint,observer,appearance,world,ctx)?;
        let materials=self.material_assets(ctx,offsets)?;
        let mut body=Vec::new();
        // P6 is an original evaluated body; sample a real row. Apply identical
        // UV orientation to the owned atlas only; HeadMale uses original UVs.
        for (i,m) in self.data.meshes.iter().enumerate() {
            let samples=m.authored_row(504).ok_or("missing authored f253 draw")?.collect::<Vec<_>>();
            for k in 0..(if i==1 {2} else {1}) {
                let mut p=Vec::new(); let mut n=Vec::new(); let mut uv=Vec::new();
                for f in m.faces.iter().filter(|row|row[6]==k) {
                    for c in 0..3 {
                        let [x,y,z,a,b,c2]=samples[f[c] as usize];
                        p.push([x,y,z]); n.push([a,b,c2]);
                        let [u,v]=m.uv[f[c+3] as usize];
                        uv.push([u,1.-v]);
                    }
                }
                if p.is_empty(){return Err("missing original fitted material draws".into());}
                let mut mesh=Mesh::new(PrimitiveTopology::TriangleList,RenderAssetUsages::MAIN_WORLD|RenderAssetUsages::RENDER_WORLD);
                mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION,p);
                mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL,n);
                mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0,uv);
                let idx=[0,1,3][i]+k as usize;
                if idx==0 || idx==3 {mesh.generate_tangents().map_err(|_|"source fitted tangent generation failed")?;}
                body.push((mesh,materials[idx].clone()));
            }
        }
        // These poses are already frame-relative (effectively world from
        // native joint). Flat QA handles preserve those transforms exactly;
        // no copied Bethesda rig hierarchy or guessed local parents.
        let native=self.native.iter().map(|&m|rigid_local(Mat4::IDENTITY,m))
            .collect::<Option<Vec<_>>>().ok_or("source native pose cannot be represented losslessly")?;
        set_weighted_targets(&mut faces,self.anchor_faces,ctx)?;
        // A new top-level hidden root, not parented to Courier, furniture or a
        // live persistent state. Nothing installs the subsystem. No sample tag.
        let root=commands.spawn((Name::new("F4PAPORT inhibited source witness"),
            Transform::from_matrix(self.basis),Visibility::Hidden)).id();
        let native_nodes=native.into_iter().enumerate().map(|(i,local)|commands.spawn((
            Name::new(format!("source frame palette slot {i}")),local,ChildOf(root))).id()).collect();
        let draws=body.into_iter().map(|(mesh,mat)|commands.spawn((
            Mesh3d(ctx.models.meshes.add(mesh)),MeshMaterial3d::<NifMaterial>(mat),
            Transform::IDENTITY,Visibility::Inherited,ChildOf(root))).id()).collect();
        let actor=spawn_actor(commands,root,Transform::IDENTITY,&faces.skeleton,&faces.parts);
        let capture=observer.record_spawn(appearance,world,&faces.skeleton,&actor,&faces.parts,
            &faces.indices,&[true;7],faces.original,&ctx.models,None);
        if capture.is_none(){
            commands.entity(root).despawn();
            return Err("actual FNV FaceGen handle or weighted draw not verified".into());
        }
        // Keep capture as return data; do not insert CapturedFace on this owner.
        Ok(HiddenWitness{root,actor:actor.root,native_nodes,draws,_capture:capture.unwrap()})
    }
}

#[allow(dead_code)]
pub(super) struct HiddenWitness {
    root:Entity, actor:Entity, native_nodes:Vec<Entity>, draws:Vec<Entity>, _capture:CapturedFace,
}
/// Only the current player's genuine FaceGen with the original proven role
/// order and inverse binds can take the six source targets. Reuse those
/// meshes, eye/oral offsets, tint, EGM identity and the actual skeleton.
fn set_weighted_targets(faces:&mut super::f4paport_head_ecs::ActualFaceInputs,
    wanted:[Mat4;6],ctx:&mut ActorCtx)->Result<(),String> {
    // Re-express the loaded authentic face with source targets. Rigid eye
    // and mouth parts keep their stock offsets; per-actor HeadMale bind
    // correction retains each affine weighted guide exactly once.
    let order=super::f4paport_head_source_qa::JOINTS;
    let mut slots=[0usize;5];
    let mut target=std::collections::HashMap::new();
    for (i,name) in order.into_iter().enumerate() {
        let j=*faces.skeleton.by_name.get(name).ok_or("missing actual FNV FaceGen joint")?;
        slots[i]=j;
        let t=if name=="Bip01 Head" {wanted[0]} else {
            weighted_joint_trs(wanted[i+1]).ok_or("invalid original affine weighted guide")?
        };
        if target.insert(j,t).is_some(){return Err("duplicated actual FNV FaceGen joint".into());}
    }
    let s=Arc::make_mut(&mut faces.skeleton);
    let mut world_rows=Vec::with_capacity(s.locals.len());
    for i in 0..s.locals.len() {
        let parent=match s.parents[i]{Some(j)=>*world_rows.get(j).ok_or("unordered original FNV rig")?,None=>Mat4::IDENTITY};
        if let Some(t)=target.get(&i) {
            s.locals[i]=rigid_local(parent,*t).ok_or("cannot preserve original face joint parent")?;
        }
        world_rows.push(parent*s.locals[i].to_matrix());
    }
    let ib=(0..5).map(|i|{
        let a=*world_rows.get(slots[i])?;
        let want=wanted[1+i]*faces.original[i];
        let local=a.inverse()*want;
        (local.is_finite() && local.determinant()>1e-8 && close(a*local,want,0.0002)).then_some(local)
    }).collect::<Option<Vec<_>>>().ok_or("cannot retain exact affine weighted skin operators")?;
    let mut applied=false;
    for u in &mut faces.parts {
        for shape in &mut Arc::make_mut(&mut u.part).shapes{
            let Some((handle,names))=shape.skin.as_mut() else{continue;};
            if applied || !names.iter().map(String::as_str).eq(order) {
                return Err("unexpected additional or reordered source face skin".into());
            }
            let old=ctx.models.bindposes.get(&*handle).ok_or("missing live original binds")?;
            if &old[..]!=faces.original.as_slice(){return Err("live original face bind changed".into());}
            *handle=ctx.models.bindposes.add(SkinnedMeshInverseBindposes::from(ib.clone()));
            applied=true;
        }
    }
    if !applied{return Err("missing live actual HeadMale skin".into());}
    Ok(())
}

/// An actual candidate draw cohort assembled with the new meshes and real
/// player FaceGen. Starts fully hidden; unlike the old witness it never loads
/// meshes 19/20, and never adds a cached head, teeth, eye or Pip-Boy draw.
#[allow(dead_code)]
pub(super) struct ClosedRaiderStage {
    pub root:Entity,
    pub actor:Entity,
    pub body:[super::f4paport_source_presenter::PinnedBody;2],
}
#[allow(dead_code,clippy::too_many_arguments)]
pub(super) fn stage_closed_raider(
    commands:&mut Commands, ctx:&mut ActorCtx, world:&crate::actors::ActorWorld,
    observer:&Observer, package:&Candidate, worn:&[fnv_sim::FormId], look:Option<&fnv_actor::Look>,
    time:f32, local_pose:Transform, drawn:[Mesh;2], targets:[Mat4;6],
)->Result<ClosedRaiderStage,String> {
    use super::f4paport_source_presenter_rules::{Owner,Slot};
    if Owner::at(time)!=Some(Owner::Worn)
        || !observer.matches_source(&package.manifest_digest)
        || package.continuous_source_head().is_none(){
        return Err("closed Raider stage refused wrong phase or source identity".into());
    }
    let appearance=world.resolve_as(fnv_sim::FormId::PLAYER_BASE.0,fnv_sim::FormId::PLAYER_REF.0,Some(worn),look)?;
    if !((appearance.race_height-1.).abs()<=1e-6){
        return Err("closed source renderer requires the verified unit-height carrier".into());
    }
    let mut faces=observer.prepare_actual_face(&appearance,world,ctx)?;
    set_weighted_targets(&mut faces,targets,ctx)?;
    let [hand_offset,..]=skin_offsets(&package.fitted_spawn_inputs().tint,observer,&appearance,world,ctx)?;
    let hands=super::f4paport_source_raider_draw::hand_material(package,&mut ctx.models,hand_offset)?;
    let liner=super::f4paport_source_raider_draw::material(package,&mut ctx.models)?;
    let root=commands.spawn((Name::new("F4PAPORT isolated Raider candidate"),local_pose,Visibility::Hidden)).id();
    let actor=spawn_actor(commands,root,Transform::IDENTITY,&faces.skeleton,&faces.parts);
    let Some(capture)=observer.record_spawn(&appearance,world,&faces.skeleton,&actor,&faces.parts,
        &faces.indices,&[true;7],faces.original,&ctx.models,None) else{
        commands.entity(root).despawn();
        return Err("closed Raider did not produce exactly the original live Courier face".into());
    };
    commands.entity(actor.root).insert(capture);
    let slots=[Slot(18,0),Slot(fnv_install::fo4_port::source_contract::raider::PRESENTATION_SLOT,0)];
    let mut items=drawn.into_iter().zip([hands,liner]).zip(slots);
    let body=std::array::from_fn(|_|{
        let ((m,material),slot)=items.next().expect("fixed two-element Raider draw roster");
        let mesh=ctx.models.meshes.add(m);
        let entity=commands.spawn((Mesh3d(mesh.clone()),MeshMaterial3d::<NifMaterial>(material.clone()),
            Transform::IDENTITY,Visibility::Inherited,ChildOf(actor.root))).id();
        super::f4paport_source_presenter::PinnedBody{slot,entity,mesh,material}
    });
    Ok(ClosedRaiderStage{root,actor:actor.root,body})
}

pub(super) fn skin_offsets(tint:&[Vec<u8>;3], observer:&Observer,a:&Appearance,
    world:&crate::actors::ActorWorld,ctx:&mut ActorCtx)->Result<[Handle<Image>;3],String>{
    let fgts=a.skin_fgts(world.race_facegen).ok_or("missing actual player skin FaceGen coefficients")?;
    let body=r"meshes\characters\_male\upperbodyhumanmale.egt";
    let hands=r"meshes\characters\_male\lefthandmale.egt";
    if a.body_egt.as_deref().is_none_or(|x|fnv_vfs::normalize(x)!=body)
        || a.body_texture.as_deref().map(fnv_vfs::texture_path).as_deref()!=Some(r"textures\characters\male\upperbodymale.dds")
        || a.hand_texture.as_deref().map(fnv_vfs::texture_path).as_deref()!=Some(r"textures\characters\male\handmale.dds") {
        return Err("actual FNV skin atlas does not match the source UV fixture".into());
    }
    let calculate=|path,expected|->Result<Image,String>{
        let raw=observer.original_asset(&ctx.models,path,2<<20).ok_or("missing active original body EGT")?;
        if fnv_util::sha256::hex(&raw)!=expected {return Err("source EGT identity changed".into());}
        let egt=Egt::parse(&raw).map_err(|_|"bad original body EGT")?;
        crate::facegen::make_offset(&egt,&fgts).map_err(|_|"actual fitted body FaceGen tint could not be calculated".into())
    };
    let h=calculate(hands,"6b4cbc529584063aceea14eff48084989d3da13678719f21d05c843227825ef9")?;
    let b=calculate(body,"385bebfd87e9bdd842198b0b6d08ada1f0a74f1c70b6cb253d34dbc3a38b6b95")?;
    let project=|i:usize,s:&Image|f4paport_v2_tint::project_owned(s,&tint[i],i)
        .ok_or_else(||"source fitted offset texture invalid".to_owned());
    Ok([project(0,&h)?,project(1,&b)?,project(2,&b)?].map(|im|ctx.models.images.add(im)))
}
