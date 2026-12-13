//! Renderer primitives for the verified local F4PAPORT cache, not an activation gate.
//! The caller must validate every asset and pick time from the real game controller.
//! Mount under an identity child in the exact coordinate space passed to this module.
use super::f4paport_v2_mesh::{Fault, Shape, ShapeDoc};
use bevy::{asset::RenderAssetUsages, math::{Affine3A, Vec3A},
    mesh::{Mesh, PrimitiveTopology, VertexAttributeValues}, prelude::{GlobalTransform, Vec3}};

const BOUNDARY_ROWS: usize = 65;

pub(super) struct Boundary {
    values: Box<[[f32; 6]]>,
    vertices: usize,
}
impl Boundary {
    pub(super) fn decode(vertex_count: usize, bytes: &[u8]) -> Result<Self, Fault> {
        if !(1..=16_384).contains(&vertex_count) || bytes.len()!=BOUNDARY_ROWS*vertex_count*24 {
            return Err(Fault::Samples);
        }
        let values: Vec<[f32;6]> = bytes.chunks_exact(24).map(|r|
            std::array::from_fn(|i| f32::from_le_bytes(r[i*4..(i+1)*4].try_into().unwrap()))
        ).collect();
        if values.iter().flatten().any(|x| !x.is_finite()) { return Err(Fault::Samples); }
        Ok(Self { values: values.into_boxed_slice(), vertices: vertex_count })
    }
    fn sample(&self, u: f32, out: &mut [[f32;6]]) -> Result<(), Fault> {
        if !(0.0..=1.0).contains(&u) || out.len()!=self.vertices { return Err(Fault::Samples); }
        let i=u*64.0;
        let lo=i.floor() as usize;
        let hi=(lo+1).min(64);
        let a=&self.values[lo*self.vertices..(lo+1)*self.vertices];
        let b=&self.values[hi*self.vertices..(hi+1)*self.vertices];
        for (d,(l,r)) in out.iter_mut().zip(a.iter().zip(b)) {
            *d=std::array::from_fn(|k| l[k]+(r[k]-l[k])*i.fract());
        }
        Ok(())
    }
}

// Blender evaluates the visibility FCurve at f32 frame precision. Worn hands
// appear after 252 exactly and before the rest of the worn pilot at 253.
fn show(transition: bool, early_hands: bool, frame: f32) -> bool {
    if !(1.0..=580.0).contains(&frame) { return false; }
    if transition { frame<253.0 || frame>=460.0 }
    else if early_hands { frame>252.0 && frame<460.0 }
    else { (253.0..460.0).contains(&frame) }
}

pub(super) fn stage_pose(doc: &ShapeDoc, shape: &Shape, frame: f64,
    before_253: Option<&Boundary>, before_460: Option<&Boundary>, out: &mut [[f32;6]],
) -> Result<bool,Fault> {
    let frame32=frame as f32;
    if !show(doc.role=="courier-transition",doc.asset_id=="BaseMaleHands_reduced:0",frame32) {
        return Ok(false);
    }
    if (252.0..253.0).contains(&frame32) {
        before_253.ok_or(Fault::Samples)?.sample(frame32-252.0,out)?;
    } else if (459.0..460.0).contains(&frame32) {
        before_460.ok_or(Fault::Samples)?.sample(frame32-459.0,out)?;
    } else { shape.sample((f64::from(frame32)-1.0)*2.0,out)?; }
    Ok(true)
}

// Same-tick GlobalTransform for the original player/armor roles, queried
// after propagation. Draw lives at identity in actor_world. Never compose the
// global frame transform (or include native_to_frame) twice.
pub(super) fn put_in_actor_space(rows: &mut [[f32;6]], actor_world: &GlobalTransform,
    mechanical_world: &GlobalTransform, native_to_frame: Affine3A,) -> Result<bool,Fault> {
    let actor=actor_world.affine();
    let inv_det=actor.matrix3.determinant();
    if !inv_det.is_finite() || inv_det.abs()<=1e-8 { return Err(Fault::Space); }
    let m=actor.inverse()*mechanical_world.affine()*native_to_frame;
    let det=m.matrix3.determinant();
    if !det.is_finite() || det.abs()<=1e-8 { return Err(Fault::Space); }
    let normal=m.matrix3.inverse().transpose();
    for row in rows {
        let p=m.transform_point3(Vec3::new(row[0],row[1],row[2]));
        let n=Vec3::from(normal*Vec3A::new(row[3],row[4],row[5])).try_normalize().ok_or(Fault::Space)?;
        if !p.is_finite() || !n.is_finite() { return Err(Fault::Space); }
        *row=[p.x,p.y,p.z,n.x,n.y,n.z];
    }
    Ok(det<0.0)
}

pub(super) struct RenderTopology {
    corners: Box<[usize]>,
    uv: Vec<[f32;2]>,
}
impl RenderTopology {
    pub(super) fn for_slot(shape: &Shape, slot: u32, reverse: bool, flip_v: bool) -> Result<Option<Self>,Fault> {
        let order=if reverse { [0,2,1] } else { [0,1,2] };
        let mut corners=Vec::new(); let mut uv=Vec::new();
        for t in &shape.tri {
            if t[6]!=slot { continue; }
            for k in order {
                corners.push(t[k] as usize);
                let [u,v]=*shape.uv.get(t[k+3] as usize).ok_or(Fault::Topology)?;
                uv.push([u,if flip_v {1.0-v} else {v}]);
            }
        }
        Ok((!corners.is_empty()).then(||Self { corners: corners.into_boxed_slice(), uv }))
    }
    pub(super) fn pose_attributes(&self, rows: &[[f32;6]]) -> Result<(Vec<[f32;3]>,Vec<[f32;3]>),Fault> {
        let mut positions=Vec::with_capacity(self.corners.len());
        let mut normals=Vec::with_capacity(self.corners.len());
        for &i in &self.corners {
            let [x,y,z,nx,ny,nz]=*rows.get(i).ok_or(Fault::Topology)?;
            positions.push([x,y,z]); normals.push([nx,ny,nz]);
        }
        Ok((positions,normals))
    }
    pub(super) fn spawn_mesh(&self, rows: &[[f32;6]]) -> Result<Mesh,Fault> {
        let (p,n)=self.pose_attributes(rows)?;
        let mut mesh=Mesh::new(PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD|RenderAssetUsages::RENDER_WORLD);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION,VertexAttributeValues::Float32x3(p));
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL,VertexAttributeValues::Float32x3(n));
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0,VertexAttributeValues::Float32x2(self.uv.clone()));
        Ok(mesh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_missing_or_double_head_at_handoffs() {
        for f in [252.0,252.25,252.5,252.99,253.0,459.0,459.5,459.99,460.0] {
            assert_ne!(show(true,false,f),show(false,false,f));
            assert_eq!(show(false,true,f),f>252.0 && f<460.0);
        }
    }
    #[test]
    fn validates_boundary_bytes() {
        assert!(Boundary::decode(1,&[0;BOUNDARY_ROWS*24]).is_ok());
        assert!(Boundary::decode(1,&[0;BOUNDARY_ROWS*24-1]).is_err());
        assert!(Boundary::decode(1,&[255;BOUNDARY_ROWS*24]).is_err());
    }
}
