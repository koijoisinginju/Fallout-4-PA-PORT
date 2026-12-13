//! Player-private stock glove positions on the same clock as the exit clip.
use bevy::asset::RenderAssetUsages;
use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

const MAX_SAMPLES: usize = 241;
const SHAPES: [&str; 2] = ["LeftHandPipBoyGlove:0", "LeftHandPipBoyGlove:1"];
type Offset = (usize, f32, f32, f32);

#[derive(Deserialize)]
struct Shape {
    vertex_count: usize,
    positions_hash: u64,
    offsets: Vec<(usize, Vec<Offset>)>,
}

#[derive(Deserialize)]
struct Correction {
    duration: f32,
    sample_count: usize,
    shapes: HashMap<String, Shape>,
}

impl Correction {
    fn valid(&self) -> bool {
        self.duration.is_finite()
            && (0.01..=10.).contains(&self.duration)
            && (2..=MAX_SAMPLES).contains(&self.sample_count)
            && self.shapes.len() == SHAPES.len()
            && SHAPES.iter().all(|name| {
                self.shapes.get(*name).is_some_and(|shape| {
                    (1..=1000).contains(&shape.vertex_count)
                        && shape.offsets.windows(2).all(|w| w[0].0 < w[1].0)
                        && shape.offsets.iter().all(|(sample, row)| {
                            *sample > 0
                                && *sample < self.sample_count - 1
                                && row.windows(2).all(|w| w[0].0 < w[1].0)
                                && row.iter().all(|&(i, x, y, z)| {
                                    i < shape.vertex_count
                                        && Vec3::new(x, y, z).length_squared() <= 16.
                                })
                        })
                })
            })
    }

    fn at(&self, name: &str, t: f32, base: &[[f32; 3]], out: &mut [[f32; 3]]) {
        out.copy_from_slice(base);
        let at = (t / self.duration).clamp(0., 1.) * (self.sample_count - 1) as f32;
        let i = at.floor() as usize;
        let blend = at.fract();
        let shape = &self.shapes[name];
        for (sample, strength) in [(i, 1. - blend), (i + 1, blend)] {
            if strength == 0. {
                continue;
            }
            if let Ok(n) = shape.offsets.binary_search_by_key(&sample, |(n, _)| *n) {
                for &(j, x, y, z) in &shape.offsets[n].1 {
                    out[j] = (Vec3::from_array(out[j]) + strength * Vec3::new(x, y, z)).to_array();
                }
            }
        }
    }
}

fn load() -> Option<&'static Correction> {
    static DATA: OnceLock<Option<Correction>> = OnceLock::new();
    DATA.get_or_init(|| {
        let (_, package) = crate::fo4_port::active()?;
        let path = package.join("exit-glove-offsets.json");
        if std::fs::metadata(&path).ok()?.len() > 12 * 1024 * 1024 {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let data: Correction = serde_json::from_slice(&bytes).ok()?;
        data.valid().then_some(data)
    })
    .as_ref()
}

fn hash(positions: &[[f32; 3]]) -> u64 {
    positions
        .iter()
        .flat_map(|p| p.iter())
        .flat_map(|x| x.to_le_bytes())
        .fold(0xcbf29ce484222325, |v, b| {
            (v ^ u64::from(b)).wrapping_mul(0x100000001b3)
        })
}

#[derive(Component)]
pub(super) struct ExitGlove {
    name: String,
    base: Vec<[f32; 3]>,
    scratch: Vec<[f32; 3]>,
    last: Option<f32>,
}

pub(super) fn bind(
    meshes: &mut Assets<Mesh>,
    source: &Mesh,
    model: &str,
    shape: &str,
) -> Option<(Mesh3d, ExitGlove)> {
    if fnv_vfs::normalize(model) != r"meshes\characters\_male\lefthandpipboyglove.nif" {
        return None;
    }
    let correction = load()?.shapes.get(shape)?;
    let VertexAttributeValues::Float32x3(vertices) = source.attribute(Mesh::ATTRIBUTE_POSITION)?
    else {
        return None;
    };
    if vertices.len() != correction.vertex_count || hash(vertices) != correction.positions_hash {
        warn!("F4PAPORT: skipped exit glove correction for non-stock {shape}");
        return None;
    }
    let mut mesh = source.clone();
    mesh.asset_usage = RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;
    Some((
        Mesh3d(meshes.add(mesh)),
        ExitGlove {
            name: shape.to_string(),
            base: vertices.clone(),
            scratch: vertices.clone(),
            last: None,
        },
    ))
}

pub(super) fn pose(
    state: Res<crate::furniture::PlayerUse>,
    mut shapes: Query<(&Mesh3d, &mut ExitGlove)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Some(data) = load() else { return };
    let time = state
        .power_armor_exit_clock()
        .map(|(_, t)| t)
        .filter(|t| t.is_finite());
    for (handle, mut shape) in &mut shapes {
        if time == shape.last {
            continue;
        }
        let Some(mut mesh) = meshes.get_mut(&handle.0) else {
            continue;
        };
        let shape = &mut *shape;
        if let Some(t) = time {
            data.at(&shape.name, t, &shape.base, &mut shape.scratch);
        } else {
            shape.scratch.copy_from_slice(&shape.base);
        }
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            VertexAttributeValues::Float32x3(shape.scratch.clone()),
        );
        shape.last = time;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolate_sparse_rows_and_restore_original_at_endpoints() {
        let mut shape = HashMap::new();
        shape.insert(
            "fixture".to_string(),
            Shape {
                vertex_count: 2,
                positions_hash: 0,
                offsets: vec![(1, vec![(0, 2., 0., 0.)]), (2, vec![(1, 0., 0., 4.)])],
            },
        );
        let data = Correction {
            duration: 3.,
            sample_count: 4,
            shapes: shape,
        };
        let source = [[1., 1., 1.], [2., 2., 2.]];
        let mut out = source;
        data.at("fixture", 1.5, &source, &mut out);
        assert_eq!(out, [[2., 1., 1.], [2., 2., 4.]]);
        for end in [0., 3.] {
            data.at("fixture", end, &source, &mut out);
            assert_eq!(out, source);
        }
    }
}
