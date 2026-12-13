//! Optional third-person local v2 vertical test. Existing draw policy remains
//! authoritative; a complete sampled group replaces only its matched native slots.
use super::{PlayerBody, f4paport_v2_cache::{self, Cache, CachedShape},
    f4paport_v2_render_mesh::{put_in_actor_space, stage_pose, RenderTopology},
    f4paport_v2_worn_skin,f4paport_v2_tint};
use bevy::{asset::RenderAssetUsages, camera::visibility::{NoFrustumCulling,RenderLayers},
    mesh::PrimitiveTopology, prelude::*};
use nvf_assets::NifMaterial;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Role { Transition, Worn }
#[derive(Component)]
pub(super) struct LocalV2Draw;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PlaybackPhase { Entry, Exit, Worn }
impl PlaybackPhase {
    fn role(self) -> Role {
        match self { Self::Entry | Self::Exit => Role::Transition, Self::Worn => Role::Worn }
    }
}
struct Slot {
    asset:String, role:Role, shape: &'static CachedShape, entity: Entity, mesh: Handle<Mesh>, policy: Entity,
    originals: Vec<Entity>, topo: RenderTopology, reverse: RenderTopology, tangent: bool,
}
#[derive(Component)]
pub(super) struct Mount { cache:&'static Cache, slots:Vec<Slot> }
#[derive(Resource, Default)]
pub(super) struct LocalOverride { stock:Vec<(Entity,Visibility)>, proxy:Vec<Entity>, reported:HashSet<(PlaybackPhase,&'static str)>,
    pub(super) head_target: Option<(Entity,bevy::math::Affine3A)>,
}

pub(super) struct NativeDraw<'a> {
    pub(super) e:Entity, pub(super) model:&'a str, pub(super) name:&'a str,
    pub(super) n:usize, pub(super) head:bool,
}
const BARE:[(&str,&str,usize);4]=[
    (r"meshes\characters\_male\upperbody.nif","Arms:0",602),
    (r"meshes\characters\_male\upperbody.nif","Arms:1",650),
    (r"meshes\characters\_male\lefthand.nif","LeftHand:0",780),
    (r"meshes\characters\_male\righthand.nif","RightHand:0",780),
];
fn all_bare(draw:&[NativeDraw<'_>],i:usize)->Vec<Entity> {
    let pick=|model:&str,name:&str,n:usize| -> Vec<Entity> {
        draw.iter().filter(|d| d.n==n && d.name.eq_ignore_ascii_case(name)
            && fnv_vfs::normalize(d.model).eq_ignore_ascii_case(model)).map(|d|d.e).collect()
    };
    let (model,name,n)=BARE[i];
    let exact=pick(model,name,n);
    if i!=2 || !exact.is_empty() { return exact; }
    // Vanilla Pip-Boy glove is a two-piece substitute for this exact bare male hand.
    // Do not match other gloves or the separate Pip-Boy item/model by name substring.
    let glove=r"meshes\characters\_male\lefthandpipboyglove.nif";
    let mut a=pick(glove,"LeftHandPipBoyGlove:0",508);
    let b=pick(glove,"LeftHandPipBoyGlove:1",524);
    if a.is_empty() || b.is_empty() { return Vec::new(); }
    a.extend(b);
    a
}
fn face(draw:&[NativeDraw<'_>], asset:&CachedShape)->Vec<Entity> {
    draw.iter().filter(|d|d.head && d.n==asset.doc.vertex_count
        && d.name.eq_ignore_ascii_case(&asset.doc.asset_id)).map(|d|d.e).collect()
}
fn asset(cache:&'static Cache, key:&str)->Option<&'static CachedShape>{cache.shapes.get(key)}
fn native_for(id:&str,draw:&[NativeDraw<'_>],bare:&[Vec<Entity>;4],cache:&'static Cache)
    -> Option<Vec<Entity>> {
    if let Some(j)=BARE.iter().position(|(_,name,_)| name.eq_ignore_ascii_case(&asset(cache,id).map_or("",|x|x.doc.asset_id.as_str()))) {
        return Some(bare[j].clone());
    }
    match id {
        "mesh-18"=>Some(bare[2].iter().chain(&bare[3]).copied().collect()),
        "mesh-19"|"mesh-20"=>Some(bare[0].iter().chain(&bare[1]).copied().collect()),
        _=>Some(face(draw,asset(cache,id)?)),
    }
}
pub(super) fn attach(commands:&mut Commands, models:&mut nvf_assets::model::ModelCtx,
    root:Entity, skeleton:&str, draw:&[NativeDraw<'_>], tint: &f4paport_v2_tint::Offsets)->Option<()> {
    let cache=f4paport_v2_cache::get()?;
    let bare:[Vec<Entity>;4]=std::array::from_fn(|i|all_bare(draw,i));
    if bare.iter().any(Vec::is_empty) {
        let matched:[usize;4]=std::array::from_fn(|i|bare[i].len());
        let actual=draw.iter().map(|d|(fnv_vfs::normalize(d.model),d.name,d.n)).collect::<Vec<_>>();
        warn!("F4PAPORT local v2 draw fallback: exact carrier mismatch; skeleton {skeleton}, matches {matched:?}, native draws {actual:?}");
        return None;
    }
    // Prepare both independently addressable roles on the actual third-person root.
    // An entry/exit need not trigger a stock-rig rebuild to select a matching overlay.
    let specs=(||{
        let mut plan=Vec::new();
        for role in [Role::Transition,Role::Worn] {
            let worn=role==Role::Worn;
            let face_keys:Vec<_>=if worn {(0..7).map(|i|format!("mesh-{i:02}")).collect()}
                else {[9,10,11,13,15,16,17].into_iter().map(|i|format!("mesh-{i:02}")).collect()};
            let face_ok=face_keys.iter().all(|k|native_for(k,draw,&bare,cache).is_some_and(|p|!p.is_empty()))
                && draw.iter().filter(|d|d.head).all(|d|face_keys.iter().any(|k|
                    native_for(k,draw,&bare,cache).is_some_and(|p|p.contains(&d.e))));
            if !face_ok { warn!("F4PAPORT local v2 {role:?}: keep complete native head/face; scene does not cover all live face, hair or headgear draws"); }
            for (k,s) in &cache.shapes {
                let required_body=if worn { matches!(k.as_str(),"mesh-18"|"mesh-19"|"mesh-20") }
                    else { matches!(k.as_str(),"mesh-07"|"mesh-08"|"mesh-12"|"mesh-14") };
                if !required_body && !(face_ok && face_keys.contains(k)) {continue;}
                let originals=native_for(k,draw,&bare,cache)?;
                let &policy=originals.first()?;
                // A split Pip-Boy glove is not the exact FNV bare hand draw: keep it live.
                if !worn && (originals.len()!=1 || s.doc.materials.len()!=1) {
                    warn!("F4PAPORT local v2: retain native transition draw for {k}; split live material or mesh");
                    continue;
                }
                // The approved FNV body and bare hand slots preserve each native
                // NIF UV corner exactly. Their live DDS must see those UVs without
                // a Blender-image V conversion. Worn atlas/external preview slots
                // keep their old convention; the two-piece Pip-Boy glove remains live.
                let flip_v = worn || !matches!(k.as_str(),
                    "mesh-07" | "mesh-08" | "mesh-12" | "mesh-14");
                for (i,doc) in s.doc.materials.iter().enumerate() {
                    let top=RenderTopology::for_slot(&s.geo,i as u32,false,flip_v).ok()??;
                    let rev=RenderTopology::for_slot(&s.geo,i as u32,true,flip_v).ok()??;
                    let mut material=cache.material(doc,&mut models.images)?;
                    if worn { material.extension.facegen_offset=f4paport_v2_tint::slot_offset(tint,k,i); }
                    let tangent=material.base.normal_map_texture.is_some();
                    plan.push((k.clone(),role,s,policy,originals.clone(),top,rev,material,tangent));
                }
            }
        }
        (!plan.is_empty()).then_some(plan)
    })();
    let Some(specs)=specs else {
        warn!("F4PAPORT local v2 draw fallback: incomplete pose topology or material group on {skeleton}");
        return None;
    };
    let slots=specs.into_iter().map(|(asset,role,shape,policy,originals,topo,reverse,mat,tangent)| {
        let material=models.materials.add(mat);
        let mesh=models.meshes.add(Mesh::new(PrimitiveTopology::TriangleList,RenderAssetUsages::MAIN_WORLD|RenderAssetUsages::RENDER_WORLD));
        let entity=commands.spawn((Mesh3d(mesh.clone()),MeshMaterial3d::<NifMaterial>(material),
            ChildOf(root),Transform::IDENTITY,Visibility::Hidden,RenderLayers::default(),NoFrustumCulling,LocalV2Draw)).id();
        Slot {asset,role,shape,entity,mesh,policy,originals,topo,reverse,tangent}
    }).collect();
    commands.entity(root).insert(Mount {cache,slots});
    info!("F4PAPORT local v2 QA draw attached for transition and worn on {skeleton}");
    Some(())
}
pub(super) fn restore(mut tx:ResMut<LocalOverride>, mut visible:Query<&mut Visibility>) {
    tx.head_target=None;
    for (e,prev) in tx.stock.drain(..) {if let Ok(mut v)=visible.get_mut(e) {*v=prev;}}
    for e in tx.proxy.drain(..) {if let Ok(mut v)=visible.get_mut(e) {*v=Visibility::Hidden;}}
}
#[derive(Clone, Copy)]
enum Sample<'a> {
    Recorded(f64, &'static str),
    Fitted(&'a crate::t45_wear::PosePair),
}
fn local_frame(s:&crate::furniture::PlayerUse)->Option<(PlaybackPhase,u32,Sample<'_>)> {
    if let Some((id,t))=s.f4paport_v2_entry_clock() {
        return t.is_finite().then(||(PlaybackPhase::Entry,id,Sample::Recorded(
            (f64::from(t)*30.+1.).clamp(1.,252.999_95),"drawn")));
    }
    if let Some((id,t))=s.power_armor_exit_clock() {
        return t.is_finite().then(||(PlaybackPhase::Exit,id,Sample::Recorded(
            (460.+f64::from(t)*30.).clamp(460.,580.),"drawn")));
    }
    if !s.t45_worn() {return None;}
    let (id,_,_,_,_,pose)=s.wear_draw()?;
    let pose=pose?;
    let recorded = |s: crate::t45_wear::RefSample, source| {
        let f=f64::from(s.lower_frame)+f64::from(s.upper_frame-s.lower_frame)*f64::from(s.fraction);
        (PlaybackPhase::Worn,id,Sample::Recorded(f,source))
    };
    if let Some(s)=pose.authored_sample {
        return Some(recorded(s, if s.lower_frame<261 {"drawn_closed"} else {"drawn_walk_edge"}));
    }
    if let Some(s)=pose.walk_sample {
        return Some(recorded(s,"drawn_walk"));
    }
    pose.approved_fit.then_some((PlaybackPhase::Worn,id,Sample::Fitted(pose)))
}
pub(super) fn pose(player:Res<PlayerBody>, uses:Res<crate::furniture::PlayerUse>,
    mounts:Query<(&Mount,&GlobalTransform)>,
    live_heads:Query<(),With<super::f4pa_head_v2::Group>>,
    frames:Query<(Entity,&crate::object_anims::GroupRig,&GlobalTransform)>,
    native_frame_draws:Query<(&crate::t45_wear::inner_skin::Visual,&Visibility)>,
    mut vs:Query<(&mut Visibility,Option<&mut RenderLayers>),Without<crate::t45_wear::inner_skin::Visual>>,
    stock_materials:Query<&MeshMaterial3d<NifMaterial>,Without<LocalV2Draw>>,
    mut proxy_materials:Query<&mut MeshMaterial3d<NifMaterial>,With<LocalV2Draw>>,
    materials:Res<Assets<NifMaterial>>,mut meshes:ResMut<Assets<Mesh>>,mut tx:ResMut<LocalOverride>,
    mut source_head:super::f4paport_head_ecs::ReadPhase,) {
    if source_head.source_renderer_active(){return;}
    source_head.watch(player.body.as_ref().map(|b|b.third.root));
    if !tx.stock.is_empty() || !tx.proxy.is_empty() {return;}
    let Some((phase,id,sample))=local_frame(&uses) else {
        if uses.t45_worn() && tx.reported.insert((PlaybackPhase::Worn,"no_reference")) {
            info!("F4PAPORT local v2 Worn: keep native draw; no approved sample for the current movement or blend (only steady forward Walk is mapped)");
        }
        return;
    };
    // Do not hide the live body unless the matching mechanical pose has actually
    // been installed on this frame reference. Diagnostic render layers are separate.
    if phase==PlaybackPhase::Worn && !native_frame_draws.iter().any(|(draw,vis)|
        draw.f4paport_frame_reference()==Some(id) && *vis!=Visibility::Hidden)
    {
        if tx.reported.insert((phase,"no_native_frame_draw")) {
            warn!("F4PAPORT local v2 {phase:?}: native mechanical draw is not live for ref {id:08X}");
        }
        return;
    }
    let role=phase.role();
    let f = if let Sample::Recorded(f, _) = sample { Some(f) } else { None };
    let fitted = if let Sample::Fitted(pose) = sample {
        let fit = crate::t45_wear::inner_skin::approved_anchor().and_then(|anchor| {
            f4paport_v2_worn_skin::ready(&anchor)?;
            crate::t45_wear::inner_skin::approved_body(pose)
        });
        let Some(fit)=fit else {
            if tx.reported.insert((phase,"invalid_native_fit")) {
                warn!("F4PAPORT fitted wearer unavailable: verified dynamic bind or approved axes did not load");
            }
            return;
        };
        Some(fit)
    } else { None };
    let Some(root)=player.body.as_ref().map(|b|b.third.root) else {return;};
    let Ok((mount,actor))=mounts.get(root) else {
        if tx.reported.insert((phase,"no_carrier")) { warn!("F4PAPORT local v2 {role:?}/{phase:?}: no compatible overlay on active player rig"); }
        return;
    };
    let mut guides=frames.iter().filter(|(_,r,_)|r.form_id==id && crate::fo4_port::is_t45_frame(r.source()));
    let Some((frame_entity,_,frame))=guides.next() else {
        if tx.reported.insert((phase,"no_frame")) { warn!("F4PAPORT local v2 {role:?}/{phase:?}: live mechanical anchor absent for {id:08X}"); }
        return;
    };
    if guides.next().is_some() {
        if tx.reported.insert((phase,"duplicate_frame")) { warn!("F4PAPORT local v2 {role:?}/{phase:?}: duplicate live mechanical anchor {id:08X}"); }
        return;
    }
    let live_head=phase==PlaybackPhase::Worn && live_heads.get(root).is_ok();
    let trace_tick = uses.wear_draw().and_then(|(_,_,_,_,_,p)| p?.landing_trace_tick);
    let mut wearer_sole = None;
    // Validate every active draw before changing any visibility or draw handle.
    let staged=(|| {
        let mut stock=HashSet::new(); let mut prepared=Vec::new();
        for slot in mount.slots.iter().filter(|s|s.role==role) {
            if live_head && !matches!(slot.asset.as_str(),"mesh-18"|"mesh-19"|"mesh-20") {continue;}
            let (visibility,layers)=vs.get(slot.policy).ok()?;
            let (_,lr)=vs.get(slot.entity).ok()?;
            lr?; meshes.get(&slot.mesh)?;
            let mut rows=vec![[0.;6];slot.shape.doc.vertex_count];
            let shown=if let Some(world)=&fitted {
                if !matches!(slot.asset.as_str(),"mesh-18"|"mesh-19"|"mesh-20") {continue;}
                f4paport_v2_worn_skin::deform(&slot.asset,slot.shape,world,&mut rows)?;
                true
            } else {
                stage_pose(&slot.shape.doc,&slot.shape.geo,f?,slot.shape.before_253.as_ref(),
                    slot.shape.before_460.as_ref(),&mut rows).ok()?
            };
            if !shown {continue;}
            if trace_tick.is_some() && slot.asset == "mesh-19" {
                let model = mount.cache.model_basis;
                let support = crate::t45_wear::inner_skin::landing_support(
                    rows.iter().map(|p| model.transform_point3(Vec3::new(p[0], p[1], p[2]))),
                    |p| frame.affine().transform_point3(p),
                );
                wearer_sole = Some(support);
            }
            let reverse=put_in_actor_space(&mut rows,actor,frame,mount.cache.model_basis).ok()?;
            let mut model=(if reverse {&slot.reverse} else {&slot.topo}).spawn_mesh(&rows).ok()?;
            // Positions come from the matched FNV shape, but the transition must show
            // the live Courier's material (including tint), not a baked preview texture.
            let appearance=if role==Role::Transition {
                proxy_materials.get(slot.entity).ok()?;
                Some(stock_materials.get(slot.policy).ok()?.0.clone())
            } else { None };
            let tangent=match &appearance {
                Some(handle)=>materials.get(handle)?.base.normal_map_texture.is_some(),
                None=>slot.tangent,
            };
            if tangent { model.generate_tangents().ok()?; }
            for &e in &slot.originals { vs.get(e).ok()?; stock.insert(e); }
            prepared.push((slot,model,*visibility,layers.cloned().unwrap_or_default(),appearance));
        }
        if prepared.is_empty() || prepared.iter().any(|(s,..)|stock.contains(&s.entity)) {return None;}
        Some((stock,prepared))
    })();
    let Some((stock,prepared))=staged else {
        if tx.reported.insert((phase,"unsafe_sample")) { warn!("F4PAPORT local v2 {role:?}/{phase:?}: invalid sample or draw group at recorded frame {f:?}; keep native draws"); }
        return;
    };
    // At this point the validated presentation proposal is pinned, but no
    // visibility/palette/mesh writes by this system have occurred. This side
    // observer cannot alter the legacy presentation, even on rejection.
    if source_head.available() {
        use super::f4paport_head_ecs::{Clock as Observe,camera_draws};
        let tick=source_head.tick();
        let clock=match (phase,sample) {
            (PlaybackPhase::Worn,Sample::Fitted(_)) if fitted.is_some() &&
                ["mesh-18","mesh-19","mesh-20"].into_iter().all(|k|
                    prepared.iter().any(|(s,_,v,_,_)| s.asset==k && *v!=Visibility::Hidden)) =>
                uses.f4pa_observed_native_settle(id,tick).map(|(serial,before,after)|Observe::Worn{serial,before,after}),
            (PlaybackPhase::Exit,Sample::Recorded(_, _)) =>
                uses.f4pa_observed_exit_clock(id,tick).map(|(serial,elapsed)|Observe::GettingOff{serial,elapsed}),
            _=>None,
        };
        source_head.observe(root,frame_entity,id,frame,mount.cache.model_basis,clock,live_heads.get(root).is_ok(),None, // this cached renderer cannot assert native source provenance
            |e|!stock.contains(&e) && vs.get(e).is_ok_and(|(v,l)|camera_draws(v,l)),
            |e|vs.get(e).is_ok_and(|(v,_)| *v==Visibility::Hidden));
    }
    for e in stock {
        let (mut v,_)=vs.get_mut(e).expect("F4PAPORT validated native actor draw");
        tx.stock.push((e,*v)); *v=Visibility::Hidden;
    }
    for (slot,mesh,show,layers,appearance) in prepared {
        *meshes.get_mut(&slot.mesh).expect("F4PAPORT validated proxy mesh")=mesh;
        if let Some(handle)=appearance {
            proxy_materials.get_mut(slot.entity).expect("F4PAPORT validated proxy material").0=handle;
        }
        let (mut vis,layer)=vs.get_mut(slot.entity).expect("F4PAPORT validated proxy draw");
        *layer.expect("F4PAPORT matching render layer")=layers; *vis=show;
        if show!=Visibility::Hidden {tx.proxy.push(slot.entity);}
    }
    if let Some(tick) = trace_tick {
        let used = if fitted.is_some() {"fitted"} else {"recorded"};
        info!("F4PAPORT LANDTRACE tick={tick} wearer {used} frame={f:?} visible_draws={} sole={wearer_sole:?}", tx.proxy.len());
    }
    if tx.proxy.is_empty() {
        if tx.reported.insert((phase,"visibility")) {
            warn!("F4PAPORT local v2 {role:?}/{phase:?}: all matched draws remained hidden by native visibility policy at recorded frame {f:?}");
        }
    } else {
        if live_head {
            tx.head_target=super::f4pa_head_v2::wanted(f,fitted.as_ref())
                .map(|m|(root,frame.affine()*mount.cache.model_basis*m));
        }
        let sample_kind=match sample {
            Sample::Recorded(_,kind)=>kind,
            Sample::Fitted(pose)=>pose.motion_clip.unwrap_or("native_mixed"),
        };
        if tx.reported.insert((phase,sample_kind)) {
            if let Some(f)=f {
                info!("F4PAPORT local v2 rendered {role:?} sample at scene frame {f:.3} on reference {id:08X} ({} visible draws; phase {phase:?}; {sample_kind})",tx.proxy.len());
            } else {
                info!("F4PAPORT rendered native FO4 fitted wearer on reference {id:08X} ({} visible draws; drawn_native_fitted_gait; clip {sample_kind}, no substituted Walk sample)",tx.proxy.len());
            }
        }
    }
}
