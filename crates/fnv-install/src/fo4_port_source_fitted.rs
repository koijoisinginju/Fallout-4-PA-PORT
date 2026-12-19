//! The inhibited ABI3 fitted-spawn input: typed bytes, not a locator or mount token.
use super::{bind, failure, f32l, p6, png_header, tint_map, u32l, weights, BODY, STARTUP};

const SPEC: [(usize, usize, usize, usize, usize, usize); 3] = [
    // vertices, faces, UVs, draw slots, dense weights, bind-position rows
    (2237,1326,3978,1,2,1), (1529,2688,8012,2,29,414), (106,144,400,1,4,1),
];
// V1 uses the owned original FO4 source reader's preorder. Wire samples are
// absolute in the frame/model basis, not local transforms. Do not embed or
// reconstruct the 110-name/hierarchy asset in public source.
pub const NATIVE_WIDTH:usize=110;
// Palette orders from the three original owned skin recipes; no alphabetic
// sorting, truncation of a weight palette or substitution of a parent.
const SLOTS_18: [usize;2] = [22,16];
const SLOTS_19: [usize;29] = [9,11,14,16,17,18,19,15,43,42,2,4,5,3,46,12,20,22,23,24,26,21,45,44,7,8,6,47,10];
const SLOTS_20: [usize;4] = [16,15,22,21];
pub const STARTUP_FRAMES:[u16;18] = [253,254,255,256,257,258,259,260,261,262,263,264,265,266,267,315,330,363];

pub struct FittedMesh {
    pub id:u8, pub vertices:usize, pub faces:Vec<[u32;7]>, pub uv:Vec<[f32;2]>,
    pub joints:&'static [usize], pub inverse:Vec<[f32;16]>, pub weights:Vec<f32>,
    bind_positions:Vec<u8>, posed:Vec<u8>, bind_rows:usize,
}
impl FittedMesh {
    fn first_tick(&self)->u16 { if self.id==18 {503} else {504} }
    pub fn bind_row(&self,tick:u16)->Option<impl Iterator<Item=[f32;3]>+'_> {
        // An early hand draw is not a closed body row (503 needs its boundary).
        let i=usize::from(tick.checked_sub(504)?);
        if i>=414{return None;}
        let at=(if self.bind_rows==1 {0} else {i})*self.vertices*12;
        Some(self.bind_positions.get(at..at+self.vertices*12)?.chunks_exact(12)
            .map(floats::<3>))
    }
    pub fn authored_row(&self,tick:u16)->Option<impl Iterator<Item=[f32;6]>+'_> {
        if tick>917{return None;}
        let at=usize::from(tick.checked_sub(self.first_tick())?)*self.vertices*24;
        Some(self.posed.get(at..at+self.vertices*24)?.chunks_exact(24).map(floats::<6>))
    }
}
pub struct FittedInputs {
    pub input_cohort:String,
    startup:Vec<u8>,
    pub meshes:[FittedMesh;3],
    pub frame_basis_document:Vec<u8>,
    pub native_pair_document:Vec<u8>,
    pub armor_worn_local13:Option<Vec<u8>>,
    pub diffuse:[Vec<u8>;3], // hand neutral, shared torso/collar, cuffs
    pub normal:[Vec<u8>;2],  // native hand and cuff BC5 unpacking
    pub tint:[Vec<u8>;3],    // hands, torso, collar; never cuffs
}
fn floats<const N:usize>(b:&[u8])->[f32;N]{std::array::from_fn(|i|f32l(b,4*i))}
impl FittedInputs {
    pub fn startup_pose(&self, frame:u16) -> Option<impl Iterator<Item=[f32;7]>+'_> {
        let at=8+STARTUP_FRAMES.iter().position(|&f|f==frame)?*NATIVE_WIDTH*28;
        Some(self.startup.get(at..at+NATIVE_WIDTH*28)?.chunks_exact(28).map(floats::<7>))
    }

    /// Fit the actual first closed sample, using the fixed native bind-palette
    /// recipe from the owned writer. No Bevy scene or legacy JSON is a bind input.
    pub fn verify_f253_anchor(&self)->Result<[f32;3],String> {
        let fail=||failure("missing or invalid f253 source palette");
        let rot=|v:[f32;7]|{
            let norm=v[3..].iter().map(|x|x*x).sum::<f32>().sqrt();
            let [x,y,z,w]=[v[3]/norm,v[4]/norm,v[5]/norm,v[6]/norm];
            [[1.-2.*(y*y+z*z),2.*(x*y-z*w),2.*(x*z+y*w),v[0]],
             [2.*(x*y+z*w),1.-2.*(x*x+z*z),2.*(y*z-x*w),v[1]],
             [2.*(x*z-y*w),2.*(y*z+x*w),1.-2.*(x*x+y*y),v[2]]]
        };
        let pose=self.startup_pose(253).ok_or_else(fail)?.map(rot).collect::<Vec<_>>();
        let mut maxima=[0.;3];
        for (k,m) in self.meshes.iter().enumerate(){
            let map=m.joints.iter().zip(&m.inverse).map(|(&j,b)|{
                let a=pose.get(j)?;
                Some(std::array::from_fn::<_,3,_>(|i|std::array::from_fn::<_,4,_>(|j|
                    a[i][0]*b[j]+a[i][1]*b[4+j]+a[i][2]*b[8+j]+if j==3{a[i][3]}else{0.})))
            }).collect::<Option<Vec<_>>>().ok_or_else(fail)?;
            let mut max=0.0_f32;
            for (i,((p,w),target)) in m.bind_row(504).ok_or_else(fail)?
                .zip(m.weights.chunks_exact(m.joints.len())).zip(m.authored_row(504).ok_or_else(fail)?).enumerate(){
                let mut point=[0.;3];
                for (&w,a) in w.iter().zip(&map) {
                    for i in 0..3{
                        point[i]+=w*(a[i][0]*p[0]+a[i][1]*p[1]+a[i][2]*p[2]+a[i][3]);
                    }
                }
                let err=(0..3).map(|i|(point[i]-target[i]).powi(2)).sum::<f32>().sqrt();
                if !(err<=0.000060){
                    return Err(format!("{}: mesh {} vertex {i}, error {err}",fail(),m.id));
                }
                max=max.max(err);
            }
            maxima[k]=max;
        }
        Ok(maxima)
    }

    // The caller supplies only authenticated bytes from one verified Manifest.
    // Reads are re-hashed after opening, not a path alias exposed to the engine.
    pub(super) fn read(cohort:&str, read:impl Fn(&str,u64)->Result<Vec<u8>,String>) -> Result<Self,String> {
        let fail=||failure("source fitted input layout, palette, anchor or material changed");
        let startup=read(STARTUP,55448)?;
        if startup.len()!=55448 || &startup[..8]!=b"F4PBSR1\0"
            || startup[8..].chunks_exact(28).any(|b| {
                let a=floats::<7>(b);
                a[..3].iter().any(|x|!(x.abs()<=256.))
                    || !(0.999..=1.001).contains(&a[3..].iter().map(|x|x*x).sum::<f32>())
            }) {return Err(fail());}
        let load_mesh=|k:usize|->Result<FittedMesh,String>{
            let id=k+18;
            let (vertices,faces_n,uv_n,mat_n,joint_n,bind_rows)=SPEC[k];
            let all_rows=if k==0 {415} else {414};
            let geo=|ext:&str,size:usize| read(&format!("{BODY}/mesh-cache/mesh-{id}.{ext}"),size as u64)
                .and_then(|b|(b.len()==size).then_some(b).ok_or_else(fail));
            let bone=|ext:&str,size:usize| read(&format!("{BODY}/armored-bind/mesh-{id}.{ext}"),size as u64)
                .and_then(|b|(b.len()==size).then_some(b).ok_or_else(fail));
            let faces=geo("tri",faces_n*28)?.chunks_exact(28)
                .map(|p|std::array::from_fn(|i|u32l(p,4*i))).collect::<Vec<[u32;7]>>();
            if faces.iter().any(|f| f[0..3].iter().any(|i|*i as usize>=vertices)
                    || f[3..6].iter().any(|i|*i as usize>=uv_n) || f[6] as usize>=mat_n)
                || (id==19 && faces.iter().filter(|x|x[6]==1).count()!=311) {
                return Err(fail());
            }
            let uv=geo("uv",uv_n*8)?.chunks_exact(8).map(floats::<2>).collect::<Vec<_>>();
            if uv.iter().flatten().any(|x|!x.is_finite()) {return Err(fail());}
            let w=bone("w32",vertices*joint_n*4)?;
            let inverse=bone("ib32",joint_n*64)?;
            let bind_positions=bone("bp32",vertices*bind_rows*12)?;
            let posed=geo("p6",vertices*all_rows*24)?;
            if !weights(&w,vertices,joint_n) || !inverse.chunks_exact(64).all(bind)
                || !posed.chunks_exact(24).all(p6)
                || bind_positions.chunks_exact(4).any(|x|!(f32l(x,0).abs()<=10000.)) {return Err(fail());}
            Ok(FittedMesh{id:id as u8,vertices,faces,uv,joints:[&SLOTS_18[..],&SLOTS_19[..],&SLOTS_20[..]][k],
                inverse:inverse.chunks_exact(64).map(floats::<16>).collect(),
                weights:w.chunks_exact(4).map(|x|f32l(x,0)).collect(),bind_positions,posed,bind_rows})
        };
        let image=|role:&str,w:u32,h:u32|->Result<Vec<u8>,String>{
            let bytes=read(&format!("{BODY}/{role}"),8<<20)?;
            let hdr=png_header(&bytes)?;
            if hdr[..4]!=w.to_be_bytes() || hdr[4..8]!=h.to_be_bytes(){return Err(fail());}
            Ok(bytes)
        };
        let lut=|n:&str,w:usize,valid:usize|->Result<Vec<u8>,String>{
            let b=read(&format!("{BODY}/worn-skin/live-tint/{n}.uvmap"),2<<20)?;
            if !tint_map(&b,w,valid){return Err(fail());}
            Ok(b)
        };
        Ok(Self{input_cohort:cohort.to_owned(),startup,
            meshes:[load_mesh(0)?,load_mesh(1)?,load_mesh(2)?],
            frame_basis_document:read("inner-worn-skin.json",16<<20)?,
            native_pair_document:read("paired-poses.json",128<<20)?,
            armor_worn_local13:None,
            diffuse:[image("worn-skin/hand-color.png",2048,2048)?,
                image("mesh-cache/image-006.png",640,640)?,image("mesh-cache/image-008.png",2048,2048)?],
            normal:[image("mesh-cache/image-004.png",2048,2048)?,image("mesh-cache/image-009.png",1024,1024)?],
            tint:[lut("hands",512,37219)?,lut("body",640,224781)?,lut("neck",640,15061)?],})
    }
}
