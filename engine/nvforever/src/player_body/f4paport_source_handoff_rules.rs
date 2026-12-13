//! Controls an exclusive third-person presentation, never inventory, camera or game time.
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Phase { Entry(f32), Worn, Exit(f32) }
impl Phase {
    pub(crate) fn clocks(entry:Option<f32>, worn:bool, exit:Option<f32>)->Option<Self> {
        match (entry,worn,exit) {
            (Some(t),false,None) if t.is_finite() && t>=0. =>
                Some(Self::Entry((1.+t*30.).min(f32::from_bits(253f32.to_bits()-1)))),
            (None,true,None)=>Some(Self::Worn),
            (None,false,Some(t)) if t.is_finite() && t>=0. =>Some(Self::Exit((460.+t*30.).min(580.))),
            _=>None,
        }
    }
    pub(crate) fn rider(self)->bool{self==Self::Worn}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct Use {
    pub frame:u32,
    pub serial:u32,
    pub tick:u32,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum ProofError { Unqualified, Overlap, Empty }

/// Exit starts on the *next* actual furniture update, with the *next* serial.
/// A same-frame cached reference or a different frame cannot carry the face.
pub(crate) fn next_exit(old:Use,new:Use,same_carrier:bool,same_appearance:bool)->bool {
    old.frame!=0 && old.frame==new.frame && same_carrier && same_appearance &&
        old.serial.checked_add(1)==Some(new.serial) && old.tick.checked_add(1)==Some(new.tick)
}
pub(crate) struct Body<'a> {
    pub stock:&'a [u64],
    pub raider:[u64;2],
    pub face:[u64;7],
    pub pipboy:&'a [u64],
}
/// Values are ECS entity bits only. Head and Pip-Boy must not be in either
/// body group; all changes are applied together after ECS readback succeeds.
pub(crate) fn body_edit(p:Phase, stamp:Use, actual:Use, has_verified_target:bool,
    x:Body<'_>)->Result<(Vec<u64>,Vec<u64>),ProofError>{
    if !has_verified_target || stamp!=actual || stamp.frame==0 || stamp.serial==0 {
        return Err(ProofError::Unqualified);
    }
    if x.stock.is_empty(){return Err(ProofError::Empty);}
    let mut all=BTreeSet::new();
    if !x.stock.iter().chain(&x.raider).chain(&x.face).chain(x.pipboy)
        .all(|e|*e!=0 && all.insert(*e)){return Err(ProofError::Overlap);}
    if p.rider(){Ok((x.stock.to_vec(),x.raider.to_vec()))}
    else{Ok((x.raider.to_vec(),Vec::new()))}
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plan(p:Phase, actual:Use, ready:bool, face:[u64;7], device:&[u64])->Result<(Vec<u64>,Vec<u64>),ProofError>{
        let stamp=Use{frame:0xa12,serial:3,tick:60};
        body_edit(p,stamp,actual,ready,Body{stock:&[1,2,3,4,5],raider:[6,7],face,pipboy:device})
    }
    const STAMP:Use=Use{frame:0xa12,serial:3,tick:60};
    const FACE:[u64;7]=[8,9,10,11,12,13,14];
    #[test] fn actual_furniture_roles_disallow_a_frame_with_both_bodies(){
        assert_eq!(Phase::clocks(Some(251./30.),false,None),Some(Phase::Entry(252.)));
        let entry=Phase::clocks(Some(252./30.),false,None).unwrap();
        assert_eq!(entry,Phase::Entry(f32::from_bits(253f32.to_bits()-1)));
        assert_eq!(plan(entry,STAMP,true,FACE,&[15]).unwrap(),(vec![6,7],vec![]));
        assert_eq!(plan(Phase::Worn,STAMP,true,FACE,&[15]).unwrap(),(vec![1,2,3,4,5],vec![6,7]));
        let exit=Phase::clocks(None,false,Some(0.)).unwrap();
        assert_eq!(exit,Phase::Exit(460.));
        assert_eq!(plan(exit,STAMP,true,FACE,&[15]).unwrap(),(vec![6,7],vec![]));
        assert_eq!(Phase::clocks(Some(0.),true,Some(0.)),None);
        assert_eq!(Phase::clocks(Some(f32::NAN),false,None),None);
    }
    #[test] fn no_carried_face_from_a_stale_or_different_authentic_assembly(){
        let right=Use{serial:STAMP.serial+1,tick:STAMP.tick+1,..STAMP};
        assert!(next_exit(STAMP,right,true,true));
        assert!(!next_exit(STAMP,Use{tick:STAMP.tick,..right},true,true));
        assert!(!next_exit(STAMP,Use{serial:STAMP.serial,..right},true,true));
        assert!(!next_exit(STAMP,Use{frame:4,..right},true,true));
        assert!(!next_exit(STAMP,right,false,true));
        assert!(!next_exit(STAMP,right,true,false));
    }
    #[test] fn rejects_overlap_including_face_and_pip_boy_and_stale_owners(){
        assert_eq!(plan(Phase::Worn,STAMP,true,[8,9,10,11,12,13,6],&[15]),Err(ProofError::Overlap));
        assert_eq!(plan(Phase::Worn,STAMP,true,FACE,&[3]),Err(ProofError::Overlap));
        assert_eq!(plan(Phase::Worn,STAMP,false,FACE,&[15]),Err(ProofError::Unqualified));
        for x in [Use{tick:59,..STAMP},Use{serial:2,..STAMP},Use{frame:0,..STAMP}] {
            assert_eq!(plan(Phase::Worn,x,true,FACE,&[15]),Err(ProofError::Unqualified));
        }
    }
}