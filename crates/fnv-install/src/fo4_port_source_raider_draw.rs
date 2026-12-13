//! CPU surface for the original source /2 Raider liner. No renderer or profile IO.
use super::RaiderLiner;

pub type Rows = [[f32; 4]; 3];
type V = [f32; 3];

fn dot(a: V, b: V) -> f32 { (0..3).map(|i| a[i]*b[i]).sum() }
fn cross(a: V, b: V) -> V { [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]] }
fn product(a: Rows, b: Rows) -> Rows {
    std::array::from_fn(|i| std::array::from_fn(|j| {
        (0..3).map(|k| a[i][k]*b[k][j]).sum::<f32>() + if j==3 {a[i][3]} else {0.}
    }))
}
fn point(a: Rows, p: V) -> V {
    a.map(|r| r[0]*p[0]+r[1]*p[1]+r[2]*p[2]+r[3])
}
fn normal(a: Rows, n: V) -> Option<V> {
    let [x,y,z] = std::array::from_fn(|j| [a[0][j], a[1][j], a[2][j]]);
    let [c,d,e] = [cross(y,z),cross(z,x),cross(x,y)];
    // Inverse-transpose of the weighted linear matrix, not the weighted
    // individual normals. Nonpositive determinants cannot be drawn safely.
    let det = dot(x,c);
    if !(det>1e-8) {return None;}
    let a = std::array::from_fn(|i| c[i]*n[0]+d[i]*n[1]+e[i]*n[2]);
    let s = dot(a,a).sqrt();
    (s.is_finite() && s>1e-8).then(|| a.map(|v| v/s))
}

impl RaiderLiner {
    /// Expand only on the real selected frame-native pose, in original
    /// 110-index space. Caller supplies no alias, stock mesh or private bake.
    pub fn evaluate_in_native_basis(&self, mut pose: impl FnMut(usize)->Option<Rows>)
        -> Option<Vec<[f32;6]>>
    {
        let mut by_slot=[None;110];
        for j in &self.joints {
            let m=product(pose(j.native_slot as usize)?,j.inverse_bind_rows);
            if !m.iter().flatten().all(|v|v.is_finite()){return None;}
            let take=by_slot.get_mut(j.native_slot as usize)?;
            if take.replace(m).is_some(){return None;}
        }
        let mut sums=vec![([[0.;4];3],0.);self.vertices.len()];
        for w in &self.influences{
            let m=by_slot.get(w.native_slot as usize)?.as_ref()?;
            let (sum,q)=sums.get_mut(w.vertex as usize)?;
            if !(w.raw_weight>0. && w.raw_weight<=1.) {return None;}
            *q+=w.raw_weight;
            for i in 0..3 { for j in 0..4 {sum[i][j]+=w.raw_weight*m[i][j];} }
        }
        self.vertices.iter().zip(sums).map(|(v,(m,w))|{
            if !(w.is_finite() && w>0.) {return None;}
            // Match native weights normalized only at evaluation; the typed
            // source package retains each original unmodified influence.
            let m=m.map(|a|a.map(|x|x/w));
            let p=point(m,v.position);
            let n=normal(m,v.native_normal)?;
            p.iter().all(|x|x.is_finite()).then_some([p[0],p[1],p[2],n[0],n[1],n[2]])
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Joint,Vertex,Influence};
    fn liner()->RaiderLiner {
        let i=[[1.,0.,0.,0.],[0.,1.,0.,0.],[0.,0.,1.,0.]];
        RaiderLiner{joints:vec![Joint{native_slot:2,inverse_bind_rows:i},Joint{native_slot:22,inverse_bind_rows:i}],
            vertices:vec![Vertex{position:[1.,2.,3.],native_normal:[0.,1.,0.],native_uv:[0.2,0.8]}],
            triangles:vec![],influences:vec![Influence{vertex:0,native_slot:2,raw_weight:0.25},
                Influence{vertex:0,native_slot:22,raw_weight:0.5}],
            original_bgsm:vec![],diffuse_dds:vec![],normal_dds:vec![],specular_dds:vec![]}
    }
    #[test]
    fn stock_weights_do_not_move_scale_or_swap_slots() {
        let x=liner();
        let eval=x.evaluate_in_native_basis(|i|Some([[1.,0.,0.,if i==2 {3.} else {9.}],
                                                     [0.,1.,0.,0.],[0.,0.,1.,0.]])).unwrap();
        assert!((eval[0][0]-8.).abs()<1e-6);
        assert!((eval[0][1]-2.).abs()<1e-6 && (eval[0][2]-3.).abs()<1e-6);
        assert_eq!(eval[0][3..], [0.,1.,0.]);
        assert_eq!(x.vertices[0].native_uv,[0.2,0.8]);
    }
    #[test]
    fn reject_missing_or_mirrored_real_joint_and_empty_coverage() {
        let mut x=liner();
        assert!(x.evaluate_in_native_basis(|_|None).is_none());
        assert!(x.evaluate_in_native_basis(|_|Some([[-1.,0.,0.,0.],[0.,1.,0.,0.],[0.,0.,1.,0.]])).is_none());
        x.influences.clear();
        assert!(x.evaluate_in_native_basis(|_|Some([[1.,0.,0.,0.],[0.,1.,0.,0.],[0.,0.,1.,0.]])).is_none());
    }
}
