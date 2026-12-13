use super::{Animator, PlayerBody, ThirdPersonRigRole};
use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::{DynamicSkinnedMeshBounds, NoFrustumCulling};
use bevy::mesh::{PrimitiveTopology, VertexAttributeValues, skinning::SkinnedMesh};
use bevy::prelude::*;
use serde::Deserialize;
use std::{collections::HashSet, sync::OnceLock};

const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Deserialize)]
struct Export {
    schema: u8,
    shapes: Vec<Shape>,
}

#[derive(Deserialize)]
struct Shape {
    model: String,
    name: String,
    vertices: Vec<[f32; 3]>,
    triangles: Vec<[usize; 3]>,
    uv: Vec<[[f32; 2]; 3]>,
    normals: Vec<[[f32; 3]; 3]>,
    joints: Vec<String>,
    inverse_bind: Vec<[f32; 16]>,
    influences: Vec<Vec<(usize, f32)>>,
    /// Source vertices of the two ends of each approved sole cut edge, then its
    /// interpolation weight. Applied after skinning, including the cut caps.
    #[serde(default)]
    post_skin: Vec<(usize, usize, f32)>,
}

impl Shape {
    fn valid(&self, schema: u8) -> bool {
        let n = self.vertices.len();
        let gate = fnv_vfs::normalize(&self.model);
        if schema == 2 {
            let expected = match (gate.as_str(), self.name.as_str()) {
                (r"meshes\characters\_male\upperbody.nif", "Arms:0") => 602,
                (r"meshes\characters\_male\upperbody.nif", "Arms:1") => 650,
                (r"meshes\characters\_male\lefthand.nif", "LeftHand:0")
                | (r"meshes\characters\_male\righthand.nif", "RightHand:0") => 780,
                _ => return false,
            };
            if n != expected || (self.name == "Arms:1" && self.post_skin.len() != 618) ||
                (self.name != "Arms:1" && !self.post_skin.is_empty()) {
                return false;
            }
        } else if !self.post_skin.is_empty() || ![
            r"meshes\armor\vaultsuit\m\outfit.nif",
            r"meshes\characters\_male\righthand.nif",
            r"meshes\characters\_male\lefthandpipboyglove.nif",
        ]
        .contains(&gate.as_str())
        {
            return false;
        }
        (1..=5000).contains(&n)
            && (1..=10000).contains(&self.triangles.len())
            && self.uv.len() == self.triangles.len()
            && self.normals.len() == self.triangles.len()
            && (1..=64).contains(&self.joints.len())
            && self.inverse_bind.len() == self.joints.len()
            && self.influences.len() == n
            && self.post_skin.iter().all(|&(a, b, w)| a < n && b < n && (0.0..=1.0).contains(&w))
            && self.triangles.iter().flatten().all(|&i| i < if self.post_skin.is_empty() { n } else { self.post_skin.len() })
            && self
                .vertices
                .iter()
                .flatten()
                .all(|v| v.is_finite() && v.abs() < 10000.0)
            && self.uv.iter().flatten().flatten().all(|v| v.is_finite())
            && self
                .normals
                .iter()
                .flatten()
                .flatten()
                .all(|v| v.is_finite())
            && self
                .inverse_bind
                .iter()
                .all(|m| Mat4::from_cols_array(m).is_finite())
            && self.influences.iter().all(|row| {
                !row.is_empty()
                    && row.len() <= 16
                    && row
                        .iter()
                        .all(|(i, w)| *i < self.joints.len() && *w > 0.0 && *w <= 1.0)
                    && (row.iter().map(|(_, w)| w).sum::<f32>() - 1.0).abs() < 0.01
            })
    }
}

fn load() -> Option<&'static Export> {
    static DATA: OnceLock<Option<Export>> = OnceLock::new();
    DATA.get_or_init(|| {
        let (_, package) = crate::fo4_port::active()?;
        // Only the outfit-independent pilot format; never use the old Vault 21 review export.
        let wanted = (2, 4);
        let path = package.join("approved-pilot-body.json");
        let result = (|| {
            if !path.is_absolute() || std::fs::metadata(&path).ok()?.len() > MAX_BYTES {
                return None;
            }
            let data: Export = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            let mut seen = HashSet::new();
            (data.schema == wanted.0
                && data.shapes.len() == wanted.1
                && data.shapes.iter().all(|s| {
                    s.valid(data.schema) && seen.insert((fnv_vfs::normalize(&s.model), s.name.clone(), s.vertices.len()))
                }))
            .then_some(data)
        })();
        if result.is_none() {
            warn!("F4PAPORT local fitted suit data rejected; keeping the stock meshes");
        }
        result
    })
    .as_ref()
}

pub(super) fn pilot_enabled() -> bool {
    load().is_some_and(|d| d.schema == 2)
}

// Convert the garment's own NIF skin offsets through the approved body adapter.
// This selects a bone, never an outfit; unfamiliar bones use the generic basis.
pub(super) fn worn_garment_inverse_bind(joint: &str) -> Option<Mat4> {
    let data = load().filter(|d| d.schema == 2)?;
    data.shapes.iter().filter(|shape| shape.name.starts_with("Arms:")).find_map(|shape| {
        let idx = shape.joints.iter().position(|name| name == joint)?;
        let bind = Mat4::from_cols_array(&shape.inverse_bind[idx]);
        ((bind.determinant().abs() - 1.).abs() <= 0.01
            && bind.w_axis.truncate().length() <= 250.).then_some(bind)
    })
}

struct Transition {
    counts: [usize; 2],
    // Phase / exported shape / tightly packed f32 triplets.
    samples: [Vec<Vec<[f32; 3]>>; 2],
}

impl Transition {
    fn load(path: &std::path::Path, shapes: &[Shape]) -> Option<Self> {
        let (_, package) = crate::fo4_port::active()?;
        let path = path.with_file_name("approved-suit-transitions.bin");
        if std::fs::metadata(&path).ok()?.len() > 32 * 1024 * 1024 {
            return None;
        }
        let buf = std::fs::read(path).ok()?;
        if buf.get(..8)? != b"F4PATSK1" {
            return None;
        }
        let hash = |name| -> Option<u64> {
            let dir = package.join("meshes/characters/_male/idleanims/nvft45pa");
            let f = dir.join(name);
            if std::fs::metadata(&f).ok()?.len() > 8 * 1024 * 1024 {
                return None;
            }
            Some(
                std::fs::read(f)
                    .ok()?
                    .iter()
                    .fold(0xcbf29ce484222325_u64, |x, &b| {
                        (x ^ u64::from(b)).wrapping_mul(0x100000001b3)
                    }),
            )
        };
        for (i, name) in ["NVFT45Enter01.kf", "NVFT45Exit01.kf"]
            .into_iter()
            .enumerate()
        {
            let k = 8 + 8 * i;
            if u64::from_le_bytes(buf.get(k..k + 8)?.try_into().ok()?) != hash(name)? {
                return None;
            }
        }
        let read_count = |i| -> Option<usize> {
            Some(u32::from_le_bytes(buf.get(i..i + 4)?.try_into().ok()?) as usize)
        };
        let counts = [read_count(24)?, read_count(28)?];
        if counts != [252, 121] {
            return None;
        }
        let mut samples = [Vec::new(), Vec::new()];
        let mut pos = 32;
        for phase in 0..2 {
            for shape in shapes {
                let n = shape.vertices.len() * counts[phase];
                let mut output = Vec::with_capacity(n);
                for _ in 0..n {
                    let mut p = [0.; 3];
                    for x in &mut p {
                        *x = f32::from_le_bytes(buf.get(pos..pos + 4)?.try_into().ok()?);
                        pos += 4;
                        if !x.is_finite() || x.abs() > 10000. {
                            return None;
                        }
                    }
                    output.push(p);
                }
                samples[phase].push(output);
            }
        }
        (pos == buf.len()).then_some(Self { counts, samples })
    }

    fn mesh(
        &self,
        shape: &Shape,
        index: usize,
        phase: usize,
        seconds: f32,
    ) -> Option<(Vec<[f32; 3]>, Vec<[f32; 3]>)> {
        if !seconds.is_finite() {
            return None;
        }
        let count = self.counts[phase];
        let frame = (seconds * 30.).clamp(0., (count - 1) as f32);
        let i = frame as usize;
        let j = (i + 1).min(count - 1);
        let w = frame.fract();
        let n = shape.vertices.len();
        let data = self.samples[phase].get(index)?;
        let v: Vec<_> = data
            .get(i * n..(i + 1) * n)?
            .iter()
            .zip(data.get(j * n..(j + 1) * n)?)
            .map(|(&a, &b)| Vec3::from_array(a).lerp(Vec3::from_array(b), w))
            .collect();
        let mut sn = vec![Vec3::ZERO; n];
        for &[a, b, c] in &shape.triangles {
            let normal = (v[b] - v[a]).cross(v[c] - v[a]);
            for i in [a, b, c] {
                sn[i] += normal;
            }
        }
        let mut p = Vec::with_capacity(shape.triangles.len() * 3);
        let mut normals = Vec::with_capacity(p.capacity());
        for (tri, ns) in shape.triangles.iter().zip(&shape.normals) {
            for (&i, &fallback) in tri.iter().zip(ns) {
                p.push(v[i].to_array());
                normals.push(
                    sn[i]
                        .try_normalize()
                        .unwrap_or(Vec3::from_array(fallback))
                        .to_array(),
                );
            }
        }
        Some((p, normals))
    }
}

fn transition(data: &Export) -> Option<&'static Transition> {
    static DATA: OnceLock<Option<Transition>> = OnceLock::new();
    DATA.get_or_init(|| {
        let (_, package) = crate::fo4_port::active()?;
        let path = package.join("approved-pilot-body.json");
        let t = Transition::load(&path, &data.shapes);
        if t.is_none() {
            warn!("F4PAPORT local suit transition data absent or for different clips");
        }
        t
    })
    .as_ref()
}

#[derive(Component)]
pub(super) struct FittedShape {
    owner: Entity,
    shape: &'static Shape,
    bones: Vec<usize>,
    index: usize,
    worn: bool,
}

pub(super) struct Slot<'a> {
    pub entity: Entity,
    pub model: &'a str,
    pub name: &'a str,
    pub vertex_count: usize,
}

fn mesh_world(a: &Animator) -> Option<Vec<Mat4>> {
    let mut out: Vec<Mat4> = Vec::with_capacity(a.skel.parents.len());
    for (i, parent) in a.skel.parents.iter().enumerate() {
        let m = if i == 0 {
            Mat4::IDENTITY
        } else {
            *out.get(parent.unwrap_or(0))? * a.locals.get(i)?.to_matrix()
        };
        if !m.is_finite() {
            return None;
        }
        out.push(m);
    }
    Some(out)
}

fn deform(
    shape: &Shape,
    bones: &[usize],
    world: &[Mat4],
) -> Option<(Vec<[f32; 3]>, Vec<[f32; 3]>)> {
    let mut palette = Vec::with_capacity(bones.len());
    for (&id, bind) in bones.iter().zip(&shape.inverse_bind) {
        palette.push(*world.get(id)? * Mat4::from_cols_array(bind));
    }
    // Preserve every Blender influence. The approved Pip-Boy glove has five
    // influences on some vertices, more than the ordinary four-slot GPU mesh.
    let mut positions = Vec::with_capacity(shape.vertices.len());
    for (&p, weights) in shape.vertices.iter().zip(&shape.influences) {
        let sum: f32 = weights.iter().map(|(_, w)| w).sum();
        positions.push(
            weights.iter().fold(Vec3::ZERO, |v, &(j, w)| {
                v + palette[j].transform_point3(Vec3::from_array(p)) * w
            }) / sum,
        );
    }
    if !shape.post_skin.is_empty() {
        positions = shape.post_skin.iter().map(|&(a, b, w)| {
            positions[a].lerp(positions[b], w)
        }).collect();
    }
    let mut corners = Vec::with_capacity(shape.triangles.len() * 3);
    let mut normals = Vec::with_capacity(corners.capacity());
    for (tri, normal) in shape.triangles.iter().zip(&shape.normals) {
        for (&i, &n) in tri.iter().zip(normal) {
            corners.push(positions[i].to_array());
            let v = shape.influences[i]
                .iter()
                .fold(Vec3::ZERO, |sum, &(j, w)| {
                    sum + palette[j].transform_vector3(Vec3::from_array(n)) * w
                })
                .normalize_or_zero();
            normals.push(v.to_array());
        }
    }
    Some((corners, normals))
}

pub(super) fn attach(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    owner: Entity,
    skel: &nvf_assets::actor::PreparedSkeleton,
    slots: &[Slot<'_>],
    worn: bool,
    state: Option<(usize, f32)>,
) -> bool {
    let Some(data) = load() else { return false };
    if data.schema == 2 && !worn { return false; }
    let transition = if worn {
        None
    } else {
        transition(data).zip(state)
    };
    if !worn && transition.is_none() {
        return false;
    }
    let mut pending = Vec::new();
    let mut changed = HashSet::new();
    for slot in slots {
        let model = fnv_vfs::normalize(slot.model);
        let Some((index, shape)) = data.shapes.iter().enumerate().find(|(_, s)| {
            fnv_vfs::normalize(&s.model) == model
                && s.name.eq_ignore_ascii_case(slot.name)
                && s.vertices.len() == slot.vertex_count
        }) else {
            continue;
        };
        let bones = if worn {
            let Some(bones) = shape
                .joints
                .iter()
                .map(|n| skel.by_name.get(n).copied())
                .collect::<Option<Vec<_>>>()
            else {
                warn!("F4PAPORT local fitted suit has unmatched joint names; ignoring the export");
                return false;
            };
            if bones.iter().zip(&shape.inverse_bind).any(|(&id, bind)| {
                if data.schema == 2 {
                    // Pilot attachments are calibrated against the approved first
                    // worn sample, not the vanilla NIF's unposed geometry.
                    let x = Mat4::from_cols_array(bind);
                    return !x.is_finite() || (x.determinant().abs() - 1.0).abs() > 0.01
                        || x.w_axis.truncate().length() > 250.0;
                }
                let m = Mat4::from(skel.bind_world[id]) * Mat4::from_cols_array(bind);
                !m.is_finite()
                    || m.to_cols_array()
                        .iter()
                        .zip(Mat4::IDENTITY.to_cols_array())
                        .any(|(a, b)| (a - b).abs() > 0.002)
            }) {
                warn!(
                    "F4PAPORT local fitted suit does not match the worn bind skeleton; ignoring the export"
                );
                return false;
            }
            bones
        } else {
            Vec::new()
        };
        changed.insert(shape.name.as_str());
        pending.push((slot.entity, index, shape, bones));
    }
    // Apply authored trims only to exact matching meshes already visible on the actor.
    if data.schema == 2 && pending.is_empty() { return false; }
    if data.schema == 1 && (!changed.contains("UpperBody") || !changed.contains("Arms")) {
        warn!(
            "F4PAPORT local fitted suit did not match both Vault 21 body shapes; ignoring the export"
        );
        return false;
    }
    let rest: Vec<_> = skel.bind_world.iter().copied().map(Mat4::from).collect();
    let n = pending.len();
    for (entity, index, shape, bones) in pending {
        let initial = if let Some((clip, (phase, seconds))) = transition {
            clip.mesh(shape, index, phase, seconds)
        } else {
            deform(shape, &bones, &rest)
        };
        let Some((positions, normals)) = initial else {
            continue;
        };
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_UV_0,
            shape.uv.iter().flatten().copied().collect::<Vec<_>>(),
        );
        commands
            .entity(entity)
            .remove::<(SkinnedMesh, DynamicSkinnedMeshBounds)>()
            .insert((
                Mesh3d(meshes.add(mesh)),
                NoFrustumCulling,
                FittedShape {
                    owner,
                    shape,
                    bones,
                    index,
                    worn,
                },
            ));
    }
    info!(
        "F4PAPORT local fitted suit: replaced {n} visible shapes with the approved Blender export, worn={worn}"
    );
    true
}

pub(super) fn phase(state: &crate::furniture::PlayerUse) -> Option<(usize, f32)> {
    state
        .power_armor_entry_clock()
        .map(|(_, t)| (0, t))
        .or_else(|| state.power_armor_exit_clock().map(|(_, t)| (1, t)))
}

pub(super) fn pose(
    state: Res<PlayerBody>,
    use_state: Res<crate::furniture::PlayerUse>,
    shapes: Query<(&Mesh3d, &FittedShape)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    if shapes.is_empty() {
        return;
    }
    let Some(body) = state
        .body
        .as_ref()
        .filter(|b| b.rig_role != ThirdPersonRigRole::Vanilla)
    else {
        return;
    };
    let world = (body.rig_role == ThirdPersonRigRole::F4paWorn)
        .then(|| mesh_world(&body.third.animator))
        .flatten();
    let motion = phase(&use_state).zip(load().filter(|d| d.schema == 1).and_then(transition));
    for (handle, part) in &shapes {
        if part.owner != body.third.root {
            continue;
        }
        let Some(mut mesh) = meshes.get_mut(&handle.0) else {
            continue;
        };
        let result = if part.worn {
            world
                .as_ref()
                .and_then(|pose| deform(part.shape, &part.bones, pose))
        } else {
            motion.and_then(|((phase, t), clip)| clip.mesh(part.shape, part.index, phase, t))
        };
        let Some((positions, normals)) = result else {
            continue;
        };
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            VertexAttributeValues::Float32x3(positions),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_NORMAL,
            VertexAttributeValues::Float32x3(normals),
        );
    }
}
