//! Selected, same-cohort dynamic source pose adapter; no mount or system is installed.
use bevy::math::{Affine3A,Mat4};
use fnv_install::fo4_port::source_contract::Candidate;
use serde::Deserialize;
use std::collections::BTreeMap;
use super::f4paport_worn_clock_rules::{self as clock,Identity,Joint,Reject,Rig,WIDTH};

#[derive(Deserialize)]
struct Roster { worn_parent_names:Vec<String>, worn_parent_indices:Vec<i16>, model_basis:[[f32;4];4] }
#[derive(Deserialize)]
struct Pair { schema:u32, native_bones:Vec<String>, clips:BTreeMap<String,Clip> }
#[derive(Deserialize)]
struct Clip { duration:f32, native_frame:Vec<Vec<([f32;3],[f32;4])>> }

pub(super) struct SourceWorn {
    basis:Mat4,
    rig:Rig,
    clips:BTreeMap<String,(f32,Vec<Vec<Joint>>)>,
}

pub(super) struct NativeReadback<'a> {
    pub identity:Identity,
    /// Only the qualified scoped source body (never cache-v2 or hidden previews).
    pub source_native:bool,
    /// Native pose actually chosen and captured by the controller/frame, before axis conversion.
    pub chosen:&'a [Joint],
    /// Candidate source rig transforms read back in frame/model coordinates after Propagate.
    pub presented:&'a [Mat4;WIDTH],
}
pub(super) enum Presentation<'a> {
    Worn {read:NativeReadback<'a>, before:f32, after:f32},
    Exit {identity:Identity, source_transition:bool, elapsed:f32},
}

impl SourceWorn {
    pub(super) fn from_verified_package(a:&Candidate)->Result<Self,String>{
        let data=a.fitted_spawn_inputs();
        if data.input_cohort!=a.manifest_digest{return Err("fitted body and dynamic source clock have different cohorts".into());}
        let r:Roster=serde_json::from_slice(&data.frame_basis_document).map_err(|_|"invalid owned source frame roster")?;
        let Pair{schema,native_bones,clips}=serde_json::from_slice::<Pair>(&data.native_pair_document)
            .map_err(|_|"invalid owned source dynamic motion file")?;
        let basis=Mat4::from_cols_array_2d(&r.model_basis).transpose();
        let taken=["armor_idle","armor_walk","armor_run","armor_sprint","crouch_idle","crouch_walk",
            "jump_up","fall_loop","land","hard_land","armor_start","armor_stop","crouch_in","crouch_out"];
        if schema!=1 || clips.len()>96 || !basis.is_finite() || (basis.determinant()-1.).abs()>0.00002 {
            return Err("invalid original worn basis/clip inventory".into());
        }
        let held=taken.into_iter().map(|k|{
            let c=clips.get(k).ok_or("required original dynamic source clip absent")?;
            if !(c.duration>0. && c.duration<=16.) || c.native_frame.len()<2 || c.native_frame.len()>600
                || (c.duration*30.-(c.native_frame.len()-1) as f32).abs()>0.001
                || c.native_frame.iter().any(|r|r.len()!=WIDTH) {return Err("bad original dynamic clock length");}
            let axes=c.native_frame.iter().map(|r|r.iter().map(|&x|Joint(x.0,x.1)).collect::<Vec<_>>()).collect::<Vec<_>>();
            if axes.iter().flatten().copied().any(|x|!x.valid()){return Err("nonfinite original source motion");}
            Ok((k.to_owned(),(c.duration,axes)))
        }).collect::<Result<BTreeMap<_,_>,_>>()?;
        let anchors=[315,330,363].map(|f|data.startup_pose(f).map(|v|v.map(Joint::from_wire).collect::<Vec<_>>()));
        let refs=anchors.each_ref().map(|p|p.as_ref().map_or(&[][..],Vec::as_slice));
        let rig=Rig::calibrate(&r.worn_parent_names,&r.worn_parent_indices,&native_bones,refs,&held["armor_walk"].1)
            .map_err(|e|format!("owned source dynamic joint conversion rejected: {e:?}"))?;
        let head_lane=rig.slots().iter().position(|&i|i==13).ok_or("source 64-lane lacks original Head slot")?;
        if data.meshes.iter().flat_map(|m|m.joints).any(|&i|!rig.contains(i))
            || a.closed_raider_liner().joints.iter().any(|j|!rig.contains(j.native_slot as usize))
            || native_bones.get(head_lane).is_none_or(|n|n!="head"){
            return Err("source dynamic tracks do not span the fitted skin palette".into());
        }
        Ok(Self{basis,rig,clips:held})
    }

    pub(super) fn selected_owner_palette(&self,p:&crate::t45_wear::PosePair)
        -> Result<[Option<Mat4>;110],Reject> {
        let lane=p.source_native_lane().map(|(t,q)|Joint(t,q)).collect::<Vec<_>>();
        let posed=self.rig.model_pose(&lane,&lane,0.)?;
        let mut palette=[None;110];
        for (&slot,pose) in self.rig.slots().iter().zip(posed) { palette[slot]=Some(pose); }
        Ok(palette)
    }

    /// Verified clip read, not substitute playhead. Requires explicit current
    /// clip and elapsed seconds from a coherent source-side phase observation.
    #[allow(dead_code)]
    pub(super) fn direct_pose(&self,key:&str,elapsed:f32)->Result<[Mat4;WIDTH],Reject>{
        let c=self.clips.get(key).ok_or(Reject::Clip)?;
        let (lo,hi,t)=clock::sample_index(elapsed,c.0,c.1.len())?;
        self.rig.model_pose(&c.1[lo],&c.1[hi],t)
    }
    pub(super) fn check_worn(&self, expected:Identity, basis:Affine3A, enabled:bool, before:f32, after:f32,
        p:&Presentation<'_>)->Result<(),Reject>{
        let Presentation::Worn{read,before:b,after:a}=p else{return Err(Reject::Phase)};
        clock::require_scope(enabled,read.source_native,expected,read.identity)?;
        clock::terminal_settle(before,after)?;
        if b.to_bits()!=before.to_bits() || a.to_bits()!=after.to_bits()
            || !close(Mat4::from(basis),self.basis,1e-5) {return Err(Reject::Clock);}
        // Use the actual selected (including mixed) native sample. Never replace
        // it with authored f253 or guess f459 from a wall-clock/ref row.
        self.rig.live_pose_is_same(read.presented,read.chosen)
    }

    pub(super) fn check_exit(&self,expected:Identity,basis:Affine3A,enabled:bool,elapsed:f32,
        p:&Presentation<'_>)->Result<(),Reject>{
        let Presentation::Exit{identity,source_transition,elapsed:t}=p else{return Err(Reject::Phase)};
        clock::require_scope(enabled,*source_transition,expected,*identity)?;
        if elapsed!=0. || elapsed.to_bits()!=t.to_bits() || !close(Mat4::from(basis),self.basis,1e-5){
            return Err(Reject::Clock);
        }
        Ok(())
    }
}
fn close(a:Mat4,b:Mat4,t:f32)->bool{
    a.to_cols_array().into_iter().zip(b.to_cols_array()).all(|(x,y)|(x-y).abs()<=t)
}
