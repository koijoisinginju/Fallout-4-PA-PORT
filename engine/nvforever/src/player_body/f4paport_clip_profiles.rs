//! Per-clip exterior PA keyframes. These are absolute bend/roll guides in the
//! actor's basis, not a time filter. Paired-reach profiles preserve one shared item registration.
use super::solve::Solution;
use bevy::math::{Mat4, Quat, Vec3};

use crate::player_body::f4paport_exterior_role::{self as exterior, Kind};

fn guide(
    route: &str,
    primary: &str,
    digest: &str,
    role: &str,
    t: f32,
    duration: f32,
) -> Option<(Kind, Vec3, f32)> {
    let row = exterior::select(route, primary)?;
    if row.digest != digest
        || row.role != role
        || !duration.is_finite()
        || (row.duration - duration).abs() > 0.00001
        || !(0.0 < t && t < duration)
    {
        return None;
    }
    let at = (row.keys.len() - 1) as f32 * (t / duration);
    let i = at.floor() as usize;
    let a = row.keys.get(i)?;
    let b = row.keys.get(i + 1)?;
    let k = at.fract();
    let weight = a[3] + (b[3] - a[3]) * k;
    if !(0.00001..=1.0).contains(&weight) {
        return None;
    }
    let v = |q: &[f32; 4]| Vec3::new(q[0], q[1], q[2]);
    Some((row.kind, v(a).lerp(v(b), k), weight))
}

fn project(v: Vec3, n: Vec3) -> Option<Vec3> {
    let p = v - n * v.dot(n);
    (p.length_squared() > 1e-6)
        .then(|| p.try_normalize())
        .flatten()
}

fn about(q: Quat, from: Vec3, to: Vec3) -> Mat4 {
    Mat4::from_rotation_translation(q, to - q * from)
}

/// Apply only to the sampled PA lane. Keep socket, wrists, complete hands,
/// armor root, legs and owner clock unchanged. Every edit is all-or-nothing.
pub(super) fn apply(
    solved: &mut Solution,
    names: &[String],
    actor_to_frame: Mat4,
    primary: &str,
    route: &str,
    digest: &str,
    role: &str,
    seconds: f32,
    duration: f32,
    clip_tilt: f32,
) -> Option<()> {
    let (kind, v, weight) = guide(route, primary, digest, role, seconds, duration)?;
    // These three level actions have distinct authored up/down alternatives.
    // Replaying a level-space pole at full tilt can amplify the wrist turn.
    // Hand the arm back to the alternate as its authored layer takes over.
    let weight = if matches!(route, "R02515" | "R03025" | "R03640") {
        if !clip_tilt.is_finite() {
            return None;
        }
        let n = weight * smooth_step((0.325 - clip_tilt.abs()) / 0.225);
        if n <= 0.00001 {
            return None;
        }
        n
    } else {
        weight
    };
    let direction = actor_to_frame.transform_vector3(v).try_normalize()?;

    drive_arm(solved, names, kind, direction, weight)
}

fn drive_arm(
    solved: &mut Solution,
    names: &[String],
    kind: Kind,
    direction: Vec3,
    weight: f32,
) -> Option<()> {
    let (side, bones) = match kind {
        Kind::LeftElbow => (
            0,
            [
                "larm_upperarm",
                "larm_uppertwist1",
                "larm_uppertwist2",
                "larm_forearm1",
                "larm_forearm2",
                "larm_forearm3",
            ],
        ),
        _ => (
            1,
            [
                "rarm_upperarm",
                "rarm_uppertwist1",
                "rarm_uppertwist2",
                "rarm_forearm1",
                "rarm_forearm2",
                "rarm_forearm3",
            ],
        ),
    };
    let arm = &mut solved.arms[side];
    let (root, elbow, wrist) = (arm.root, arm.elbow, arm.achieved);
    let mut indices = [0; 6];
    for (j, name) in bones.iter().enumerate() {
        indices[j] = names.iter().position(|n| n == *name)?;
    }
    let (upper, lower, corrected) = match kind {
        Kind::RightSleeve => {
            // Transport the authored transverse axis onto this frame's real
            // shaft. The wrist has independent KF rotation and is never rolled.
            let n = (wrist - elbow).try_normalize()?;
            let q = Quat::from_array(solved.lane.get(indices[3])?.1);
            let a = project(q * Vec3::Z, n)?;
            let b = project(direction, n)?;
            let theta = n.dot(a.cross(b)).atan2(a.dot(b)) * weight;
            let delta = Quat::from_axis_angle(n, theta);
            (Mat4::IDENTITY, about(delta, elbow, elbow), elbow)
        }
        Kind::RightElbow | Kind::LeftElbow => {
            let axis = (wrist - root).try_normalize()?;
            let center = root + axis * axis.dot(elbow - root);
            let offset = elbow - center;
            if offset.length_squared() < 1e-6 {
                return None;
            }
            let target = project(direction, axis)?;
            let pole = offset.normalize().lerp(target, weight).try_normalize()?;
            let fixed = center + pole * offset.length();
            let turn = |u: Vec3, v: Vec3| {
                // Preserve the tiny endpoint keys too: the usual shortest-arc
                // helper snaps near-parallel vectors to identity.
                let a = u.try_normalize()?;
                let b = v.try_normalize()?;
                let w = 1.0 + a.dot(b);
                if w < 1e-5 {
                    return None;
                }
                let v = a.cross(b);
                Some(Quat::from_xyzw(v.x, v.y, v.z, w).normalize())
            };
            let up = turn(elbow - root, fixed - root)?;
            let low = turn(wrist - elbow, wrist - fixed)?;
            (about(up, root, root), about(low, elbow, fixed), fixed)
        }
    };
    if !upper.is_finite()
        || !lower.is_finite()
        || !corrected.is_finite()
        || (corrected.distance(root) - elbow.distance(root)).abs() > 0.001
        || (corrected.distance(wrist) - elbow.distance(wrist)).abs() > 0.001
    {
        return None;
    }
    let first = if matches!(kind, Kind::RightSleeve) {
        3
    } else {
        0
    };
    let mut pending = [([0.; 3], [0.; 4]); 6];
    for j in first..6 {
        let (p, q) = *solved.lane.get(indices[j])?;
        let m = if j < 3 { upper } else { lower };
        let point = m.transform_point3(Vec3::from_array(p));
        let rotation = (Quat::from_mat4(&m) * Quat::from_array(q)).normalize();
        if !rotation.is_finite() || !point.is_finite() || point.abs().max_element() > 256. {
            return None;
        }
        pending[j] = (point.to_array(), rotation.to_array());
    }
    for j in first..6 {
        solved.lane[indices[j]] = pending[j];
    }
    arm.elbow = corrected;
    if first == 0 {
        arm.upper_delta = upper * arm.upper_delta;
    }
    arm.lower_delta = lower * arm.lower_delta;
    Some(())
}

// Paired reach guides for verified exterior clips with an over-folded elbow.
// The actor's arm can fold farther than the frame because the link lengths
// differ. Move both hand targets together before solving, not one glove or
// the held model independently. The authoring landmarks and clocks never move.
#[rustfmt::skip]
const PAIRED_REACH: &[(&str, &str, f32)] = &[
    // 2hrattack5is.kf
    ("R01077","2da77675a89a45960be5fd0c0d0972b18ca21f262a966eef9695cd139f334f95",0.6666665077209473f32),
    // 2hrattack3is.kf
    ("R02002","367a5b3a68e554b7b130c041201e4780c0b24a99d4b80680bf9b53bd7c818fa2",1.3333330154418945f32),
    // sneak2hrattack3.kf
    ("R02008","928ca2cbe2e214aa17ad4a130e7234f6d3de1aa1d5e0e527e12195160c67123f",1.3333330154418945f32),
    // 2hrattack7is.kf
    ("R02892","789600179884bede30555cbeee09b1d412cbc0aa5c5790d3781eb25f34324ffd",1.1333332061767578f32),
    // 2hrattack9is.kf
    ("R03120","6e715a55440a3be3515eef199a4070216a31474f1f875eaf505d87bfb3fc2732",2.3333330154418945f32),
    // sneak2hrattack9is.kf
    ("R03129","e76e50620b1fc86b804bb7fd3e4511aa5b7b7bc6fdb6568afa26df3138d06d9f",2.3333330154418945f32),
    // 2hrattackleftis.kf
    ("R03290","51cb323498108af1311ce9b6c994833329697512d156427d949f06f63a7e893f",0.5f32),
];

fn smooth_step(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn paired_reach(
    original: &Solution,
    lane: &[super::solve::Joint],
    names: &[String],
    source: &std::collections::HashMap<String, Mat4>,
    actor_to_frame: Mat4,
    route: &str,
    digest: &str,
    role: &str,
    seconds: f32,
    duration: f32,
    up: f32,
) -> Option<Solution> {
    if role != "attack" || !seconds.is_finite() || !duration.is_finite()
        || !up.is_finite() || !(0.0..=1.0).contains(&up)
        || seconds <= 0. || seconds >= duration
    {
        return None;
    }
    let &(_, _, span) = PAIRED_REACH.iter().find(|&&(id, sha, _)|
        route == id && digest == sha
    )?;
    if (duration - span).abs() > 0.00001 {
        return None;
    }
    let arm = &original.arms[1];
    let ray = arm.requested - arm.root;
    let d = ray.length();
    if !d.is_finite() || !(1.0..10.0).contains(&d) {
        return None;
    }
    // The 9 U roll-off is tangent to the original reach at 10 U. Only
    // the measured fold area is affected. Fade close to zero-length rays
    // (ambiguous direction) and at both authored clip boundaries.
    let amount = if d <= 8. { 9. - d } else { 0.25 * (10. - d).powi(2) };
    let frames = (span * 60.).round();
    let edge = seconds.min(duration - seconds) * (frames / duration);
    let mut weight = smooth_step(edge * 0.5) * smooth_step(d - 1.);
    // The high alternate already has sufficient reach on this shared path.
    // Its other wrist runs out of reach if moved in tandem at high pitch.
    if route == "R02892" {
        weight *= smooth_step((0.60 - up) / 0.18);
    }
    let shift = if matches!(route, "R01077" | "R02002" | "R02008") {
        // A radial lift can pull the upper arm inwards through a wider stock.
        // Here the verified common grip supplies a better displacement axis.
        // Blend back to radial when the grip and the reach disagree.
        let line = original.arms[0].requested - arm.requested;
        let along = line.try_normalize()?;
        let normal = ray / d;
        let front = smooth_step((normal.dot(along) - 0.15) / 0.35)
            * smooth_step((0.50 - up) / 0.25);
        let axis = normal.lerp(along, front).try_normalize()?;
        let proj = axis.dot(ray);
        let goal = d + amount;
        let extent = (goal * goal - d * d + proj * proj).max(0.).sqrt() - proj;
        axis * (extent.clamp(0., 6.98) * weight)
    } else {
        ray * ((amount * weight) / d)
    };
    // The opposing wrist can already be at full extension near the end
    // of the downward alternate. Taper before its measured reach limit;
    // never stretch a link or pop back when the hard error gate trips.
    let shift = if route == "R02892" {
        let other = &original.arms[0];
        let cap = other.root.distance(other.elbow) + other.elbow.distance(other.achieved);
        let predicted = (other.requested - other.root + shift).length();
        shift * smooth_step((cap - predicted - 0.01) / 0.50)
    } else {
        shift
    };
    if !shift.is_finite() || shift.length_squared() <= 1e-10 || shift.length_squared() > 49. {
        return None;
    }
    // Adjust just the two source registration landmarks on a private copy.
    // The unchanged solve derives one common translation for the full arm
    // chains and for the existing presentation owner. No second prop offset.
    let delta = actor_to_frame.inverse().transform_vector3(shift).extend(0.);
    let mut shifted = source.clone();
    for name in ["larm_shoulder", "rarm_shoulder"] {
        shifted.get_mut(name)?.w_axis -= delta;
    }
    let result = super::solve::solve(lane, names, &shifted, actor_to_frame)?;
    let gap = |pose: &Solution| (pose.arms[0].residual() - pose.arms[1].residual()).length();
    if result.registration.distance(original.registration + shift) > 0.001
        || gap(&result) > gap(original) + 0.001
    {
        return None;
    }
    Some(result)
}


/// Retry a rejected spin sample only while its verified right-elbow track is active.
/// The short donor projection can lose perpendicularity at f32 precision. Preserve
/// its bend plane but give the hinge a unit-length perpendicular hint instead.
/// No joints of the original donor, arm lengths, or solver tolerances change.
pub(super) fn retry_spin(
    lane: &[super::solve::Joint],
    names: &[String],
    source: &std::collections::HashMap<String, Mat4>,
    to_frame: Mat4,
    route: &str,
    digest: &str,
    role: &str,
    seconds: f32,
    duration: f32,
) -> Option<Solution> {
    if !matches!(route, "R02748" | "R02751")
        || !matches!(guide(route, "", digest, role, seconds, duration)?, (Kind::RightElbow, _, _))
        || !to_frame.is_finite() || to_frame.determinant() <= 1e-7
    {
        return None;
    }
    let shoulder = |name: &str| {
        let i = names.iter().position(|s| s == name)?;
        Some(Vec3::from_array(lane.get(i)?.0))
    };
    let point = |key: &str| Some((to_frame * *source.get(key)?).w_axis.truncate());
    let root = shoulder("rarm_upperarm")?;
    let registration = (shoulder("larm_upperarm")? + root
        - point("larm_shoulder")? - point("rarm_shoulder")?) * 0.5;
    let axis = (point("rarm_hand")? + registration - root).try_normalize()?;
    let offset = point("rarm_elbow")? + registration - root;
    let perpendicular = axis.cross(offset.cross(axis));
    if !(0.001..0.125).contains(&perpendicular.length()) {
        return None;
    }
    let hint = root - registration + perpendicular.try_normalize()?;
    let mut donor = source.clone();
    donor.get_mut("rarm_elbow")?.w_axis = to_frame.inverse().transform_point3(hint).extend(1.);
    super::solve::solve(lane, names, &donor, to_frame)
}

// Third-person melee presentation only. Clip times below are native seconds.
// One-handed accessories and skin-mounted pairs have separable wrists. No
// shared two-handed grip, uncovered hands or camera pose uses these rules.
type ArmWindow = Option<[f32; 4]>;
struct MeleeClip {
    route: &'static str,
    digest: &'static str,
    duration: f32,
    parent: &'static str,
    sides: [ArmWindow; 2],
}

#[rustfmt::skip]
static MELEE_CLIPS: &[MeleeClip] = &[
    MeleeClip { route: "R01281", digest: "60ec592256b461fadc101371a6d7c2c8bdcde1eeb6eaa529a1cfe2aa7db9bca9", duration: 1.133333683013916, parent: "Bip01 R Hand", sides: [Some([0.040, 0.1120, 0.1950, 0.2650]), None] },
    MeleeClip { route: "R02721", digest: "795ad92df029c693551cb7192c8c72c1a74c02641b5b0f5cd6024809d3a5774f", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R02724", digest: "795ad92df029c693551cb7192c8c72c1a74c02641b5b0f5cd6024809d3a5774f", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R02727", digest: "795ad92df029c693551cb7192c8c72c1a74c02641b5b0f5cd6024809d3a5774f", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R02730", digest: "795ad92df029c693551cb7192c8c72c1a74c02641b5b0f5cd6024809d3a5774f", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03533", digest: "795ad92df029c693551cb7192c8c72c1a74c02641b5b0f5cd6024809d3a5774f", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03536", digest: "795ad92df029c693551cb7192c8c72c1a74c02641b5b0f5cd6024809d3a5774f", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03613", digest: "f54fd6ec6a1a29c7d868a7e2a24e54b8589e52d79cf1345470bfad1f2c0636fb", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03616", digest: "f54fd6ec6a1a29c7d868a7e2a24e54b8589e52d79cf1345470bfad1f2c0636fb", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03619", digest: "f54fd6ec6a1a29c7d868a7e2a24e54b8589e52d79cf1345470bfad1f2c0636fb", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03622", digest: "f54fd6ec6a1a29c7d868a7e2a24e54b8589e52d79cf1345470bfad1f2c0636fb", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03671", digest: "56bb919051f19c1b5423cb1194088c32ab8f16f5e42086dac7d2ccf59a5e19e4", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03674", digest: "56bb919051f19c1b5423cb1194088c32ab8f16f5e42086dac7d2ccf59a5e19e4", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03677", digest: "56bb919051f19c1b5423cb1194088c32ab8f16f5e42086dac7d2ccf59a5e19e4", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
    MeleeClip { route: "R03680", digest: "56bb919051f19c1b5423cb1194088c32ab8f16f5e42086dac7d2ccf59a5e19e4", duration: 1.0999999046325684, parent: "Bip01 R ForeTwist", sides: [None, Some([0.2680, 0.350, 0.4350, 0.5220])] },
];

// C1 approximation of max(0, distance). At each edge the value and
// derivative agree with the linear or stationary branch.
fn arm_soft_limit(distance: f32, half_width: f32) -> f32 {
    if distance <= -half_width {
        0.
    } else if distance >= half_width {
        distance
    } else {
        (distance + half_width).powi(2) / (4. * half_width)
    }
}

fn melee_landmarks(
    arm: &super::solve::Arm,
    native_root: Vec3,
    pole: Vec3,
    weight: f32,
) -> Option<Vec3> {
    let upper = (pole - native_root).try_normalize()?;
    let lower = (arm.requested - pole).try_normalize()?;
    let a = arm.root.distance(arm.old_elbow);
    let b = arm.old_elbow.distance(arm.original);
    if !a.is_finite() || !b.is_finite() || a.min(b) <= 0.002 {
        return None;
    }
    // Keep the current line of reach. Restore only the measured
    // missing flex, leaving a small band of native extension free.
    let ray = arm.requested - arm.root;
    let d = ray.length();
    let native_angle = upper.dot(lower).clamp(-1., 1.).acos();
    let angle = (native_angle - 10_f32.to_radians()).clamp(1_f32.to_radians(), 179.5_f32.to_radians());
    let goal = (a * a + b * b + 2. * a * b * angle.cos()).max(0.).sqrt();
    let contraction = arm_soft_limit(d - goal, 0.90);
    let room = (d - arm.root.distance(arm.achieved)).max(0.) + 5.;
    let bias = contraction.min(room - arm_soft_limit(room - contraction, 0.5));
    let delta = -ray.try_normalize()? * (bias.max(0.) * weight);
    delta.is_finite().then_some(delta)
}

pub(super) fn melee_reach(
    original: &Solution,
    lane: &[super::solve::Joint],
    names: &[String],
    source: &std::collections::HashMap<String, Mat4>,
    actor_to_frame: Mat4,
    route: &str,
    digest: &str,
    role: &str,
    seconds: f32,
    duration: f32,
    form: u32,
    parent: &str,
    has_glove: bool,
) -> Option<Solution> {
    if form == 0 || form == 0x1F4 || role != "attack"
        || !seconds.is_finite() || !duration.is_finite()
        || seconds <= 0. || seconds >= duration
        || (parent == "Bip01 R ForeTwist" && !has_glove)
    {
        return None;
    }
    let rule = MELEE_CLIPS.iter().find(|p| p.route == route
        && p.digest == digest && parent == p.parent
        && (p.duration - duration).abs() <= 1e-5)?;
    let mut offsets = [Vec3::ZERO; 2];
    for (i, guide) in rule.sides.iter().enumerate() {
        let Some([lo, enter, leave, hi]) = *guide else { continue };
        if seconds <= lo || seconds >= hi { continue; }
        let weight = smooth_step((seconds - lo) / (enter - lo))
            * smooth_step((hi - seconds) / (hi - leave));
        if weight <= 1e-5 { continue; }
        let point = |name: &str| Some(actor_to_frame.transform_point3(
            source.get(name)?.w_axis.truncate()) + original.registration);
        let shoulder = point(["larm_shoulder", "rarm_shoulder"][i])?;
        let elbow = point(["larm_elbow", "rarm_elbow"][i])?;
        offsets[i] = melee_landmarks(&original.arms[i], shoulder, elbow, weight)?;
    }
    shifted_landmarks(original, lane, names, source, actor_to_frame, offsets, [Vec3::ZERO; 2])
}

// P004 alternating strikes. Drive the mechanical left upper/forearm
// along the authored chain in the affected windup or recovery window.
// Interpolating a point through the unreachable inside of the arm instead
// flips the forearm near a full fold. No input queue or contact-key edits.
fn turn_unit(a: Vec3, b: Vec3, amount: f32) -> Option<Vec3> {
    if amount >= 1. { return Some(b); }
    let dot = a.dot(b);
    if dot <= -0.998 { return None; }
    let axis = a.cross(b);
    let angle = axis.length().atan2(dot);
    if angle < 0.0001 { return a.lerp(b, amount).try_normalize(); }
    (Quat::from_axis_angle(axis.try_normalize()?, angle * amount) * a).try_normalize()
}

fn left_track(
    arm: &super::solve::Arm, start: Vec3, elbow: Vec3,
    actor_to_frame: Mat4, gain: f32, spread: Vec3, angle_deg: f32, lean: Vec3,
) -> Option<(Vec3, Vec3)> {
    let goal = arm.requested;
    let old_up = arm.elbow - arm.root;
    let old_low = arm.achieved - arm.elbow;
    let bias = actor_to_frame.transform_vector3(spread);
    let up = ((elbow - start).try_normalize()? + bias).try_normalize()?;
    let next_elbow = arm.root + up * old_up.length();
    let native = (goal - elbow).try_normalize()?;
    let toward = (goal - next_elbow).try_normalize()?;
    let low = native.lerp(toward, 0.24).try_normalize()?;
    let normal = up.cross(low);
    let low = if normal.length_squared() > 1e-8 {
        Quat::from_axis_angle(normal.try_normalize()?, -angle_deg.to_radians()) * low
    } else { low };
    // Trim the shoulder-side flare. Keep the low elbow path and
    // the end of the authored arc intact. Lean is in the actor's basis.
    let low = (low + actor_to_frame.transform_vector3(lean)).try_normalize()?;
    let up = turn_unit(old_up.try_normalize()?, up, gain)?;
    let low = turn_unit(old_low.try_normalize()?, low, gain)?;
    let pole = arm.root + up * old_up.length();
    let dst = pole + low * old_low.length();
    Some((dst - goal, pole - elbow))
}

pub(super) fn secondary_arc(
    original: &Solution,
    lane: &[super::solve::Joint],
    names: &[String],
    source: &std::collections::HashMap<String, Mat4>,
    actor_to_frame: Mat4,
    route: &str,
    digest: &str,
    role: &str,
    seconds: f32,
    duration: f32,
    form: u32,
    parent: &str,
    has_glove: bool,
    profile: &str,
) -> Option<Solution> {
    if profile != "P004" || role != "attack" || !has_glove
        || matches!(form, 0 | 0x1F4) || parent != "Bip01 R ForeTwist"
        || !duration.is_finite() || !(0. <= seconds && seconds < duration)
    {
        return None;
    }
    let (expected, span, keys) = match route {
        "R00376" => ("68f1ca20991b5b3e1addd5345e2fcd9a7e2f731d7756b0c2a5527a42d5facf61", 1.433333396911621f32, 86f32),
        "R00379" => ("2d67796a96e2866f3d1078fba2f4f2cabd0ca803d6d25df3cbee12018c32b558", 1.1000003814697266f32, 66f32),
        "R00382" => ("5e85b6234841d41e085471b00b69b13bee0f7897c03e61a2ffe1cfd61fe901f1", 0.9000000953674316f32, 54f32),
        "R00385" => ("d2d04d7f9a22335270b2600ccba19040e514f9abd883fff628f2cad7e590176d", 0.7666668891906738f32, 46f32),
        _ => return None,
    };
    if digest != expected || (duration - span).abs() > 1e-5 { return None; }
    let frame = seconds * (keys / duration);
    let mut offsets = [Vec3::ZERO; 2];
    let mut poles = [Vec3::ZERO; 2];
    let point = |name: &str| Some(actor_to_frame.transform_point3(
        source.get(name)?.w_axis.truncate()) + original.registration);
    // Both right variants transition into either left variant. Preserve the
    // source strike/contact interval; only their returning *free* hand moves.
    let (left, bias, open) = match route {
        "R00376" | "R00379" => (
            0.75 * smooth_step((frame - 19.) / 17.) * smooth_step((60. - frame) / 15.),
            Vec3::new(-0.12, 0.06, 0.), 20.,
        ),
        "R00382" => (
            smooth_step((17.5 - frame) / 4.25), Vec3::new(-0.12, 0.06, 0.), 24.,
        ),
        "R00385" => {
            let fan = smooth_step((frame - 2.75) / 4.5);
            let weight = (0.72 + 0.28 * smooth_step((frame - 0.25) / 3.25))
                * smooth_step((14.25 - frame) / 2.5);
            (weight, Vec3::new(-0.12 - 0.17 * fan, 0.06 + 0.20 * fan, -0.28 * fan), 20. + 7. * fan)
        }
        _ => return None,
    };
    if left > 1e-5 {
        // Carry the return of either right-hand clip into the next left
        // onset without moving the native grip pulse or extending a new clock.
        let (bias, lean) = match route {
            "R00382" => {
                let entry = smooth_step((8. - frame) / 4.);
                let arc = smooth_step((frame - 9.5) / 2.3) * smooth_step((15. - frame) / 1.75);
                (bias - Vec3::Z * (0.18 * arc),
                    Vec3::new(-0.04 * arc, -0.025 * arc - 0.0765 * entry, 0.135 * arc + 0.17 * entry))
            }
            "R00385" => {
                let entry = smooth_step((5.8 - frame) / 3.5);
                let arc = smooth_step((frame - 7.) / 3.) * smooth_step((13.15 - frame) / 1.55);
                (bias, Vec3::new(0.33 * arc - 0.22 * entry, -0.10 * entry, 0.23 * entry))
            }
            _ => (bias, Vec3::ZERO),
        };
        (offsets[0], poles[0]) = left_track(
            &original.arms[0], point("larm_shoulder")?, point("larm_elbow")?,
            actor_to_frame, left, bias, open, lean,
        )?;
    }
    // Keep the previous right-side guard correction independent. Both
    // sides share the same input and one constrained solve for the same tick.
    let gain = smooth_step((frame - 11.) / 4.75) * smooth_step((37.75 - frame) / 10.75);
    if route == "R00382" && gain > 1e-5 {
        let arm = &original.arms[1];
        let start = point("rarm_shoulder")?;
        let elbow = point("rarm_elbow")?;
        let goal = arm.requested;
        let upper = (elbow - start).try_normalize()?;
        let lower = (goal - elbow).try_normalize()?;
        let normal = upper.cross(lower);
        let angle = normal.length().atan2(upper.dot(lower));
        let open = (0.65 * angle).min(15_f32.to_radians());
        let lower = Quat::from_axis_angle(normal.try_normalize()?, -open) * lower;
        // Keep the trailing cuff clear on the way back into the idle sleeve.
        let swivel = 12_f32.to_radians() * smooth_step((frame - 26.) / 5.)
            * smooth_step((38. - frame) / 3.);
        let lower = Quat::from_axis_angle(upper, swivel) * lower;
        let next_pole = arm.root + upper * arm.root.distance(arm.elbow);
        let next_goal = next_pole + lower * arm.elbow.distance(arm.achieved);
        offsets[1] = (next_goal - goal) * gain;
        poles[1] = (next_pole - elbow) * gain;
    }
    shifted_landmarks(original, lane, names, source, actor_to_frame, offsets, poles)
}

fn shifted_landmarks(
    original: &Solution,
    lane: &[super::solve::Joint],
    names: &[String],
    source: &std::collections::HashMap<String, Mat4>,
    actor_to_frame: Mat4,
    offsets: [Vec3; 2],
    poles: [Vec3; 2],
) -> Option<Solution> {
    let active = |hand: &Vec3| hand.length_squared() > 1e-10;
    if !offsets.iter().any(active) { return None; }

    // Shift only private source landmarks. Keep the 15 mechanical finger
    // links rigid to their own wrist. The original solver and its branch,
    // length and registration checks remain the authority for both arms.
    let inv = actor_to_frame.inverse();
    let mut donor = source.clone();
    for (i, &hand) in offsets.iter().enumerate() {
        if !active(&offsets[i]) { continue; }
        let prefix = ["larm_", "rarm_"][i];
        let shift = inv.transform_vector3(hand).extend(0.);
        let mut shifted = 0;
        for (name, mat) in &mut donor {
            let Some(id) = name.strip_prefix(prefix) else { continue };
            if id == "hand" || id.starts_with("finger") {
                mat.w_axis += shift;
                shifted += 1;
            } else if id == "elbow" && poles[i] != Vec3::ZERO {
                mat.w_axis += inv.transform_vector3(poles[i]).extend(0.);
            }
        }
        if shifted != 16 { return None; }
    }
    let mut result = super::solve::solve(lane, names, &donor, actor_to_frame)?;
    if original.registration.distance(result.registration) > 0.00001 { return None; }
    for (after, before) in result.arms.iter_mut().zip(&original.arms) {
        // Native sockets and skinned accessories still use the original
        // source. Residual is the complete rigid hand-space displacement;
        // omitting it would leave the item behind while the arm moves.
        after.requested = before.requested;
    }

    // Avoid re-inverting a translated donor for the final hand. The two
    // poses differ by rigid displacement at this stage. On a zero step
    // (including a clamped reach) keep every digit byte-identical.
    for (side, (after, before)) in result.arms.iter().zip(&original.arms).enumerate() {
        if !active(&offsets[side]) { continue; }
        let delta = after.achieved - before.achieved;
        let prefix = ["larm_", "rarm_"][side];
        for (i, name) in names.iter().enumerate() {
            let Some(id) = name.strip_prefix(prefix) else { continue };
            if id == "hand" || id.starts_with("finger") {
                let (p, q) = original.lane[i];
                result.lane[i] = if delta == Vec3::ZERO {
                    (p, q)
                } else if id == "hand" {
                    (after.achieved.to_array(), q)
                } else {
                    ((Vec3::from_array(p) + delta).to_array(), q)
                };
            }
        }
    }
    Some(result)
}

// After the established mounted guides, transport only the right arm's
// bend plane about its *current* root-to-wrist line. This changes the
// silhouette but neither hand, the released item nor any action clock.
// The same native file elsewhere is not sufficient: its underlying idle,
// stance, attachment and accumulated guide must have been verified too.
struct WindupPlane {
    route: &'static str,
    clip: &'static str,
    parent: &'static str,
    duration: f32,
    seconds: [f32; 4],
    degrees: f32,
}

#[rustfmt::skip]
static WINDUP_PLANES: &[WindupPlane] = &[
    WindupPlane { route: "R01278", clip: "981a49d13e70f938f6f4010ea07497f7b4b50a1daac27d3abb930e5a93f520c8", parent: "Bip01 R Hand", duration: 1.133333683013916, seconds: [0.104166699, 0.150000046, 0.158333382, 0.200000062], degrees: 20.0 },
    WindupPlane { route: "R01281", clip: "60ec592256b461fadc101371a6d7c2c8bdcde1eeb6eaa529a1cfe2aa7db9bca9", parent: "Bip01 R Hand", duration: 1.133333683013916, seconds: [0.050000015, 0.141666710, 0.166666718, 0.279166753], degrees: 55.0 },
];

pub(super) fn windup_plane(
    solved: &mut Solution,
    names: &[String],
    route: &str,
    clip: &str,
    role: &str,
    seconds: f32,
    duration: f32,
    parent: &str,
    form: u32,
    tilt: f32,
) -> Option<f32> {
    if role != "attack" || matches!(form, 0 | 0x1F4)
        || !tilt.is_finite() || !duration.is_finite()
        || !(0. < seconds && seconds < duration)
    {
        return None;
    }
    let plane = WINDUP_PLANES.iter().find(|p| p.route == route
        && p.clip == clip && p.parent == parent
        && (p.duration - duration).abs() <= 1e-5)?;
    let [start, enter, leave, end] = plane.seconds;
    if seconds <= start || seconds >= end {
        return None;
    }
    // Return smoothly to stock before the mounted alternate takes over.
    let gain = smooth_step((seconds - start) / (enter - start))
        * smooth_step((end - seconds) / (end - leave))
        * smooth_step((0.125 - tilt.abs()) / 0.075);
    if gain <= 1e-5 {
        return None;
    }
    let degrees = plane.degrees * gain;
    let arm = &solved.arms[1];
    let axis = (arm.achieved - arm.root).try_normalize()?;
    let dir = project(arm.elbow - arm.root, axis)?;
    let target = Quat::from_axis_angle(axis, degrees.to_radians()) * dir;
    drive_arm(solved, names, Kind::RightElbow, target, 1.)?;
    Some(degrees)
}

// Small coherent exterior motion on the original standing attack clocks.
// Purely a display transform: leave the native player, hit key, collision
// model, furniture controller, bare hands and both first-person lanes alone.
fn support_bump(t: f32, a: f32, b: f32) -> f32 {
    if ! (a < t && t < b) { return 0.; }
    let u = (t - a) / (b - a);
    let v = 4. * u * (1. - u);
    v * v * v
}

pub(super) fn support_degrees(
    route: &str, clip: &str, role: &str, seconds: f32, duration: f32,
    profile: &str, parent: &str, glove: bool, bipl: bool, form: u32,
    model: &str, parts: usize, tilt: f32,
) -> Option<f32> {
    if role != "attack" || matches!(form, 0 | 0x1f4)
        || !(0. < seconds && seconds < duration) || !duration.is_finite()
        || !tilt.is_finite() || tilt.abs() >= 0.125 || parts != 1
    { return None; }
    let (digest, span, keys, hit, chain, degrees) = match route {
        "R00376" => ("68f1ca20991b5b3e1addd5345e2fcd9a7e2f731d7756b0c2a5527a42d5facf61", 1.433333396911621f32, 86f32, 18.0f32, 38.0f32, -7.0f32),
        "R00379" => ("2d67796a96e2866f3d1078fba2f4f2cabd0ca803d6d25df3cbee12018c32b558", 1.1000003814697266f32, 66f32, 20.00001f32, 38.0f32, -3.7f32),
        "R00382" => ("5e85b6234841d41e085471b00b69b13bee0f7897c03e61a2ffe1cfd61fe901f1", 0.9000000953674316f32, 54f32, 20.0f32, 38.0f32, 6.0f32),
        "R00385" => ("d2d04d7f9a22335270b2600ccba19040e514f9abd883fff628f2cad7e590176d", 0.7666668891906738f32, 46f32, 16.00001f32, 32.0f32, 5.0f32),
        "R01278" => ("981a49d13e70f938f6f4010ea07497f7b4b50a1daac27d3abb930e5a93f520c8", 1.133333683013916f32, 68f32, 18.00001f32, 26.0f32, -5.0f32),
        "R01281" => ("60ec592256b461fadc101371a6d7c2c8bdcde1eeb6eaa529a1cfe2aa7db9bca9", 1.133333683013916f32, 68f32, 18.00001f32, 26.0f32, -5.0f32),
        "R00619" => ("1b0fbefc8a45395a75ef983b0039be09660bae332927dbc3a025f26d05fac578", 1.5333337783813477f32, 92f32, 34.0f32, 40.0f32, -4.0f32),
        _ => return None,
    };
    if clip != digest || (duration - span).abs() > 1e-5 { return None; }
    let allowed = match route {
        // A separate left/right tape cuff disappeared in two orthographic
        // samples. Do not silently generalize the single-part rigid fit.
        "R00376" | "R00379" | "R00382" | "R00385" =>
            profile == "P004" && parent == "Bip01 R ForeTwist" && glove && bipl
            && model == "6bd08eff0ac6f2934a310ee95b7090492166f8445928e707ca0df182b5aece0e",
        "R01278" | "R01281" => profile == "P014" && parent == "Bip01 R Hand"
            && !glove && !bipl,
        "R00619" => matches!(profile, "P006" | "P109") && parent == "Bip01 L Hand"
            && !glove && !bipl,
        _ => false,
    };
    if !allowed { return None; }
    let t = seconds * (keys / duration);
    let launch = match route {
        "R00379" => support_bump(t, 0.2, 9.5),
        "R00619" => support_bump(t, 16., hit - 1.5),
        _ => support_bump(t, 0.35, hit - 1.25),
    };
    let recover = if chain - hit >= 12. {
        support_bump(t, hit + 1.2, chain - 1.)
    } else { 0. };
    // C2 in time. Hold the contact neighborhood, chain opening and both
    // endpoints at the original pose. Never rotate through a camera cut.
    let turn = degrees * (launch - 0.37 * recover)
        * smooth_step((0.125 - tilt.abs()) / 0.0375);
    (turn.abs() > 1e-5 && turn.is_finite()).then_some(turn)
}

pub(super) fn support_lane(
    lane: &mut [super::solve::Joint], names: &[String], to_frame: Mat4, degrees: f32,
) -> Option<(Mat4, Mat4)> {
    if names.len() != 64 || names.len() != lane.len() || !degrees.is_finite()
        || degrees.abs() > 7.001 || !to_frame.is_finite() || to_frame.determinant() <= 1e-7
    { return None; }
    let pivot = Vec3::from_array(lane[names.iter().position(|n| n == "spine2")?].0);
    let q = Quat::from_rotation_z(degrees.to_radians());
    let turn = Mat4::from_rotation_translation(q, pivot - q * pivot);
    // Place every visual under the same rigid displacement, regardless of
    // whether its ordinary owner is a hand socket or a skinned accessory.
    let prop = to_frame.inverse() * turn * to_frame;
    if !prop.is_finite() || (prop.determinant() - 1.).abs() > 0.001 { return None; }
    let mut axes = 0;
    let mut tmp = [([0.; 3], [0.; 4]); 64];
    tmp.copy_from_slice(lane);
    for (name, (pt, rot)) in names.iter().zip(&mut tmp) {
        let key = name.as_str();
        if matches!(key, "spine2" | "chest" | "neck" | "head" | "l_pauldron" | "r_pauldron") {
            axes += 1;
        } else if !key.starts_with("larm_") && !key.starts_with("rarm_") {
            continue;
        }
        let dst = turn.transform_point3(Vec3::from_array(*pt));
        if !dst.is_finite() || dst.abs().max_element() > 256. { return None; }
        *pt = dst.to_array();
        // The native head remains aimed in its original direction.
        if key != "head" {
            let out = (q * Quat::from_array(*rot)).normalize();
            if !out.is_finite() { return None; }
            *rot = out.to_array();
        }
    }
    if axes != 6 { return None; }
    lane.copy_from_slice(&tmp);
    Some((turn, prop))
}

// Free right-side follow-through, only after the authored left contact.
// Blend upper/forearm *directions*, then solve both segments at their own
// measured lengths. Both genuine outgoing animations share this corridor.
pub(super) fn support_return(
    original: &Solution, previous: Option<&Solution>,
    lane: &[super::solve::Joint], names: &[String],
    source: &std::collections::HashMap<String, Mat4>, actor_to_frame: Mat4,
    route: &str, clip: &str, role: &str, seconds: f32, duration: f32,
    profile: &str, parent: &str, glove: bool, bipl: bool, form: u32, model: &str, parts: usize,
) -> Option<Solution> {
    if route != "R00382" || clip != "5e85b6234841d41e085471b00b69b13bee0f7897c03e61a2ffe1cfd61fe901f1" || role != "attack"
        || profile != "P004" || parent != "Bip01 R ForeTwist" || !glove || !bipl
        || matches!(form,0 | 0x1f4) || model != "6bd08eff0ac6f2934a310ee95b7090492166f8445928e707ca0df182b5aece0e" || parts != 1
        || !duration.is_finite() || (duration - 0.9000000953674316f32).abs() > 1e-5
        || !(0. < seconds && seconds < duration)
    { return None; }
    let t = seconds * (54. / duration);
    let w = 0.86 * smooth_step((t - 26.) / 11.25) * smooth_step((53.5 - t) / 13.5);
    if w < 1e-5 { return None; }
    let arm = &previous.unwrap_or(original).arms[1];
    let upper = arm.elbow - arm.root;
    let lower = arm.achieved - arm.elbow;
    let a = actor_to_frame.transform_vector3(Vec3::new(0.62,-0.15,-0.78)).try_normalize()?;
    let b = actor_to_frame.transform_vector3(Vec3::new(-0.23,0.96,0.05)).try_normalize()?;
    let pole = arm.root + upper.length() * turn_unit(upper.try_normalize()?,a,w)?;
    let wrist = pole + lower.length() * turn_unit(lower.try_normalize()?,b,w)?;
    let raw = actor_to_frame.transform_point3(source.get("rarm_elbow")?.w_axis.truncate())
        + original.registration;
    shifted_landmarks(original,lane,names,source,actor_to_frame,
        [Vec3::ZERO,wrist-original.arms[1].requested],[Vec3::ZERO,pole-raw])
}

// Consecutive exterior attacks are independent sequences in the FNV data.
// Blend only their validated visual arm channels. The previous endpoint is
// immutable and must come from the preceding actual camera receipt. This
// deliberately does not feed the edited pose back into the next solve.
type CutLane = [super::solve::Joint;64];

#[derive(Clone,Copy)]
pub(super) struct CutKey {
    tick: u32,
    generation: u64,
    action: u64,
    wearer: u32,
    form: u32,
    model: [u8;64],
    clip: u16,
    frame: f32,
    chain: f32,
    width: f32,
}

// Only these two exact mounted, zero-variant skins have proven disjoint
// unit-weight wrist islands. Route/profile/role guards remain separate.
fn p004_pair(form:u32, model:&[u8])->bool {
    (form==0x4324 && model==b"6bd08eff0ac6f2934a310ee95b7090492166f8445928e707ca0df182b5aece0e")
        || (form==0x4354 && model==b"11b5ae9e5745f85c8e70568659eb743bd459868cb1a6ece3eaf8259fd06a1447")
}

pub(super) fn boundary_key(
    tick: u32, generation: u64, action: u64, wearer: u32, form: u32,
    profile: &str, role: &str, route: &str, clip: &str,
    seconds: f32, span: f32, tilt: f32, parent: &str, model: &str,
    parts: usize, glove: bool, worn: bool,
) -> Option<CutKey> {
    if matches!(form,0|0x1f4) || role != "attack" || parts != 1
        || !tilt.is_finite() || tilt.abs() > 0.0751
        || !span.is_finite() || !(0. <= seconds && seconds <= span)
        || !model.as_bytes().iter().all(u8::is_ascii_hexdigit)
    { return None; }
    let (id, digest, length, frames, chain) = match route {
        "R00376" => (376, "68f1ca20991b5b3e1addd5345e2fcd9a7e2f731d7756b0c2a5527a42d5facf61", 1.433333396911621f32, 86f32, 38f32),
        "R00379" => (379, "2d67796a96e2866f3d1078fba2f4f2cabd0ca803d6d25df3cbee12018c32b558", 1.1000003814697266f32, 66f32, 38f32),
        "R00382" => (382, "5e85b6234841d41e085471b00b69b13bee0f7897c03e61a2ffe1cfd61fe901f1", 0.9000000953674316f32, 54f32, 38f32),
        "R00385" => (385, "d2d04d7f9a22335270b2600ccba19040e514f9abd883fff628f2cad7e590176d", 0.7666668891906738f32, 46f32, 32f32),
        "R01278" => (1278, "981a49d13e70f938f6f4010ea07497f7b4b50a1daac27d3abb930e5a93f520c8", 1.133333683013916f32, 68f32, 26f32),
        "R01281" => (1281, "60ec592256b461fadc101371a6d7c2c8bdcde1eeb6eaa529a1cfe2aa7db9bca9", 1.133333683013916f32, 68f32, 26f32),
        "R01284" => (1284, "d4e108dc67966d004408be5089ad470eb757a6a487806d2077ceb7e2f86f2e82", 1.0999999046325684f32, 66f32, 24f32),
        "R01287" => (1287, "fa9ab18e8c3b2feea7a1d59c51ca02dc03040ecf394e17a4a52cd8ba8d17f150", 1.0999999046325684f32, 66f32, 24f32),
        _ => return None,
    };
    if digest != clip || (span - length).abs() > 0.00001 { return None; }
    let width=if id<1000 {
        if profile!="P004" || parent!="Bip01 R ForeTwist" || !glove || !worn
            || !p004_pair(form,model.as_bytes()) { return None; }
        7.
    } else {
        if profile!="P014" || parent!="Bip01 R Hand" || glove || worn {return None;}
        if id==1284||id==1287 {10.74999} else {11.}
    };
    Some(CutKey {
        tick,generation,action,wearer,form,model:model.as_bytes().try_into().ok()?,
        clip:id,frame:seconds*(frames/span),chain,width,
    })
}

#[derive(Clone,Copy)]
struct CutArm {
    shoulder: Vec3,
    elbow: Vec3,
    hand: Vec3,
    rot: [Quat;3],
}
fn cut_arm(lane: &CutLane,names:&[String],prefix:&str)->Option<CutArm> {
    let read=|bone:&str| {
        let j=names.iter().position(|x|x.strip_prefix(prefix)==Some(bone))?;
        let (p,q)=lane[j];
        let (p,q)=(Vec3::from(p),Quat::from_array(q));
        (p.is_finite() && p.abs().max_element()<=256. && (0.999..=1.001).contains(&q.length_squared())).then_some((p,q.normalize()))
    };
    let (shoulder,q0)=read("upperarm")?;
    let (elbow,q1)=read("forearm1")?;
    let (hand,q2)=read("hand")?;
    Some(CutArm{shoulder,elbow,hand,rot:[q0,q1,q2]})
}

#[derive(Clone,Copy)]
struct CutFrom {
    source: u16,
    source_frame: f32,
    last: [CutArm;2],
    first: [[Quat;3];2],
}
#[derive(Clone,Copy)]
pub(super) struct CutState {
    key:CutKey,
    native:[CutArm;2],
    from:Option<CutFrom>,
}

// An earlier B->A departure has a different outgoing arm direction:
// use a smaller pose carry over its own observed corridor, with smooth
// falloff to zero at its boundaries. Late P004 and all P014 are separate.
fn p004_early_carry(source:u16, target:u16, frame:f32)->f32 {
    if (source,target)!=(379,382) || !(57.55..58.90).contains(&frame) {
        return 0.;
    }
    0.8 * smooth_step((frame-57.55)/0.10) * smooth_step((58.90-frame)/0.10)
}

#[cfg(test)]
mod p004_tests {
    use super::{boundary_key, p004_early_carry};

    #[test]
    fn boundary_admits_both_stock_knuckles_and_refuses_unproven_variants() {
        let brass = "6bd08eff0ac6f2934a310ee95b7090492166f8445928e707ca0df182b5aece0e";
        let spiked = "11b5ae9e5745f85c8e70568659eb743bd459868cb1a6ece3eaf8259fd06a1447";
        let admit = |form, model, role, parent, parts, glove, worn| boundary_key(
            1, 1, 1, 0x14, form, "P004", role, "R00379",
            "2d67796a96e2866f3d1078fba2f4f2cabd0ca803d6d25df3cbee12018c32b558",
            1.0, 1.1000003814697266, 0.0, parent, model, parts, glove, worn,
        ).is_some();
        let mount = "Bip01 R ForeTwist";
        assert!(admit(0x4324, brass, "attack", mount, 1, true, true));
        assert!(admit(0x4354, spiked, "attack", mount, 1, true, true));
        assert!(!admit(0x4324, spiked, "attack", mount, 1, true, true));
        assert!(!admit(0x4354, brass, "attack", mount, 1, true, true));
        assert!(!admit(0x4354, spiked, "equip", mount, 1, true, true));
        assert!(!admit(0x4354, spiked, "attack", "Bip01 R Hand", 1, true, true));
        assert!(!admit(0x4354, spiked, "attack", mount, 2, true, true));
        assert!(!admit(0x4354, spiked, "attack", mount, 1, false, true));
        assert!(!admit(0x4354, spiked, "attack", mount, 1, true, false));
    }

    #[test]
    fn early_carry_only_touches_the_measured_departure() {
        assert_eq!(p004_early_carry(379, 382, 58.0), 0.8);
        let ramp = p004_early_carry(379, 382, 57.60);
        assert!(ramp > 0.0 && ramp < 0.8);
        for frame in [57.50, 57.55, 58.90, 58.96, 60.0, f32::NAN] {
            assert_eq!(p004_early_carry(379, 382, frame), 0.0);
        }
        assert_eq!(p004_early_carry(379, 385, 58.0), 0.0);
        assert_eq!(p004_early_carry(1278, 1284, 58.0), 0.0);
    }
}

impl CutState {
    fn continued(self, next:CutKey, native:[CutArm;2])->Option<CutFrom> {
        let k=self.key;
        if k.tick.checked_add(1)!=Some(next.tick)
            || k.generation.checked_add(1)!=Some(next.generation)
            || (k.wearer,k.form,k.model)!=(next.wearer,next.form,next.model)
            || next.frame>=next.width || smooth_step(next.frame/next.width)>=1.-1e-6 { return None; }
        if k.action==next.action {
            return if k.clip==next.clip && k.frame<=next.frame {self.from} else {None};
        }
        if k.action.checked_add(1)!=Some(next.action) || k.frame+0.0001<k.chain
            || next.frame>4. {
            return None;
        }
        // Only observed entrance and exit neighborhoods. A late recovery
        // differs from an interrupted forearm follow-through on the same KF.
        // P014: comparison in f32 seconds. The round trip for 31.75 on
        // the 68-key source and 38 on 66 keys moves the edge by one ULP.
        let f31_75=f32::from_bits(31.75f32.to_bits()-1);
        let f38=f32::from_bits(38f32.to_bits()+1);
        let f51_05=f32::from_bits(51.05f32.to_bits()-1);
        let f49_5=f32::from_bits(49.5f32.to_bits()-1);
        let f50_875=f32::from_bits(50.875f32.to_bits()-1);
        let f51_375=f32::from_bits(51.375f32.to_bits()+1);
        let late_knuckles=(k.clip,next.clip)==(379,382) && (59.25..=61.5).contains(&k.frame);
        let early_knuckles=p004_early_carry(k.clip,next.clip,k.frame)>1e-6;
        let covered=if k.form==0x4354 { late_knuckles || early_knuckles } else { match (k.clip,next.clip) {
            (376,382) => (38.0..=40.0).contains(&k.frame) || (50.0..=50.3).contains(&k.frame),
            (382,376) => (38.0..=40.0).contains(&k.frame),
            // Split the staggered P004 departures by authored action pair.
            // Early 379 -> 385 remains unbridged; neighbouring poses touch the shoulder.
            (385,376) => (32.0..=33.0).contains(&k.frame),
            (379,382) => (50.0..=52.0).contains(&k.frame) || late_knuckles || early_knuckles,
            (376,385) => (38.0..=41.0).contains(&k.frame) || (45.0..=52.0).contains(&k.frame),
            (379,385) => (47.5..=50.0).contains(&k.frame),
            (385,379) => (32.0..=38.0).contains(&k.frame),
            // Measured P014 returns: carry the prior arm directions only.
            (1287,1281) => (33.0..=f38).contains(&k.frame),
            (1284,1281) => (33.0..=36.0).contains(&k.frame),
            // Exact forward and reverse attack directions have separate
            // measured limits; the short and late departures retain separate corridors.
            (1281,1284) => (31.5..=35.125).contains(&k.frame)
                || (f51_05..=54.5).contains(&k.frame),
            (1281,1287) => (32.0..=34.0).contains(&k.frame)
                || (51.5..=54.5).contains(&k.frame),
            (1287,1278) => (33.0..=39.0).contains(&k.frame),
            (1284,1278) => (32.0..=f38).contains(&k.frame),
            (1278,1287) => (31.5..=36.5).contains(&k.frame) || (f49_5..=54.5).contains(&k.frame),
            (1278,1284) => (f31_75..=36.5).contains(&k.frame) || (f50_875..=f51_375).contains(&k.frame) || (51.5..=54.5).contains(&k.frame),
            _ => false,
        }};
        if !covered {return None;}
        Some(CutFrom{source:k.clip,source_frame:k.frame,last:self.native,first:native.map(|a|a.rot)})
    }
}

fn cut_lift(a:Quat,b:Quat,first:Quat,w:f32,lift_z:bool)->Option<Quat>{
    // The same source half-turn can straddle 180 degrees at two adjacent
    // native handoff ticks. Use a coherent signed spin for this clip pair
    // instead of letting the starting tick randomly reverse the held mesh.
    let rel=first*a.inverse();
    let score=if lift_z && rel.w.abs()<0.20 && rel.z.abs()>0.50 {rel.z}else{rel.w};
    let first=if score<0. {-first}else{first};
    // Choose the branch only on the first incoming sample; reselecting the
    // shortest arc each tick can reverse the prop midway through a half-turn.
    let b=if first.dot(b)<0. {-b}else{b};
    let d=a.dot(b).clamp(-1.,1.);
    if d< -0.997 {return None;}
    let q=if d>0.9999 {a*(1.-w)+b*w} else {
        let t=d.acos();
        a*((1.-w)*t).sin()+b*(w*t).sin()
    };
    (q.is_finite()&&q.length_squared()>1e-8).then(||q.normalize())
}

pub(super) struct CutDelta {
    pub from: u16,
    pub shift: Mat4,
    pub elbow: [Vec3;2],
    pub wrist: [Vec3;2],
}
// P014 visual follow-through, in the active third-person pose only.
// Rotate the rigid forearm anchor as a unit; no actor transform or clock change.
// Boundary_key has already bound the exact zero-mask model, owner, route and span.
pub(super) fn elbow_recovery(
    lane: &mut [super::solve::Joint], names:&[String], to_frame:Mat4, key:CutKey,
) -> Option<CutDelta> {
    if !matches!(key.clip,1278|1281) || !(19.0..50.0).contains(&key.frame)
        || names.len()!=64 || !to_frame.is_finite() || to_frame.determinant()<=1e-7 { return None; }
    // B approaches the hip later: preserve its early outgoing cuts (through
    // f34), and release before either of the profile's late handoffs. The
    // fixed elbow and rigid distal carrier are shared with A, not its clock.
    let turn_z=smooth_step((50.-key.frame)/11.);
    let (x,z)=if key.clip==1281 {
        let rise=smooth_step((key.frame-35.)/7.);
        (rise*smooth_step((50.-key.frame)/10.),rise*turn_z)
    }else{
        let t=smooth_step((key.frame-19.)/10.)*turn_z;
        (t,t)
    };
    if x.max(z)<1.0e-6 {return None;}
    let mut tmp:CutLane=(&*lane).try_into().ok()?;
    let left=cut_arm(&tmp,names,"larm_")?;
    let right=cut_arm(&tmp,names,"rarm_")?;
    let rot = Quat::from_rotation_z((-27.0_f32*z).to_radians())*Quat::from_rotation_x((40.0_f32*x).to_radians());
    let origin=to_frame.inverse().transform_point3(right.elbow);
    let shift=Mat4::from_rotation_translation(rot,origin-rot*origin);
    let step=to_frame*shift*to_frame.inverse();
    if !step.is_finite() || (step.determinant()-1.).abs()>0.0005 {return None;}
    let q=Quat::from_mat4(&step).normalize();
    let mut count=0;
    for (name,(p,r)) in names.iter().zip(tmp.iter_mut()){
        if !name.starts_with("rarm_forearm") && name!="rarm_hand"
            && !name.starts_with("rarm_finger") { continue; }
        let x=step.transform_point3(Vec3::from_array(*p));
        let u=(q*Quat::from_array(*r)).normalize();
        if !x.is_finite() || x.abs().max_element()>256. || !u.is_finite() {return None;}
        *p=x.to_array();*r=u.to_array();count+=1;
    }
    if count!=19 {return None;}
    let current=cut_arm(&tmp,names,"rarm_")?;
    if current.elbow.distance(right.elbow)>0.0002 ||
        (current.elbow.distance(current.hand)-right.elbow.distance(right.hand)).abs()>0.0002 { return None; }
    lane.copy_from_slice(&tmp);
    Some(CutDelta{from:key.clip,shift,elbow:[left.elbow,current.elbow],wrist:[left.hand,current.hand]})
}


// P004 equipment-only, phase-locked correction of the tight fold on the
// incoming right arc. The original contact sample and the entire return are
// untouched. Use carrier->target once, not another roll on an existing pole.
pub(super) fn equipment_windup(
    lane: &mut [super::solve::Joint], carrier: &[super::solve::Joint], names: &[String],
    to_frame: Mat4, support: Mat4, key: CutKey,
) -> Option<CutDelta> {
    if key.clip!=376 || key.form!=0x4324 || names.len()!=64 || !to_frame.is_finite()
        || to_frame.determinant()<=1e-7 || !support.is_finite()
        || (support.determinant()-1.).abs()>0.0005 { return None; }
    let i=key.frame;
    if !(4.5..17.95).contains(&i) { return None; }
    let gain=smooth_step((i-4.5)/4.5)*smooth_step((17.95-i)/0.5);
    if gain<1e-6 {return None;}
    let mut tmp:CutLane=(&*lane).try_into().ok()?;
    let src:&CutLane=carrier.try_into().ok()?;
    let a=cut_arm(&tmp,names,"rarm_")?;
    let left=cut_arm(&tmp,names,"larm_")?;
    let rest=cut_arm(src,names,"rarm_")?;
    let sh=support.transform_point3(rest.shoulder);
    let el=support.transform_point3(rest.elbow);
    let wr=support.transform_point3(rest.hand);
    if a.shoulder.distance(sh)>0.0004 {return None;}
    let t=((i-4.5)/13.45).powf(1.25);
    let lift=Vec3::X*(0.12*smooth_step((i-14.5)/1.7)*smooth_step((17.95-i)/0.6));
    let axis=|a:Vec3,b:Vec3,c:Vec3,offset:Vec3,raw:Vec3| -> Option<Vec3>{
        let (a,b,c,d)=(a.normalize(),b.normalize(),c.normalize(),Vec3::new(-0.36,0.92,-0.08).normalize());
        let u=a.lerp(b,t);let v=b.lerp(c,t);let w=c.lerp(d,t);
        let arc=u.lerp(v,t).lerp(v.lerp(w,t),t).try_normalize()?;
        let guide=to_frame.transform_vector3(arc+offset).try_normalize()?;
        Some(raw.length()*turn_unit(raw.try_normalize()?,guide,gain)?)
    };
    let upper=axis(Vec3::new(0.52,-0.10,-0.83),Vec3::new(0.85,-0.16,-0.44),
        Vec3::new(0.75,-0.51,-0.39),lift,a.elbow-a.shoulder)?;
    let lower=axis(Vec3::new(-0.48,0.79,0.41),Vec3::new(0.18,0.97,0.12),
        Vec3::new(0.04,1.,0.18),-0.6*lift,a.hand-a.elbow)?;
    let e=a.shoulder+upper;
    let h=e+lower;
    let up=cut_map(el-sh,upper,sh,a.shoulder,Quat::IDENTITY)?*support;
    let low=cut_map(wr-el,lower,el,e,Quat::IDENTITY)?*support;
    let hand=Mat4::from_translation(h-a.hand);
    let shift=to_frame.inverse()*hand*to_frame;
    if !shift.is_finite() || (shift.determinant()-1.).abs()>0.0005 {return None;}
    let mut count=0;
    for (j,(name,(p,r))) in names.iter().zip(tmp.iter_mut()).enumerate(){
        let Some(k)=name.strip_prefix("rarm_") else {continue};
        let (m,(pt,rot))=if k.starts_with("upper"){(up,src[j])}
            else if k.starts_with("fore"){(low,src[j])}
            else if k=="hand" || k.starts_with("finger"){(hand,(*p,*r))}
            else {continue};
        let x=m.transform_point3(Vec3::from_array(pt));
        let q=(Quat::from_mat4(&m)*Quat::from_array(rot)).normalize();
        if !x.is_finite() || x.abs().max_element()>256. || !q.is_finite() {return None;}
        *p=x.to_array();*r=q.to_array();count+=1;
    }
    if count!=22 {return None;}
    let check=cut_arm(&tmp,names,"rarm_")?;
    if check.elbow.distance(e)>0.0003 || check.hand.distance(h)>0.0003
        || (check.shoulder.distance(check.elbow)-a.shoulder.distance(a.elbow)).abs()>0.0003
        || (check.hand.distance(check.elbow)-a.hand.distance(a.elbow)).abs()>0.0003 {return None;}
    lane.copy_from_slice(&tmp);
    Some(CutDelta{from:key.clip,shift,elbow:[left.elbow,e],wrist:[left.hand,h]})
}

fn cut_map(a:Vec3,b:Vec3,src:Vec3,dst:Vec3,pre:Quat)->Option<Mat4>{
    let x=(pre*a).try_normalize()?;
    let y=b.try_normalize()?;
    if x.dot(y)<= -0.998 {return None;}
    let cross=x.cross(y);
    let turn=(Quat::from_xyzw(cross.x,cross.y,cross.z,1.+x.dot(y)).normalize()*pre).normalize();
    Some(Mat4::from_rotation_translation(turn,dst-turn*src))
}
// The late B return has a different carrier-space wrist path from the A
// return. Constrain its short offset with the original link lengths and
// elbow half-plane. A degenerate chain rejects the entire temporary lane.
fn cut_offset(u:Vec3,v:Vec3,offset:Vec3)->Option<(Vec3,Vec3)>{
    if offset.length_squared()<1e-14{return Some((u,v));}
    let target=u+v+offset;
    let len=target.length();
    let a=u.length();
    let b=v.length();
    if !(len>(a-b).abs() && len<a+b){return None;}
    let ray=target/len;
    let t=(a*a-b*b+len*len)/(2.*len);
    let pole=(u-ray*ray.dot(u)).try_normalize()?;
    let upper=ray*t+pole*(a*a-t*t).max(0.).sqrt();
    Some((upper,target-upper))
}
fn mix_cut(
    lane:&mut CutLane, names:&[String], to_frame:Mat4, state:&CutState, from:CutFrom,
)->Option<CutDelta>{
    let span=state.key.width;
    let late=matches!(from.source,1278|1281) && matches!(state.key.clip,1284|1287)
        && from.source_frame>=(if (from.source,state.key.clip)==(1278,1287) {f32::from_bits(49.5f32.to_bits()-1)} else {50.});
    let early=matches!(state.key.clip,1284|1287);
    let native_weight=smooth_step(state.key.frame/span);
    let earlier_carry=p004_early_carry(from.source,state.key.clip,from.source_frame);
    // Preserve the previously tested arithmetic for all other branches.
    let right=if earlier_carry>0. {
        1.-earlier_carry*(1.-native_weight)
    }else{native_weight};
    if right>=1.-1e-6 {return None;}
    let mut shift=Mat4::IDENTITY;
    let mut elbow=[Vec3::ZERO;2];
    let mut wrist=[Vec3::ZERO;2];
    for (i,prefix) in ["larm_","rarm_"].into_iter().enumerate(){
        let src=from.last[i];let cur=state.native[i];
        // Release the free arm a quarter-frame earlier only on the
        // newly measured late return. Preserve its old path at the edge.
        let w=if early && i==0 {
            let a=if (from.source,state.key.clip)==(1278,1284) {
                // At the newly measured A→A late departure, let the free left
                // arm finish its guided recovery before it reaches the shoulder
                // plate. Fade into the old lane at 51.5; never change the right grip.
                if late && from.source_frame<51.5 {
                    2.25*smooth_step((51.5-from.source_frame)/0.16)
                }else{
                    0.25*smooth_step((from.source_frame-52.75)/0.5)
                }
            }else{0.};
            smooth_step(state.key.frame/(8.-a))
        }else{right};
        let (upper_guide,lower_guide)=match(from.source,state.key.clip,i) {
            (1281,1284|1287,0) if late => (Vec3::new(-0.02,0.12,0.),Vec3::new(-0.69,0.20,0.28)),
            (1281,1284,1) if late => (Vec3::new(1.14,-0.26,0.11),Vec3::new(0.35,0.5,0.12)),
            (1281,1287,1) if late => {
                // Compact support, with both value and slope zero at each edge.
                let t=((state.key.frame-4.5)/5.).clamp(0.,1.);
                let k=4.*t*(1.-t);
                (Vec3::new(1.18,-0.23,0.23)+Vec3::new(0.06,0.04,0.)*(k*k*k),Vec3::new(0.42,0.57,0.12))
            }
            (1281,1284,0) if !late => (Vec3::new(-0.01,-0.08,0.),Vec3::new(-0.22,-0.04,0.12)),
            (1281,1287,0) => (Vec3::new(-0.05,0.,0.),Vec3::new(-0.15,0.,0.)),
            (1281,1287,1) => (Vec3::new(0.2,0.05,0.1),Vec3::new(-0.15,0.,0.18)),
            (1278,1284|1287,1) if late => (Vec3::new(1.14,-0.26,0.11),Vec3::new(0.35,0.5,0.12)),
            (1278,1284|1287,1) => (Vec3::new(0.16,0.,0.),Vec3::new(0.2,0.,0.)),
            (1278,1284,0) if !late => (Vec3::ZERO,Vec3::new(-0.2,0.,0.)),
            (1278,1284,0) => (Vec3::new(-0.09,0.,-0.12),Vec3::new(-0.27,0.,0.)),
            (1278,1287,0) if !late => (Vec3::new(-0.09,0.,-0.12),Vec3::new(-0.27,0.,0.)),
            _ => (Vec3::ZERO,Vec3::ZERO),
        };
        // P014 only. Short B return: lift the lower guide off the chest.
        // Late A and B returns: the shoulder guard enters on different sides
        // of the arc. Do not apply either nudge beyond its sampled corridor.
        let (mut upper_guide,mut lower_guide)=(upper_guide,lower_guide);
        let at=state.key.frame;
        let origin=from.source_frame;
        let (mut early_upper,mut early_lower)=(Vec3::ZERO,Vec3::ZERO);
        let pulse=|start:f32| {
            let t=((at-start)*0.2).clamp(0.,1.);
            let v=4.*t*(1.-t);
            v*v*v
        };
        match (from.source,state.key.clip,i) {
            (1281,1284,_) if !late && origin>34. => {
                let amount=smooth_step((origin-34.6)/0.2);
                if i==0 {
                    early_upper.x-=amount*0.022*smooth_step((2.25-at)/1.75);
                }else{
                    lower_guide.z+=0.055*smooth_step((origin-34.)*4.)*pulse(0.75);
                    early_upper.x+=amount*0.018*smooth_step((1.5-at)/1.5);
                    early_lower.y+=amount*0.18*smooth_step((at+0.25)/2.25)*smooth_step((6.5-at)/3.);
                }
            }
            (1278,1287,1) if late && origin<52.4 => {
                let margin=smooth_step((51.5-origin)/2.);
                upper_guide.x+=(0.12*smooth_step((52.4-origin)/0.15)+0.04*margin)*pulse(4.75);
                upper_guide.y+=(-0.05)*margin*pulse(4.75);
            }
            (1281,1287,1) if late && from.source_frame<53. => {
                upper_guide.z-=0.18*smooth_step((53.-from.source_frame)*4.)
                    *smooth_step(at)*smooth_step((5.25-at)/1.75);
            }
            _=>{}
        }
        let map=|v:Vec3,d:Vec3,guide:Vec3,entrance:Vec3|->Option<Vec3>{
            // Consecutive solved carriers vary in their original link lengths.
            // Borrow directions only; the invariant is preservation of THIS
            // tick's source lengths, not equality between different input ticks.
            let dir=turn_unit(v.try_normalize()?,d.try_normalize()?,w)?;
            let arc=to_frame.transform_vector3(guide*(4.*w*(1.-w))+entrance);
            Some((dir+arc).try_normalize()?*d.length())
        };
        let a=cur.elbow-cur.shoulder;
        let b=cur.hand-cur.elbow;
        let u=map(src.elbow-src.shoulder,a,upper_guide,early_upper)?;
        let v=map(src.hand-src.elbow,b,lower_guide,early_lower)?;
        let (u,v)=if late && from.source==1281 && i==1 {
            let gain=smooth_step((from.source_frame-53.)/0.75);
            let t=smooth_step(state.key.frame/3.);
            let offset=to_frame.transform_vector3(Vec3::new(3.,-3.,0.))*(gain*4.*t*(1.-t));
            cut_offset(u,v,offset)?
        }else{(u,v)};
        let e=cur.shoulder+u;let h=e+v;
        let pre=|j:usize|->Option<Quat>{
            if state.key.clip<1000 {Some(Quat::IDENTITY)}
            else {
                let q=if late && j==2 {w-0.62*w*(1.-w)} else {w};
                Some((cut_lift(src.rot[j],cur.rot[j],from.first[i][j],q,i==1 && j==2 && late)?*cur.rot[j].inverse()).normalize())
            }
        };
        let upper=cut_map(a,u,cur.shoulder,cur.shoulder,pre(0)?)?;
        let lower=cut_map(b,v,cur.elbow,e,pre(1)?)?;
        let palm=pre(2)?;
        let hand=Mat4::from_rotation_translation(palm,h-palm*cur.hand);
        if i==1 {shift=to_frame.inverse()*hand*to_frame;}
        elbow[i]=e;wrist[i]=h;
        let mut count=0;
        for (name,(p,q)) in names.iter().zip(lane.iter_mut()){
            let Some(k)=name.strip_prefix(prefix)else{continue};
            let rotate=if k.starts_with("upper"){upper}
             else if k.starts_with("fore"){lower}
             else if k=="hand" || k.starts_with("finger"){hand}
             else {continue};
            let pos=rotate.transform_point3(Vec3::from_array(*p));
            let rot=(Quat::from_mat4(&rotate)*Quat::from_array(*q)).normalize();
            if !pos.is_finite() || !rot.is_finite() || pos.abs().max_element()>256. {return None;}
            *p=pos.to_array();*q=rot.to_array();count+=1;
        }
        if count!=22 {return None;}
        let check=cut_arm(lane,names,prefix)?;
        if (check.shoulder.distance(check.elbow)-a.length()).abs()>0.0002
            || (check.hand.distance(check.elbow)-b.length()).abs()>0.0002
            || check.hand.distance(h)>0.0002 || check.elbow.distance(e)>0.0002 {return None;}
    }
    if !shift.is_finite() || (shift.determinant()-1.).abs()>0.001 {return None;}
    Some(CutDelta{shift,from:from.source,elbow,wrist})
}

pub(super) fn boundary(
    lane:&mut [super::solve::Joint],names:&[String],to_frame:Mat4,
    prior:Option<CutState>,key:CutKey,
)->Option<(CutState,Option<CutDelta>)>{
    if names.len()!=64 || !to_frame.is_finite() || to_frame.determinant()<=1e-7 {return None;}
    let mut tmp:CutLane=(&*lane).try_into().ok()?;
    let native=[cut_arm(&tmp,names,"larm_")?,cut_arm(&tmp,names,"rarm_")?];
    let from=prior.and_then(|p|p.continued(key,native));
    let state=CutState{key,native,from};
    let delta=if let Some(anchor)=from {
        let x=mix_cut(&mut tmp,names,to_frame,&state,anchor)?;
        lane.copy_from_slice(&tmp);Some(x)
    }else{None};
    Some((state,delta))
}

// The exact P004 skin contains two disconnected islands. Both joints are
// already processed by Extra::deform, but the visual arm changes are
// translations PER WRIST, not a single object-space motion. Snapshot AFTER
// the common torso rotation and BEFORE a windup and/or an overlapping blend.
pub(super) fn dual_origins(
    key: CutKey, lane: &[super::solve::Joint], names: &[String],
) -> Option<[Vec3;2]> {
    if !p004_pair(key.form,&key.model) || !matches!(key.clip,376|379|382|385) {
        return None;
    }
    let lane:&CutLane=lane.try_into().ok()?;
    Some([cut_arm(lane,names,"larm_")?.hand,cut_arm(lane,names,"rarm_")?.hand])
}

pub(super) fn dual_skin_delta(
    before:[Vec3;2], after:[Vec3;2], to_actor:Mat4, support:Mat4,
) -> Option<[Vec3;2]> {
    if !support.is_finite() || (support.determinant()-1.).abs()>0.001
        || !to_actor.is_finite() || to_actor.determinant()<=1e-7 {return None;}
    // The palette is deformed before the shared support turn, so re-express
    // each displacement in that space. Do not apply the right turn twice.
    let map=support.inverse()*to_actor;
    let delta: [Vec3;2] = std::array::from_fn(|i| map.transform_vector3(after[i]-before[i]));
    delta.iter().all(|q|q.is_finite()).then_some(delta)
}
