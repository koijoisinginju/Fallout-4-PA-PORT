//! The /2 pose transaction is camera-independent. This module owns a disposable
//! presentation for one observed player and one current carrier. All draw edits
//! are rolled back before next Update, including the failed-receipt path.
use super::f4paport_head_ecs::Observer;
use super::f4paport_source_handoff as handoff;
use super::f4paport_source_handoff_rules::{Phase, Use};
use super::f4paport_view_rules::{self as rules, Part};
use super::f4paport_view_sample::{Model, Reader, Sample};
use super::*;
use bevy::{camera::visibility::VisibleEntities, diagnostic::FrameCount};
use nvf_play::combat::worn_action::Record;
use serde::Deserialize;
use std::{any::TypeId, collections::HashMap};

#[path = "f4paport_pose.rs"]
mod solve;
#[path = "f4paport_clip_profiles.rs"]
mod clip_profiles;

// Same-cohort registration is immutable. Parse once per admitted source,
// never read the live mesh draw back as the next action's bind.
struct Registration {
    source: Arc<crate::t45_wear::SourcePairs>,
    basis: Mat4,
    rest: HashMap<String, Mat4>,
}
impl Registration {
    fn read(observer: &Observer, source: Arc<crate::t45_wear::SourcePairs>) -> Option<Self> {
        #[derive(Deserialize)]
        struct Rows {
            bones: Vec<String>,
            skin_inverse: Vec<[[f32; 4]; 4]>,
            model_basis: [[f32; 4]; 4],
        }
        let data = observer.render_package()?.fitted_spawn_inputs();
        let rows: Rows = serde_json::from_slice(&data.frame_basis_document).ok()?;
        let basis = Mat4::from_cols_array_2d(&rows.model_basis).transpose();
        if rows.bones.len() != rows.skin_inverse.len()
            || !basis.is_finite()
            || (basis.determinant() - 1.).abs() > 0.001
        {
            return None;
        }
        let mut rest = HashMap::new();
        for (bone, inv) in rows.bones.into_iter().zip(rows.skin_inverse) {
            let m = Mat4::from_cols_array_2d(&inv).transpose();
            if !m.is_finite() || m.determinant() <= 1e-7 || rest.insert(bone, m.inverse()).is_some()
            {
                return None;
            }
        }
        Some(Self {
            source,
            basis,
            rest,
        })
    }
}

struct Published {
    cut: Option<clip_profiles::CutState>,
    stamp: Use,
    root: Entity,
    carrier: Entity,
    pair: crate::t45_wear::PosePair,
    sample: Record,
    // Actor-local rigid corrections, indexed left, right, then body.
    shifts: [Vec3; 3],
    item_turn: Mat4,
    head: Option<Vec3>,
    reach: f32,
}
impl Published {
    fn exact(&self, stamp: Use, root: Entity, carrier: Entity, sample: &Sample) -> bool {
        self.stamp == stamp
            && self.root == root
            && self.carrier == carrier
            && self.sample == sample.record
    }
    fn adjust(&self, owner: Option<usize>) -> Mat4 {
        self.item_turn * Mat4::from_translation(self.shifts[owner.unwrap_or(2)])
    }
}

fn exterior(samples: &(Sample, Sample)) -> &Sample {
    if samples.0.record.third_person {
        &samples.0
    } else {
        &samples.1
    }
}

fn publish(world: &World, s: &mut Session) -> Result<Published, &'static str> {
    let tick = world.resource::<FrameCount>().0;
    if !s.active || tick != s.tick {
        return Err("inactive-tick");
    }
    let sample = exterior(s.samples.as_ref().ok_or("no-action")?);
    let r = &sample.record;
    let (stamp, phase, closed, pair) = world
        .resource::<crate::furniture::PlayerUse>()
        .source_draw_clock(tick)
        .ok_or("no-current-owner")?;
    // Never disturb the authenticated close key or manufacture transition motion.
    if !phase.rider() || closed || !r.third_person || r.frame != stamp.frame {
        return Err("not-active-worn");
    }
    let pair = pair.ok_or("no-worn-pose")?;
    let root = world
        .resource::<PlayerBody>()
        .body
        .as_ref()
        .ok_or("missing-body")?
        .third
        .root;
    let current = world.resource::<handoff::ResolvedFrame>();
    if current.stamp != Some(stamp) || s.owner != Some((stamp, root)) {
        return Err("stale-pose-owner");
    }
    let carrier = current.entity.ok_or("missing-carrier")?;
    let actor = world
        .get::<GlobalTransform>(root)
        .ok_or("actor-matrix")?
        .to_matrix();
    let frame = world
        .get::<GlobalTransform>(carrier)
        .ok_or("frame-matrix")?
        .to_matrix();
    let observer = world.get_resource::<Observer>().ok_or("no-observer")?;
    let source = observer.source_motion().ok_or("missing-cohort")?;
    if !pair.is_selected_source(&source) {
        return Err("foreign-pose");
    }
    if s.registration
        .as_ref()
        .is_none_or(|cache| !Arc::ptr_eq(&cache.source, &source))
    {
        s.registration = Registration::read(observer, source);
    }
    let cache = s.registration.as_ref().ok_or("native-registration")?;
    let frame_world = frame * cache.basis;
    if !actor.is_finite()
        || actor.determinant() <= 1e-7
        || !frame_world.is_finite()
        || frame_world.determinant() <= 1e-7
    {
        return Err("invalid-roots");
    }
    let to_frame = frame_world.inverse() * actor;
    let to_actor = to_frame.inverse();
    let lane: Vec<_> = pair.source_native_lane().collect();
    let names = pair.action_joint_names().ok_or("missing-joint-order")?;
    let donor = sample.retarget(&cache.rest).ok_or("action-registration")?;
    // Only verified live 3P motions consume these profile keys. A hidden backing
    // sample for the first-person camera must always retain its native pose.
    let live_profile = s.samples.as_ref().is_some_and(|p| p.0.record.third_person)
        && r.clock_third_person && r.mask == 0 && !r.presentation_only()
        && matches!(r.role.as_str(), "equip" | "unequip" | "attack" | "reload");
    let mut solved = solve::solve(&lane, names, &donor, to_frame)
        .or_else(|| {
            if !live_profile || !r.attached || r.released || sample.authored_draw_gap {
                return None;
            }
            clip_profiles::retry_spin(
                &lane, names, &donor, to_frame,
                &r.route, &sample.actual_clip, &r.role, r.seconds, r.duration,
            )
        })
        .ok_or("invalid-solve")?;
    if live_profile {
        if r.attached && !r.released && !sample.authored_draw_gap {
            let previous = clip_profiles::melee_reach(
                &solved, &lane, names, &donor, to_frame,
                &r.route, &sample.actual_clip, &r.role, r.seconds, r.duration,
                r.form, &r.attachment, r.has_glove,
            ).or_else(|| clip_profiles::secondary_arc(
                &solved, &lane, names, &donor, to_frame,
                &r.route, &sample.actual_clip, &r.role, r.seconds, r.duration,
                r.form, &r.attachment, r.has_glove, &r.profile,
            ));
            let revised = clip_profiles::support_return(
                &solved,previous.as_ref(),&lane,names,&donor,to_frame,
                &r.route,&sample.actual_clip,&r.role,r.seconds,r.duration,&r.profile,&r.attachment,
                r.has_glove,r.bipl_only,r.form,r.components.first().map_or("",|m|m.1.as_str()),
                r.components.len(),
            );
            if let Some(fit) = revised.or(previous) {
                if trace() {
                    for (i, (before, after)) in solved.arms.iter().zip(&fit.arms).enumerate() {
                        let delta = before.achieved.distance(after.achieved);
                        if delta > 0.0001 || before.elbow.distance(after.elbow) > 0.0001 {
                            info!("F4PAPORT_ARM_ARC,tick={tick},owner={},action={},form={:08X}:{},route={},profile={},clip={},side={},native_s={},raw_deg={},fit_deg={},raw_elbow={:?},raw_hand={:?},root={:?},delta_u={delta}",
                                stamp.serial,r.serial,r.form,r.mask,r.route,r.profile,sample.actual_clip,
                                ["L","R"][i],r.seconds,before.bend_deg,after.bend_deg,before.elbow,before.achieved,before.root);
                        }
                    }
                }
                solved = fit;
            }
            if let Some(paired) = clip_profiles::paired_reach(
                &solved, &lane, names, &donor, to_frame,
                &r.route, &sample.actual_clip, &r.role,
                r.seconds, r.duration, s.clip_tilt.max(0.),
            ) {
                solved = paired;
            }
        }
        let _ = clip_profiles::apply(
            &mut solved, names, to_frame,
            r.components.first().map_or("", |(_, digest)| digest.as_str()),
            &r.route, &sample.actual_clip,
            &r.role, r.seconds, r.duration, s.clip_tilt,
        );
        if r.attached && !r.released && !sample.authored_draw_gap {
            let before = solved.arms[1].elbow;
            if let Some(degrees) = clip_profiles::windup_plane(
                &mut solved, names, &r.route, &sample.actual_clip, &r.role,
                r.seconds, r.duration, &r.attachment, r.form, s.clip_tilt,
            ) {
                if trace() {
                    let arm = &solved.arms[1];
                    info!("F4PAPORT_ARM_PLANE,tick={tick},owner={},action={},form={:08X}:{},route={},profile={},clip={},side=R,native_s={},tilt={},degrees={degrees},before={before:?},after={:?},root={:?},wrist={:?}",
                        stamp.serial, r.serial, r.form, r.mask, r.route, r.profile,
                        sample.actual_clip, r.seconds, s.clip_tilt,
                        arm.elbow, arm.root, arm.achieved);
                }
            }
        }
    }
    let mut frame_turn = Mat4::IDENTITY;
    let mut item_turn = Mat4::IDENTITY;
    if live_profile && r.attached && !r.released && !sample.authored_draw_gap {
        if let Some(degrees) = clip_profiles::support_degrees(
            &r.route,&sample.actual_clip,&r.role,r.seconds,r.duration,&r.profile,&r.attachment,
            r.has_glove,r.bipl_only,r.form,r.components.first().map_or("",|m|m.1.as_str()),
            r.components.len(),s.clip_tilt,
        ) {
            if let Some((upper, prop)) = clip_profiles::support_lane(
                &mut solved.lane, names, to_frame, degrees,
            ) {
                frame_turn = upper;
                item_turn = prop;
                if trace() {
                    info!("F4PAPORT_SUPPORT,tick={tick},owner={},action={},form={:08X}:{},route={},profile={},clip={},native_s={},tilt={},degrees={degrees},frame_turn={},item_turn={}",
                        stamp.serial,r.serial,r.form,r.mask,r.route,r.profile,sample.actual_clip,
                        r.seconds,s.clip_tilt,packed(upper.to_cols_array()),packed(prop.to_cols_array()));
                }
            }
        }
    }

    // Link only consecutive accepted active 3P samples under the same
    // mounted actor, carrier and clock; an invisible 1P peer is never a link.
    let mut cut = None;
    let mut mixed = None;
    let mut dual = None;
    if live_profile && !s.hidden && r.supported && r.attached && !r.released
        && !sample.authored_draw_gap && r.clock_route == r.route {
        let prior=s.cuts.filter(|(c,_)| *c==carrier).map(|(_,state)| state);
        if let Some(key)=clip_profiles::boundary_key(
            tick,r.generation(),r.serial,r.wearer,r.form,&r.profile,&r.role,
            &r.route,&sample.actual_clip,r.seconds,r.duration,s.clip_tilt,&r.attachment,
            r.components.first().map_or("",|m|m.1.as_str()),r.components.len(),r.has_glove,r.bipl_only,
        ) {
            dual=clip_profiles::dual_origins(key,&solved.lane,names).map(|w|(w,item_turn));
            // Apply the welded recovery before remembering the outgoing
            // anchors. Incoming handoff windows end before this envelope.
            let adjust=clip_profiles::elbow_recovery(&mut solved.lane,names,to_frame,key)
                .or_else(||clip_profiles::equipment_windup(&mut solved.lane,&lane,names,to_frame,frame_turn,key));
            if let Some(d)=adjust {
                if trace(){
                    info!("F4PAPORT_LIMB,tick={tick},generation={},owner={},action={},form={:08X}:{},profile={},route={},clip={},native_s={},elbow={:?},wrist={:?},rigid={}",
                        r.generation(),stamp.serial,r.serial,r.form,r.mask,r.profile,r.route,sample.actual_clip,
                        r.seconds,d.elbow[1],d.wrist[1],packed(d.shift.to_cols_array()));
                }
                item_turn=d.shift*item_turn;
                mixed=Some(d);
            }
            if let Some((state,delta))=clip_profiles::boundary(&mut solved.lane,names,to_frame,prior,key) {
                cut=Some(state);
                if let Some(d)=delta {
                    if trace(){
                        for (j, arm) in solved.arms.iter().enumerate(){
                            info!("F4PAPORT_BOUNDARY,tick={tick},generation={},owner={},action={},form={:08X}:{},profile={},from=R{:05},route={},clip={},native_s={},side={},elbow_before={:?},elbow_after={:?},wrist_before={:?},wrist_after={:?},rigid={}",
                                r.generation(),stamp.serial,r.serial,r.form,r.mask,r.profile,d.from,r.route,sample.actual_clip,
                                r.seconds,["L","R"][j],frame_turn.transform_point3(arm.elbow),d.elbow[j],
                                frame_turn.transform_point3(arm.achieved),d.wrist[j],packed(d.shift.to_cols_array()));
                        }
                    }
                    item_turn=d.shift*item_turn;
                    mixed=Some(d);
                }
            }
        }
    }
    let pair = pair.with_action_lane(&solved.lane).ok_or("invalid-lane")?;
    let offset = |d: Vec3| to_actor.transform_vector3(solved.registration + d);
    let mut shifts = [
        offset(solved.arms[0].residual()),
        offset(solved.arms[1].residual()),
        offset(Vec3::ZERO),
    ];
    if let (Some((original,support)), Some(d))=(dual,mixed.as_ref()) {
        let extra=clip_profiles::dual_skin_delta(original,d.wrist,to_actor,support)
            .ok_or("invalid-dual-motion")?;
        shifts[0]+=extra[0];
        shifts[1]+=extra[1];
        if trace(){
            let retained=|i:usize| support.transform_vector3(extra[i]);
            let on_screen=|i:usize| to_actor.transform_vector3(d.wrist[i]-original[i]);
            info!("F4PAPORT_DUAL,tick={tick},owner={},action={},form={:08X}:{},profile={},route={},native_s={},offset_l={:?},offset_r={:?},old_l_err={},final_l_err={},final_r_err={}",
                stamp.serial,r.serial,r.form,r.mask,r.profile,r.route,r.seconds,
                retained(0),retained(1),retained(1).distance(on_screen(0)),
                retained(0).distance(on_screen(0)),retained(1).distance(on_screen(1)));
        }
        item_turn=support;
    }
    if shifts.iter().any(|d| !d.is_finite()) {
        return Err("invalid-attachment");
    }
    let reach = solved
        .arms
        .iter()
        .map(|a| a.residual().length())
        .fold(0f32, f32::max);
    if trace() {
        // Requested and achieved wrist frames use identical solved orientation.
        // The hinge can constrain translation but never stretches a finger.
        {
            use std::sync::atomic::{AtomicU32, Ordering};
            static WRIST: AtomicU32 = AtomicU32::new(0);
            if WRIST
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < 8192).then_some(n + 1)
                })
                .is_ok()
            {
                for (side, name) in ["larm_hand", "rarm_hand"].into_iter().enumerate() {
                    if let Some(j) = names.iter().position(|id| id == name) {
                        let (pt, q) = solved.lane[j];
                        let actual = Mat4::from_rotation_translation(
                            Quat::from_array(q),
                            Vec3::from_array(pt),
                        );
                        let mut request = actual;
                        request.w_axis = frame_turn.transform_point3(solved.arms[side].requested).extend(1.);
                        info!("F4PAPORT_WRIST,tick={tick},view=3P,frame={:08X},owner={},action={},form={:08X}:{},profile={},route={},role={},side={},clamp_u={},request_m={},actual_m={},frame_world_m={}",
                        stamp.frame,stamp.serial,r.serial,r.form,r.mask,r.profile,r.route,r.role,["L","R"][side],solved.arms[side].residual().length(),
                        packed(request.to_cols_array()),packed(actual.to_cols_array()),packed(frame_world.to_cols_array()));
                    }
                }
            }
        }
        // This diagnostic uses the verified reader's actual corrected *pilot* axes
        // and the separately ordered native *frame* lane. No identity assumption.
        if let Some((_, _, palette)) = observer.dress_palette(&pair, false) {
            for (side, arm) in solved.arms.iter().enumerate() {
                let j = [16usize, 22][side];
                let Some(pilot) = palette[j] else {
                    continue;
                };
                let old = sample.socket.w_axis.truncate();
                let socket = if r.attached && !r.released && !r.bipl_only {
                    item_turn.transform_point3(old + shifts[sample.socket_side.unwrap_or(2)])
                } else {
                    old
                };
                let elbow=mixed.as_ref().map_or_else(||frame_turn.transform_point3(arm.elbow),|d|d.elbow[side]);
                let achieved=mixed.as_ref().map_or_else(||frame_turn.transform_point3(arm.achieved),|d|d.wrist[side]);
                let separation = elbow.distance(pilot.w_axis.truncate());
                let bend=if mixed.is_some() {
                    let u=elbow-frame_turn.transform_point3(arm.root);
                    let v=achieved-elbow;
                    u.angle_between(v).to_degrees()
                } else {arm.bend_deg};
                let shoulder = arm
                    .root
                    .distance(arm.upper_delta.transform_point3(arm.root));
                let follow = arm.original.distance(achieved);
                info!("F4PAPORT_POSE,tick={tick},frame={:08X},owner={},action={},form={:08X}:{},profile={},route={},role={},origin3p={},phase={},native_s={},clock_s={},side={},requested={:?},achieved={:?},residual={},elbow={:?},old_elbow={:?},bend_deg={},shoulder_drift={},pilot_frame_forearm_error={},wrist_motion={},socket_before={old:?},socket_after={socket:?},parent={},attached={},released={},wearable_only={}",
                   stamp.frame,stamp.serial,r.serial,r.form,r.mask,r.profile,r.route,r.role,r.clock_third_person,r.phase,r.seconds,r.clock_seconds,
                   ["L","R"][side],frame_turn.transform_point3(arm.requested),achieved,arm.residual().length(),elbow,arm.old_elbow,bend,shoulder,separation,follow,r.attachment,r.attached,r.released,r.bipl_only);
            }
        }
    }
    let head = if trace() {
        names
            .iter()
            .position(|id| id == "head")
            .map(|j| frame_world.transform_point3(Vec3::from_array(solved.lane[j].0)))
    } else {
        None
    };
    Ok(Published {
        cut,
        head,
        stamp,
        root,
        carrier,
        pair,
        sample: r.clone(),
        shifts,
        item_turn,
        reach,
    })
}

pub(super) fn solve_pose(world: &mut World) {
    world.resource_scope(|world, mut s: Mut<Session>| {
        s.solved = None;
        if s.samples.is_none() {
            return;
        }
        match publish(world, &mut s) {
            Ok(value) => s.solved = Some(value),
            Err(reason) => {
                s.refusal = Some(reason);
                if trace() {
                    warn!("F4PAPORT_POSE_REJECT,tick={},reason={reason}", s.tick);
                }
            }
        }
    });
}

/// None means no applicable action. The caller keeps this tick's unmodified
/// owner pose, never a stale solved pose, for all three consumers.
pub(super) fn posed_pair(
    world: &World,
    stamp: Use,
    root: Entity,
    carrier: Entity,
) -> Option<&crate::t45_wear::PosePair> {
    let s = world.get_resource::<Session>()?;
    let p = s.solved.as_ref()?;
    p.exact(stamp, root, carrier, exterior(s.samples.as_ref()?))
        .then_some(&p.pair)
}

#[derive(Deserialize)]
struct Skin {
    first: super::f4paport_view_first::First,
    bones: Vec<String>,
    worn_parent_names: Vec<String>,
    weights: Vec<Vec<(usize, f32)>>,
    skin_inverse: Vec<[[f32; 4]; 4]>,
    bind: Vec<[f32; 3]>,
}
struct Arms {
    carrier: Entity,
    source: Entity,
    source_mesh: Handle<Mesh>,
    draw: Entity,
    mesh: Handle<Mesh>,
    skin: Skin,
    side: Vec<u8>,
}
impl Arms {
    fn new(world: &mut World, carrier: Entity, source: Entity) -> Option<Self> {
        // Only the very same verified mounted cohort and current mechanical surface.
        let observer = world.get_resource::<Observer>()?;
        let bytes = &observer
            .render_package()?
            .fitted_spawn_inputs()
            .frame_basis_document;
        let mut skin: Skin = serde_json::from_slice(bytes).ok()?;
        let source_mesh = world.get::<Mesh3d>(source)?.0.clone();
        let mesh = world.resource::<Assets<Mesh>>().get(&source_mesh)?;
        let VertexAttributeValues::Float32x3(points) =
            mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()? else { return None; };
        if points.len() != skin.weights.len()
            || skin.bind.len() != skin.weights.len()
            || skin.skin_inverse.len() != skin.bones.len()
            || skin.worn_parent_names.len() != 110
        {
            return None;
        }
        // Never crop an exterior skin to stand in for the native first-person rig.
        let (mesh, mat, side) = skin.first.create(world)?;
        let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
        let draw = world
            .spawn((
                Name::new("F4PAPORT local mechanical arms"),
                Mesh3d(mesh.clone()),
                MeshMaterial3d::<NifMaterial>(mat),
                Transform::IDENTITY,
                Visibility::Hidden,
                RenderLayers::layer(ARMS_LAYER),
                NoFrustumCulling,
                ChildOf(carrier),
            ))
            .id();
        Some(Self {
            carrier,
            source,
            source_mesh,
            draw,
            mesh,
            skin,
            side,
        })
    }
    fn valid(&self, world: &World, carrier: Entity, surface: Entity) -> bool {
        self.carrier == carrier
            && self.source == surface
            && world
                .get::<Mesh3d>(surface)
                .is_some_and(|m| m.0 == self.source_mesh)
            && world
                .get::<Mesh3d>(self.draw)
                .is_some_and(|m| m.0 == self.mesh)
            && belongs(world, self.draw, carrier)
    }
}

pub(super) fn belongs(world: &World, mut e: Entity, root: Entity) -> bool {
    for _ in 0..128 {
        if e == root {
            return true;
        }
        let Some(p) = world.get::<ChildOf>(e) else {
            return false;
        };
        e = p.parent();
    }
    false
}

#[derive(Clone, Copy)]
struct Lens {
    id: Entity,
    world: Mat4,
    fov: f32,
    aspect: f32,
    near: f32,
    mag: f32,
}
impl Lens {
    fn get(world: &mut World, requested: f32) -> Option<Self> {
        let mut query=world.query_filtered::<(Entity,&Camera,&GlobalTransform,&Projection),With<nvf_play::PlayerCamera>>();
        let (id, cam, t, p) = query.single(world).ok()?;
        let Projection::Perspective(p) = p else {
            return None;
        };
        if !cam.is_active
            || !t.to_matrix().is_finite()
            || !t.to_matrix().inverse().is_finite()
            || !rules::camera_ok(p.fov, p.aspect_ratio, p.near)
        {
            return None;
        }
        let vfov = world
            .get_resource::<crate::split::view::HalfAspect>()
            .map_or(p.fov, |half| half.arms_vfov(p.fov));
        let mag = arms_magnification(vfov, requested);
        (mag.is_finite() && mag > 0.).then_some(Self {
            id,
            world: t.to_matrix(),
            fov: p.fov,
            aspect: p.aspect_ratio,
            near: p.near,
            mag,
        })
    }
    fn native(self) -> Mat4 {
        // +Y forward, +Z up in native space vs camera -Z, +Y up. Pitch is
        // already in the actual camera. Never apply the sampled eye twice.
        self.world
            * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(self.mag, 1., self.mag))
    }
    fn visible(self, model: Mat4, p: &[[f32; 3]], side: &[u8]) -> u8 {
        let m = self.world.inverse() * model;
        let mut flags = 0;
        for (&pt, &s) in p.iter().zip(side) {
            if s == 0 || flags & s != 0 {
                continue;
            }
            let v = m.transform_point3(Vec3::from_array(pt));
            if rules::admitted(v.x, v.y, -v.z, self.fov, self.aspect, self.near) {
                flags |= s;
            }
        }
        flags
    }
}

#[derive(Default)]
struct Undo {
    vis: Vec<(Entity, Visibility)>,
    transforms: Vec<(Entity, GlobalTransform)>,
}
impl Undo {
    fn set(&mut self, world: &mut World, e: Entity, mat: Mat4) {
        let mut tr = world
            .get_mut::<GlobalTransform>(e)
            .expect("validated draw in exclusive world");
        self.transforms
            .push((e, std::mem::replace(&mut *tr, GlobalTransform::from(mat))));
        let mut vis = world
            .get_mut::<Visibility>(e)
            .expect("validated draw in exclusive world");
        self.vis
            .push((e, std::mem::replace(&mut *vis, Visibility::Visible)));
    }
    fn restore(&mut self, world: &mut World) {
        for (e, x) in self.vis.drain(..).rev() {
            if let Some(mut t) = world.get_mut::<Visibility>(e) {
                *t = x;
            }
        }
        for (e, x) in self.transforms.drain(..).rev() {
            if let Some(mut t) = world.get_mut::<GlobalTransform>(e) {
                *t = x;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AccessoryOwner {
    root: Entity,
    carrier: Entity,
    frame: u32,
    generation: u32,
    form: u32,
    mask: u8,
}
struct Accessory {
    owner: AccessoryOwner,
    source: Arc<Mesh>,
    material: Handle<NifMaterial>,
    e: Entity,
    handle: Handle<Mesh>,
}
impl Accessory {
    fn retire(self, world: &mut World) {
        let _ = world.despawn(self.e);
        // This handle belongs only to the private draw; never remove a shared NIF asset.
        world.resource_mut::<Assets<Mesh>>().remove(self.handle.id());
    }
}

fn editable_layout(mesh: &Mesh) -> Option<usize> {
    let VertexAttributeValues::Float32x3(points) =
        mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()? else { return None; };
    let VertexAttributeValues::Float32x3(normals) =
        mesh.try_attribute(Mesh::ATTRIBUTE_NORMAL).ok()? else { return None; };
    mesh.try_indices_option().ok()?;
    (!points.is_empty() && points.len() == normals.len()).then_some(points.len())
}

// Read-only diagnostics must use the same fallible accessors as gameplay.
fn mesh_evidence(world: &World, handle: &Handle<Mesh>) -> String {
    world.resource::<Assets<Mesh>>().get(handle).map_or_else(
        || format!("id={:?},flags=-,vertices=missing", handle.id()),
        |asset| format!("id={:?},flags={:#x},vertices={:?}", handle.id(),
            asset.asset_usage.bits(), editable_layout(asset)),
    )
}

#[derive(Default)]
struct Accessories {
    // Separate view+part slots; cache identity is checked before each reuse.
    cache: HashMap<(bool, usize), Accessory>,
}
impl Accessories {
    fn clear(&mut self, world: &mut World) {
        for (_, prev) in self.cache.drain() {
            prev.retire(world);
        }
    }

    fn drop_slot(&mut self, world: &mut World, key: (bool, usize)) {
        if let Some(prev) = self.cache.remove(&key) {
            prev.retire(world);
        }
    }

    fn surface(
        &mut self,
        world: &mut World,
        owner: AccessoryOwner,
        first: bool,
        index: usize,
        part: &super::f4paport_view_sample::Extra,
        shifts: Option<&[Vec3; 3]>,
        trace_key: impl Fn() -> String,
    ) -> Result<Entity, &'static str> {
        let key = (first, index);
        let retain = !part.palette.is_empty();
        let expected = if retain { editable_layout(&part.cpu) } else { None };
        let same = self.cache.get(&key).is_some_and(|entry| {
            entry.owner == owner
                && Arc::ptr_eq(&entry.source, &part.cpu)
                && entry.material == part.material
                && world.get::<Mesh3d>(entry.e).is_some_and(|m| m.0 == entry.handle)
                && belongs(world, entry.e, owner.carrier)
                && world.resource::<Assets<Mesh>>().get(&entry.handle).is_some_and(|asset| {
                    !retain || (expected.is_some()
                        && asset.asset_usage.contains(RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD)
                        && editable_layout(asset) == expected)
                })
        });
        if same {
            let entry = &self.cache[&key];
            if !retain {
                // A rigid extra only changes transform; its arrays may be GPU-only.
                return Ok(entry.e);
            }
            let posed = world.resource_mut::<Assets<Mesh>>()
                .get_mut(&entry.handle).is_some_and(|mut asset| {
                    part.deform(&mut asset, shifts).is_some()
                });
            if posed { return Ok(entry.e); }
            if trace() {
                info!("F4PAPORT_MESH {} slot={index} reason=deform-refused {}",
                    trace_key(), mesh_evidence(world, &entry.handle));
            }
            self.drop_slot(world, key);
            return Err("attachment-deform");
        }

        // A removed or extracted asset cannot be revived by editing its flags.
        // Retire at most one old slot and pose a fresh private clone before
        // publishing its handle. Never write into an extracted slot or show a
        // stale shape while a new item is being admitted.
        if trace() {
            if let Some(old) = self.cache.get(&key) {
                info!("F4PAPORT_MESH {} slot={index} reason=replace {}",
                    trace_key(), mesh_evidence(world, &old.handle));
            }
        }
        self.drop_slot(world, key);
        let mut mesh = (*part.cpu).clone();
        if retain {
            mesh.asset_usage |= RenderAssetUsages::MAIN_WORLD;
        }
        // Already dynamically posed below; remove the old skin attributes
        // to prevent a second GPU skin pass with the ordinary body.
        for attr in [Mesh::ATTRIBUTE_JOINT_INDEX, Mesh::ATTRIBUTE_JOINT_WEIGHT] {
            if mesh.try_attribute_option(attr.clone()).map_err(|_| "attachment-template")?.is_some() {
                mesh.try_remove_attribute(attr).map_err(|_| "attachment-template")?;
            }
        }
        part.deform(&mut mesh, shifts).ok_or("attachment-deform")?;
        let handle = world.resource_mut::<Assets<Mesh>>().add(mesh);
        let material = if first {
            arms_material(
                &mut world.resource_mut::<Assets<NifMaterial>>(),
                &part.material,
            )
        } else {
            part.material.clone()
        };
        let e = world
            .spawn((
                Name::new("F4PAPORT mechanical attachment"),
                Mesh3d(handle.clone()),
                MeshMaterial3d::<NifMaterial>(material),
                Transform::IDENTITY,
                Visibility::Hidden,
                NoFrustumCulling,
                ChildOf(owner.carrier),
            ))
            .id();
        if first {
            world.entity_mut(e).insert(RenderLayers::layer(ARMS_LAYER));
        }
        if trace() {
            info!("F4PAPORT_MESH {} slot={index} reason=installed {}",
                trace_key(), mesh_evidence(world, &handle));
        }
        self.cache.insert(
            key,
            Accessory { owner, source: part.cpu.clone(), material: part.material.clone(), e, handle },
        );
        Ok(e)
    }
}

#[cfg(test)]
mod accessory_tests {
    use super::*;
    use bevy::mesh::{Indices, MeshAccessError, PrimitiveTopology};
    use super::super::f4paport_view_sample::Extra;

    fn setup() -> (World, AccessoryOwner, Extra) {
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<NifMaterial>>();
        let root = world.spawn_empty().id();
        let carrier = world.spawn_empty().id();
        let asset = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.,0.,0.],[1.,0.,0.],[0.,1.,0.]])
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.,0.,1.];3])
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.,0.],[1.,0.],[0.,1.]])
            .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(vec![[0,0,0,0];3]))
            .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, VertexAttributeValues::Float32x4(vec![[1.,0.,0.,0.];3]))
            .with_inserted_indices(Indices::U32(vec![0,1,2]));
        let owner = AccessoryOwner { root, carrier, frame: 0xff000002, generation: 1, form: 0x4324, mask: 0 };
        let extra = Extra { wear_probe: None, side: Some(1), owners: vec![Some(1)], group: 0, cpu: Arc::new(asset),
            material: Handle::default(), place: Mat4::IDENTITY, palette: vec![Mat4::IDENTITY] };
        (world, owner, extra)
    }

    fn extract(world: &mut World, handle: &Handle<Mesh>) -> Mesh {
        let mut assets = world.resource_mut::<Assets<Mesh>>();
        let mesh = assets.get_mut_untracked(handle.id()).unwrap();
        // Mirror the real extract_render_asset ownership branch and invoke
        // the actual Bevy Mesh data move, not a mocked missing asset.
        if mesh.asset_usage == RenderAssetUsages::RENDER_WORLD {
            mesh.take_gpu_data().unwrap()
        } else {
            assert!(mesh.asset_usage.contains(RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD));
            mesh.clone()
        }
    }

    fn draw(cache: &mut Accessories, world: &mut World, owner: AccessoryOwner,
        first: bool, index: usize, extra: &Extra) -> Result<Entity, &'static str> {
        cache.surface(world, owner, first, index, extra, None, String::new)
    }

    #[test]
    fn accessory_cached_render_only_clone_reports_extracted_on_second_update() {
        let (mut world, _, extra) = setup();
        let mut template = (*extra.cpu).clone();
        template.remove_attribute(Mesh::ATTRIBUTE_JOINT_INDEX);
        template.remove_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT);
        assert!(extra.deform(&mut template, None).is_some());
        let handle = world.resource_mut::<Assets<Mesh>>().add(template);
        let rendered = extract(&mut world, &handle);
        assert_eq!(editable_layout(&rendered), Some(3));
        let mut assets = world.resource_mut::<Assets<Mesh>>();
        let mut stub = assets.get_mut(&handle).unwrap();
        assert!(matches!(stub.try_attribute(Mesh::ATTRIBUTE_POSITION), Err(MeshAccessError::ExtractedToRenderWorld)));
        assert!(matches!(stub.try_insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32;3];3]),
            Err(MeshAccessError::ExtractedToRenderWorld)));
        assert!(extra.deform(&mut stub, None).is_none());
        assert_eq!(editable_layout(&extra.cpu), Some(3));
    }

    #[test]
    fn accessory_cache_survives_extraction_and_replaces_stale_slots_once() {
        let (mut world, owner, mut extra) = setup();
        let mut cache = Accessories::default();
        let a = draw(&mut cache, &mut world, owner, false, 0, &extra).unwrap();
        let b = draw(&mut cache, &mut world, owner, true, 0, &extra).unwrap();
        assert_ne!(a,b);
        let old3p = world.get::<Mesh3d>(a).unwrap().0.clone();
        let old1p = world.get::<Mesh3d>(b).unwrap().0.clone();
        for i in 1..=32 {
            let m = Mat4::from_rotation_translation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                Vec3::new(i as f32, 0., 0.));
            extra.palette[0] = m;
            for (first,e,id) in [(false,a,&old3p),(true,b,&old1p)] {
                assert_eq!(editable_layout(&extract(&mut world,id)), Some(3));
                assert_eq!(draw(&mut cache,&mut world,owner,first,0,&extra).unwrap(),e);
                assert_eq!(&world.get::<Mesh3d>(e).unwrap().0,id);
                let mesh=world.resource::<Assets<Mesh>>().get(id).unwrap();
                let expected=VertexAttributeValues::Float32x3(vec![
                    m.transform_point3(Vec3::ZERO).to_array(),
                    m.transform_point3(Vec3::X).to_array(),
                    m.transform_point3(Vec3::Y).to_array(),
                ]);
                assert_eq!(mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).unwrap(),&expected);
                let VertexAttributeValues::Float32x3(n)=mesh.try_attribute(Mesh::ATTRIBUTE_NORMAL).unwrap() else{panic!("test normal format")};
                assert!(n.iter().all(|&x|Vec3::from_array(x).abs_diff_eq(Vec3::X,1e-5)));
                assert_eq!(mesh.try_indices_option().unwrap(),extra.cpu.try_indices_option().unwrap());
                assert_eq!(mesh.try_attribute(Mesh::ATTRIBUTE_UV_0).unwrap(),extra.cpu.try_attribute(Mesh::ATTRIBUTE_UV_0).unwrap());
                assert!(mesh.try_attribute_option(Mesh::ATTRIBUTE_JOINT_INDEX).unwrap().is_none());
                assert!(mesh.try_attribute_option(Mesh::ATTRIBUTE_JOINT_WEIGHT).unwrap().is_none());
            }
            assert_eq!(world.resource::<Assets<Mesh>>().len(),2);
        }
        assert_eq!(extra.cpu.asset_usage,RenderAssetUsages::RENDER_WORLD);
        assert!(extra.cpu.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).is_some());
        // Deliberately corrupt the old lifetime; a real extraction leaves its handle in Assets.
        world.resource_mut::<Assets<Mesh>>().get_mut(&old3p).unwrap().asset_usage=RenderAssetUsages::RENDER_WORLD;
        let _ = extract(&mut world, &old3p);
        let c=draw(&mut cache,&mut world,owner,false,0,&extra).unwrap();
        assert_ne!(a,c);
        assert!(world.resource::<Assets<Mesh>>().get(&old3p).is_none());
        assert_eq!(draw(&mut cache,&mut world,owner,false,0,&extra).unwrap(),c);
        world.resource_mut::<Assets<Mesh>>().remove(old1p.id());
        let d=draw(&mut cache,&mut world,owner,true,0,&extra).unwrap();
        assert_ne!(b,d);
        assert_eq!(world.resource::<Assets<Mesh>>().len(),2);

        // A new body/armor generation or another variant/template may not reuse the prior mesh.
        let owner=AccessoryOwner{root:world.spawn_empty().id(),generation:2,..owner};
        let e=draw(&mut cache,&mut world,owner,true,0,&extra).unwrap();
        assert_ne!(d,e);
        extra.cpu=Arc::new((*extra.cpu).clone());
        let f=draw(&mut cache,&mut world,owner,true,0,&extra).unwrap();
        assert_ne!(e,f);
        assert_eq!(world.resource::<Assets<Mesh>>().len(),2);
        cache.clear(&mut world);
        assert!(world.resource::<Assets<Mesh>>().is_empty());
        let reentry=AccessoryOwner{generation:3,..owner};
        assert_ne!(draw(&mut cache,&mut world,reentry,true,0,&extra).unwrap(),f);
    }

    #[test]
    fn accessory_rigid_buffers_stay_gpu_only_and_invalid_pose_is_not_published() {
        let (mut world, owner, mut extra) = setup();
        let mut cache = Accessories::default();
        extra.palette.clear();
        let a=draw(&mut cache,&mut world,owner,false,0,&extra).unwrap();
        let id=world.get::<Mesh3d>(a).unwrap().0.clone();
        let _=extract(&mut world,&id);
        assert_eq!(draw(&mut cache,&mut world,owner,false,0,&extra).unwrap(),a);
        extra.palette.push(Mat4::IDENTITY);
        let b=draw(&mut cache,&mut world,owner,false,0,&extra).unwrap();
        assert_ne!(a,b);
        extra.palette[0].w_axis.x=f32::NAN;
        assert_eq!(draw(&mut cache,&mut world,owner,false,0,&extra),Err("attachment-deform"));
        assert!(world.resource::<Assets<Mesh>>().is_empty());
        assert!(cache.cache.is_empty());
    }
}

struct Stamp {
    clock: Use,
    phase: Phase,
    root: Entity,
    carrier: Entity,
    lens: Lens,
    first: bool,
    valid: bool,
    reason: &'static str,
    seed: Option<Use>,
    roster: HashMap<Entity, Part>,
    arms_in_frustum: u8,
    reach: f32,
    private: Option<Entity>,
    active_parts: Vec<Entity>,
    required: Vec<Vec<Entity>>,
    mounted: Vec<Entity>,
    muzzle: Option<[f32; 3]>,
    casing: Option<([f32; 3], [f32; 3])>,
}
#[derive(Resource, Default)]
pub(super) struct Session {
    tick: u32,
    active: bool,
    hidden: bool,
    ready: bool,
    arms_fov: f32,
    reader: Reader,
    samples: Option<(Sample, Sample)>,
    clip_tilt: f32,
    registration: Option<Registration>,
    solved: Option<Published>,
    cuts: Option<(Entity,clip_profiles::CutState)>,
    refusal: Option<&'static str>,
    undo: Undo,
    shot: Option<Stamp>,
    arms: Option<Arms>,
    fists: crate::t45_wear::FistsStatus,
    accessories: Accessories,
    owner: Option<(Use, Entity)>,
    trace_commit: Option<(Entity, Entity, u32, u32, bool, &'static str)>,
    trace_filter: Option<(Entity, u32, bool, &'static str)>,
}
impl Session {
    pub fn begin(&mut self, tick: u32) {
        self.tick = tick;
        self.active = false;
        self.samples = None;
        self.solved = None;
        self.refusal = None;
    }
    pub fn start(&mut self, hidden: bool, arms_fov: f32, fists: crate::t45_wear::FistsStatus) {
        self.active = true;
        self.hidden = hidden;
        self.arms_fov = arms_fov;
        self.fists = fists;
        self.ready = fists.ready || fists.drawing || fists.holstering || fists.guard_only;
    }
    pub fn owner(&mut self, stamp: Option<Use>, root: Entity, anim: &mut WeaponAnim) {
        let same = self.owner.zip(stamp).is_some_and(|((old, actor), now)| {
            actor == root
                && old.frame == now.frame
                && old.serial == now.serial
                && old.tick.checked_add(1) == Some(now.tick)
        });
        if !same {
            self.cuts = None;
            self.reader = Reader::default();
            if self.owner.is_some() {
                anim.worn_action.invalidate();
                anim.worn_action.begin_frame(true);
            }
        }
        self.owner = stamp.map(|s| (s, root));
    }
    pub fn sample(
        &mut self,
        r: Record,
        body: &mut Body,
        m: &Motion,
        ctx: &mut ActorCtx,
        models: &Query<&Model>,
        stance: Stance,
        pitch: f32,
        anim: &mut WeaponAnim,
    ) {
        let pair = anim
            .worn_action
            .companion(&r)
            .ok_or("no-companion")
            .and_then(|other| {
                if r.serial != other.serial
                    || r.third_person == other.third_person
                    || r.form != other.form
                    || r.frame != other.frame
                    || r.role != other.role
                    || r.mask != other.mask
                    || r.wearer != other.wearer
                    || r.generation() != other.generation()
                    || r.presentation_only() != other.presentation_only()
                    || (r.phase - other.phase).abs() > 0.0001
                    || !other.crossings.is_empty()
                {
                    return Err("companion-mismatch");
                }
                let active = self.reader.run(r, body, m, ctx, models, stance, pitch)?;
                let peer = self
                    .reader
                    .run(other, body, m, ctx, models, stance, pitch)?;
                Ok((active, peer))
            });
        match pair {
            Ok((active, peer)) => {
                anim.worn_action.paired_ready(&active.record, &peer.record);
                let r = &active.record;
                if !r.presentation_only() && !active.authored_draw_gap
                    && anim.worn_action.permits(Some(r.form), r.mask)
                {
                    anim.worn_apply_timing(r);
                }
                let [_, (_, up), (_, down)] = aim_weights(pitch);
                self.clip_tilt = up - down;
                self.samples = Some((active, peer));
            }
            Err(reason) => {
                self.refusal = Some(reason);
                anim.worn_action.invalidate();
            }
        }
    }
}
pub(super) fn restore(world: &mut World) {
    world.resource_scope(|world, mut session: Mut<Session>| {
        session.undo.restore(world);
        session.shot = None;
        session.active = false;
        session.samples = None;
        session.solved = None;
    });
}
fn record_descendants(world: &World, root: Entity, part: Part, out: &mut HashMap<Entity, Part>) {
    let mut stack = vec![root];
    while let Some(parent) = stack.pop() {
        if let Some(children) = world.get::<Children>(parent) {
            for e in children.iter() {
                if world.get::<Mesh3d>(e).is_some() {
                    out.insert(e, part);
                }
                stack.push(e);
            }
        }
    }
}
fn stamp(world: &mut World, s: &Session) -> Option<Stamp> {
    if !s.active || world.resource::<FrameCount>().0 != s.tick {
        return None;
    }
    let lens = Lens::get(world, s.arms_fov)?;
    let u = world.resource::<crate::furniture::PlayerUse>();
    if !u.source_courier_active() {
        return None;
    }
    let (clock, phase, _, _) = u.source_draw_clock(s.tick)?;
    let resolved = world.resource::<handoff::ResolvedFrame>();
    if resolved.stamp != Some(clock) {
        return None;
    }
    let carrier = resolved.entity?;
    let body = world.resource::<PlayerBody>().body.as_ref()?;
    let root = body.third.root;
    let mut roster = HashMap::new();
    record_descendants(world, root, Part::Pilot, &mut roster);
    record_descendants(world, carrier, Part::Exterior, &mut roster);
    for d in &body.third.drawn {
        if d.arm
            && !d.head
            && !handoff::device(world, root, d.entity)
            && belongs(world, d.entity, root)
        {
            roster.insert(d.entity, Part::TransitionArm);
        }
    }
    super::f4paport_transition::classify(world, root, phase, &mut roster);
    // Exclude stale stock holders, duplicate hand models and released
    // props from every camera. Active parts are explicitly re-admitted.
    if phase.rider() && s.samples.is_some() {
        for rig in std::iter::once(&body.third).chain(body.first.as_ref()) {
            for part in &rig.weapon_parts {
                roster.insert(part.entity, Part::Inactive);
            }
        }
    }
    let j = world.resource::<handoff::Journal>();
    if let Some((original, surface)) = j.draw {
        roster.insert(original, Part::Exterior);
        roster.insert(surface, Part::Exterior);
    }
    let valid = j
        .result
        .is_some_and(|(stamp, p, _, commit)| commit && stamp == clock && p == phase);
    let reason = if valid {
        "ok"
    } else {
        j.result.map_or("no-transaction", |x| x.2)
    };
    let first = !world.resource::<PlayerControl>().third_person_view();
    Some(Stamp {
        clock,
        phase,
        carrier,
        root,
        lens,
        first,
        valid,
        reason,
        seed: j.seed(),
        roster,
        arms_in_frustum: 0,
        reach: 0.,
        private: None,
        active_parts: Vec::new(),
        required: Vec::new(),
        mounted: Vec::new(),
        muzzle: None,
        casing: None,
    })
}
fn can_set(world: &World, e: Entity) -> bool {
    world.get::<Mesh3d>(e).is_some()
        && world.get::<GlobalTransform>(e).is_some()
        && world.get::<Visibility>(e).is_some()
}
fn arm_pose(world: &mut World, s: &mut Session, v: &mut Stamp) -> Result<(), &'static str> {
    if !v.phase.rider() || s.hidden {
        return Ok(());
    }
    if !v.valid {
        return Err(v.reason);
    }
    if !s.ready && s.samples.is_none() {
        return Ok(());
    }
    if !v.first && s.samples.is_none() {
        return Ok(());
    }
    let (_, surface) = world.resource::<handoff::Journal>().draw.ok_or("surface")?;
    if v.first
        && s.arms
            .as_ref()
            .is_none_or(|a| !a.valid(world, v.carrier, surface))
    {
        s.accessories.clear(world);
        if let Some(old) = s.arms.take() {
            let _ = world.despawn(old.draw);
        }
        s.arms = Arms::new(world, v.carrier, surface);
    }
    if v.first && !can_set(world, s.arms.as_ref().ok_or("arm-topology")?.draw) {
        return Err("arm-draw");
    }
    let actor = world
        .get::<GlobalTransform>(v.root)
        .ok_or("actor-transform")?
        .to_matrix();
    if !actor.is_finite() || actor.determinant() <= 1e-7 {
        return Err("singular-root");
    }
    let mut local = None;
    let mut writes = Vec::new();
    if let Some((active, peer)) = &s.samples {
        if active.record.frame != v.clock.frame || active.record.third_person == v.first {
            return Err("owner-drift");
        }
        let p = s
            .solved
            .as_ref()
            .filter(|p| {
                p.exact(
                    v.clock,
                    v.root,
                    v.carrier,
                    if active.record.third_person {
                        active
                    } else {
                        peer
                    },
                )
            })
            .ok_or(s.refusal.unwrap_or("unpublished-3p"))?;
        v.reach = p.reach;
        // Keep the 3P backing surface and prop in phase even if the player is in 1P.
        for sample in [active, peer] {
            let first = !sample.record.third_person;
            if first && !v.first {
                continue;
            }
            let model = if first {
                v.lens.native() * sample.eye.ok_or("no-eye")?.inverse()
            } else {
                actor
            };
            // Solve the cuff in unprojected units. A display lens must not
            // distort the bone solve itself.
            if first {
                let arms = s.arms.as_ref().ok_or("arm-topology")?;
                let (points, normals) = arms.skin.first.held(sample).ok_or("first-retarget")?;
                local = Some((model, points, normals));
            }
            let visual_only = sample.record.presentation_only() || sample.authored_draw_gap;
            let mut groups = if sample.record.attached && !sample.record.released && !visual_only {
                vec![Vec::new(); sample.record.components.len()]
            } else {
                Vec::new()
            };
            for (index, extra) in sample.extras.iter().enumerate() {
                let owner = AccessoryOwner {
                    root: v.root, carrier: v.carrier, frame: v.clock.frame,
                    generation: v.clock.serial, form: sample.record.form, mask: sample.record.mask,
                };
                let e = s.accessories.surface(
                    world, owner, first, index, extra, (!first).then_some(&p.shifts),
                    || format!("run={} tick={} owner={:?} frame={:08X} armor_generation={} generation={} serial={} form={:08X}:{} view={} profile={} phase={:?}",
                        std::process::id(), v.clock.tick, v.root, v.clock.frame, v.clock.serial,
                        sample.record.generation(), sample.record.serial, sample.record.form, sample.record.mask,
                        if first {"1P"} else {"3P"}, sample.record.profile, v.phase),
                )?;
                if !can_set(world, e) {
                    return Err("attachment-draw");
                }
                // Rigid extras follow one owner. Skinned extras already applied
                // the per-joint correction, including two-sided wearables.
                let place = if first {
                    extra.place
                } else if !extra.palette.is_empty() {
                    p.item_turn * extra.place
                } else {
                    p.adjust(extra.side) * extra.place
                };
                let placement = model * place;
                if !placement.is_finite() {
                    return Err("invalid-extra");
                }
                writes.push((e, placement));
                v.roster
                    .insert(e, if first { Part::ViewItem } else { Part::Pilot });
                groups.get_mut(extra.group).ok_or("extra-count")?.push(e);
                if let Some((hand, kept, human)) = extra.wear_probe {
                    let r = &sample.record;
                    // Planned entity, not proof that it survived the camera filter.
                    // Join to F4PAPORT_VIEW by tick/frame/owner/route and entity id.
                    info!("F4PAPORT_WEARABLE,tick={},frame={:08X},owner={},state={:?},form={:08X}:{},profile={},route={},action={},role={},time={},phase={},group={},entity={},human={human},hand={hand},kept={kept},END",
                        v.clock.tick, v.clock.frame, v.root.to_bits(), v.phase, r.form, r.mask,
                        r.profile, r.route, r.serial, r.role, r.seconds, r.phase, extra.group, e.to_bits());
                }
            }
            for &e in &sample.mounts {
                let parent = world.get::<ChildOf>(e).ok_or("mount-parent")?.parent();
                let body = world
                    .resource::<PlayerBody>()
                    .body
                    .as_ref()
                    .ok_or("mount-rig")?;
                let rig = &body.third;
                if first
                    || !can_set(world, e)
                    || !belongs(world, e, v.root)
                    || !["Bip01 Spine2", "Bip01 Pelvis"].iter().any(|name| {
                        rig.animator
                            .skel
                            .by_name
                            .get(*name)
                            .and_then(|i| rig.animator.nodes.get(*i))
                            == Some(&parent)
                    })
                {
                    return Err("unowned-mount");
                }
                let basis = world
                    .get::<GlobalTransform>(parent)
                    .ok_or("mount-basis")?
                    .to_matrix();
                let local = world.get::<Transform>(e).ok_or("mount-local")?.to_matrix();
                let m = basis * local;
                if !m.is_finite() {
                    return Err("mount-invalid");
                }
                writes.push((e, m));
                v.roster.insert(e, Part::Pilot);
            }
            // One rigid correction *outside* the authored attachment and its
            // animated child chain. Release/detach never synthesize a draw.
            let socket = if first {
                model * sample.socket
            } else {
                model * p.adjust(sample.socket_side) * sample.socket
            };
            for &part in &sample.parts {
                let m = socket * sample.relative(world, part).ok_or("item-tree")?;
                if !can_set(world, part) || !m.is_finite() {
                    return Err("item-draw");
                }
                groups.first_mut().ok_or("extra-after-release")?.push(part);
                writes.push((part, m));
                v.roster
                    .insert(part, if first { Part::ViewItem } else { Part::Pilot });
            }
            if sample.axis.is_some() {
                axis_row(world, v, actor, model, socket, sample, p.head);
            }
            if groups.iter().any(Vec::is_empty) {
                return Err("empty-component");
            }
            if first == v.first {
                v.active_parts = groups.iter().flatten().copied().collect();
                v.required = groups;
                v.mounted = sample.mounts.clone();
                let node = |e| sample.relative(world, e).map(|m| socket * m);
                if !visual_only {
                    v.muzzle = sample.muzzle.and_then(node).map(|m| m.w_axis.truncate().to_array());
                    v.casing = sample.casing.and_then(node).map(|m| {
                        (
                            m.w_axis.truncate().to_array(),
                            m.transform_vector3(Vec3::Z).normalize_or_zero().to_array(),
                        )
                    });
                }
            }
        }
    } else if v.first {
        // Bare fists share only a semantic clock and action with the exterior.
        let arms = s.arms.as_ref().ok_or("arm-topology")?;
        let (positions, normals) = arms.skin.first.fist(s.fists).ok_or("first-track")?;
        local = Some((v.lens.native(), positions, normals));
    }
    if let Some((model, positions, normals)) = local {
        let arms = s.arms.as_ref().ok_or("arm-topology")?;
        if !model.is_finite() {
            return Err("invalid-lens");
        }
        v.arms_in_frustum = v.lens.visible(model, &positions, &arms.side);
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        let mut mesh = meshes.get_mut(&arms.mesh).ok_or("arm-mesh")?;
        let len = positions.len();
        if normals.len() != len
            || editable_layout(&mesh) != Some(len)
            || !positions.iter().chain(normals.iter()).flatten().all(|c| c.is_finite())
        {
            return Err("arm-attributes");
        }
        // No extraction can run between the two validated writes in this exclusive system.
        mesh.try_insert_attribute(Mesh::ATTRIBUTE_POSITION, positions).map_err(|_| "arm-position")?;
        mesh.try_insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals).map_err(|_| "arm-normal")?;
        writes.push((arms.draw, model));
        v.roster.insert(arms.draw, Part::ViewArm);
        v.private = Some(arms.draw);
    }
    for (e, m) in writes {
        s.undo.set(world, e, m);
    }
    Ok(())
}
pub(super) fn present(world: &mut World) {
    world.resource_scope(|world, mut session: Mut<Session>| {
        let s = &mut *session;
        let Some(mut v) = stamp(world, s) else {
            s.accessories.clear(world);
            if let Some(a) = s.arms.take() {
                let _ = world.despawn(a.draw);
            }
            if s.samples.is_some() {
                world.resource_mut::<WeaponAnim>().worn_action.invalidate();
            }
            if trace() {
                if let Some((root, carrier, frame, generation, first, _)) = s.trace_commit.take() {
                    info!("F4PAPORT_PRESENT_STATE run={} tick={} root={root:?} carrier={carrier:?} frame={frame:08X} armor_generation={generation} first={first} reason=no-stamp",
                        std::process::id(), world.resource::<FrameCount>().0);
                }
                s.trace_filter=None;
            }
            s.owner = None;
            s.reader = Reader::default();
            return;
        };
        if let Err(reason) = arm_pose(world, s, &mut v) {
            s.refusal = Some(reason);
            if s.samples.take().is_some() {
                world.resource_mut::<WeaponAnim>().worn_action.invalidate();
                s.undo.restore(world);
                v.active_parts.clear();
                v.required.clear();
                v.mounted.clear();
                v.private = None;
                // Reuse the live fist surface if a new item cannot be proven.
                if s.ready && v.valid && v.first {
                    let _ = arm_pose(world, s, &mut v);
                }
            }
        }
        if trace() {
            let reason=if !v.valid {v.reason} else {s.refusal.unwrap_or("ok")};
            let now=(v.root,v.carrier,v.clock.frame,v.clock.serial,v.first,reason);
            let prior=s.trace_commit.replace(now);
            if prior!=Some(now) {
                let old_root=prior.map(|x|x.0);
                let action=s.samples.as_ref().map(|(a,_)|
                    (a.record.generation(),a.record.serial,a.record.form,a.record.mask,a.record.profile.as_str()));
                info!("F4PAPORT_PRESENT_STATE run={} tick={} root={:?} carrier={:?} frame={:08X} armor_generation={} first={} phase={:?} reason={reason} prior_root={old_root:?} action={action:?} roster={}",
                    std::process::id(),v.clock.tick,v.root,v.carrier,v.clock.frame,v.clock.serial,v.first,v.phase,v.roster.len());
            }
        }
        s.shot = Some(v);
    });
}

// Only for optical review. This probe never supplies a pose, a permission,
// a visibility decision or a gameplay direction. Points are in Bevy world.
fn optical_axis(camera: Mat4, axis: Vec3) -> Option<f32> {
    let horizontal = |v: Vec3| Vec3::new(v.x, 0., v.z).try_normalize();
    let f = horizontal(-camera.z_axis.truncate())?;
    let r = horizontal(camera.x_axis.truncate())?;
    let d = horizontal(axis)?;
    let (x, y) = (d.dot(r), d.dot(f));
    ((x * x + y * y) > 1e-8).then(|| x.atan2(y).to_degrees())
}
fn angle_delta(a: f32, b: f32) -> f32 {
    (a - b + 180.).rem_euclid(360.) - 180.
}
fn axis_ndc(camera: Mat4, near: f32, fov: f32, aspect: f32, pt: Vec3) -> Option<[f32; 2]> {
    let p = camera.inverse().transform_point3(pt);
    let scale = -p.z * (0.5 * fov).tan();
    let xy = [p.x / (aspect * scale), p.y / scale];
    (-p.z > near && xy.iter().all(|x| x.is_finite())).then_some(xy)
}
fn packed<const N: usize>(v: [f32; N]) -> String {
    v.map(|x| x.to_string()).join(";")
}
fn axis_row(
    world: &World,
    v: &Stamp,
    actor: Mat4,
    model: Mat4,
    socket: Mat4,
    sample: &Sample,
    head: Option<Vec3>,
) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static ROWS: AtomicU32 = AtomicU32::new(0);
    let Some(obs) = sample.axis.as_deref() else {
        return;
    };
    if ROWS
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |i| {
            (i < 8192).then_some(i + 1)
        })
        .is_err()
    {
        return;
    }
    let r = &sample.record;
    let first = !r.third_person;
    let mut reason = "ok";
    let missing = String::from("NA");
    let (mut before, mut after, mut clearance) = (f32::NAN, f32::NAN, f32::NAN);
    let (mut near, mut far, mut old_near, mut old_far) = (
        missing.clone(),
        missing.clone(),
        missing.clone(),
        missing.clone(),
    );
    let matrix = |m: Mat4| packed(m.to_cols_array());
    let mut paths = missing.clone();
    if !r.attached || r.released {
        reason = "detached"
    } else if r.bipl_only || sample.parts.is_empty() {
        reason = "no_rigid_segment"
    } else if let Some((base, tip)) = obs.anchors {
        paths = format!("{};{}", matrix(base), matrix(tip));
        let project = |p| {
            axis_ndc(v.lens.world, v.lens.near, v.lens.fov, v.lens.aspect, p)
                .map(packed)
                .unwrap_or_else(|| missing.clone())
        };
        let measure = |m: Mat4| {
            let o = (m * base).w_axis.truncate();
            let d = ((m * tip).w_axis.truncate() - o).try_normalize()?;
            let yaw = optical_axis(v.lens.world, d)?;
            Some((yaw, project(o + 64. * d), project(o + 1024. * d)))
        };
        if let (Some(a), Some(b)) = (measure(model * sample.socket), measure(socket)) {
            (before, old_near, old_far) = a;
            (after, near, far) = b;
            if !first {
                if let Some(h) = head {
                    let o = (socket * base).w_axis.truncate();
                    let d = (socket * tip).w_axis.truncate() - o;
                    let t = ((h - o).dot(d) / d.length_squared()).clamp(0., 1.);
                    clearance = h.distance(o + d * t);
                }
            }
        } else {
            reason = "degenerate"
        }
    } else {
        reason = "no_marker_pair"
    }
    let child = sample
        .parts
        .first()
        .and_then(|&e| sample.relative(world, e));
    let bone = |j: usize| obs.bones[j].map(matrix).unwrap_or_else(|| missing.clone());
    let view = if first { "1P" } else { "3P" };
    let camera = if v.first { "1P" } else { "3P" };
    let stance = match obs.stance {
        Stance::Stand => "stand",
        Stance::Sneak => "sneak",
        #[allow(unreachable_patterns)]
        _ => "other",
    };
    let delta = angle_delta(after, before);
    info!("F4PAPORT_AXIS,tick={},camera={camera},view={view},active={},frame={:08X},owner={},wearer={:08X},action={},form={:08X}:{},profile={},route={},role={},stance={stance},variant={},clip_sha256={},clock_route={},clock_s={},native_s={},phase={},pitch={},fov_rad={},aspect={},near={},mag={},parent={},attached={},released={},reference_deg={before},measured_deg={after},delta_deg={delta},ref64={old_near},ref1024={old_far},ndc64={near},ndc1024={far},head_proxy_u={clearance},valid={},reason={reason},camera_m={},actor_m={},model_m={},bip_m={},nonaccum_m={},spine_m={},socket_m={},final_m={},anchors_m={paths},part_m={}",
       v.clock.tick,first==v.first,v.clock.frame,v.clock.serial,r.wearer,r.serial,r.form,r.mask,r.profile,r.route,r.role,r.variant,r.clip_hash,r.clock_route,r.clock_seconds,r.seconds,r.phase,obs.pitch,v.lens.fov,v.lens.aspect,v.lens.near,v.lens.mag,r.attachment,r.attached,r.released,reason=="ok",matrix(v.lens.world),matrix(actor),matrix(model),bone(0),bone(1),bone(2),matrix(sample.socket),matrix(socket),child.map(matrix).unwrap_or(missing));
}

pub(super) fn trace() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("F4PAPORT_TRACE_VIEWS").is_ok_and(|v| v == "1"))
}
pub(super) fn filter_local(world: &mut World) {
    world.resource_scope(|world,mut session:Mut<Session>|{
        let s=&mut *session;
        let Some(v)=s.shot.as_ref() else{super::f4paport_transition::missing_stamp(world);return;};
        let tick=world.resource::<FrameCount>().0;
        let control=world.resource::<PlayerControl>();
        let pov=control.pov;
        let third=control.third_person_view();
        let same=tick==v.clock.tick && third!=v.first &&
            world.resource::<handoff::ResolvedFrame>().entity==Some(v.carrier) &&
            world.resource::<PlayerBody>().body.as_ref().is_some_and(|b|b.third.root==v.root);
        let mut active=Vec::new();
        let mut found=false;
        let trace_on=trace();
        let kind=if trace_on {
            world.resource::<PlayerBody>().body.as_ref().filter(|b|b.third.root==v.root)
                .map(|b|b.third.drawn.iter().map(|d|(d.entity,(d.head,d.arm))).collect::<HashMap<_,_>>())
                .unwrap_or_default()
        } else {HashMap::new()};
        let tally=|entities:&[Entity]|{
            let mut n=[0usize;4];
            for e in entities {
                if let Some(p)=v.roster.get(e) {
                    let (face,arm)=kind.get(e).copied().unwrap_or_default();
                    n[0]+=1;
                    n[1]+=usize::from(face);
                    n[2]+=usize::from(arm || p.arm() || *p==Part::ViewArm);
                    n[3]+=usize::from(*p==Part::Exterior);
                }
            }
            n
        };
        let mut before=[0;4];
        // Only camera lists. No collision changes, no shared layer changes,
        // and no light visibility or shadow list edits.
        let policy=super::f4paport_transition::policy(world,v.phase,v.carrier,v.root,v.lens.world,v.lens.fov,v.lens.aspect,v.lens.near,v.valid,s.hidden);
        let mut cameras=world.query::<(Entity,&mut VisibleEntities)>();
        for (id,mut visible) in cameras.iter_mut(world){
            let local=id==v.lens.id;
            if !local && v.private.is_none() && s.samples.is_none(){continue;}
            let rows=visible.get_mut(TypeId::of::<Mesh3d>());
            if local && trace_on {
                before=tally(rows);
            }
            super::f4paport_transition::filter(rows,&v.roster,local,if same {v.first} else {!third},same,policy,tick,id);
            if local{
                found=true;
                active.extend(rows.iter().copied().filter(|e|v.roster.contains_key(e)));
            }
        }
        let mut receipt=false;
        let mut confirmed_reload=false;
        if let Some((a,peer))=&s.samples{
            let mut anim=world.resource_mut::<WeaponAnim>();
            let arms=if v.first {
                v.private.is_some_and(|e|active.contains(&e))
                    && !(v.arms_in_frustum==0 && a.record.role=="aim" && a.record.attached)
            }else{
                active.iter().any(|e|v.roster.get(e)==Some(&Part::Exterior))
            };
            let visual_only=a.record.presentation_only() || a.authored_draw_gap;
            let item=if a.record.attached&&!a.record.released&&!visual_only {
                v.required.len()==a.record.components.len() &&
                v.required.iter().all(|component|component.iter().any(|e|active.contains(e)))
            }else{
                // The donor intentionally contains no attached item before
                // attach, after detach or after release. Still require real hands.
                v.required.is_empty() && v.active_parts.is_empty()
            };
            // A body-mounted shape may be outside the camera, but never
            // grant a receipt solely because a backpack happened to be visible.
            if trace() && !v.mounted.is_empty(){
                info!("F4PAPORT_MOUNT,{tick},{},{}",v.mounted.len(),v.mounted.iter().filter(|e|active.contains(e)).count());
            }
            if same && found && v.valid && !s.hidden && item && arms {
                let confirmed=if a.authored_draw_gap {
                    anim.worn_action.confirm_authored_draw_gap(&a.record,&peer.record)
                } else {
                    anim.worn_action.confirm(&a.record,&a.actual_clip,&a.actual_model,&a.record.role,third,v.lens.fov.to_degrees())
                };
                if confirmed && !visual_only {
                    anim.worn_apply_timing(&a.record);
                    anim.muzzle=v.muzzle;anim.casing=v.casing;
                    receipt=true;
                    confirmed_reload=true; // The bridge accepts only the exact pending reload span.
                } else if visual_only {
                    anim.muzzle=None;anim.casing=None;
                }
            }else if same && found && v.valid && !s.hidden && (!item || !arms) {
                // No authorization on culled output. A validated pair still
                // owns its clock; a camera miss is not a second draw command.
                if trace() {
                    use std::sync::atomic::{AtomicU32,Ordering};
                    static MISSES:AtomicU32=AtomicU32::new(0);
                    if MISSES.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|i|(i<1024).then_some(i+1)).is_ok(){
                        info!("F4PAPORT_CULL,tick={tick},frame={:08X},owner={},action={},view={},profile={},route={},arms={arms},item={item}",v.clock.frame,v.clock.serial,a.record.serial,if third{"3P"}else{"1P"},a.record.profile,a.record.route);
                    }
                }
                anim.worn_action.withhold_draw(&a.record,&peer.record);
            }else{anim.worn_action.invalidate();}
        }
        s.cuts=if receipt && third {
            s.solved.as_ref().and_then(|p|p.cut.map(|c|(p.carrier,c)))
        } else {None};
        if confirmed_reload {
            if let Some((a,peer))=&s.samples {
                crate::anim_sounds::confirmed_worn_reload(world,&a.record,&a.clip,&peer.clip);
            }
        }
        if !trace(){return;}
        let reason=if !same {"stale-stamp"} else if !found {"no-camera-list"}
            else if !v.valid {v.reason} else {"ok"};
        let after=tally(&active);
        let key=(v.root,v.clock.serial,v.first,reason);
        if s.trace_filter.replace(key)!=Some(key) {
            let all=v.roster.keys().copied().collect::<Vec<_>>();
            let expected=tally(&all);
            info!("F4PAPORT_FILTER_STATE run={} tick={tick} owner={:?} carrier={:?} frame={:08X} armor_generation={} first={} phase={:?} expected={expected:?} before={before:?} after={after:?} counts=total/head/arms/shell reason={reason}",
                std::process::id(),v.root,v.carrier,v.clock.frame,v.clock.serial,v.first,v.phase);
        }
        let ids=|part|active.iter().filter(|e|v.roster.get(e)==Some(&part))
            .map(|e|e.to_bits().to_string()).collect::<Vec<_>>().join("|");
        let (profile,role,serial,phase,route,rate)=s.samples.as_ref().map_or(("-","-",0,0.,"-",0.),|(a,_)|
            (a.record.profile.as_str(),a.record.role.as_str(),a.record.serial,a.record.phase,a.record.route.as_str(),a.record.rate));
        // save_input is the current preference serialized by save.rs, not a
        // claim that the user made a save. Verify actual reload independently.
        let seed=v.seed.map(|x|format!("{:08X}:{}:{}",x.frame,x.serial,x.tick)).unwrap_or_default();
        let matrix=v.lens.world.to_cols_array().iter().map(f32::to_string).collect::<Vec<_>>().join("|");
        info!("F4PAPORT_VIEW,{tick},{:08X},{},{:?},{},{},{pov:?},{},{},{},{},{},{},{},{},{},{},{},{seed},{},{},{},{},{},{},{},{profile},{role},{serial},{phase},{rate},{route},{receipt},{},{matrix},END",
            v.clock.frame,v.clock.serial,v.phase,v.carrier.to_bits(),v.root.to_bits(),if third{"3P"}else{"1P"},
            v.valid,if v.valid{"committed"}else{v.reason},found && same,ids(Part::Pilot),ids(Part::TransitionArm),
            ids(Part::Exterior),ids(Part::ViewArm),ids(Part::ViewItem),v.lens.id.to_bits(),s.hidden,
            v.lens.fov.to_degrees(),v.lens.aspect,v.lens.near,v.lens.mag,v.arms_in_frustum,v.reach,
            s.ready,s.refusal.unwrap_or("-"));
    });
}
