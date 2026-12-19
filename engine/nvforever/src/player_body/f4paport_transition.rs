//! One-frame local presentation for a source-backed power-frame transition.
//! Read only the committed skeleton and the live lens. Never set perspective,
//! reparent geometry, create a second player, or mutate the pose transaction.
use super::f4paport_source_handoff as handoff;
use super::f4paport_source_handoff_rules::Phase;
use super::f4paport_view::belongs;
use super::f4paport_view_rules::{self as rules, Part, View};
use super::{PlayerBody, PlayerControl, NECK_TURN};
use bevy::camera::visibility::VisibleEntities;
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use std::{any::TypeId, collections::HashMap};

use super::f4paport_head_ecs::camera_draws;
use super::f4paport_view_rules::{Eye, Mode};
use bevy::camera::visibility::RenderLayers;
use bevy::mesh::{
    skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    PrimitiveTopology, VertexAttributeValues,
};

// Render-only assets may still have a handle after their CPU data is extracted.
fn skin_weights(mesh: &Mesh) -> Option<nvf_assets::actor::SkinWeights<'_>> {
    let VertexAttributeValues::Uint16x4(joints) =
        mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_INDEX).ok()?
    else {
        return None;
    };
    let VertexAttributeValues::Float32x4(weights) =
        mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).ok()?
    else {
        return None;
    };
    (joints.len() == weights.len()).then_some((joints, weights))
}

// The actor spawner parents rigid devices under the real ForeTwist. A skin,
// in contrast, is parented to the root: test the weights of referenced
// vertices, not the full joint palette (mixed sleeves keep unused vertices).
fn influences(world: &World, e: Entity, bones: &[Entity]) -> bool {
    if bones.is_empty() {
        return false;
    }
    let Some(skin) = world.get::<SkinnedMesh>(e) else {
        return bones.iter().any(|&b| belongs(world, e, b));
    };
    let Some(mesh) = world
        .get::<Mesh3d>(e)
        .and_then(|id| world.get_resource::<Assets<Mesh>>()?.get(&id.0))
    else {
        return false;
    };
    let Some((indices, weights)) = skin_weights(mesh) else {
        return false;
    };
    let used = |i: usize| {
        let (Some(j), Some(w)) = (indices.get(i), weights.get(i)) else {
            return false;
        };
        (0..4).any(|k| {
            w[k].is_finite()
                && w[k] > 0.
                && skin
                    .joints
                    .get(j[k] as usize)
                    .is_some_and(|b| bones.contains(b))
        })
    };
    match mesh.try_indices_option() {
        Ok(Some(idx)) => idx.iter().any(used),
        Ok(None) => (0..weights.len()).any(used),
        Err(_) => false,
    }
}

pub(super) fn classify(
    world: &World,
    root: Entity,
    phase: Phase,
    roster: &mut HashMap<Entity, Part>,
) {
    let interaction = rules::interaction(phase);
    // Tag the physical device even on transfer ticks for accounting; only
    // the interaction mode can admit it to a first-person list.
    let Some(body) = world.resource::<PlayerBody>().body.as_ref() else {
        return;
    };
    if body.third.root != root {
        return;
    }
    let rig = &body.third.animator;
    let node = |name: &str| {
        let e = *rig.nodes.get(*rig.skel.by_name.get(name)?)?;
        point(world, root, e).map(|_| e)
    };
    let wrist = node("Bip01 L ForeTwist");
    let forearm = node("Bip01 L Forearm");
    let left: Vec<_> = wrist.into_iter().chain(forearm).collect();
    let trunk: Vec<_> = [
        "Bip01 Spine1",
        "Bip01 Spine2",
        "Bip01 L Clavicle",
        "Bip01 R Clavicle",
    ]
    .into_iter()
    .filter_map(node)
    .collect();
    let sleeve = |e| {
        world
            .get::<Name>(e)
            .and_then(|name| fnv_actor::mesh::pipboy_sleeve(name.as_str()))
    };
    let explicit = interaction
        && body
            .third
            .drawn
            .iter()
            .any(|d| d.arm && !d.head && sleeve(d.entity) == Some(true));
    let mut ordinal = 0;
    for d in &body.third.drawn {
        let slot = ordinal;
        if d.transition_torso {
            ordinal += 1;
        }
        let e = d.entity;
        if d.head || !belongs(world, e, root) || world.get::<Mesh3d>(e).is_none() {
            continue;
        }
        let Some(p) = roster.get_mut(&e) else {
            continue;
        };
        if handoff::device(world, root, e) {
            // Only marked physical draws from this root; no name-based
            // promotion of the UI model, the left glove, or untagged children.
            if *p == Part::Pilot {
                let attached = wrist.is_some_and(|w| belongs(world, e, w))
                    && point(world, root, e).is_some()
                    && world.get::<SkinnedMesh>(e).is_none();
                *p = if attached {
                    Part::Device
                } else {
                    Part::UnboundDevice
                };
            }
        } else if interaction && d.arm && *p == Part::TransitionArm {
            // An explicit PipBoyOn/0n sleeve always wins. Do not let a
            // glove, a right-only draw, or an off-sleeve replace it.
            let named = match sleeve(e) {
                Some(on) => on,
                None => {
                    !explicit
                        && world.get::<Name>(e).is_some_and(|name| {
                            fnv_actor::first_person::is_first_person_shape(name.as_str())
                        })
                }
            };
            if named && influences(world, e, &left) {
                *p = Part::LeftSleeve;
            }
        } else if d.transition_torso && !d.arm && *p == Part::Pilot {
            *p = Part::TransitionTorso {
                slot,
                left: interaction && !explicit && influences(world, e, &left),
                trunk: interaction && influences(world, e, &trunk),
            };
        }
    }
}

fn point(world: &World, owner: Entity, id: Entity) -> Option<Vec3> {
    if !belongs(world, id, owner) {
        return None;
    }
    let v = world.get::<GlobalTransform>(id)?.translation();
    v.is_finite().then_some(v)
}

// Use current world-space bone positions rather than distance to a parked
// reference or a hard-coded clip time. The shoulder line spans the aperture;
// its half-width is a conservative clearance radius around the upper shell.
fn shell_clear(world: &World, carrier: Entity, eye: Vec3, near: f32) -> Option<bool> {
    let frame = world.get::<crate::object_anims::GroupRig>(carrier)?;
    let node = |name: &str| point(world, carrier, frame.node(name)?);
    let l = node("T45_LArm_UpperArm")?;
    let r = node("T45_RArm_UpperArm")?;
    let span = l.distance(r) * 0.5;
    if !span.is_finite() || span <= 0. {
        return None;
    }
    let center = (l + r) * 0.5;
    let chest = node("T45_Chest")?;
    let rear = node("T45_Back_Armor")?;
    let head = node("T45_Head").unwrap_or(center);
    Some(
        [head, center, chest, rear]
            .into_iter()
            .all(|p| eye.distance(p) > near + span),
    )
}

// The old sphere is a broad-phase proxy. If it overlaps the lens, test the
// actual posed triangle bounds against BOTH the collar volume and frustum.
// A visible rim or near-plane cut rejects that draw, not every other piece.
// Conservative AABB rejection only; never edit vertices, add rows or claim
// to make a hole in a single combined mesh.
struct LensGuard {
    local: Mat4,
    head: Vec3,
    radius: f32,
    sx: f32,
    sy: f32,
    near: f32,
}
impl LensGuard {
    fn may_intersect(&self, tri: [Vec3; 3]) -> bool {
        let [a, b, c] = tri;
        let lo = a.min(b).min(c);
        let hi = a.max(b).max(c);
        let overlaps = |low: Vec3, high: Vec3| {
            let d = -low.z;
            low.cmple(high).all()
                && d >= self.near
                && low.x <= d * self.sx
                && high.x >= -d * self.sx
                && low.y <= d * self.sy
                && high.y >= -d * self.sy
        };
        if -hi.z <= self.near && overlaps(lo, hi) {
            return true;
        }
        let radius = Vec3::splat(self.radius);
        overlaps(lo.max(self.head - radius), hi.min(self.head + radius))
    }
    // A triangle bound can hit the collar and frustum without any part of
    // that triangle inside both. Refine only that ambiguous case.
    fn intersects(&self, tri: [Vec3; 3]) -> bool {
        const EPS: f32 = 1e-4;
        let planes = [
            (Vec3::new(1., 0., -self.sx), EPS),
            (Vec3::new(-1., 0., -self.sx), EPS),
            (Vec3::new(0., 1., -self.sy), EPS),
            (Vec3::new(0., -1., -self.sy), EPS),
            (-Vec3::Z, EPS - self.near),
        ];
        let lo = tri[0].min(tri[1]).min(tri[2]).z;
        let hi = tri[0].max(tri[1]).max(tri[2]).z;
        let mut hull = [Vec3::ZERO; 14];
        hull[..3].copy_from_slice(&tri);
        if lo <= -self.near + EPS && hi >= -self.near - EPS
            && clipped(hull, 3, planes.into_iter().chain([(Vec3::Z, self.near + EPS)]))
        {
            return true;
        }
        let r = self.radius + EPS;
        clipped(hull, 3, planes.into_iter().chain([Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z]
            .map(|axis| (axis, r - axis.dot(self.head)))))
    }

    fn clearance(&self, world: &World, root: Entity, e: Entity) -> Option<(bool, bool)> {
        if !belongs(world, e, root) {
            return None;
        }
        let mesh = world
            .get_resource::<Assets<Mesh>>()?
            .get(&world.get::<Mesh3d>(e)?.0)?;
        if mesh.primitive_topology() != PrimitiveTopology::TriangleList {
            return None;
        }
        let VertexAttributeValues::Float32x3(pos) =
            mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()?
        else {
            return None;
        };
        let skin = world.get::<SkinnedMesh>(e);
        let mut points = Vec::with_capacity(pos.len());
        if let Some(skin) = skin {
            let (indices, weights) = skin_weights(mesh)?;
            if indices.len() != pos.len() {
                return None;
            }
            let binds = world
                .get_resource::<Assets<SkinnedMeshInverseBindposes>>()?
                .get(&skin.inverse_bindposes)?;
            let mut joints = Vec::with_capacity(skin.joints.len());
            for (i, &joint) in skin.joints.iter().enumerate() {
                if joint == e || !belongs(world, joint, root) {
                    return None;
                }
                joints.push(
                    self.local
                        * world.get::<GlobalTransform>(joint)?.to_matrix()
                        * *binds.get(i)?,
                );
            }
            for ((&v, ii), ww) in pos.iter().zip(indices).zip(weights) {
                let mut q = Vec3::ZERO;
                let mut weight = 0.;
                for k in 0..4 {
                    if ww[k] == 0. {
                        continue;
                    }
                    if !ww[k].is_finite() || ww[k] < 0. {
                        return None;
                    }
                    q += joints
                        .get(ii[k] as usize)?
                        .transform_point3(Vec3::from_array(v))
                        * ww[k];
                    weight += ww[k];
                }
                if (weight - 1.).abs() > 0.01 {
                    return None;
                }
                points.push(q);
            }
        } else {
            let m = self.local * world.get::<GlobalTransform>(e)?.to_matrix();
            points.extend(pos.iter().map(|&v| m.transform_point3(Vec3::from_array(v))));
        }
        if points.iter().any(|p| !p.is_finite()) {
            return None;
        }
        let mut seen = 0usize;
        let mut tri = [Vec3::ZERO; 3];
        let mut legacy_clear = true;
        let mut test = |i: usize| -> Option<bool> {
            tri[seen % 3] = *points.get(i)?;
            seen += 1;
            if seen % 3 != 0 || !self.may_intersect(tri) {
                return Some(true);
            }
            legacy_clear = false;
            Some(!self.intersects(tri))
        };
        if let Some(indices) = mesh.try_indices_option().ok()? {
            for i in indices.iter() {
                if !test(i)? {
                    return Some((false, false));
                }
            }
        } else {
            for i in 0..points.len() {
                if !test(i)? {
                    return Some((false, false));
                }
            }
        }
        (seen > 0 && seen % 3 == 0).then_some((true, legacy_clear))
    }

    #[cfg(test)]
    fn clear(&self, world: &World, root: Entity, e: Entity) -> Option<bool> {
        self.clearance(world, root, e).map(|(safe, _)| safe)
    }
}

// Clip the posed triangle against a convex set of camera-space half-planes.
fn clipped(mut vertices: [Vec3; 14], mut len: usize, planes: impl Iterator<Item = (Vec3, f32)>) -> bool {
    for (normal, offset) in planes {
        let mut next = [Vec3::ZERO; 14];
        let mut n = 0;
        let mut prev = vertices[len - 1];
        let mut d_prev = normal.dot(prev) + offset;
        for &p in &vertices[..len] {
            let d = normal.dot(p) + offset;
            if !d_prev.is_finite() || !d.is_finite() {
                return true; // Data too large to prove safe.
            }
            if (d_prev < 0.) != (d < 0.) {
                if n == next.len() { return true; }
                next[n] = prev.lerp(p, d_prev / (d_prev - d));
                n += 1;
            }
            if d >= 0. {
                if n == next.len() { return true; }
                next[n] = p;
                n += 1;
            }
            (prev, d_prev) = (p, d);
        }
        if n == 0 {
            return false;
        }
        (vertices, len) = (next, n);
    }
    true
}

// Near vertical, reconstruct the yaw of the same camera from its right
// vector. Normalizing an almost zero forward projection is unstable, and
// storing the previous yaw would leak another tick's or camera's decision.
fn heading(forward: Vec3, right: Vec3) -> Option<(Vec3, bool)> {
    let flat = forward - Vec3::Y * forward.y;
    if flat.length_squared() < 1e-6 {
        Some((Vec3::Y.cross(right).try_normalize()?, true))
    } else {
        Some((flat.try_normalize()?, false))
    }
}

fn outfit_clear(
    world: &World,
    root: Entity,
    camera: Mat4,
    vertical: f32,
    aspect: f32,
    near: f32,
    probe: &mut Eye,
) -> Result<(), &'static str> {
    let eye = camera.w_axis.truncate();
    let forward = -camera.z_axis.truncate();
    let body = world
        .resource::<PlayerBody>()
        .body
        .as_ref()
        .ok_or("missing-body")?;
    if body.third.root != root {
        return Err("owner-changed");
    }
    let rig = &body.third.animator;
    let node = |name: &str| point(world, root, *rig.nodes.get(*rig.skel.by_name.get(name)?)?);
    let neck = node("Bip01 Neck1").ok_or("missing-neck")?;
    let head = node("Bip01 Head").ok_or("missing-head")?;
    let offset = eye - head;
    let collar = (head - neck).length().min(offset.length()) * 0.5;
    probe.distance = Some(collar.is_finite() && collar > 0. && neck.distance(eye) > near + collar);
    let facing = (offset - Vec3::Y * offset.y).try_normalize();
    probe.facing = Some(facing.is_some());
    let look = heading(forward, camera.x_axis.truncate());
    probe.vertical_basis = look.map(|x| x.1);
    probe.yaw = facing
        .zip(look)
        .map(|(face, (dir, _))| face.dot(dir) >= NECK_TURN.cos());
    let inv = camera.inverse();
    if !inv.is_finite() {
        return Err("invalid-inverse");
    }
    let h = inv.transform_point3(head);
    probe.rim = Some(rules::outside_rim(
        h.to_array(),
        collar,
        vertical,
        aspect,
        near,
    ));
    probe.center_visible = Some(rules::admitted(h.x, h.y, -h.z, vertical, aspect, near));
    if probe.distance != Some(true) {
        return Err("neck-distance");
    }
    if probe.yaw.is_none() {
        return Err("unresolved-heading");
    }
    if probe.yaw != Some(true) {
        return Err("yaw-limit");
    }
    if probe.rim == Some(true) {
        return Ok(());
    }
    if probe.center_visible == Some(true) {
        return Err("head-center-visible");
    }
    let sy = (vertical * 0.5).tan();
    let lens = LensGuard {
        local: inv,
        head: h,
        radius: collar,
        sx: sy * aspect,
        sy,
        near,
    };
    let mut mask = 0u64;
    let mut wrist_mask = 0u64;
    for (slot, d) in body
        .third
        .drawn
        .iter()
        .filter(|d| d.transition_torso)
        .enumerate()
    {
        if slot >= 64 || d.head || d.arm || handoff::device(world, root, d.entity) {
            probe.unavailable += 1;
            continue;
        }
        match lens.clearance(world, root, d.entity) {
            Some((true, legacy_clear)) => {
                mask |= 1u64 << slot;
                if legacy_clear { wrist_mask |= 1u64 << slot; }
            }
            Some((false, _)) => probe.rejected += 1,
            None => probe.unavailable += 1,
        }
    }
    probe.safe = Some(mask);
    probe.wrist_safe = Some(wrist_mask);
    if mask != 0 {
        Ok(())
    } else if probe.unavailable != 0 {
        Err("rim-draw-unavailable")
    } else {
        Err("rim-or-near-cut")
    }
}

pub(super) fn policy(
    world: &World,
    phase: Phase,
    carrier: Entity,
    root: Entity,
    camera: Mat4,
    vertical: f32,
    aspect: f32,
    near: f32,
    valid: bool,
    hidden: bool,
) -> View {
    let mut probe = Eye::default();
    probe.pitch = (-camera.z_axis.truncate())
        .try_normalize()
        .map(|v| v.y.clamp(-1., 1.).asin().to_degrees());
    let (mode, reason) = if !valid {
        (Mode::Interior, "uncommitted")
    } else if phase.rider() && hidden {
        (Mode::Interior, "hidden")
    } else if phase.rider() {
        (Mode::Worn, "worn")
    } else if !rules::interaction(phase) {
        (Mode::Interior, "transfer")
    } else if !camera.is_finite() || !rules::camera_ok(vertical, aspect, near) {
        (Mode::Interior, "invalid-lens")
    } else {
        probe.shell = shell_clear(world, carrier, camera.w_axis.truncate(), near);
        let check = if hidden {
            Err("hidden")
        } else {
            outfit_clear(world, root, camera, vertical, aspect, near, &mut probe)
        };
        (
            Mode::Interaction {
                torso: check.is_ok(),
                shell: probe.shell == Some(true),
            },
            check.err().unwrap_or(if probe.safe.is_some() {
                "posed-clear"
            } else {
                "level-clear"
            }),
        )
    };
    if trace() {
        // After visibility propagation: this is the normal world/body layer
        // test, not evidence that this specific camera saw any pixels.
        let tick = world.resource::<FrameCount>().0;
        if let Some(body) = world
            .resource::<PlayerBody>()
            .body
            .as_ref()
            .filter(|b| b.third.root == root)
        {
            let mut tagged = 0;
            for d in &body.third.drawn {
                let e = d.entity;
                if !handoff::device(world, root, e) {
                    if !phase.rider() && (d.transition_torso || d.arm) {
                        let layer = world
                            .get::<Visibility>(e)
                            .map(|v| camera_draws(v, world.get::<RenderLayers>(e)));
                        let inherited = world.get::<InheritedVisibility>(e).map(|v| v.get());
                        info!("F4PAPORT_OUTFIT tick={tick} root={} entity={} torso={} arm={} layer_visible={layer:?} inherited={inherited:?} mesh={}",root.to_bits(),e.to_bits(),d.transition_torso,d.arm,world.get::<Mesh3d>(e).is_some());
                    }
                    continue;
                }
                tagged += 1;
                let layer = world
                    .get::<Visibility>(e)
                    .map(|v| camera_draws(v, world.get::<RenderLayers>(e)));
                let inherited = world.get::<InheritedVisibility>(e).map(|v| v.get());
                let twist = body
                    .third
                    .animator
                    .skel
                    .by_name
                    .get("Bip01 L ForeTwist")
                    .and_then(|i| body.third.animator.nodes.get(*i))
                    .map(|&joint| belongs(world, e, joint));
                info!("F4PAPORT_WRIST tick={tick} root={} entity={} under_root={} twist={twist:?} layer_visible={layer:?} inherited={inherited:?} mesh={} skinned={}",root.to_bits(),e.to_bits(),belongs(world,e,root),world.get::<Mesh3d>(e).is_some(),world.get::<SkinnedMesh>(e).is_some());
            }
            if tagged == 0 {
                info!(
                    "F4PAPORT_WRIST tick={tick} root={} tagged=0",
                    root.to_bits()
                );
            }
        }
    }
    View {
        phase,
        root: root.to_bits(),
        carrier: carrier.to_bits(),
        valid,
        hidden,
        reason,
        mode,
        eye: probe,
    }
}

fn trace() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("F4PAPORT_TRACE_VIEWS").is_ok_and(|s| s == "1"))
}

#[derive(Default, Debug)]
struct Count {
    torso: usize,
    arms: usize,
    device: usize,
    shell: usize,
    backing: usize,
    view_arm: usize,
    view_item: usize,
    unbound: usize,
}
fn count(rows: &[Entity], roster: &HashMap<Entity, Part>) -> Count {
    let mut c = Count::default();
    for e in rows {
        let Some(&p) = roster.get(e) else {
            continue;
        };
        c.torso += usize::from(p.torso());
        c.arms += usize::from(p.arm());
        c.device += usize::from(p.wrist());
        c.shell += usize::from(p == Part::Exterior);
        c.backing += usize::from(p == Part::Pilot);
        c.view_arm += usize::from(p == Part::ViewArm);
        c.view_item += usize::from(p == Part::ViewItem);
        c.unbound += usize::from(p == Part::UnboundDevice);
    }
    c
}

pub(super) fn filter(
    rows: &mut Vec<Entity>,
    roster: &HashMap<Entity, Part>,
    local: bool,
    first: bool,
    current: bool,
    view: View,
    tick: u32,
    camera: Entity,
) {
    let before = trace().then(|| count(rows, roster));
    let mut supported = false;
    let mut wrist_supported = false;
    let mut left = false;
    let mode = view.mode;
    if local
        && first
        && current
        && view.valid
        && !view.hidden
        && matches!(mode, Mode::Interaction { torso: true, .. })
    {
        // Query only surviving rows from THIS camera. A glove alone does not
        // support a device. Never let an isolated belt rescue a cut torso.
        for e in rows.iter() {
            match roster.get(e).copied() {
                Some(Part::TransitionTorso {
                    slot,
                    left: sleeve,
                    trunk,
                }) if view.safe(slot) => {
                    supported |= trunk;
                    if view.eye.wrist_safe.is_none_or(|m| slot < 64 && m & (1u64 << slot) != 0) {
                        wrist_supported |= trunk;
                        left |= sleeve;
                    }
                }
                Some(Part::LeftSleeve) => left = true,
                _ => (),
            }
        }
    }
    let mut wrist = std::collections::HashSet::new();
    rows.retain(|e| {
        let Some(&p) = roster.get(e) else {
            return true;
        };
        if local && first {
            match p {
                Part::TransitionTorso { slot, .. } if !view.safe(slot) => return false,
                Part::Device if !wrist_supported || !left || !wrist.insert(*e) => return false,
                _ => (),
            }
        }
        rules::keep(p, local, first, current, mode, supported)
    });
    if let Some(b) = before {
        let c = count(rows, roster);
        let id = camera.to_bits();
        let a = view.eye;
        let reason = if !local || !first {
            "world"
        } else if !current {
            "stale"
        } else if matches!(mode, Mode::Interaction { torso: true, .. })
            && !roster.values().any(|p| p.torso())
        {
            "no-torso-registered"
        } else if matches!(mode, Mode::Interaction { torso: true, .. }) && b.torso == 0 {
            "no-torso-in-list"
        } else if matches!(mode, Mode::Interaction { torso: true, .. }) && !supported {
            "no-safe-support"
        } else {
            view.reason
        };
        let registered_torso = roster.values().filter(|p| p.torso()).count();
        let device_reason = if !local || !first {
            "world"
        } else if !supported {
            "no-interaction"
        } else if b.device == 0 {
            "absent-from-list"
        } else if b.device == b.unbound {
            "no-wrist-binding"
        } else if !left {
            "no-left-sleeve"
        } else {
            "attached"
        };
        info!("F4PAPORT_CAMERA tick={tick} camera={id} local={local} first={first} current={current} policy={mode:?} supported={supported} torso={} arms={} shell={} backing={} view_arm={} view_item={}",
              c.torso,c.arms,c.shell,c.backing,c.view_arm,c.view_item);
        info!("F4PAPORT_TRANSITION tick={tick} camera={id} local={local} first={first} phase={:?} root={} carrier={} pitch_deg={:?} valid={} hidden={} current={current} neck_distance={:?} facing={:?} vertical_basis={:?} yaw_ok={:?} rim_outside={:?} center_visible={:?} shell_clear={:?} safe_mask={:?} unavailable={} rejected={} support={supported} left={left} gate={} reason={reason} wrist={device_reason} registered_torso={registered_torso} before_torso={} before_arm={} before_device={} before_shell={} before_unbound={} after_torso={} after_arm={} after_device={} after_shell={}",
              view.phase,view.root,view.carrier,a.pitch,view.valid,view.hidden,a.distance,a.facing,a.vertical_basis,a.yaw,a.rim,a.center_visible,a.shell,a.safe,a.unavailable,a.rejected,view.reason,b.torso,b.arms,b.device,b.shell,b.unbound,c.torso,c.arms,c.device,c.shell);
    }
}

// An invalid lens or an incomplete one-tick owner during reload must not
// expose the first-person viewer to the inside of the stock head. With no
// positive carrier identity never hide a parked or neighbouring frame.
pub(super) fn missing_stamp(world: &mut World) {
    let Some(use_state) = world.get_resource::<crate::furniture::PlayerUse>() else {
        return;
    };
    if !use_state.source_courier_active()
        || !world
            .get_resource::<PlayerControl>()
            .is_some_and(|p| !p.third_person_view())
    {
        return;
    }
    let tick = world.resource::<FrameCount>().0;
    let resolved = world.resource::<handoff::ResolvedFrame>();
    let carrier = use_state
        .source_draw_clock(tick)
        .and_then(|(clock, _, _, _)| {
            (resolved.stamp == Some(clock))
                .then_some(resolved.entity)
                .flatten()
        });
    let root = world
        .resource::<PlayerBody>()
        .body
        .as_ref()
        .map(|b| b.third.root);
    if root.is_none() && carrier.is_none() {
        return;
    }
    let mut cameras = world.query_filtered::<(Entity, &Camera), With<nvf_play::PlayerCamera>>();
    let Ok((id, camera)) = cameras.single(world) else {
        return;
    };
    if !camera.is_active {
        return;
    }
    let mut blocked = Vec::new();
    let mut stack: Vec<_> = root.into_iter().chain(carrier).collect();
    while let Some(parent) = stack.pop() {
        if let Some(children) = world.get::<Children>(parent) {
            for child in children.iter() {
                if world.get::<Mesh3d>(child).is_some() {
                    blocked.push(child);
                }
                stack.push(child);
            }
        }
    }
    if let Some(mut visible) = world.get_mut::<VisibleEntities>(id) {
        visible
            .get_mut(TypeId::of::<Mesh3d>())
            .retain(|e| !blocked.contains(e));
    }
    if trace() {
        info!(
            "F4PAPORT_CAMERA tick={tick} camera={} policy=NoStamp",
            id.to_bits()
        );
        info!("F4PAPORT_TRANSITION tick={tick} camera={} local=true first=true phase=unknown root={root:?} carrier={carrier:?} pitch_deg=None valid=false reason=missing-stamp before=unknown after=unknown",id.to_bits());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_activated_shell_never_takes_the_parked_one() {
        let mut world = World::new();
        let [arm, torso, face, shell, parked, cam] =
            std::array::from_fn(|_| world.spawn_empty().id());
        let roster = HashMap::from([
            (arm, Part::TransitionArm),
            (
                torso,
                Part::TransitionTorso {
                    slot: 0,
                    left: false,
                    trunk: true,
                },
            ),
            (face, Part::Pilot),
            (shell, Part::Exterior),
        ]);
        let visible = vec![arm, torso, face, shell, parked];
        let view = interaction();
        let mut rows = visible.clone();
        filter(&mut rows, &roster, true, true, true, view, 1, cam);
        assert_eq!(rows, [arm, torso, shell, parked]);
        let mut rows = vec![arm, shell, parked];
        filter(&mut rows, &roster, true, true, true, view, 2, cam);
        assert_eq!(rows, [shell, parked]);
        for (local, first, current, expected) in [
            (true, false, true, visible.clone()),
            (false, true, true, visible.clone()),
            (true, true, false, vec![parked]),
            (true, false, false, visible.clone()),
        ] {
            let mut rows = visible.clone();
            filter(&mut rows, &roster, local, first, current, view, 3, cam);
            assert_eq!(rows, expected);
        }
    }

    fn interaction() -> View {
        View {
            phase: Phase::Entry(120.),
            root: 1,
            carrier: 2,
            valid: true,
            hidden: false,
            reason: "fixture",
            mode: Mode::Interaction {
                torso: true,
                shell: true,
            },
            eye: Eye::default(),
        }
    }

    #[test]
    fn same_frame_gaze_no_history() {
        let h = Vec3::new(0., -3., -2.);
        let guard = LensGuard {
            local: Mat4::IDENTITY,
            head: h,
            radius: 1.,
            sx: 1.,
            sy: 1.,
            near: 1.,
        };
        // Correct downward basis and an overly conservative sphere that
        // clips the lens but not an actual shirt below that volume.
        assert!(!rules::outside_rim(
            h.to_array(),
            1.,
            std::f32::consts::FRAC_PI_2,
            1.,
            1.
        ));
        assert!(!rules::admitted(
            0.,
            -3.,
            2.,
            std::f32::consts::FRAC_PI_2,
            1.,
            1.
        ));
        let clear = [
            Vec3::new(-0.3, -2., -6.),
            Vec3::new(0.3, -2., -6.),
            Vec3::new(0., -1., -5.),
        ];
        let rim = [
            Vec3::new(0., -2., -2.5),
            Vec3::new(0., -3., -2.),
            Vec3::new(1., -2., -3.),
        ];
        assert!(!guard.intersects(clear));
        assert!(guard.may_intersect(rim));
        assert!(guard.intersects([Vec3::new(0., 0., -1.), Vec3::ZERO, Vec3::new(0., 0., -2.)]));
        for f in [
            -Vec3::Z,
            Vec3::new(0., -0.98, -0.2),
            Vec3::new(0., -1., -0.000001),
            -Vec3::Y,
            -Vec3::Z,
        ] {
            let (yaw, _) = heading(f, Vec3::X).unwrap();
            assert!(yaw.dot(-Vec3::Z) > 0.999);
        }
        assert!(heading(-Vec3::Y, Vec3::Y).is_none());
        assert!(heading(Vec3::X, Vec3::Z).unwrap().0.dot(-Vec3::Z) < NECK_TURN.cos());
    }
    #[test]
    fn only_attached_device_with_current_left_sleeve() {
        let mut world = World::new();
        let [trunk, sleeve, glove, tag, orphan, hood, parked, cam, foreign] =
            std::array::from_fn(|_| world.spawn_empty().id());
        let mut roster = HashMap::from([
            (
                trunk,
                Part::TransitionTorso {
                    slot: 0,
                    left: false,
                    trunk: true,
                },
            ),
            (
                hood,
                Part::TransitionTorso {
                    slot: 1,
                    left: false,
                    trunk: false,
                },
            ),
            (sleeve, Part::LeftSleeve),
            (glove, Part::TransitionArm),
            (tag, Part::Device),
            (orphan, Part::UnboundDevice),
            (foreign, Part::Pilot),
        ]);
        let mut v = interaction();
        v.eye.safe = Some(1);
        let mut rows = vec![
            trunk, sleeve, glove, tag, tag, orphan, hood, parked, foreign,
        ];
        filter(&mut rows, &roster, true, true, true, v, 1, cam);
        assert_eq!(rows, [trunk, sleeve, glove, tag, parked]);
        let mut rows = vec![trunk, glove, tag, orphan, hood];
        filter(&mut rows, &roster, true, true, true, v, 2, cam);
        assert_eq!(rows, [trunk, glove]);
        let mut rows = vec![glove, tag, sleeve, hood, parked];
        filter(&mut rows, &roster, true, true, true, v, 3, cam);
        assert_eq!(rows, [parked]);
        roster.insert(
            trunk,
            Part::TransitionTorso {
                slot: 0,
                left: true,
                trunk: true,
            },
        );
        let mut rows = vec![trunk, tag];
        filter(&mut rows, &roster, true, true, true, v, 4, cam);
        assert_eq!(rows, [trunk, tag]);
        for (local, first, current, hidden, kept) in [
            (true, true, false, false, false),
            (true, true, true, true, false),
            (true, false, true, false, true),
            (false, true, true, false, true),
        ] {
            let mut rows = vec![trunk, sleeve, tag, parked];
            let mut sample = v;
            sample.hidden = hidden;
            filter(&mut rows, &roster, local, first, current, sample, 5, cam);
            assert_eq!(rows.contains(&tag), kept);
            assert!(rows.contains(&parked));
        }
    }
    #[test]
    fn wrist_chain_requires_the_real_twist_not_a_sibling_or_another_root() {
        let mut world = World::new();
        let [root, wrist, mid, part, other, wrong] =
            std::array::from_fn(|_| world.spawn_empty().id());
        for (e, parent) in [(wrist, root), (mid, wrist), (part, mid), (wrong, other)] {
            world.entity_mut(e).insert(ChildOf(parent));
        }
        assert!(belongs(&world, part, wrist) && belongs(&world, part, root));
        assert!(!belongs(&world, wrong, wrist));
        assert!(!belongs(&world, root, wrist));
    }

    fn extracted_outfit(
        usage: bevy::asset::RenderAssetUsages,
    ) -> (World, Entity, Entity, Entity, Entity) {
        use bevy::asset::RenderAssetUsages;
        use bevy::mesh::Indices;

        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, usage)
            .with_inserted_attribute(
                Mesh::ATTRIBUTE_POSITION,
                vec![
                    [0.0, -3.0, -2.0],
                    [-0.3, -2.0, -6.0],
                    [0.3, -2.0, -6.0],
                    [0.0, -1.0, -5.0],
                ],
            )
            .with_inserted_attribute(
                Mesh::ATTRIBUTE_JOINT_INDEX,
                VertexAttributeValues::Uint16x4(vec![[1, 0, 0, 0], [0; 4], [0; 4], [0; 4]]),
            )
            .with_inserted_attribute(
                Mesh::ATTRIBUTE_JOINT_WEIGHT,
                vec![[1.0_f32, 0.0, 0.0, 0.0]; 4],
            )
            .with_inserted_indices(Indices::U32(vec![1, 2, 3]));

        // Match Bevy's extract_render_asset branches, without a render app or GPU.
        let render_copy = if usage == RenderAssetUsages::RENDER_WORLD {
            mesh.take_gpu_data().unwrap()
        } else {
            mesh.clone()
        };
        assert!(render_copy.try_attribute(Mesh::ATTRIBUTE_POSITION).is_ok());
        assert_eq!(
            mesh.try_indices().is_ok(),
            usage.contains(RenderAssetUsages::MAIN_WORLD)
        );
        assert_eq!(
            mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).is_ok(),
            usage.contains(RenderAssetUsages::MAIN_WORLD)
        );

        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
        let mut inverse_binds = Assets::<SkinnedMeshInverseBindposes>::default();
        let binds = inverse_binds.add(SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY; 2]));
        world.insert_resource(inverse_binds);

        let root = world.spawn_empty().id();
        let bone = world.spawn((ChildOf(root), GlobalTransform::IDENTITY)).id();
        let unused = world.spawn((ChildOf(root), GlobalTransform::IDENTITY)).id();
        let draw = world
            .spawn((
                ChildOf(root),
                Mesh3d(mesh),
                SkinnedMesh {
                    inverse_bindposes: binds,
                    joints: vec![bone, unused],
                },
            ))
            .id();
        (world, root, draw, bone, unused)
    }

    fn fixture_lens() -> LensGuard {
        LensGuard {
            local: Mat4::IDENTITY,
            head: Vec3::new(0.0, -3.0, -2.0),
            radius: 1.0,
            sx: 1.0,
            sy: 1.0,
            near: 1.0,
        }
    }

    #[test]
    fn exact_rim_test_keeps_clear_triangle_with_overlapping_bounds() {
        let lens = LensGuard { head: Vec3::new(0., 0., -3.), radius: 0.5, ..fixture_lens() };
        let clear = [Vec3::new(2., 0., -3.), Vec3::new(0., 2., -3.), Vec3::new(2., 2., -3.)];
        assert!(lens.may_intersect(clear));
        assert!(!lens.intersects(clear));
        let rim = [Vec3::new(-2., 0., -3.), Vec3::new(2., 0., -3.), Vec3::new(2., 2., -3.)];
        assert!(lens.intersects(rim));
        let cut = [Vec3::new(-0.5, 0., -2.), Vec3::new(0., 0.5, -0.5), Vec3::new(0.5, 0., -2.)];
        assert!(lens.intersects(cut));
    }

    #[test]
    fn recovered_trunk_does_not_change_wrist_or_shell_admission() {
        let mut world = World::new();
        let [trunk, sleeve, device, shell, cam] = std::array::from_fn(|_| world.spawn_empty().id());
        let parts = HashMap::from([
            (trunk, Part::TransitionTorso { slot: 0, trunk: true, left: true }),
            (sleeve, Part::TransitionArm),
            (device, Part::Device),
            (shell, Part::Exterior),
        ]);
        let mut v = interaction();
        v.eye.safe = Some(1);
        v.eye.wrist_safe = Some(0);
        let mut rows = vec![trunk, sleeve, device, shell];
        filter(&mut rows, &parts, true, true, true, v, 0, cam);
        assert_eq!(rows, vec![trunk, sleeve, shell]);
    }

    #[test]
    fn render_only_extracted_sleeve_fails_closed() {
        use bevy::asset::RenderAssetUsages;
        let (world, _, draw, bone, _) = extracted_outfit(RenderAssetUsages::RENDER_WORLD);
        assert!(!influences(&world, draw, &[bone]));
    }

    #[test]
    fn render_only_extracted_torso_fails_closed() {
        use bevy::asset::RenderAssetUsages;
        let (world, root, draw, _, _) = extracted_outfit(RenderAssetUsages::RENDER_WORLD);
        assert_eq!(fixture_lens().clear(&world, root, draw), None);
    }

    #[test]
    fn retained_indexed_outfit_keeps_valid_coverage_without_admitting_clipping() {
        use bevy::asset::RenderAssetUsages;
        let retained = RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;
        let (world, root, draw, bone, unused) = extracted_outfit(retained);
        assert!(influences(&world, draw, &[bone]));
        // Vertex 0 has the other joint and lies inside the head volume, but
        // does not appear in the index buffer. It must not count as a sleeve.
        assert!(!influences(&world, draw, &[unused]));
        assert_eq!(fixture_lens().clear(&world, root, draw), Some(true));

        let clipping = LensGuard {
            head: Vec3::new(0.0, -1.6, -5.5),
            ..fixture_lens()
        };
        assert_eq!(clipping.clear(&world, root, draw), Some(false));
    }
}
