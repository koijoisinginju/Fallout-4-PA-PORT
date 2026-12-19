//! Authenticated locally-generated wearable HKX local channels. Parallel to,
//! never appended to/replacing, the existing native64 shape and clock.
use super::{Clip,Pairs,Pose};
use bevy::prelude::*;
use serde::Deserialize;
use std::collections::BTreeSet;

pub(super) const WIDTH:usize=13;
pub(super) const INDEX:[usize;WIDTH]=[92,93,94,97,98,99,100,101,102,104,105,106,107];
pub(super) const PARENT:[usize;WIDTH]=[11,92,11,15,21,22,16,4,101,7,104,6,13];
pub(super) const NAMES:[&str;WIDTH]=["back_armor","tank_armor","pauldron_armor","larm_upperarm_armor",
    "rarm_upperarm_armor","rarm_forearm_armor","larm_forearm_armor","lleg_calf_armor1",
    "lleg_calf_armor2","rleg_calf_armor1","rleg_calf_armor2","rleg_thigh_armor","helmet_armor"];
pub(super) const DRIVER:[&str;WIDTH]=["chest","back_armor","chest","larm_upperarm","rarm_upperarm",
    "rarm_forearm1","larm_forearm1","lleg_calf","lleg_calf_armor1","rleg_calf",
    "rleg_calf_armor1","rleg_thigh","head"];
const PROOF:&str="6734b4521e4b19bd114597112e0dde1415254bb4c7c90d032c2bf45c2770e9c8";
const RIG:&str="4928f3317e970e3d5baf478fa1b7f1aa276b4e760d52381d83080ed63ac29b9b";

#[derive(Clone,Copy,PartialEq)]
pub(super) struct Local(pub(super) Pose,[f32;3]);
impl Local {
    pub(super) fn blend(self,r:Self,u:f32)->Self {
        Self(self.0.mix(r.0,u),Vec3::from_array(self.1).lerp(Vec3::from_array(r.1),u).to_array())
    }
    pub(super) fn matrix(self)->Option<Mat4> {
        if !self.0.valid() || self.1.iter().any(|&s| !(0.99..=1.01).contains(&s)) {return None;}
        Some(Mat4::from_scale_rotation_translation(Vec3::from_array(self.1),Quat::from_array(self.0.1).normalize(),
            Vec3::from_array(self.0.0)))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    schema:String,basis:String,pose:String,indices:[usize;WIDTH],parents:[usize;WIDTH],
    paired_sha256:String,rig_sha256:String,proof_sha256:String,sample_total:usize,
    rows:Vec<Row>,payload_sha256:String,authority:String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {name:String,byte_offset:usize,duration:f32,samples:usize,source_sha256:String}
fn fixed(raw:&[u8])->Option<u32> {Some(u32::from_le_bytes(raw.try_into().ok()?))}
fn load_row(raw:&[u8], c:&Clip,n:usize)->Option<Vec<[Local;WIDTH]>> {
    if n!=c.native_frame.len()||raw.len()!=n.checked_mul(WIDTH*40)? {return None;}
    raw.chunks_exact(WIDTH*40).map(|r| {
        let mut out=[Local(Pose([0.;3],[0.,0.,0.,1.]),[1.;3]);WIDTH];
        for (target,data) in out.iter_mut().zip(r.chunks_exact(40)) {
            let mut f=[0.;10];
            for (v,c) in f.iter_mut().zip(data.chunks_exact(4)) {*v=f32::from_bits(fixed(c)?);}
            *target=Local(Pose([f[0],f[1],f[2]],[f[3],f[4],f[5],f[6]]),[f[7],f[8],f[9]]);
            target.matrix()?;
        }
        Some(out)
    }).collect()
}
pub(super) fn bind(raw:&[u8],original:&[u8],p:&mut Pairs)->Option<()> {
    if raw.len()>3<<20||raw.get(..8)?!=b"F4PAWO13" {return None;}
    let n=fixed(raw.get(8..12)?)? as usize;
    if n>128<<10 {return None;}
    let h:Header=serde_json::from_slice(raw.get(12..12+n)?).ok()?;
    let data=raw.get(12+n..)?;
    if h.schema!="f4paport.worn-local-supplement/1"||h.basis!="wearable HKX local"||h.pose!="txyz,qxyzw,sxyz"
        ||h.indices!=INDEX||h.parents!=PARENT||h.rig_sha256!=RIG||h.proof_sha256!=PROOF
        ||h.paired_sha256!=fnv_util::sha256::hex(original)||h.sample_total!=4750||h.rows.len()!=89||h.rows.len()!=p.clips.len()
        ||h.payload_sha256!=fnv_util::sha256::hex(data)||h.authority!="none"
    {return None;}
    let mut seen=BTreeSet::new();
    let mut end=0usize;
    let mut provisional=Vec::new();
    for r in &h.rows {
        let c=p.clips.get(&r.name)?;
        if !seen.insert(&r.name)||r.byte_offset!=end||!r.duration.is_finite()||
            (r.duration-c.duration).abs()>1e-5||r.source_sha256.len()!=64||
            !r.source_sha256.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))
        {return None;}
        end=end.checked_add(r.samples.checked_mul(WIDTH*40)?)?;
        provisional.push((r.name.clone(),load_row(data.get(r.byte_offset..end)?,c,r.samples)?));
    }
    if end!=data.len()||end!=h.sample_total*WIDTH*40 {return None;}
    for (k,v) in provisional {p.clips.get_mut(&k)?.armor_local=v;}
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interp_is_bounded_and_preserves_authored_local_scale() {
        let a=Local(Pose([0.,0.,0.],[0.,0.,0.,1.]),[1.;3]);
        let b=Local(Pose([2.,0.,0.],[0.,0.,0.,1.]),[1.001,1.,1.]);
        let m=a.blend(b,0.5).matrix().unwrap();
        assert!(m.w_axis.x==1. && (m.x_axis.x-1.0005).abs()<0.00001);
        assert!(Local(a.0,[0.,1.,1.]).matrix().is_none());
    }
}
