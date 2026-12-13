//! Exclusive body owner for the source-only route. No clock or ECS writes.
use std::collections::BTreeSet;
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub(super) enum Owner { Entry, Worn, Exit }
#[derive(Clone,Copy,PartialEq,Eq,PartialOrd,Ord,Debug)]
pub(super) struct Slot(pub u8,pub u8);
const WORN:[Slot;2]=[Slot(18,0),Slot(fnv_install::fo4_port::source_contract::raider::PRESENTATION_SLOT,0)];
// All seven archived face meshes are audit witnesses, NEVER extra draws.
const TRANSITION:[Slot;4]=[Slot(7,0),Slot(8,0),Slot(12,0),Slot(14,0)];
const PIP_GLOVE_COMPONENT:Slot=Slot(12,1);

impl Owner {
    pub(super) fn at(frame:f32)->Option<Self> {
        if !(1. ..=580.).contains(&frame){return None;}
        Some(if frame<253. {Self::Entry} else if frame<460. {Self::Worn} else {Self::Exit})
    }
}

pub(super) fn complete(phase:Owner, marks:impl IntoIterator<Item=(Slot,u64)>) -> bool {
    complete_group(phase,false,marks)
}
pub(super) fn complete_group(phase:Owner, split_pipboy_left:bool, marks:impl IntoIterator<Item=(Slot,u64)>)->bool {
    if phase==Owner::Worn && split_pipboy_left{return false;}
    let target=match phase{Owner::Worn=>&WORN[..],Owner::Entry|Owner::Exit=>&TRANSITION[..]};
    let mut slots=BTreeSet::new();
    let mut entities=BTreeSet::new();
    for (key,e) in marks {
        if e==0 || !(target.contains(&key) || split_pipboy_left && key==PIP_GLOVE_COMPONENT)
            || !slots.insert(key) || !entities.insert(e){return false;}
    }
    slots.len()==target.len()+usize::from(split_pipboy_left)
}
pub(super) fn distinct64(slots:&[u64;64], body:&[u64]) -> bool {
    let mut keys=BTreeSet::new();
    slots.iter().all(|&e|e!=0 && !body.contains(&e) && keys.insert(e))
}
pub(super) fn genuine_scope(enabled:bool, activated:bool, expected:[u8;32],actual:[u8;32],rev:u64,fresh:u64)->bool{
    enabled && activated && expected!=[0;32] && actual==expected && rev!=0 && rev==fresh
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_hands_and_liner_switch_together_and_not_early(){
        for (f,p) in [(f32::from_bits(253f32.to_bits()-1),Owner::Entry),(253.,Owner::Worn),
            (f32::from_bits(460f32.to_bits()-1),Owner::Worn),(460.,Owner::Exit)] {
            assert_eq!(Owner::at(f),Some(p));
        }
        assert!(Owner::at(f32::NAN).is_none());
        assert!(complete(Owner::Worn,[(Slot(18,0),1),(Slot(21,0),2)]));
        assert!(!complete(Owner::Worn,[(Slot(18,0),1),(Slot(19,0),2)]));
        assert!(!complete(Owner::Worn,[(Slot(18,0),1),(Slot(21,0),1)]));
        assert!(!complete(Owner::Worn,[(Slot(18,0),1),(Slot(21,0),2),(Slot(20,0),3)]));
    }
    #[test]
    fn live_face_is_not_a_cached_body_slot_and_glove_is_one_hand(){
        let a=[(Slot(7,0),1),(Slot(8,0),2),(Slot(12,0),3),(Slot(14,0),4)];
        assert!(complete(Owner::Entry,a));
        assert!(complete(Owner::Exit,a));
        assert!(!complete(Owner::Exit,a.into_iter().chain([(Slot(11,0),5)])));
        assert!(!complete_group(Owner::Exit,true,a));
        assert!(complete_group(Owner::Exit,true,a.into_iter().chain([(Slot(12,1),5)])));
        assert!(!complete_group(Owner::Worn,true,[(Slot(18,0),1),(Slot(21,0),2)]));
    }
}
