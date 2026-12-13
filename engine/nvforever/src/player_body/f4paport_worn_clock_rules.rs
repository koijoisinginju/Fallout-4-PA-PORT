//! Read-only ownership and native source pose projection. No gameplay clock.
use bevy::math::{Mat4,Quat,Vec3};
use std::collections::BTreeSet;
pub(super) const WIDTH:usize=64;
pub(super) const RIG:usize=110;
pub(super) const ANCHORS:[usize;3]=[0,15,48];
#[derive(Clone,Copy,Debug)]
pub(super) struct Joint(pub [f32;3],pub [f32;4]);
impl Joint {
    pub(super) fn valid(self)->bool{
        self.0.iter().all(|x|x.abs()<=256.) &&
            (0.999..=1.001).contains(&self.1.iter().map(|x|x*x).sum::<f32>())
    }
    fn rot(self)->Quat{Quat::from_array(self.1).normalize()}
    fn pos(self)->Vec3{Vec3::from(self.0)}
    pub(super) fn from_wire(a:[f32;7])->Self {Self([a[0],a[1],a[2]],[a[3],a[4],a[5],a[6]])}
    fn mix(self,b:Self,u:f32)->Self{Self(self.pos().lerp(b.pos(),u).to_array(),self.rot().slerp(b.rot(),u).normalize().to_array())}
}
#[derive(Debug, PartialEq,Eq)] pub(super) enum Reject { Roster, Axis, Clip, Scope, Clock, Phase, InvalidPose, WrongRenderedPose }
pub(super) struct Rig {
    slots:[usize;WIDTH],
    corrections:[Quat;WIDTH],
}
impl Rig {
    pub(super) fn calibrate(native:&[String], parents:&[i16], lane:&[String],
        controls:[&[Joint];3], walk:&[Vec<Joint>])->Result<Self,Reject>{
        if native.len()!=RIG || parents.len()!=RIG || lane.len()!=WIDTH || walk.len()!=49
            || native.iter().collect::<BTreeSet<_>>().len()!=RIG || lane.iter().collect::<BTreeSet<_>>().len()!=WIDTH
            || native.iter().any(|x|x.is_empty() || !x.is_ascii() || x.to_ascii_lowercase()!=*x)
            || parents[0]!=-1 || parents.iter().copied().enumerate().skip(1).any(|(i,p)|p<0 || p as usize>=i) {
            return Err(Reject::Roster);
        }
        if controls.iter().any(|r|r.len()!=RIG || !r.iter().copied().all(Joint::valid)) {
            return Err(Reject::InvalidPose);
        }
        let slots:[usize;WIDTH]=lane.iter().map(|n|native.iter().position(|s|s==n)).collect::<Option<Vec<_>>>()
            .ok_or(Reject::Roster)?.try_into().map_err(|_|Reject::Roster)?;
        let mut corrections=[Quat::IDENTITY;WIDTH];
        for (slot,&i) in slots.iter().enumerate(){
            let a:Joint=controls[0][i];
            let c=(a.rot().inverse()*walk[0].get(slot).copied().ok_or(Reject::Clip)?.rot()).normalize();
            for (samples,k) in controls.iter().zip(ANCHORS) {
                let src=samples[i];
                let donor=*walk[k].get(slot).ok_or(Reject::Clip)?;
                if !donor.valid() || src.pos().distance(donor.pos())>0.04
                    || (src.rot()*c).dot(donor.rot()).abs()<0.9999976 {
                    return Err(Reject::Axis);
                }
            }
            corrections[slot]=c;
        }
        Ok(Self{slots,corrections})
    }
    pub(super) fn contains(&self,slot:usize)->bool{self.slots.contains(&slot)}
    pub(super) fn slots(&self)->&[usize;WIDTH]{&self.slots}
    pub(super) fn model_pose(&self, lower:&[Joint], upper:&[Joint],u:f32)->Result<[Mat4;WIDTH],Reject>{
        if lower.len()!=WIDTH || upper.len()!=WIDTH || !(0.0..=1.).contains(&u)
            || !lower.iter().chain(upper).copied().all(Joint::valid){return Err(Reject::InvalidPose);}
        Ok(std::array::from_fn(|i|{
            let p=lower[i].mix(upper[i],u);
            Mat4::from_rotation_translation((p.rot()*self.corrections[i].inverse()).normalize(),p.pos())
        }))
    }
    pub(super) fn live_pose_is_same(&self,want:&[Mat4;WIDTH], live:&[Joint])->Result<(),Reject>{
        let got=self.model_pose(live,live,0.)?;
        if want.iter().zip(got).any(|(a,b)|
            a.to_cols_array().into_iter().zip(b.to_cols_array()).any(|(x,y)| (x-y).abs()>2e-4)){
            return Err(Reject::WrongRenderedPose);
        }
        Ok(())
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) struct Identity {
    pub cohort:[u8;32],
    pub ref_id:u32,
    pub carrier:u64,
    pub actor:u64,
    pub serial:u32,
    pub tick:u64,
}
/// For a source-only render check, data ownership and phase proof are
/// independent. A legacy/cached actor or unpublished test snapshot cannot
/// represent a live source present even if its transforms happen to match.
pub(super) fn require_scope(enabled:bool, source_native:bool, expected:Identity, got:Identity)->Result<(),Reject>{
    if !enabled || !source_native || expected.cohort == [0;32] || expected.ref_id==0
        || expected.actor==0 || expected.carrier==0
        || expected.tick==0 || expected!=got {return Err(Reject::Scope);}
    Ok(())
}
pub(super) fn sample_index(t:f32, duration:f32,n:usize)->Result<(usize,usize,f32),Reject>{
    if n<2 || n>600 || !duration.is_finite() || duration<=0. || !(0. ..=duration).contains(&t){return Err(Reject::Clock);}
    let x=t/duration*(n-1) as f32;
    let lo=x.floor() as usize;
    Ok((lo,(lo+1).min(n-1),x.fract()))
}
pub(super) fn terminal_settle(before:f32,after:f32)->Result<(),Reject>{
    if !before.is_finite() || !after.is_finite() || before<0.23
        || after<=before || after-before>0.05 || after>0.33 {return Err(Reject::Clock);}
    Ok(())
}
