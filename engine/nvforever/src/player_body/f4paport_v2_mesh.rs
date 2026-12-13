//! Local F4PAPORT mesh cache format used by the explicitly selected v2 scene.
//! This decoder alone is not an engine-ready capability or activation receipt.
//! The caller must provide verified package bytes and the live scene-to-entity matrix.
use serde::Deserialize;
use std::collections::BTreeMap;

const V2: &str = "private approved-scene migration disabled in the source-only fork";
const LIMIT: usize = 16384;
const FRAME_TICKS: u32 = 1158;
#[derive(Debug)]
pub(super) enum Fault { Manifest, Topology, Samples, Visibility, Space }
#[derive(Deserialize)]
pub(super) struct Manifest {
    schema: u32, source_sha256: String, fps: u32, frame_start: u32, frame_end: u32,
    ticks_per_frame: u32, basis: String, closed_hands_begin_tick: u32,
    phases: BTreeMap<String,[u32; 2]>, provenance: String,
    pub(super) meshes: BTreeMap<String, ShapeDoc>,
}
#[derive(Deserialize)]
pub(super) struct ShapeDoc {
    pub(super) role: String,
    pub(super) asset_id: String,
    pub(super) name: String,
    pub(super) vertex_count: usize,
    pub(super) triangle_count: usize,
    pub(super) uv_count: usize,
    pub(super) topology: String,
    pub(super) uv: String,
    pub(super) samples: String,
    ticks: Vec<u32>,
    pub(super) materials: Vec<MaterialDoc>,
}
#[derive(Deserialize)]
pub(super) struct MaterialDoc {
    pub(super) name: String,
    pub(super) images: Vec<ImageDoc>,
    pub(super) diffuse: [f32;4],
}
#[derive(Deserialize)]
pub(super) struct ImageDoc { pub(super) file: String, pub(super) node: String, pub(super) space: String }

impl Manifest {
    /// Use this only after the indexed package bytes and presence of the engine
    /// feature have been verified at mount. Does not convert an offline cache to ready.
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, Fault> {
        if bytes.len() > 256 * 1024 {return Err(Fault::Manifest);}
        let a: Self = serde_json::from_slice(bytes).map_err(|_| Fault::Manifest)?;
        if a.schema != 1 || a.source_sha256 != V2 || a.fps != 30 || a.frame_start != 1
            || a.frame_end != 580 || a.ticks_per_frame != 2 || a.basis != "blender-world"
            || a.closed_hands_begin_tick != 503 || a.provenance != "local-approved-reference"
            || a.phases.len()!=3 || a.phases.get("entry")!=Some(&[1,252])
            || a.phases.get("worn")!=Some(&[253,459]) || a.phases.get("exit")!=Some(&[460,580])
            || a.meshes.len()!=21 { return Err(Fault::Manifest); }
        let mut transitions = 0;
        let mut worn = 0;
        let mut early_hands = 0;
        for i in 0..21 {
            let key = format!("mesh-{i:02}");
            let m = a.meshes.get(&key).ok_or(Fault::Manifest)?;
            if m.topology != format!("{key}.tri") || m.uv != format!("{key}.uv")
                || m.samples != format!("{key}.p6") || m.materials.is_empty()
                || m.materials.len()>8 || m.name.is_empty()
                || ![m.triangle_count,m.vertex_count,m.uv_count].into_iter().all(|x|(1..=LIMIT).contains(&x)) {
                return Err(Fault::Manifest);
            }
            if m.role == "courier-transition" {
                transitions+=1;
                if !m.ticks.iter().copied().eq((0..504).chain(918..=FRAME_TICKS)) { return Err(Fault::Visibility); }
            } else if m.role == "courier-worn" {
                worn+=1;
                let start = if m.asset_id == "BaseMaleHands_reduced:0" {
                    early_hands+=1;
                    if m.vertex_count != 2237 {return Err(Fault::Topology);}
                    503
                } else {504};
                if !m.ticks.iter().copied().eq(start..918) { return Err(Fault::Visibility); }
            } else { return Err(Fault::Visibility); }
        }
        if (transitions,worn,early_hands)!=(11,10,1) { return Err(Fault::Visibility); }
        Ok(a)
    }
}

pub(super) struct Shape {
    pub(super) tri: Vec<[u32;7]>,
    pub(super) uv: Vec<[f32;2]>,
    rows: Vec<[f32;6]>,
    n: usize,
    ticks: Vec<u32>,
}
fn floats<const N: usize>(bytes:&[u8]) -> [f32;N] {
    std::array::from_fn(|i|f32::from_le_bytes(bytes[4*i..4*i+4].try_into().expect("bounded exact record")))
}
fn ints<const N: usize>(bytes:&[u8]) -> [u32;N] {
    std::array::from_fn(|i|u32::from_le_bytes(bytes[4*i..4*i+4].try_into().expect("bounded exact record")))
}
impl Shape {
    pub(super) fn decode(doc:&ShapeDoc,tri:&[u8],uv:&[u8],rows:&[u8]) -> Result<Self,Fault> {
        if tri.len()!=doc.triangle_count*28 || uv.len()!=doc.uv_count*8
            || Some(rows.len())!=doc.ticks.len().checked_mul(doc.vertex_count).and_then(|n| n.checked_mul(24))
            || rows.len()>128*1024*1024 {return Err(Fault::Topology);}
        let tri = tri.chunks_exact(28).map(ints::<7>).collect::<Vec<_>>();
        let uv = uv.chunks_exact(8).map(floats::<2>).collect::<Vec<_>>();
        for t in &tri {
            if t[..3].iter().any(|&i| i as usize >= doc.vertex_count)
                || t[3..6].iter().any(|&i| i as usize >= doc.uv_count)
                || t[6] as usize >= doc.materials.len() {return Err(Fault::Topology);}
        }
        if uv.iter().flatten().any(|u| !u.is_finite()) {return Err(Fault::Topology);}
        let rows = rows.chunks_exact(24).map(floats::<6>).collect::<Vec<_>>();
        for row in &rows {
            let n2=row[3..].iter().map(|v|v*v).sum::<f32>();
            if !(0.95..=1.05).contains(&n2) || row[..3].iter().any(|v| !v.is_finite() || v.abs()>10000.) {
                return Err(Fault::Samples);
            }
        }
        Ok(Self {tri,uv,rows,n:doc.vertex_count,ticks:doc.ticks.clone()})
    }

    /// For known visibility ranges only, in scene world coordinates. Error if the two
    /// frames straddle an intentional cover/handoff; don't interpolate through absence.
    /// At most one full pilot should be active. Frame 252.5's early native hands use
    /// their own recorded inclusion, not the visibility of the rest of the worn set.
    pub(super) fn sample(&self,tick:f64,out:&mut [[f32;6]]) -> Result<(),Fault> {
        if !tick.is_finite() || out.len()!=self.n {return Err(Fault::Samples);}
        let hi=self.ticks.partition_point(|x| f64::from(*x)<tick);
        if hi==self.ticks.len() {return Err(Fault::Visibility);}
        let exact=f64::from(self.ticks[hi])==tick;
        let lo=if exact {hi} else {hi.checked_sub(1).ok_or(Fault::Visibility)?};
        let dt=self.ticks[hi]-self.ticks[lo];
        if dt>1 {return Err(Fault::Visibility);}
        let u=if exact {0.} else {((tick-f64::from(self.ticks[lo]))/f64::from(dt)) as f32};
        for (i,p) in out.iter_mut().enumerate() {
            let a=self.rows[lo*self.n+i]; let b=self.rows[hi*self.n+i];
            *p=std::array::from_fn(|j| a[j]+(b[j]-a[j])*u);
            if !exact {
                let normal=p[3..].iter().map(|v|v*v).sum::<f32>().sqrt();
                if normal>0.001 {for v in &mut p[3..] {*v/=normal;}}
                else {p[3..].copy_from_slice(if u<0.5 {&a[3..]} else {&b[3..]});}
            }
        }
        Ok(())
    }
}

/// Existing player and furniture already apply world coordinates. For matched
/// skinned children the draw transform is identity beneath their moving root;
/// don't use this with independently positioned face/rigid parts.
#[allow(dead_code)]
pub(super) fn to_skinned_entity(
    actor_world: bevy::math::Mat4, furniture_world: bevy::math::Mat4,
    ref_to_furniture: bevy::math::Mat4,
) -> Result<bevy::math::Mat4,Fault> {
    if !actor_world.is_finite() || !furniture_world.is_finite() || !ref_to_furniture.is_finite()
        || actor_world.determinant().abs()<1e-6 {return Err(Fault::Space);}
    let exact=actor_world.inverse()*furniture_world*ref_to_furniture;
    if !exact.is_finite() || exact.determinant().abs()<1e-6 {return Err(Fault::Space);}
    Ok(exact)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_and_half_sample_but_not_the_hidden_gap() {
        let rows=vec![[0.,0.,0.,0.,0.,1.],[2.,0.,0.,0.,0.,1.],[4.,0.,0.,0.,0.,1.]];
        let s=Shape{tri:vec![],uv:vec![],rows,n:1,ticks:vec![502,503,918]};
        let mut out=[[0.;6]];
        s.sample(502.5,&mut out).unwrap();assert_eq!(out[0],[1.,0.,0.,0.,0.,1.]);
        s.sample(918.,&mut out).unwrap();assert_eq!(out[0][0],4.);
        assert!(matches!(s.sample(503.5,&mut out),Err(Fault::Visibility)));
        assert!(s.sample(f64::NAN,&mut out).is_err());
    }
    #[test]
    fn actor_motion_is_subtracted_once() {
        use bevy::math::{Mat4,Vec3};
        let a=Mat4::from_translation(Vec3::new(12.,15.,0.));
        let f=Mat4::from_translation(Vec3::new(10.,10.,0.));
        let m=to_skinned_entity(a,f,Mat4::IDENTITY).unwrap();
        assert_eq!(m.transform_point3(Vec3::new(2.,5.,3.)),Vec3::Z*3.);
    }
}
