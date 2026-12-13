//! Dedicated original Fallout 4 Raider liner for closed presentation.
//! This is not fitted-human mesh 19, and contains no mount capability.
#[path = "fo4_port_source_raider_draw.rs"]
mod draw;
use super::{f32l, failure, u32l};
use std::path::PathBuf;

pub const ROLES: [&str; 5] = [
    "source-v1/raider/liner.f4rl",
    "source-v1/raider/material.bgsm",
    "source-v1/raider/d.dds",
    "source-v1/raider/n.dds",
    "source-v1/raider/s.dds",
];
pub(super) const DESCRIPTOR: &str =
    "closed-render\tRaider_Body:0\t15x110\t253\t460\tnative-uv\tlegacy-fit-witness-only";
pub const PRESENTATION_SLOT: u8 = 21;
const NATIVE_BONES: u32 = 110;
const VERTICES: usize = 2768;
const TRIANGLES: usize = 4414;
const INFLUENCES: usize = 4104;
const FIRST_CLOSED: u32 = 253;
const FIRST_EXIT: u32 = 460;
const SLOTS: [u32; 15] = [2, 3, 4, 6, 7, 9, 10, 11, 12, 14, 15, 16, 20, 21, 22];
const SIZE: usize = 36 + 52*SLOTS.len() + 32*VERTICES + 12*TRIANGLES + 12*INFLUENCES;

// Exact stock authoring inputs qualified against the installed FO4 archives.
// Decoded DDS headers are the original DX10 top-level data; no Blender
// re-encoding, normal swizzle, color adjustment, or external file identity.
const QUALIFIED_WIRE_SHA: &str = "f3064173d875fe023a3ce83ceafb4c7d8d16b4c8f82d99db0e5fe7934b10d69e";
const MATERIAL: [(usize, &str); 4] = [
    (405, "d05a6e3f0a93a5f2f8d84e8fa4372a7fbee7303240bf6bbea9d4e5a83ffa4321"),
    (2097300, "07ff365538cd6f27df75f47ef89ca61deddfc47e30fed3e401b8408dad41e5c0"),
    (1048724, "d2e929fafdfc4a8507137036427c16e5b105fb625bbfd69695216eaeb4e20961"),
    (1048724, "b2f16dec66091b8016971d11b64d780d20c3a0cd4e70527e76b14f4d16df62fe"),
];

pub struct Joint {
    pub native_slot: u32,
    pub inverse_bind_rows: [[f32; 4]; 3],
}
pub struct Vertex {
    pub position: [f32; 3],
    pub native_normal: [f32; 3],
    pub native_uv: [f32; 2],
}
pub struct Influence {
    pub vertex: u32,
    pub native_slot: u32,
    pub raw_weight: f32,
}
/// Source extraction bytes have been verified before exposing typed geometry.
/// Kept in the isolated Candidate, never usable to install or mount a profile.
pub struct RaiderLiner {
    pub joints: Vec<Joint>,
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<[u32; 3]>,
    pub influences: Vec<Influence>,
    pub original_bgsm: Vec<u8>,
    pub diffuse_dds: Vec<u8>,
    pub normal_dds: Vec<u8>,
    pub specular_dds: Vec<u8>,
}
impl RaiderLiner {
    pub fn owns_frame(frame: f32) -> bool {
        (FIRST_CLOSED as f32..FIRST_EXIT as f32).contains(&frame)
    }
}

struct Geometry {
    joints: Vec<Joint>,
    vertices: Vec<Vertex>,
    triangles: Vec<[u32; 3]>,
    influences: Vec<Influence>,
}

fn geometry(b: &[u8]) -> Result<Geometry, String> {
    let bad = |what: &str| failure(&format!("Raider liner {what}"));
    if b.len() != SIZE || !b.starts_with(b"F4PRL01\0")
        || [NATIVE_BONES, VERTICES as u32, TRIANGLES as u32, SLOTS.len() as u32,
            INFLUENCES as u32, FIRST_CLOSED, FIRST_EXIT]
            .into_iter().enumerate().any(|(i, n)| u32l(b, 8 + i*4) != n)
    {
        return Err(bad("has invalid complete wire header/counts/phase"));
    }
    let (j, b) = b[36..].split_at(52*SLOTS.len());
    let (v, b) = b.split_at(32*VERTICES);
    let (t, w) = b.split_at(12*TRIANGLES);
    let mut joints = Vec::with_capacity(SLOTS.len());
    for (row, native_slot) in j.chunks_exact(52).zip(SLOTS) {
        let mat: [[f32; 4]; 3] = std::array::from_fn(|y| std::array::from_fn(|x| f32l(row, 4*(1+4*y+x))));
        let [a,c,d] = mat;
        let det = a[0]*(c[1]*d[2]-c[2]*d[1]) - a[1]*(c[0]*d[2]-c[2]*d[0])
            + a[2]*(c[0]*d[1]-c[1]*d[0]);
        if u32l(row,0) != native_slot || !mat.iter().flatten().all(|v| v.is_finite() && v.abs() <= 10000.)
            || !det.is_finite() || det <= 1e-8 {
            return Err(bad("has wrong bone order or inverse bind"));
        }
        joints.push(Joint {native_slot, inverse_bind_rows:mat});
    }
    let mut vertices = Vec::with_capacity(VERTICES);
    for row in v.chunks_exact(32) {
        let position = std::array::from_fn(|i| f32l(row, i*4));
        let native_normal = std::array::from_fn(|i| f32l(row, (3+i)*4));
        let native_uv = std::array::from_fn(|i| f32l(row, (6+i)*4));
        let norm2 = native_normal.iter().map(|x: &f32| x*x).sum::<f32>();
        if !position.iter().all(|x: &f32| x.abs() <= 10000.) || !(0.8..=1.2).contains(&norm2)
            || !native_uv.iter().all(|x: &f32| x.abs() <= 64.)
        {
            return Err(bad("has invalid mesh position, native normal or UV"));
        }
        vertices.push(Vertex {position, native_normal, native_uv});
    }
    let mut triangles = Vec::with_capacity(TRIANGLES);
    for row in t.chunks_exact(12) {
        let indices = [u32l(row,0),u32l(row,4),u32l(row,8)];
        if !indices.iter().all(|&i| (i as usize) < VERTICES)
            || indices[0]==indices[1] || indices[0]==indices[2] || indices[1]==indices[2]
        { return Err(bad("has invalid triangle indices")); }
        triangles.push(indices);
    }
    let mut influences = Vec::with_capacity(INFLUENCES);
    let mut sum = vec![0f64; VERTICES];
    let mut slots = [false; SLOTS.len()];
    let mut prev = None;
    for row in w.chunks_exact(12) {
        let vertex = u32l(row,0);
        let native_slot = u32l(row,4);
        let raw_weight = f32l(row,8);
        let bone = SLOTS.binary_search(&native_slot).map_err(|_|bad("has a foreign influence slot"))?;
        if vertex as usize >= VERTICES || prev.is_some_and(|q| q >= (vertex,native_slot))
            || !(raw_weight > 0. && raw_weight <= 1.)
        { return Err(bad("has unsorted/duplicate or invalid influences")); }
        prev = Some((vertex,native_slot));
        slots[bone] = true;
        sum[vertex as usize] += f64::from(raw_weight);
        influences.push(Influence {vertex,native_slot,raw_weight});
    }
    // Source NIF stores quantized weights. Refuse a new normalization or
    // missing driver here; evidence belongs to original stored influences.
    if !slots.into_iter().all(|p|p) || sum.into_iter().any(|w|(w-1.).abs()>0.002) {
        return Err(bad("has missing drivers or weight totals outside native precision"));
    }
    Ok(Geometry {joints, vertices, triangles, influences})
}

fn texture(b: &[u8], edge: u32, dxgi: u32) -> bool {
    b.len() >= 148 && b.starts_with(b"DDS ") && u32l(b,4) == 124
        && u32l(b,12) == edge && u32l(b,16) == edge && &b[84..88] == b"DX10"
        && u32l(b,128) == dxgi
}

impl super::Manifest {
    pub(super) fn raider_liner(&self, locate: &impl Fn(&str) -> PathBuf,
        bytes_digest: &impl Fn(&[u8]) -> String) -> Result<RaiderLiner, String>
    {
        let load = |role: &str, bytes: usize, want: &str| -> Result<Vec<u8>, String> {
            let item = self.files.get(role).ok_or_else(||failure("missing dedicated Raider role"))?;
            if item.n != bytes as u64 || item.sha != want {
                return Err(failure(&format!("wrong qualified original source bytes: {role}")));
            }
            let data = super::read_small(&locate(role), bytes as u64)?;
            if data.len() != bytes || bytes_digest(&data) != want {
                return Err(failure(&format!("Raider role changed during typed read: {role}")));
            }
            Ok(data)
        };
        let g = geometry(&load(ROLES[0], SIZE, QUALIFIED_WIRE_SHA)?)?;
        let get = |i:usize| load(ROLES[i+1], MATERIAL[i].0, MATERIAL[i].1);
        let (original_bgsm,diffuse_dds,normal_dds,specular_dds) = (get(0)?,get(1)?,get(2)?,get(3)?);
        if !original_bgsm.starts_with(b"BGSM") || !texture(&diffuse_dds,2048,71)
            || !texture(&normal_dds,1024,83) || !texture(&specular_dds,1024,83)
        { return Err(failure("wrong original Raider BGSM or D/N/S channel format")); }
        Ok(RaiderLiner {joints:g.joints, vertices:g.vertices, triangles:g.triangles, influences:g.influences,
            original_bgsm,diffuse_dds,normal_dds,specular_dds})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_owner_is_exact_and_invalid_wire_fails_closed() {
        assert!(!RaiderLiner::owns_frame(f32::from_bits(253f32.to_bits()-1)));
        assert!(RaiderLiner::owns_frame(253.));
        assert!(RaiderLiner::owns_frame(f32::from_bits(460f32.to_bits()-1)));
        assert!(!RaiderLiner::owns_frame(460.));
        assert!(!RaiderLiner::owns_frame(f32::NAN));
        assert!(geometry(&[]).is_err());
        let mut wrong = vec![0; SIZE];
        wrong[..8].copy_from_slice(b"F4PRL01\0");
        for (i,v) in [110u32,2768,4414,15,4104,253,460].into_iter().enumerate() {
            wrong[8+4*i..12+4*i].copy_from_slice(&v.to_le_bytes());
        }
        // A spoofed native header alone cannot pass.
        assert!(geometry(&wrong).is_err());
        assert!(!texture(b"DDS ",2048,71));
    }
}

