//! Dedicated local mechanical view. No external calibration files, body stretch,
//! writes to the exterior pose, or authority over the player's camera.
use super::f4paport_view_sample::Sample;
use super::*;
use crate::t45_wear::FistsStatus;
use bevy::mesh::{Indices, PrimitiveTopology};
use serde::Deserialize;
use std::collections::HashMap;

type Map = HashMap<String, Mat4>;
type Pair = (Vec<[f32; 3]>, Vec<[f32; 3]>);

#[derive(Deserialize)]
struct MotionTrack {
    duration: f32,
    hit: Option<f32>,
    frames: Vec<Vec<f32>>,
}
#[derive(Deserialize)]
pub(super) struct First {
    schema: u8,
    bones: Vec<String>,
    parents: Vec<i16>,
    bind_world: Vec<[[f32; 4]; 4]>,
    clips: HashMap<String, MotionTrack>,
    weights: Vec<Vec<(usize, f32, [f32; 3], [f32; 3])>>,
    triangles: Vec<[u32; 3]>,
    uv: Vec<[f32; 2]>,
    diffuse: String,
    normal: String,
}
fn decode(hex: &str, width: u32, colour: bool) -> Option<Image> {
    if !hex.is_ascii() || !hex.len().is_multiple_of(2) || hex.len() > 12 << 20 {
        return None;
    }
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect::<Option<Vec<_>>>()?;
    let expected = width.to_be_bytes();
    let height = (width / 2).to_be_bytes();
    if bytes.get(16..20)? != expected || bytes.get(20..24)? != height {
        return None;
    }
    Image::from_buffer(
        &bytes,
        bevy::image::ImageType::Extension("png"),
        default(),
        colour,
        default(),
        default(),
    )
    .ok()
}
fn hit_clock(t: f32, hit: f32, to: f32) -> f32 {
    if hit <= 0. || hit >= 1. || to <= 0. || to >= 1. {
        return t;
    }
    if t <= hit {
        t * to / hit
    } else {
        to + (t - hit) * (1. - to) / (1. - hit)
    }
}
impl First {
    fn bind(&self, i: usize) -> Mat4 {
        Mat4::from_cols_array_2d(&self.bind_world[i]).transpose()
    }
    pub(super) fn create(
        &mut self,
        world: &mut World,
    ) -> Option<(Mesh, Handle<NifMaterial>, Vec<u8>)> {
        let count = self.uv.len();
        if self.schema != 1
            || self.bones.len() != 40
            || self.parents.len() != 40
            || self.bind_world.len() != 40
            || !(1..=40000).contains(&count)
            || self.weights.len() != count
            || self.triangles.is_empty()
            || self
                .triangles
                .iter()
                .flatten()
                .any(|&i| (i as usize) >= count)
        {
            return None;
        }
        for (i, (&p, name)) in self.parents.iter().zip(&self.bones).enumerate() {
            if p < -1
                || p >= i as i16
                || (p < 0) != name.ends_with("_upperarm")
                || !self.bind(i).inverse().is_finite()
                || self.bones[..i].contains(name)
            {
                return None;
            }
        }
        let mut side = Vec::with_capacity(count);
        for row in &self.weights {
            let mut flags = 0;
            let mut sum = 0.;
            if row.is_empty() || row.len() > 4 {
                return None;
            }
            for &(b, w, point, normal) in row {
                if !w.is_finite()
                    || w < 0.
                    || !Vec3::from_array(point).is_finite()
                    || !Vec3::from_array(normal).is_finite()
                {
                    return None;
                }
                let name = self.bones.get(b)?;
                flags |= if name.starts_with("larm_") {
                    1
                } else if name.starts_with("rarm_") {
                    2
                } else {
                    return None;
                };
                sum += w;
            }
            if !matches!(flags, 1 | 2) || (sum - 1.).abs() > 0.001 {
                return None;
            }
            side.push(flags);
        }
        if !side.contains(&1)
            || !side.contains(&2)
            || self
                .triangles
                .iter()
                .any(|t| !super::f4paport_view_rules::triangle(t.map(|i| side[i as usize])))
        {
            return None;
        }
        let diffuse = decode(&self.diffuse, 2048, true)?;
        let normal = decode(&self.normal, 1024, false)?;
        self.diffuse = String::new();
        self.normal = String::new();
        let (points, normals) = self.fist(FistsStatus::default())?;
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, std::mem::take(&mut self.uv));
        mesh.insert_indices(Indices::U32(
            std::mem::take(&mut self.triangles)
                .into_iter()
                .flatten()
                .collect(),
        ));
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, points);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.generate_tangents().ok()?;
        let mut images = world.resource_mut::<Assets<Image>>();
        let mut mat = NifMaterial {
            base: StandardMaterial {
                base_color_texture: Some(images.add(diffuse)),
                normal_map_texture: Some(images.add(normal)),
                flip_normal_map_y: true,
                perceptual_roughness: 0.68,
                ..default()
            },
            extension: default(),
        };
        mat.extension.first_person = true;
        mat.extension.shade_light = true;
        Some((
            mesh,
            world.resource_mut::<Assets<NifMaterial>>().add(mat),
            side,
        ))
    }
    fn skin(&self, pose: &[Mat4]) -> Option<Pair> {
        let mut points = Vec::with_capacity(self.weights.len());
        let mut normals = Vec::with_capacity(self.weights.len());
        for row in &self.weights {
            let mut p = Vec3::ZERO;
            let mut n = Vec3::ZERO;
            for &(i, w, pos, normal) in row {
                let m = pose.get(i)?;
                p += w * m.transform_point3(Vec3::from_array(pos));
                n += w * m.transform_vector3(Vec3::from_array(normal));
            }
            if !p.is_finite() || !n.is_finite() {
                return None;
            }
            points.push(p.to_array());
            normals.push(n.try_normalize()?.to_array());
        }
        Some((points, normals))
    }
    pub(super) fn fist(&self, f: FistsStatus) -> Option<Pair> {
        // Controller 03 owns the clocks and the logical stance. Interpolate
        // native local joints before FK, never a skinned vertex or an event.
        let k = if f.view_key.is_empty() {
            "idle"
        } else {
            f.view_key
        };
        let mut joints = self.local_joints(k, f.view_phase, f.hit_phase)?;
        if !f.action_priority && !f.travel_key.is_empty() {
            let w = f.guard_weight;
            if !(0.0..=1.).contains(&w) || !matches!(f.travel_key, "run" | "sprintforward") {
                return None;
            }
            if w < 1. {
                let travel = self.local_joints(f.travel_key, f.travel_phase, 0.)?;
                for ((t, q), (start, rot)) in joints.iter_mut().zip(travel) {
                    *t = start.lerp(*t, w);
                    *q = rot.slerp(*q, w).normalize();
                }
            }
        }
        let mut pose: Vec<Mat4> = Vec::with_capacity(40);
        for (&p, (tr, q)) in self.parents.iter().zip(joints) {
            let base = if p < 0 {
                Mat4::IDENTITY
            } else {
                *pose.get(p as usize)?
            };
            pose.push(base * Mat4::from_rotation_translation(q, tr));
        }
        self.skin(&pose)
    }

    fn local_joints(&self, k: &str, phase: f32, hit: f32) -> Option<Vec<(Vec3, Quat)>> {
        let clip = self.clips.get(k)?;
        if !(2..=600).contains(&clip.frames.len())
            || !(0.0..=1.).contains(&phase)
            || clip.duration <= 0.
            || !clip.duration.is_finite()
        {
            return None;
        }
        let t = hit_clock(phase, hit, clip.hit.unwrap_or(0.) / clip.duration);
        let u = t * (clip.frames.len() - 1) as f32;
        let a = clip.frames.get(u.floor() as usize)?;
        let b = clip.frames.get(u.ceil() as usize)?;
        if a.len() != 166 || b.len() != 166 {
            return None;
        }
        let mut cursor = 0;
        let mut joints = Vec::with_capacity(40);
        for (i, &p) in self.parents.iter().enumerate() {
            let tr = if p < 0 {
                let v = Vec3::from_slice(a.get(cursor..cursor + 3)?)
                    .lerp(Vec3::from_slice(b.get(cursor..cursor + 3)?), u.fract());
                cursor += 3;
                v
            } else {
                let offset = self.bind(p as usize).inverse() * self.bind(i);
                offset.w_axis.truncate()
            };
            let qa = Quat::from_slice(a.get(cursor..cursor + 4)?);
            let qb = Quat::from_slice(b.get(cursor..cursor + 4)?);
            cursor += 4;
            if !tr.is_finite()
                || !qa.is_finite()
                || !qb.is_finite()
                || qa.length_squared() < 0.5
                || qb.length_squared() < 0.5
            {
                return None;
            }
            let q = qa.normalize().slerp(qb.normalize(), u.fract()).normalize();
            joints.push((tr, q));
        }
        (cursor == 166).then_some(joints)
    }
    pub(super) fn held(&self, s: &Sample) -> Option<Pair> {
        let rest: Map = self
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| (b.clone(), self.bind(i)))
            .collect();
        let mut pose = s.retarget(&rest)?;
        for side in ["larm_", "rarm_"] {
            let idx = |name: &str| format!("{side}{name}");
            let hand = pose.get(&idx("hand"))?.w_axis.truncate();
            let elbow = pose.get(&idx("elbow"))?.w_axis.truncate();
            let shoulder = pose.get(&idx("shoulder"))?.w_axis.truncate();
            // A viewmodel has no torso anchor. Work back from the measured wrist,
            // preserving the native rest offsets and both intermediate twists.
            let mut end = hand;
            for (name, child, pole) in [
                ("forearm1", "hand", elbow),
                ("upperarm", "forearm1", shoulder),
            ] {
                let key = idx(name);
                let bind = *rest.get(&key)?;
                let child = *rest.get(&idx(child))?;
                let source = *pose.get(&key)?;
                let direction = (end - pole).try_normalize()?;
                let off = source
                    .transform_vector3(bind.inverse().transform_point3(child.w_axis.truncate()));
                let swing = Quat::from_rotation_arc(off.try_normalize()?, direction);
                let rot =
                    Mat4::from_quat(swing * source.to_scale_rotation_translation().1.normalize());
                end -= swing * off;
                pose.insert(key, Mat4::from_translation(end) * rot);
            }
            let fore = idx("forearm1");
            let delta = *pose.get(&fore)? * rest.get(&fore)?.inverse();
            for name in ["forearm2", "forearm3"] {
                let key = idx(name);
                pose.insert(key.clone(), delta * *rest.get(&key)?);
            }
        }
        let mats = self
            .bones
            .iter()
            .map(|k| pose.get(k).copied())
            .collect::<Option<Vec<_>>>()?;
        self.skin(&mats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hit_alignment_never_retimes_combat() {
        assert_eq!(hit_clock(0., 0.3, 0.6), 0.);
        assert_eq!(hit_clock(1., 0.3, 0.6), 1.);
        assert!((hit_clock(0.3, 0.3, 0.6) - 0.6).abs() < 1e-6);
        assert_eq!(hit_clock(0.4, 0., 0.6), 0.4);
    }
}
