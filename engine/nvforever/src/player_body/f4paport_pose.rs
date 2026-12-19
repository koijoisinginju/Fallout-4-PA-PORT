//! Disposable worn arm solution. All inputs and outputs here are in *native frame*
//! model space (not corrected garment joint axes, not view-projected coordinates).
use bevy::math::{Mat4, Quat, Vec3};
use std::collections::HashMap;

pub(super) type Joint = ([f32; 3], [f32; 4]);

pub(super) struct Arm {
    pub root: Vec3,
    pub original: Vec3,
    pub requested: Vec3,
    pub achieved: Vec3,
    pub elbow: Vec3,
    pub old_elbow: Vec3,
    pub bend_deg: f32,
    pub upper_delta: Mat4,
    pub lower_delta: Mat4,
}

impl Arm {
    pub fn residual(&self) -> Vec3 {
        self.achieved - self.requested
    }
}

pub(super) struct Solution {
    pub lane: Vec<Joint>,
    pub registration: Vec3,
    pub arms: [Arm; 2],
}

fn point(m: Mat4) -> Vec3 {
    m.w_axis.truncate()
}

fn transform(j: Joint) -> Option<Mat4> {
    let q = Quat::from_array(j.1);
    let p = Vec3::from_array(j.0);
    if !p.is_finite() || !(0.999..=1.001).contains(&q.length_squared()) {
        return None;
    }
    Some(Mat4::from_rotation_translation(q.normalize(), p))
}

fn joint(m: Mat4) -> Option<Joint> {
    if !m.is_finite() || !(0.999..=1.001).contains(&m.determinant()) {
        return None;
    }
    let q = Quat::from_mat4(&m).normalize();
    let p = point(m);
    (q.is_finite() && p.abs().max_element() <= 256.).then(|| (p.to_array(), q.to_array()))
}

fn align(a: Vec3, b: Vec3, from: Vec3, to: Vec3) -> Option<Mat4> {
    let turn = Quat::from_rotation_arc(a.try_normalize()?, b.try_normalize()?);
    Some(Mat4::from_rotation_translation(turn, to - turn * from))
}

fn hinge(root: Vec3, mid: Vec3, tip: Vec3, requested: Vec3, pole: Vec3) -> Option<Arm> {
    let (a, b) = (root.distance(mid), mid.distance(tip));
    let ray = requested - root;
    if !a.is_finite()
        || !b.is_finite()
        || a.min(b) <= 0.002
        || !ray.is_finite()
        || !pole.is_finite()
    {
        return None;
    }
    let axis = ray
        .try_normalize()
        .or_else(|| (tip - root).try_normalize())?;
    let d = ray.length().clamp((a - b).abs() + 0.001, a + b - 0.001);
    let project = |v: Vec3| {
        let p = v - axis * v.dot(axis);
        if p.length_squared() < 1e-6 {
            None
        } else {
            p.try_normalize()
        }
    };
    // An exactly straight donor has no bend plane; prefer the current
    // locomotion elbow. The last resort is deterministic and perpendicular.
    let normal = project(pole - root)
        .or_else(|| project(mid - root))
        .unwrap_or_else(|| axis.any_orthonormal_vector());
    let along = (a * a - b * b + d * d) / (2. * d);
    let elbow = root + axis * along + normal * (a * a - along * along).max(0.).sqrt();
    let achieved = root + axis * d;
    let upper_delta = align(mid - root, elbow - root, root, root)?;
    let lower_delta = align(tip - mid, achieved - elbow, mid, elbow)?;
    let bend_deg = ((d * d - a * a - b * b) / (2. * a * b))
        .clamp(-1., 1.)
        .acos()
        .to_degrees();
    if !bend_deg.is_finite()
        || (elbow.distance(root) - a).abs() > 0.001
        || (achieved.distance(elbow) - b).abs() > 0.001
    {
        return None;
    }
    Some(Arm {
        root,
        original: tip,
        requested,
        achieved,
        elbow,
        old_elbow: mid,
        bend_deg,
        upper_delta,
        lower_delta,
    })
}

/// Solve both sides or publish neither. Keep the complete unrelated lane byte-for-byte.
/// The donor is an ordinary character (different shoulder height/width). Translate
/// its shoulder *midpoint* once, not its wrists independently or the actor root twice.
/// Preserve authored hand-to-hand spacing until a chain actually runs out of reach.
pub(super) fn solve(
    lane: &[Joint],
    names: &[String],
    posed: &HashMap<String, Mat4>,
    actor_to_frame: Mat4,
) -> Option<Solution> {
    if lane.len() != 64
        || names.len() != lane.len()
        || !actor_to_frame.is_finite()
        || actor_to_frame.determinant() <= 1e-7
    {
        return None;
    }
    let (scale, turn, _) = actor_to_frame.to_scale_rotation_translation();
    if !turn.is_finite()
        || scale.min_element() <= 0.
        || scale.max_element() - scale.min_element() > 0.001
    {
        return None;
    }
    let slot = |name: &str| names.iter().position(|n| n == name);
    let old = |name: &str| transform(lane[slot(name)?]);
    let donor = |name: &str| Some(actor_to_frame * *posed.get(name)?);
    let registration = (point(old("larm_upperarm")?) + point(old("rarm_upperarm")?)
        - point(donor("larm_shoulder")?)
        - point(donor("rarm_shoulder")?))
        * 0.5;
    if !registration.is_finite() {
        return None;
    }
    let mut out = lane.to_vec();
    let mut one = |side: &str| -> Option<Arm> {
        let id = |suffix: &str| format!("{side}arm_{suffix}");
        let shoulder = point(old(&id("upperarm"))?);
        let elbow = point(old(&id("forearm1"))?);
        let wrist = point(old(&id("hand"))?);
        let goal = point(donor(&id("hand"))?) + registration;
        let pole = point(donor(&id("elbow"))?) + registration;
        let solved = hinge(shoulder, elbow, wrist, goal, pole)?;
        for bone in [
            "upperarm",
            "uppertwist1",
            "uppertwist2",
            "forearm1",
            "forearm2",
            "forearm3",
        ] {
            let name = id(bone);
            let delta = if bone.starts_with("upper") {
                solved.upper_delta
            } else {
                solved.lower_delta
            };
            out[slot(&name)?] = joint(delta * old(&name)?)?;
        }
        // Express the already length-preserving mechanical digits relative to
        // the wrist. Never scale finger link lengths with an actor scale.
        let src = *posed.get(&id("hand"))?;
        let hand = Mat4::from_rotation_translation(
            (turn.normalize() * Quat::from_mat4(&src)).normalize(),
            solved.achieved,
        );
        out[slot(&id("hand"))?] = joint(hand)?;
        let map = hand * src.inverse();
        for f in 1..=5 {
            for j in 1..=3 {
                let name = id(&format!("finger{f}{j}"));
                out[slot(&name)?] = joint(map * *posed.get(&name)?)?;
            }
        }
        Some(solved)
    };
    let arms = [one("l")?, one("r")?];
    Some(Solution {
        lane: out,
        registration,
        arms,
    })
}
