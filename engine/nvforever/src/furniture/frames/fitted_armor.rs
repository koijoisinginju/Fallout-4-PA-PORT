//! Draw projection for the real /3 inventory, not an owner or alternate asset lane.
use super::{armor_ownership,live,visible,Furnishings,InstalledCatalog,Managed,PlayerUse};
use crate::object_anims::GroupRig;
use bevy::{camera::visibility::{DynamicSkinnedMeshBounds,RenderLayers},diagnostic::FrameCount,light::NotShadowCaster,
    mesh::skinning::SkinnedMesh,prelude::*};
use fnv_sim::{forms::ItemKind,FormId};
use nvf_assets::model::{ModelCtx,Rig};
use crate::tesla_fx::{self, DrawMaterial, TeslaMaterial};
use nvf_play::{RefNodes,RefVisual,RenderCell,script::ScriptState,sim::SimState};
use nvf_assets::anim_play::Playing;
use crate::player_body::{CommittedFrameArticulation,f4paport_source_handoff_rules::Phase};
use std::collections::{BTreeMap,BTreeSet};

use crate::world::checked_armor_catalog::PARK_BIND_CARRIER as CARRIER;

// Exact positive-weight parked donor roster from CHECKED-BONES.json. Three
// case differences are deliberate aliases from the actual managed skeleton.
fn carrier_joint(donor:&str)->Option<String> {
    let suffix=match donor {
        "HEAD"=>"Head","SPINE1"=>"Spine1","SPINE2"=>"Spine2",
        "Back_Armor"|"Chest"|"Helmet_Armor"|"LArm_ForeArm1"|"LArm_ForeArm_Armor"|
        "LArm_UpperArm"|"LArm_UpperArm_Armor"|"LLeg_Calf"|"LLeg_Calf_Armor1"|
        "LLeg_Calf_Armor2"|"LLeg_Foot"|"LLeg_Thigh"|"LLeg_Thigh_Armor"|"LLeg_Toe1"|
        "L_Pauldron"|"Pauldron_Armor"|"Pelvis"|"Pelvis_Armor"|"RArm_ForeArm1"|
        "RArm_ForeArm_Armor"|"RArm_UpperArm"|"RArm_UpperArm_Armor"|"RLeg_Calf"|
        "RLeg_Calf_Armor1"|"RLeg_Calf_Armor2"|"RLeg_Foot"|"RLeg_Thigh"|
        "RLeg_Thigh_Armor"|"RLeg_Toe1"|"R_Pauldron"|"Tank_Armor"=>donor,
        _=>return None,
    };
    Some(format!("T45_{suffix}"))
}

#[derive(Clone,Debug,PartialEq,Eq)]
struct Part {slot:usize, id:u64, mesh:String, sha:String, roles:Vec<String>}
#[derive(Clone,Debug,PartialEq,Eq)]
struct Stamp {root:Entity, frame:u32, epoch:u64, revision:u64, parts:Vec<Part>}
#[derive(Component)]
pub(crate) struct FittedDraw {root:Entity,instance:u64}

#[derive(Default)]
pub(crate) struct Fitted { frames:BTreeMap<u32,FittedFrame> }
#[derive(Default)]
struct FittedFrame {
    active:Option<(Stamp,RenderLayers,Vec<Entity>)>,
    // Asset file immutable under the same mount. Never reuse this proof for
    // a different runtime carrier root or a different VFS path.
    carrier:Option<(Entity,String)>,
    source:Option<(u64,String,u64,Vec<Part>)>,
}

fn same_local(a:&Transform,b:&Transform)->bool {
    a.translation.is_finite() && a.scale.is_finite() && a.rotation.is_finite()
        && b.translation.is_finite() && b.scale.is_finite() && b.rotation.is_finite()
        && a.scale.min_element()>0. && b.scale.min_element()>0.
        && (a.rotation.length_squared()-1.).abs()<0.00002
        && (a.translation-b.translation).length()<0.001
        && (a.scale-b.scale).abs().max_element()<0.00001
        && (1.-a.rotation.dot(b.rotation).abs()).abs()<0.000001
}
fn rig_rest(rig:&Rig, mut i:usize)->Option<Mat4> {
    let mut out=Mat4::IDENTITY;
    for _ in 0..32 {
        if i==0 {return (out.is_finite()&&out.determinant()>1e-8).then_some(out);}
        let n=rig.nodes.get(i)?;
        out=n.local.to_matrix()*out;
        let p=n.parent.unwrap_or(0);
        if p>=i {return None;}
        i=p;
    }
    None
}
// The bind matrix is immutable. The *entities* are the mechanical rig's
// own current, already-propagated joints, never a new/rest-only skeleton.
fn carrier_palette(
    root:Entity, rig:&GroupRig, refs:&RefNodes, parents:&Query<&ChildOf>, poses:&Query<&Transform>,
    globals:&Query<&GlobalTransform>,
)->Option<BTreeMap<String,(Entity,Mat4)>> {
    let nodes=rig.model().rig.as_ref()?;
    let mut joints=BTreeMap::new();
    let mut seen=BTreeSet::new();
    for (i,n) in nodes.nodes.iter().enumerate().skip(1) {
        let Some(name)=n.name.as_deref().filter(|p|p.starts_with("T45_")) else {continue;};
        let e=rig.node(name)?;
        if e==root || refs.nodes.get(name).copied()!=Some(e) || !seen.insert(e) {return None;}
        let p=n.parent.unwrap_or(0);
        if p>=i {return None;}
        let parent=if p==0 {root} else {rig.node(nodes.nodes.get(p)?.name.as_deref()?)?};
        if parents.get(e).ok()?.parent()!=parent {return None;}
        let parent_world=globals.get(parent).ok()?.to_matrix();
        let local=poses.get(e).ok()?.to_matrix();
        let drawn=globals.get(e).ok()?.to_matrix();
        // Validate the live render hierarchy, not equality to the bind pose.
        if ![local,drawn,parent_world].iter().all(|m|m.is_finite()&&m.determinant()>1e-10)
            || !same_world(parent_world*local,drawn) {return None;}
        if p>0 && !nodes.nodes[p].name.as_deref().is_some_and(|p|joints.contains_key(p)) {return None;}
        if joints.insert(name.to_owned(),(e,rig_rest(nodes,i)?)).is_some() {return None;}
    }
    (!joints.is_empty()).then_some(joints)
}
fn skin_rebase(native:Mat4,donor:Mat4,inverse:Mat4)->Option<Mat4> {
    if ![native,donor,inverse].iter().all(|m|m.is_finite()&&m.determinant()>1e-8) {return None;}
    let corrected=native.inverse()*donor*inverse;
    (corrected.is_finite()&&corrected.determinant()>1e-8).then_some(corrected)
}
// Preserve the original NiSkinData and the live furniture curve:
// current furniture global * (FO4 furniture ref^-1 * FO4 wearable ref) * source inverse.
fn mounted_inverse(mount:Mat4,inverse:Mat4)->Option<Mat4> {
    let corrected=mount*inverse;
    (inverse.is_finite()&&inverse.determinant()>1e-8
        && corrected.is_finite()&&corrected.determinant()>1e-8).then_some(corrected)
}
fn same_world(a:Mat4,b:Mat4)->bool {
    a.is_finite()&&b.is_finite()
        && a.x_axis.abs_diff_eq(b.x_axis,0.00002)
        && a.y_axis.abs_diff_eq(b.y_axis,0.00002)
        && a.z_axis.abs_diff_eq(b.z_axis,0.00002)
        // FNV world coordinates around this frame are above 65536.
        && a.w_axis.abs_diff_eq(b.w_axis,0.04)
}
fn in_tree(parents:&Query<&ChildOf>, mut draw:Entity, root:Entity)->bool {
    for _ in 0..32 {
        if draw==root {return true;}
        let Ok(parent)=parents.get(draw) else {return false;};
        draw=parent.parent();
    }
    false
}
fn matches_native_clock(name:&str, expected:&str, exact_seconds:f32, start:f32, stop:f32, time:f32)->bool {
    name.eq_ignore_ascii_case(expected) && exact_seconds.is_finite() && exact_seconds>=0.
        && start.is_finite() && stop.is_finite() && stop>=start && time.is_finite()
        && ((start+exact_seconds).clamp(start,stop)-time).abs()<=0.0002
}
type Draw=(Handle<Mesh>,DrawMaterial,SkinnedMesh);
fn prepare(
    models:&mut ModelCtx,p:&Part,palette:&BTreeMap<String,(Entity,Mat4)>,
    mounts:Option<&BTreeMap<String,Mat4>>,
    mut tesla: Option<&mut Assets<TeslaMaterial>>,
)->Option<Vec<Draw>> {
    let bytes=models.data.vfs.read_at_most(&p.mesh,32<<20,32<<20)?.ok()?;
    if fnv_util::sha256::hex(&bytes)!=p.sha {return None;}
    let model=models.fitted_armor_model(&p.mesh,&p.sha,&bytes,&p.roles)?;
    let rig=model.rig.as_ref()?;
    if rig.nodes.first()?.name.as_deref()!=Some("F4PAPORT_Armor")
        || rig.idle.is_some()||rig.door.is_some()||rig.effect.is_some()||!rig.groups.is_empty()
        || rig.shapes.is_empty()
    {return None;}
    let mut out=Vec::with_capacity(rig.shapes.len());
    for shape in &rig.shapes {
        let node=rig.nodes.get(shape.node)?;
        if node.parent!=Some(0) || node.hidden || !same_local(&node.local,&Transform::IDENTITY)
            || shape.animated || shape.morph.is_some()
        {return None;}
        let Some(mat)=tesla_fx::material(models,tesla.as_deref_mut(),&p.mesh,&p.roles,shape)? else {continue;};
        let (binds,indices)=shape.skin.as_ref()?;
        let inverse=models.bindposes.get(binds)?;
        if inverse.len()!=indices.len()||indices.is_empty() {return None;}
        let mut joints=Vec::with_capacity(indices.len());
        let mut corrected=Vec::with_capacity(indices.len());
        for (&ix,&inverse) in indices.iter().zip(inverse.iter()) {
            let n=rig.nodes.get(ix)?;
            if n.parent!=Some(0) {return None;}
            let bone=n.name.as_deref()?;
            let (entity,native)=*palette.get(&carrier_joint(bone)?)?;
            if joints.contains(&entity) {return None;}
            joints.push(entity);
            corrected.push(if let Some(mounts)=mounts {
                mounted_inverse(*mounts.get(&bone.to_ascii_lowercase())?,inverse)?
            } else {
                // Byte-compatible behavior for the previous authenticated /3 package only.
                skin_rebase(native,rig_rest(rig,ix)?,inverse)?
            });
        }
        out.push((shape.mesh.clone(),mat,SkinnedMesh {
            inverse_bindposes:models.bindposes.add(corrected),joints,
        }));
    }
    Some(out)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    mut cmds:Commands, mut cache:Local<Fitted>,
    (catalog,sim,usage,script,tick):(Res<InstalledCatalog>,Res<SimState>,Res<PlayerUse>,
        Option<Res<ScriptState>>,Res<FrameCount>),
    (f,articulation):(Option<Res<Furnishings>>,Option<Res<CommittedFrameArticulation>>),
    cells:Query<&RenderCell>,
    roots:Query<(Entity,&Managed,&RefNodes,&RefVisual,&GroupRig,&Visibility,Option<&Playing>)>,
    original:Query<(Entity,&RefVisual,&Visibility,Option<&RenderLayers>),With<crate::console_toggles::F4paMechanicalDraw>>,
    (parents,poses,globals,draws):(Query<&ChildOf>,Query<&Transform>,Query<&GlobalTransform>,Query<(&FittedDraw,&ChildOf)>),
    mut models:ModelCtx,
    mut tesla: Option<ResMut<Assets<TeslaMaterial>>>,
) {
    // Parked siblings and the worn/transition frame retain separate draw state.
    // Include old cached IDs so disappearance/unload retires their own children.
    let mut ids:BTreeSet<_>=roots.iter().map(|(_,m,..)|m.id).collect();
    ids.extend(cache.frames.keys().copied());
    for reference in ids {
      let entry=cache.frames.entry(reference).or_default();
      let prepared=(|| {
        let f=f.as_deref()?;
        let rt=script.as_deref()?.rt.as_ref()?;
        let frame_key=armor_ownership::key_for_reference(&catalog.registry,reference)?;
        let (resolved,checked_base,_)=armor_ownership::resolve_key(&catalog.registry,frame_key)?;
        let id=FormId(reference);
        let (base,anchor)=live(f,&sim,reference)?;
        let epoch=sim.world.created_epoch();
        if resolved!=reference || base.0!=checked_base
            || !armor_ownership::world_has_frame(&sim.world,reference,checked_base)
        {return None;}
        let mut matched=roots.iter().filter(|(_,m,..)|m.id==id.0);
        let (root,m,nodes,visual,group,vis,playing)=matched.next()?;
        if matched.next().is_some()||m.epoch!=epoch||!m.ready
            ||visual.0!=id.0||nodes.reference!=id.0||group.form_id!=id.0
            ||*vis==Visibility::Hidden||parents.get(root).is_ok()
            ||!crate::fo4_port::is_t45_frame(group.source())
        {return None;}
        let clock=usage.source_draw_clock(tick.0).filter(|(stamp,_,_,_)|stamp.frame==id.0);
        if m.in_use {
            let (stamp,phase,_,_)=clock?;
            let proof=articulation.as_deref()?;
            if (proof.stamp,proof.phase,proof.root)!=(stamp,phase,root) {return None;}
            let (requested, sample)=match phase{
                Phase::Entry(_)=>("Forward",usage.power_armor_entry_clock()?),
                Phase::Exit(_)=>("Backward",usage.power_armor_exit_clock()?),
                Phase::Worn=>return None, // exclusively the existing Worn renderer
            };
            let k=playing?;
            if sample.0!=id.0 || k.source!=group.source()
                || !matches_native_clock(&k.name,requested,sample.1,k.start,k.stop,k.sequence_time()) {return None;}
        } else {
            // Render ownership is narrower than physics/interactions but does not
            // require a collider or a rest pose. asked() is historical until reset;
            // Backward can remain there after a completely successful Exit.
            if clock.is_some()||m.last!=anchor||!visible(&sim,id,anchor,&cells)
                ||!same_local(poses.get(root).ok()?,&anchor.render())
                ||f.users.get(&id.0).is_some_and(|u|!u.is_empty())
                ||rt.game.furniture_used_by_other(FormId::PLAYER_REF,id)
            {return None;}
        }
        let root_world=*globals.get(root).ok()?;
        if !root_world.to_matrix().is_finite()
            ||!same_world(root_world.to_matrix(),poses.get(root).ok()?.to_matrix()) {return None;}
        // The original named mechanical skinned surface, not its 3P Worn
        // CPU clone: the clone is never written with RefVisual.
        let mut originals=original.iter().filter(|(e,v,_,_)|v.0==id.0&&in_tree(&parents,*e,root));
        let (_,_,carrier_vis,carrier_layers)=originals.next()?;
        if originals.next().is_some()||*carrier_vis==Visibility::Hidden {return None;}
        let layers=carrier_layers.cloned().unwrap_or_default();
        if entry.carrier.as_ref().is_none_or(|(r,path)|*r!=root||path!=group.source()) {
            let bytes=models.data.vfs.read_at_most(group.source(),16<<20,16<<20)?.ok()?;
            if fnv_util::sha256::hex(&bytes)!=CARRIER {return None;}
            entry.carrier=Some((root,group.source().into()));
        }
        let raw=sim.world.frame_inventory()?;
        if catalog.registry.selection_check().is_err() {return None;}
        if entry.source.as_ref().is_none_or(|(e,text,_,_)|*e!=epoch||text!=raw) {
            let checked=armor_ownership::stage(raw.as_bytes(),&catalog.registry,&sim.world).ok()?.into_owned();
            let f=checked.frames.iter().find(|o|o.local_ref==frame_key)?;
            let mut parts=Vec::new();
            for (slot,p) in f.slots.iter().enumerate().filter_map(|(i,p)|Some((i,p.as_ref()?))) {
                let d=catalog.registry.definition(&p.definition)?;
                parts.push(Part {slot,id:p.id,mesh:d.mesh_role.clone(),sha:d.mesh_sha.clone(),roles:d.texture_roles.clone()});
            }
            entry.source=Some((epoch,raw.into(),f.revision,parts));
        }
        let (_,_,revision,parts)=entry.source.as_ref()?;
        let mut observed=Vec::with_capacity(parts.len());
        for part in parts {
            // Rerun the native inert-armor check even when the typed ledger
            // bytes are unchanged: an active script override invalidates it.
            let d=catalog.registry.by_mesh(&part.mesh,&part.sha)?;
            let form=sim.forms.get(d.native)?;
            let item=sim.forms.item(d.native)?;
            if form.sig!=*b"ARMO"||form.script.is_some()||sim.world.item_override(d.native).is_some()
                ||sim.world.effective_slots(d.native)!=Some(0)||item.kind!=ItemKind::Armor
                ||!item.non_playable||!item.power_armor||item.slots!=Some(0)
            {return None;}
            observed.push(part.clone());
        }
        let palette=carrier_palette(root,group,nodes,&parents,&poses,&globals)?;
        Some((Stamp {root,frame:id.0,epoch,revision:*revision,parts:observed},palette,root_world,layers))
    })();
    let matches=|root:Entity,x:Entity|draws.get(x).is_ok_and(|(d,p)|d.root==root&&d.instance>0&&p.parent()==root);
    if let Some((last,old_layers,drawn))=&mut entry.active {
        if let Some((_,_,_,layers))=prepared.as_ref().filter(|(now,_,_,_)|now==&*last) {
            if drawn.iter().all(|&e|matches(last.root,e)){
                if &*old_layers!=layers {
                    for &e in drawn.iter(){cmds.entity(e).insert(layers.clone());}
                    *old_layers=layers.clone();
                }
                continue;
            }
        }
        for &e in drawn.iter() {if matches(last.root,e){cmds.entity(e).try_despawn();}}
        entry.active=None;
    }
    let Some((stamp,palette,root_world,layers))=prepared else {continue;};
    let mut entities=Vec::new();
    for p in &stamp.parts {
        let Some(shapes)=prepare(&mut models,p,&palette,catalog.registry.park_binds(),tesla.as_deref_mut()) else {
            warn!("F4PAPORT fitted slot {} instance {} refused validated articulated drawing: {}",p.slot,p.id,p.mesh);
            continue;
        };
        for (mesh,mat,skin) in shapes {
            let mut entity=cmds.spawn((FittedDraw {root:stamp.root,instance:p.id},ChildOf(stamp.root),
                Transform::IDENTITY,root_world,Visibility::Inherited,layers.clone(),
                Mesh3d(mesh),skin,DynamicSkinnedMeshBounds,NotShadowCaster));
            match mat {
                DrawMaterial::Nif(h)=>{entity.insert(MeshMaterial3d(h));}
                DrawMaterial::Tesla(h)=>{entity.insert(MeshMaterial3d(h));}
            }
            entities.push(entity.id());
        }
    }
    entry.active=Some((stamp,layers,entities));
    }
    cache.frames.retain(|_,entry|entry.active.is_some());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_group_clock_never_admits_a_stale_or_wrong_sequence() {
        assert!(matches_native_clock("Forward","Forward",0.25,2.,6.,2.25));
        assert!(matches_native_clock("backward","Backward",7.,2.,6.,6.));
        assert!(!matches_native_clock("Forward","Backward",0.25,2.,6.,2.25));
        assert!(!matches_native_clock("Backward","Backward",0.25,2.,6.,2.24));
        assert!(!matches_native_clock("Backward","Backward",f32::NAN,2.,6.,2.25));
    }
    #[test]
    fn mounted_bind_keeps_live_carrier_motion() {
        let live=Mat4::from_translation(Vec3::new(3.,4.,5.));
        let mount=Mat4::from_rotation_z(0.04);
        let inverse=Mat4::from_translation(Vec3::new(-2.,1.,0.));
        let actual=live*mounted_inverse(mount,inverse).unwrap();
        assert!(actual.abs_diff_eq(live*mount*inverse,1e-6));
        assert!(!actual.abs_diff_eq(mount*inverse,1e-6));
        assert!(mounted_inverse(mount,Mat4::ZERO).is_none());
    }
    #[test]
    fn exact_physical_aliases_and_root_space_rebase() {
        assert_eq!(carrier_joint("HEAD").as_deref(),Some("T45_Head"));
        assert_eq!(carrier_joint("LArm_ForeArm1").as_deref(),Some("T45_LArm_ForeArm1"));
        assert_eq!(carrier_joint("RLeg_Calf_Armor1").as_deref(),Some("T45_RLeg_Calf_Armor1"));
        assert!(carrier_joint("LArm_ForeArm2").is_none());
        let n=Mat4::from_translation(Vec3::new(3.,4.,5.));
        let a=Mat4::from_rotation_z(0.3);
        let r=Mat4::from_translation(Vec3::new(-2.,1.,0.));
        assert!((n*skin_rebase(n,a,r).unwrap()).abs_diff_eq(a*r,1e-6));
        assert!(skin_rebase(Mat4::ZERO,a,r).is_none());
    }
}

// Closed worn parts consume only the published, committed native Worn surface
// clock. No fitted draw is placed on the parked rig or on a first-person body.
#[derive(Component)]
pub(crate) struct WornGuide;
#[derive(Component)]
pub(crate) struct WornDraw;
#[derive(Default)]
pub(crate) struct WornFitted {
    active:Option<(Entity,u64,u64,String,Vec<(Entity,String)>,Vec<Entity>)>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_worn(
    mut cmds:Commands,mut cache:Local<WornFitted>,mut models:ModelCtx,
    mut tesla: Option<ResMut<Assets<TeslaMaterial>>>,
    (catalog,sim,control,usage,tick):(Option<Res<InstalledCatalog>>,Res<SimState>,
        Res<nvf_play::control::PlayerControl>,Res<PlayerUse>,Res<bevy::diagnostic::FrameCount>),
    committed:Option<Res<crate::player_body::CommittedArmorWear>>,
    roots:Query<(&Managed,&RefVisual,&GlobalTransform,&Visibility),Without<WornGuide>>,
    mut guides:Query<(&mut GlobalTransform,&ChildOf),With<WornGuide>>,
    drawn:Query<(&ChildOf, &WornDraw)>,
) {
    fn retire(cmds:&mut Commands,entities:Vec<Entity>,guides:Vec<(Entity,String)>) {
        for e in entities.into_iter().chain(guides.into_iter().map(|(e,_)|e)) {
            cmds.entity(e).try_despawn();
        }
    }
    let allowed=(|| {
        let c=committed.as_deref()?;
        let a=catalog.as_deref()?;
        let (stamp,phase,closed,_)=usage.source_draw_clock(tick.0)?;
        if !control.third_person_view()||(closed&&!c.startup)||!matches!(phase,Phase::Worn)
            || c.tick!=stamp.tick||c.serial!=u64::from(stamp.serial)||c.frame!=stamp.frame
            || a.registry.selection_check().is_err()
        {return None;}
        let (m,v,world,vis)=roots.get(c.root).ok()?;
        let epoch=sim.world.created_epoch();
        if m.id!=c.frame||m.epoch!=epoch||!m.in_use||!m.ready||v.0!=c.frame
            ||*vis==Visibility::Hidden||!world.to_matrix().is_finite()
        {return None;}
        let local=armor_ownership::key_for_reference(&a.registry,c.frame)?;
        let (resolved,base,_)=armor_ownership::resolve_key(&a.registry,local)?;
        if resolved!=c.frame || !armor_ownership::world_has_frame(&sim.world,c.frame,base) {return None;}
        let raw=sim.world.frame_inventory()?;
        Some((c,a,raw,epoch,local,world.to_matrix()))
    })();
    let Some((commit,a,raw,epoch,local,world))=allowed else {
        if let Some((_,_,_,_,old,draw))=cache.active.take(){retire(&mut cmds,draw,old);}
        return;
    };
    let matrix=|n:&str| -> Option<GlobalTransform> {
        let p=world* *commit.palette.get(n)?;
        (p.is_finite()&&p.determinant()>1e-8).then(||GlobalTransform::from(p))
    };
    if let Some((r,e,s,body,current,entities))=&cache.active {
        if (*r,*e,*s,body.as_str())==(commit.root,epoch,commit.serial,raw)
            && entities.iter().all(|&x|drawn.get(x).is_ok_and(|(c,_)|c.parent()==commit.root))
        {
            let candidate=current.iter().map(|(e,n)| matrix(n).map(|m|(*e,m))).collect::<Option<Vec<_>>>();
            if let Some(candidate)=candidate.filter(|q|q.iter().all(|&(e,_)|
                guides.get(e).is_ok_and(|(_,p)|p.parent()==commit.root))) {
                for (e,m) in candidate {
                    if let Ok((mut x,_))=guides.get_mut(e){*x=m;}
                }
                return;
            }
        }
    }
    if let Some((_,_,_,_,old,draw))=cache.active.take(){retire(&mut cmds,draw,old);}
    let Some(snapshot)=armor_ownership::stage(raw.as_bytes(),&a.registry,&sim.world).ok().map(|s|s.into_owned())
    else {return;};
    let Some(frame)=snapshot.frames.iter().find(|x|x.local_ref==local) else {return;};
    let mut owned_guides=Vec::new();
    let mut entities=Vec::new();
    for (slot,p) in frame.slots.iter().enumerate().filter_map(|(i,p)|Some((i,p.as_ref()?))) {
        let setup=(|| {
            let d=a.registry.definition(&p.definition)?;
            let f=sim.forms.get(d.native)?;
            let item=sim.forms.item(d.native)?;
            if f.sig!=*b"ARMO"||f.script.is_some()||sim.world.item_override(d.native).is_some()
                ||sim.world.effective_slots(d.native)!=Some(0)||item.kind!=ItemKind::Armor
                ||!item.non_playable||!item.power_armor||item.slots!=Some(0)
            {return None;}
            let raw=models.data.vfs.read_at_most(&d.mesh_role,32<<20,32<<20)?.ok()?;
            if fnv_util::sha256::hex(&raw)!=d.mesh_sha {return None;}
            let m=models.fitted_armor_model(&d.mesh_role,&d.mesh_sha,&raw,&d.texture_roles)?;
            let rig=m.rig.as_ref()?;
            if rig.nodes.first()?.name.as_deref()!=Some("F4PAPORT_Armor")||rig.idle.is_some()
                ||rig.door.is_some()||rig.effect.is_some()||!rig.groups.is_empty()
            {return None;}
            let mut ready=Vec::new();
            for shape in &rig.shapes {
                let Some(mat)=tesla_fx::material(&mut models,tesla.as_deref_mut(),&d.mesh_role,&d.texture_roles,shape)? else {continue;};
                let node=rig.nodes.get(shape.node)?;
                let (inverse,indices)=shape.skin.as_ref()?;
                if shape.animated||shape.morph.is_some()||node.parent!=Some(0)||node.hidden
                    ||!same_local(&node.local,&Transform::IDENTITY)||indices.is_empty()
                    ||models.bindposes.get(inverse)?.len()!=indices.len()
                    ||models.bindposes.get(inverse)?.iter().any(|m|!m.is_finite()||m.determinant()<=1e-8)
                {return None;}
                let joints=indices.iter().map(|&i| {
                    let n=rig.nodes.get(i)?;
                    let name=n.name.as_deref()?;
                    if n.parent!=Some(0)||carrier_joint(name).is_none(){return None;}
                    let name=name.to_ascii_lowercase();
                    let transform=matrix(&name)?;
                    Some((name,transform))
                }).collect::<Option<Vec<_>>>()?;
                // Every named weighted lane in this shape must resolve on
                // the same current, committed Worn palette; no parent guess.
                if joints.iter().map(|(n,_)|n).collect::<BTreeSet<_>>().len()!=joints.len(){return None;}
                ready.push((shape.mesh.clone(),mat,inverse.clone(),joints));
            }
            (!ready.is_empty()).then_some(ready)
        })();
        let Some(ready)=setup else {
            warn!("F4PAPORT Worn fitted slot {slot} instance {} refused incomplete draw/pose",p.id);
            continue;
        };
        for (mesh,material,inverse,joint_mats) in ready {
            let mut joint_entities=Vec::with_capacity(joint_mats.len());
            for (name,m) in joint_mats {
                let e=cmds.spawn((WornGuide,ChildOf(commit.root),Transform::IDENTITY,m)).id();
                owned_guides.push((e,name));
                joint_entities.push(e);
            }
            let mut entity=cmds.spawn((WornDraw,ChildOf(commit.root),Transform::IDENTITY,GlobalTransform::from(world),
                Visibility::Inherited,commit.layers.clone(),Mesh3d(mesh),
                SkinnedMesh {inverse_bindposes:inverse,joints:joint_entities},DynamicSkinnedMeshBounds,NotShadowCaster));
            match material {
                DrawMaterial::Nif(h)=>{entity.insert(MeshMaterial3d(h));}
                DrawMaterial::Tesla(h)=>{entity.insert(MeshMaterial3d(h));}
            }
            entities.push(entity.id());
        }
    }
    cache.active=Some((commit.root,epoch,commit.serial,raw.into(),owned_guides,entities));
}
