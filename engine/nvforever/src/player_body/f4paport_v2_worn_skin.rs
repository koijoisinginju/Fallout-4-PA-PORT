//! Local QA only: place the three approved cloth/skin draws on the live FO4 wearer.
//! This does not activate a package, change the rig, or own phase/visibility policy.
use super::f4paport_v2_cache::{self, CachedShape};
use bevy::{log::warn, math::{Mat3, Mat4, Vec3}};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::Path,
    sync::OnceLock,
};

const SCENE: &str = "private approved-scene migration disabled in the source-only fork";
const ANCHOR_TICK: u32 = 504;
const ANCHOR_ERROR: f32 = 6e-5;

// The exact f253 runtime reconstruction of the reduced FO4 hand vertices
// differs by up to 7.81e-5 scene units after the exported pose is represented
// as f32 translation/quaternion. Body and cuff tolerances stay unchanged.
const HAND_ANCHOR_ERROR: f32 = 1e-4;
// (cache slot, exact asset id, vertices, weighted native joints, bind rows, first visible tick).
const SLOTS: [(&str, &str, usize, usize, usize, u32); 3] = [
    ("mesh-18", "BaseMaleHands_reduced:0", 2237, 2, 1, 503),
    ("mesh-19", "Courier underwear", 1529, 29, 414, 504),
    ("mesh-20", "native cuff strips from frame.nif", 106, 4, 1, 504),
];

#[derive(Deserialize)]
struct SceneIndex {
    descriptors: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct Index {
    schema: String,
    approved_scene_sha256: String,
    approved_base_sha256: String,
    tracks: BTreeMap<String, Track>,
}
#[derive(Deserialize)]
struct Track {
    nvert: usize,
    nbone: usize,
    stored_rows: usize,
    ticks: Vec<u32>,
    bones: Vec<String>,
    weight_file: String,
    inverse_bind_file: String,
    position_file: String,
}
struct Vertex {
    bind_position: Vec3,
    bind_normal: Vec3,
    weights: Vec<(usize, f32)>,
}
struct Skin {
    asset_id: &'static str,
    bones: Vec<(String, Mat4)>,
    vertices: Vec<Vertex>,
}
type FittedSkin = BTreeMap<&'static str, Skin>;
static FITTED: OnceLock<FittedSkin> = OnceLock::new();

fn read(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    let len = usize::try_from(meta.len()).ok()?;
    if !meta.is_file() || len == 0 || len > limit {
        return None;
    }
    let mut buf = Vec::with_capacity(len);
    file.take(len as u64 + 1).read_to_end(&mut buf).ok()?;
    (buf.len() == len).then_some(buf)
}
fn floats(root: &Path, file: &str, count: usize) -> Option<Vec<f32>> {
    let size = count.checked_mul(4)?;
    let data = read(&root.join(file), size)?;
    if data.len() != size {
        return None;
    }
    data.chunks_exact(4)
        .map(|b| {
            let x = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            x.is_finite().then_some(x)
        })
        .collect()
}

fn affine(m: Mat4) -> bool {
    m.is_finite()
        && [m.x_axis.w, m.y_axis.w, m.z_axis.w].into_iter().all(|w| w.abs() < 1e-6)
        && (m.w_axis.w - 1.).abs() < 1e-6
        && m.determinant() > 1e-8
}
fn bone_maps(bones: &[(String, Mat4)], joint_world: &BTreeMap<String, Mat4>) -> Option<Vec<Mat4>> {
    bones
        .iter()
        .map(|(name, ib)| {
            // Native names are case-insensitive; never substitute a parent/twist bone.
            let mut equivalent = joint_world.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name));
            let (_, pose) = equivalent.next()?;
            if equivalent.next().is_some() || !affine(*pose) {
                return None;
            }
            let map = *pose * *ib;
            affine(map).then_some(map)
        })
        .collect()
}
fn blend(weights: &[(usize, f32)], maps: &[Mat4]) -> Option<(Mat3, Vec3)> {
    let (mut a, mut t) = (Mat3::ZERO, Vec3::ZERO);
    for &(j, weight) in weights {
        let m = *maps.get(j)?;
        a += Mat3::from_mat4(m) * weight;
        t += m.w_axis.truncate() * weight;
    }
    let det = a.determinant();
    (a.is_finite() && t.is_finite() && det.is_finite() && det > 1e-8).then_some((a, t))
}
fn unbind_normal(anchor: Mat3, evaluated: Vec3) -> Option<Vec3> {
    (anchor.transpose() * evaluated).try_normalize()
}
fn posed_normal(current: Mat3, bind: Vec3) -> Option<Vec3> {
    (current.inverse().transpose() * bind).try_normalize()
}

fn load(approved_anchor: &BTreeMap<String, Mat4>) -> Option<FittedSkin> {
    let cache = f4paport_v2_cache::get()?;
    let (_, package) = crate::fo4_port::active()?;
    let base = package.join("F4PAPORT-v2");
    let folder = base.join("armored-bind");
    // The same process-stable, ABI-3 package and its file hashes were verified by cache::get.
    let scene: SceneIndex = serde_json::from_slice(&read(&base.join("approved-f4paport-scene.json"), 4096)?).ok()?;
    let index: Index = serde_json::from_slice(&read(&folder.join("approved-worn-bind.json"), 512 << 10)?).ok()?;
    if index.schema != "F4PAPORT.approved-worn-bind/v1"
        || index.approved_scene_sha256 != SCENE
        || scene.descriptors.get("mesh-cache/approved-v2-cache.json")? != &index.approved_base_sha256
        || index.tracks.len() != SLOTS.len()
    {
        return None;
    }
    let mut fitted = FittedSkin::new();
    for (slot, asset_id, nvert, nbone, stored_rows, first_tick) in SLOTS {
        let d = index.tracks.get(slot)?;
        let shape = cache.shapes.get(slot)?;
        if shape.doc.role != "courier-worn"
            || shape.doc.asset_id != asset_id
            || shape.doc.vertex_count != nvert
            || (d.nvert, d.nbone, d.stored_rows, d.bones.len()) != (nvert, nbone, stored_rows, nbone)
            || !d.ticks.iter().copied().eq(first_tick..=917)
            || d.weight_file != format!("{slot}.w32")
            || d.inverse_bind_file != format!("{slot}.ib32")
            || d.position_file != format!("{slot}.bp32")
        {
            return None;
        }
        let mut bones = Vec::<(String, Mat4)>::with_capacity(nbone);
        for (name, row) in d.bones.iter().zip(floats(&folder, &d.inverse_bind_file, nbone * 16)?.chunks_exact(16)) {
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || bones.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
            {
                return None;
            }
            let matrix = Mat4::from_cols_array(row.try_into().ok()?).transpose();
            if !affine(matrix) {
                return None;
            }
            bones.push((name.to_ascii_lowercase(), matrix));
        }
        let Some(anchor_maps) = bone_maps(&bones, approved_anchor) else {
            warn!("F4PAPORT worn bind rejected {slot} ({asset_id}): missing, ambiguous or invalid f253 joint basis");
            return None;
        };
        let row = if stored_rows == 1 { 0 } else { d.ticks.binary_search(&ANCHOR_TICK).ok()? };
        let weights = floats(&folder, &d.weight_file, nvert * nbone)?;
        let positions = floats(&folder, &d.position_file, stored_rows * nvert * 3)?;
        let start = row * nvert * 3;
        let mut p6 = vec![[0.; 6]; nvert];
        shape.geo.sample(f64::from(ANCHOR_TICK), &mut p6).ok()?;
        let mut vertices = Vec::with_capacity(nvert);
        let limit = if slot == "mesh-18" { HAND_ANCHOR_ERROR } else { ANCHOR_ERROR };
        for (vertex, ((weights, p), reference)) in weights.chunks_exact(nbone)
            .zip(positions.get(start..start + nvert * 3)?.chunks_exact(3))
            .zip(p6)
            .enumerate()
        {
            if weights.iter().any(|w| !(0. ..=1.).contains(w))
                || (weights.iter().sum::<f32>() - 1.).abs() > 1e-6
            {
                warn!("F4PAPORT worn bind rejected {slot} ({asset_id}) vertex {vertex}: invalid f253 skin weights");
                return None;
            }
            let weights: Vec<_> = weights.iter().copied().enumerate().filter(|&(_, w)| w > 0.).collect();
            let Some((a, t)) = blend(&weights, &anchor_maps) else {
                warn!("F4PAPORT worn bind rejected {slot} ({asset_id}) vertex {vertex}: invalid blended f253 transform");
                return None;
            };
            let bind_position = Vec3::new(p[0], p[1], p[2]);
            let target = Vec3::new(reference[0], reference[1], reference[2]);
            let error = (a * bind_position + t - target).length();
            if !error.is_finite() || error > limit {
                warn!("F4PAPORT worn bind rejected {slot} ({asset_id}) vertex {vertex}: f253 position error {error:.9}, limit {limit:.9} scene units");
                return None;
            }
            let Some(bind_normal) = unbind_normal(a, Vec3::new(reference[3], reference[4], reference[5])) else {
                warn!("F4PAPORT worn bind rejected {slot} ({asset_id}) vertex {vertex}: invalid f253 reference normal");
                return None;
            };
            vertices.push(Vertex { bind_position, bind_normal, weights });
        }
        fitted.insert(slot, Skin { asset_id, bones, vertices });
    }
    Some(fitted)
}

/// Initialize once from the fixed f253 joint roster in the approved scene axes, not live pose.
pub(crate) fn ready(approved_anchor: &BTreeMap<String, Mat4>) -> Option<()> {
    if FITTED.get().is_none() {
        let Some(skin) = load(approved_anchor) else {
            warn!("F4PAPORT fitted wearer unavailable: approved f253 body, hands and cuffs did not all pass validation; keeping the native fallback");
            return None;
        };
        let _ = FITTED.set(skin);
    }
    Some(())
}

/// Output remains in the approved scene axes; the mount owns the only actor/model transform.
/// Discard the staging buffer on failure. This fallback keeps the f253 bind correction;
/// use the exact evaluated cache for authored walk and both handoffs instead.
pub(super) fn deform(
    slot: &str,
    shape: &CachedShape,
    joint_world_in_approved_axes: &BTreeMap<String, Mat4>,
    out: &mut [[f32; 6]],
) -> Option<()> {
    let skin = FITTED.get()?.get(slot)?;
    if shape.doc.role != "courier-worn" || shape.doc.asset_id != skin.asset_id
        || out.len() != skin.vertices.len() || out.len() != shape.doc.vertex_count
    {
        return None;
    }
    let maps = bone_maps(&skin.bones, joint_world_in_approved_axes)?;
    for (o, v) in out.iter_mut().zip(&skin.vertices) {
        let (a, t) = blend(&v.weights, &maps)?;
        let p = a * v.bind_position + t;
        let n = posed_normal(a, v.bind_normal)?;
        if !p.is_finite() || !n.is_finite() {
            return None;
        }
        *o = [p.x, p.y, p.z, n.x, n.y, n.z];
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_and_unbind_normals_in_the_same_axes() {
        let first = Mat4::from_translation(Vec3::new(2., 1., 0.));
        let second = Mat4::from_scale(Vec3::new(2., 1., 1.));
        let weights = [(0, 0.25), (1, 0.75)];
        let (anchor, t) = blend(&weights, &[first, second]).unwrap();
        assert_eq!(anchor * Vec3::X + t, Vec3::new(2.25, 0.25, 0.));
        let reference = Vec3::new(1., 2., 3.).normalize();
        let bind = unbind_normal(anchor, reference).unwrap();
        assert!((posed_normal(anchor, bind).unwrap() - reference).length() < 1e-6);
        let next = Mat3::from_mat4(Mat4::from_scale(Vec3::new(1., 2., 3.)));
        let n = posed_normal(next, bind).unwrap();
        let tangent = next * bind.cross(Vec3::X);
        assert!(n.dot(tangent).abs() < 1e-6);
        assert!(blend(&[(0, 1.)], &[Mat4::from_scale(Vec3::ZERO)]).is_none());
    }

    #[test]
    fn never_guesses_a_native_joint_or_ambiguous_alias() {
        let bones = vec![("larm_forearm1".into(), Mat4::IDENTITY)];
        let mut joints = BTreeMap::from([("LArm_ForeArm2".into(), Mat4::IDENTITY)]);
        assert!(bone_maps(&bones, &joints).is_none());
        joints.insert("LArm_ForeArm1".into(), Mat4::IDENTITY);
        assert!(bone_maps(&bones, &joints).is_some());
        joints.insert("larm_forearm1".into(), Mat4::IDENTITY);
        assert!(bone_maps(&bones, &joints).is_none());
    }
}
