//! Applies the Blender-authored, rigid worn-head placement to visual shapes only.
use bevy::{math::Affine3A, mesh::skinning::SkinnedMesh, prelude::*};
use nvf_assets::{actor::{PartUse, PreparedSkeleton, SpawnedActor}, anim_blend::Animator};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Deserialize)]
struct Export {
    schema: String,
    motions: Motions,
}
#[derive(Deserialize)]
struct Motions {
    approved_idle: Vec<Sample>,
    armor_walk: Vec<Sample>,
}
#[derive(Deserialize)]
struct Sample {
    frame: u32,
    seconds: f32,
    shift: [f32; 3],
    rotation_xyzw: [f32; 4],
}
impl Sample {
    fn transform(&self) -> Transform {
        Transform::from_translation(Vec3::from_array(self.shift))
            .with_rotation(Quat::from_array(self.rotation_xyzw).normalize())
    }
}
fn load() -> Option<&'static Export> {
    static DATA: OnceLock<Option<Export>> = OnceLock::new();
    DATA.get_or_init(|| {
        let (_, package) = crate::fo4_port::active()?;
        let path = package.join("approved-worn-head-runtime.json");
        let data = (|| {
            if !path.is_absolute() || std::fs::metadata(&path).ok()?.len() > 128 * 1024 { return None }
            let data: Export = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
            let valid = |rows: &[Sample], lo: u32, len: usize| {
                rows.len() == len && rows.iter().enumerate().all(|(i, row)| {
                    let q = Quat::from_array(row.rotation_xyzw);
                    row.frame == lo + i as u32
                        && (row.seconds - i as f32 / 30.).abs() < 0.00001
                        && Vec3::from_array(row.shift).length() < 32.
                        && (q.length_squared() - 1.).abs() < 0.001
                })
            };
            (data.schema == "f4pa.approved-worn-head-runtime/1"
                && valid(&data.motions.approved_idle, 281, 1)
                && valid(&data.motions.armor_walk, 339, 49)).then_some(data)
        })();
        if data.is_none() { warn!("F4PAPORT: rejected worn-head placement data"); }
        data
    }).as_ref()
}

pub(crate) fn blend(a: Transform, b: Transform, u: f32) -> Transform {
    Transform::from_translation(a.translation.lerp(b.translation, u))
        .with_rotation(a.rotation.slerp(b.rotation, u))
}

pub(crate) fn placement(clip: &str, sample: usize, count: usize, duration: f32) -> (Transform, u32) {
    let Some(data) = load() else { return (Transform::IDENTITY, 0); };
    // The approved seated calibration is the fallback, not a retimed 6.67 s idle loop.
    let row = if clip == "armor_walk" && count == 49 && (duration - 1.6).abs() < 0.001 {
        &data.motions.armor_walk[sample.min(48)]
    } else {
        &data.motions.approved_idle[0]
    };
    (row.transform(), row.frame)
}

pub(super) struct HeadVisual {
    head: usize,
    proxies: BTreeMap<usize, Entity>,
}

impl HeadVisual {
    pub(super) fn spawn(
        commands: &mut Commands, actor: &SpawnedActor, skel: &PreparedSkeleton,
        uses: &[PartUse], head_parts: &[bool],
    ) -> Option<Self> {
        load()?;
        let head = *skel.by_name.get("Bip01 Head")?;
        let mut proxies = BTreeMap::new();
        let mut proxy = |commands: &mut Commands, index: usize| {
            *proxies.entry(index).or_insert_with(|| commands.spawn((
                Name::new("F4PAPORT worn face visual joint"),
                Transform::from_matrix(Mat4::from(skel.bind_world[index])),
                Visibility::Inherited, ChildOf(actor.root),
            )).id())
        };
        for ((&entity, &part), &shape) in actor.drawn.iter().zip(&actor.part_of).zip(&actor.shape_of) {
            if !head_parts[part] { continue; }
            let use_part = &uses[part];
            if let Some((binds, names)) = &use_part.part.shapes[shape].skin {
                let Some(indices) = names.iter().map(|name| skel.by_name.get(name).copied()).collect::<Option<Vec<_>>>() else { continue; };
                let joints = indices.into_iter().map(|index| proxy(commands, index)).collect();
                commands.entity(entity).insert(SkinnedMesh { inverse_bindposes: binds.clone(), joints });
            } else if !use_part.by_ancestor {
                let index = skel.by_name.get(use_part.part.attach_bone()).copied().unwrap_or(0);
                let parent = proxy(commands, index);
                commands.entity(entity).insert(ChildOf(parent));
            }
        }
        if proxies.is_empty() { return None; }
        info!("F4PAPORT: approved worn head attached via {} visual joints", proxies.len());
        Some(Self { head, proxies })
    }

    pub(super) fn apply(&self, animator: &Animator, local: Transform, transforms: &mut Query<&mut Transform>) {
        let correction = actor_correction(animator.model_space(self.head), local);
        for (&index, &entity) in &self.proxies {
            if let Ok(mut proxy) = transforms.get_mut(entity) {
                *proxy = Transform::from_matrix(Mat4::from(correction * animator.model_space(index)));
            }
        }
    }
}

fn actor_correction(head: Affine3A, local: Transform) -> Affine3A {
    head * local.compute_affine() * head.inverse()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rigid_correction_matches_blender_head_local_rule_for_all_visual_joints() {
        let head = Transform::from_xyz(2., 6., 92.)
            .with_rotation(Quat::from_rotation_y(0.7)).compute_affine();
        let local = Transform::from_xyz(-4., 0.2, -0.3)
            .with_rotation(Quat::from_rotation_z(-0.12));
        let joints = [
            Transform::from_xyz(1., 3., 85.).compute_affine(),
            head,
            Transform::from_xyz(4., 7., 92.).with_rotation(Quat::from_rotation_x(0.3)).compute_affine(),
        ];
        let delta = actor_correction(head, local);
        let point = Vec3::new(0.4, 1.2, -3.);
        for joint in joints {
            let p = joint.transform_point3(point);
            let expected = head.transform_point3(local.transform_point(head.inverse().transform_point3(p)));
            assert!((delta * joint).transform_point3(point).distance(expected) < 0.0001);
        }
        assert!((delta.transform_point3(Vec3::X).distance(delta.transform_point3(Vec3::ZERO)) - 1.).abs() < 0.0001);
    }
}
