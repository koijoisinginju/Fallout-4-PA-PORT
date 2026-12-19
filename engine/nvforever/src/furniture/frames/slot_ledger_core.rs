//! Internal candidate core. No serializer, world clone, or ordinary inventory.
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

const BAG_LIMIT: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PartId(pub(super) NonZeroU64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Slot {
    Head,
    Torso,
    ArmLeft,
    ArmRight,
    LegLeft,
    LegRight,
}
impl Slot {
    pub(super) const ALL: [Self; 6] = [
        Self::Head,
        Self::Torso,
        Self::ArmLeft,
        Self::ArmRight,
        Self::LegLeft,
        Self::LegRight,
    ];
    fn index(self) -> usize {
        self as usize
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Part {
    pub(super) id: PartId,
    pub(super) slot: Slot,
    pub(super) definition_key: u32,
    pub(super) condition_milli: u16,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Loadout {
    Legacy,
    Managed([Option<Part>; 6]),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Frame {
    pub(super) revision: u64,
    pub(super) loadout: Loadout,
}
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Owner<K> {
    pub(super) epoch: u64,
    pub(super) stock: K,
    pub(super) base: K,
    pub(super) frames: BTreeMap<K, Frame>,
    pub(super) bag: Vec<Part>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Command<K> {
    pub(super) epoch: u64,
    pub(super) frame: K,
    pub(super) revision: u64,
    pub(super) slot: Slot,
    pub(super) old: Option<PartId>, // Exact expected slot contents, including empty.
    pub(super) new: Option<PartId>, // From the player bag; None removes the occupant.
}
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Error {
    Disabled,
    StaleEpoch,
    RefusedRef,
    NotParked,
    NoLoadout,
    Legacy,
    Empty,
    StaleRevision,
    WrongOld,
    NotInBag,
    WrongSlot,
    Duplicate,
    InvalidState,
    Limits,
    Overflow,
    Injected,
}
impl<K: Ord + Copy> Owner<K> {
    pub(super) fn check(&self) -> Result<(), Error> {
        if self.frames.len() > 128 || self.bag.len() > BAG_LIMIT {
            return Err(Error::Limits);
        }
        let mut seen = BTreeSet::new();
        let mut part = |item: Part, slot: Option<Slot>| {
            if item.condition_milli > 1000 || slot.is_some_and(|s| item.slot != s) {
                return Err(Error::InvalidState);
            }
            if !seen.insert(item.id) {
                return Err(Error::Duplicate);
            }
            Ok(())
        };
        for &value in &self.bag {
            part(value, None)?;
        }
        for f in self.frames.values() {
            if let Loadout::Managed(slots) = &f.loadout {
                for slot in Slot::ALL {
                    if let Some(p) = slots[slot.index()] {
                        part(p, Some(slot))?;
                    }
                }
            }
        }
        Ok(())
    }

    // One typed click is one revision, even when it exchanges two instances.
    pub(super) fn exchange_admitted(&mut self, q: Command<K>) -> Result<u64, Error> {
        if q.old.is_none() && q.new.is_none() { return Err(Error::InvalidState); }
        self.transfer_admitted(q, false)
    }

    // Verify both postconditions before the staged world inventory can publish.
    pub(super) fn committed_parts(&self, q:Command<K>) -> Option<(Option<Part>,Option<Part>)> {
        let f=self.frames.get(&q.frame)?;
        if self.epoch!=q.epoch || q.revision.checked_add(1)!=Some(f.revision) ||
            (q.old.is_none() && q.new.is_none()) {return None}
        let Loadout::Managed(slots)=&f.loadout else {return None};
        let incoming=slots[q.slot.index()];
        if incoming.map(|p|p.id)!=q.new || incoming.is_some_and(|p|p.slot!=q.slot) {return None}
        let returned=match q.old {
            Some(id)=>Some(*self.bag.iter().find(|p|p.id==id && p.slot==q.slot)?),
            None=>None
        };
        Some((incoming,returned))
    }

    // Caller has already admitted the exact owner in this exclusive call.
    pub(super) fn transfer_admitted(
        &mut self,
        q: Command<K>,
        fail_before_publish: bool,
    ) -> Result<u64, Error> {
        if q.epoch != self.epoch {
            return Err(Error::StaleEpoch);
        }
        self.check()?;
        let frame = self.frames.get(&q.frame).ok_or(Error::NoLoadout)?;
        if frame.revision != q.revision {
            return Err(Error::StaleRevision);
        }
        let Loadout::Managed(slots) = &frame.loadout else {
            return Err(Error::Legacy);
        };
        let old = slots[q.slot.index()];
        if old.map(|p| p.id) != q.old {
            return Err(if old.is_none() { Error::Empty } else { Error::WrongOld });
        }
        let incoming = q.new.map(|id| {
            let (index, &part) = self.bag.iter().enumerate()
                .find(|(_, part)| part.id == id).ok_or(Error::NotInBag)?;
            if part.slot != q.slot { return Err(Error::WrongSlot); }
            Ok((index, part))
        }).transpose()?;
        let revision = frame.revision.checked_add(1).ok_or(Error::Overflow)?;
        if incoming.is_none() {
            if old.is_none() { return Err(Error::Empty); }
            if self.bag.len() == BAG_LIMIT { return Err(Error::Limits); }
        }
        if fail_before_publish { return Err(Error::Injected); }
        if incoming.is_none() {
            self.bag.try_reserve(1).map_err(|_| Error::Limits)?;
        }

        // No allocation, callback, user code, or fallible checks after preflight.
        let frame = self.frames.get_mut(&q.frame).expect("preflight target still present");
        let Loadout::Managed(slots) = &mut frame.loadout else { unreachable!("preflight") };
        match (incoming, old) {
            (Some((index, _)), Some(displaced)) => self.bag[index] = displaced,
            (Some((index, _)), None) => { self.bag.remove(index); }
            (None, Some(displaced)) => self.bag.push(displaced),
            (None, None) => unreachable!("preflight refused an empty transfer"),
        }
        slots[q.slot.index()] = incoming.map(|(_, part)| part);
        frame.revision = revision;
        Ok(revision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;
    fn id(x: u64) -> PartId {
        PartId(NonZeroU64::new(x).unwrap())
    }
    fn part(n: u64, slot: Slot, c: u16) -> Part {
        Part {
            id: id(n),
            slot,
            definition_key: 51,
            condition_milli: c,
        }
    }
    fn list(p: Part) -> Loadout {
        let mut a = [None; 6];
        a[p.slot.index()] = Some(p);
        Loadout::Managed(a)
    }
    fn owner() -> Owner<u32> {
        Owner {
            epoch: 17,
            stock: 7,
            base: 9,
            frames: BTreeMap::from([
                (
                    1,
                    Frame {
                        revision: 4,
                        loadout: list(part(1, Slot::ArmRight, 430)),
                    },
                ),
                (
                    3,
                    Frame {
                        revision: 1,
                        loadout: list(part(3, Slot::ArmRight, 610)),
                    },
                ),
            ]),
            bag: vec![part(2, Slot::ArmRight, 820), part(4, Slot::ArmLeft, 710)],
        }
    }
    fn q() -> Command<u32> {
        Command {
            epoch: 17,
            frame: 1,
            revision: 4,
            slot: Slot::ArmRight,
            old: Some(id(1)),
            new: Some(id(2)),
        }
    }
    fn snapshot(o: &Owner<u32>) -> (Vec<Part>, BTreeMap<u32, Frame>, u64) {
        (o.bag.clone(), o.frames.clone(), o.epoch)
    }

    #[test]
    fn spawned_swap_never_reaches_authored_or_sibling_frame() {
        let mut o=owner();
        let a=0xff000002;
        let b=0xff000003;
        let wanted=part(5,Slot::ArmRight,430);
        let incoming=part(2,Slot::ArmRight,820);
        o.frames.insert(a,Frame {revision:4,loadout:list(wanted)});
        o.frames.insert(b,Frame {revision:4,loadout:list(part(6,Slot::ArmRight,533))});
        let before=snapshot(&o);
        let cmd=Command {frame:a,old:Some(wanted.id),..q()};
        assert!(o.exchange_admitted(Command {frame:b,..cmd}).is_err());
        assert!(o.exchange_admitted(Command {epoch:16,..cmd}).is_err());
        assert_eq!(snapshot(&o),before);
        assert_eq!(o.exchange_admitted(cmd),Ok(5));
        assert_eq!(o.committed_parts(cmd),Some((Some(incoming),Some(wanted))));
        for id in [1,3,b] {assert_eq!(o.frames[&id],before.1[&id]);}
        assert_eq!(o.bag[0],wanted);
    }
    #[test]
    fn swap_six_preserves_exact_instances_and_receipt() {
        for slot in Slot::ALL {
            let mut o=owner();
            let old=part(1,slot,337);
            let new=Part {definition_key:102,..part(2,slot,813)};
            o.frames.get_mut(&1).unwrap().loadout=list(old); o.bag=vec![new];
            let cmd=Command{slot,..q()};
            assert_eq!(o.exchange_admitted(cmd),Ok(5));
            assert_eq!(o.bag,vec![old]);
            assert_eq!(o.committed_parts(cmd),Some((Some(new),Some(old))));
            assert!(o.committed_parts(Command{old:Some(id(12)),..cmd}).is_none());
            assert!(o.committed_parts(Command{new:Some(id(13)),..cmd}).is_none());
            let before=snapshot(&o);assert!(o.exchange_admitted(cmd).is_err());
            assert_eq!(before,snapshot(&o));
        }
    }
    #[test]
    fn removal_preserves_exact_condition_on_roundtrip() {
        let mut o = owner();
        let before = snapshot(&o);
        assert!(o.exchange_admitted(Command {old:Some(id(999)), ..q()}).is_err());
        assert!(o.exchange_admitted(Command { old: None, ..q() }).is_err());
        assert_eq!(snapshot(&o),before);
        assert_eq!(o.exchange_admitted(Command { new: None, ..q() }), Ok(5));
        assert_eq!(o.bag.last(),Some(&part(1, Slot::ArmRight,430)));
        let after = snapshot(&o);
        for bad in [Command {old:None, ..q()},Command {old:None, revision:5, new:Some(id(4)), ..q()},
                    Command{old:None,revision:5,new:Some(id(3)),..q()}] {
            assert!(o.exchange_admitted(bad).is_err());
            assert_eq!(snapshot(&o),after);
        }
        assert_eq!(o.exchange_admitted(Command {old:None,revision:5,new:Some(id(1)),..q()}),Ok(6));
        assert_eq!(o.frames[&1].loadout,before.1[&1].loadout);
        assert_eq!(o.frames[&3],before.1[&3]);
        assert_eq!(o.bag,before.0);
    }

    #[test]
    fn bounded_commit_and_untouched_frame_and_bag_cell() {
        let mut o = owner();
        let b = o.frames[&3].clone();
        let p = o.bag[1];
        let bag_ptr = o.bag.as_ptr();
        assert_eq!(o.transfer_admitted(q(), false), Ok(5));
        assert_eq!(o.bag.as_ptr(), bag_ptr);
        assert_eq!(o.bag, vec![part(1, Slot::ArmRight, 430), p]);
        assert_eq!(
            o.frames[&1],
            Frame {
                revision: 5,
                loadout: list(part(2, Slot::ArmRight, 820))
            }
        );
        assert_eq!(o.frames[&3], b);
        assert_eq!(
            o.transfer_admitted(
                Command {
                    old: Some(id(2)),
                    new: Some(id(1)),
                    ..q()
                },
                false
            ),
            Err(Error::StaleRevision)
        );
    }
    #[test]
    fn precommit_failure_and_wrong_side_no_delta_and_retry() {
        let mut o = owner();
        let before = snapshot(&o);
        assert_eq!(o.transfer_admitted(q(), true), Err(Error::Injected));
        assert_eq!(snapshot(&o), before);
        assert_eq!(
            o.transfer_admitted(Command { new: Some(id(4)), ..q() }, false),
            Err(Error::WrongSlot)
        );
        assert_eq!(snapshot(&o), before);
        assert_eq!(o.transfer_admitted(q(), false), Ok(5));
    }
    #[test]
    fn invalid_global_owner_in_another_frame_refuses() {
        let mut o = owner();
        o.bag.push(part(3, Slot::ArmRight, 610));
        let before = snapshot(&o);
        assert_eq!(o.transfer_admitted(q(), false), Err(Error::Duplicate));
        assert_eq!(snapshot(&o), before);
    }
    #[test]
    fn stale_epoch_wrong_slot_old_id_and_legacy_reject() {
        let mut o = owner();
        let before = snapshot(&o);
        assert_eq!(
            o.transfer_admitted(Command { epoch: 18, ..q() }, false),
            Err(Error::StaleEpoch)
        );
        assert_eq!(
            o.transfer_admitted(Command { old: Some(id(3)), ..q() }, false),
            Err(Error::WrongOld)
        );
        assert_eq!(
            o.transfer_admitted(Command { new: Some(id(3)), ..q() }, false),
            Err(Error::NotInBag)
        );
        assert_eq!(snapshot(&o), before);
        o.frames.get_mut(&1).unwrap().loadout = Loadout::Legacy;
        let before = snapshot(&o);
        assert_eq!(o.transfer_admitted(q(), false), Err(Error::Legacy));
        assert_eq!(snapshot(&o), before);
    }

    #[test]
    fn six_anatomical_slots_accept_any_approved_set_and_hold_one_instance_each() {
        let mut o = owner();
        let original_slots = Slot::ALL.map(|slot| Part {
            definition_key: if slot.index() % 2 == 0 { 45 } else { 51 },
            ..part(21 + slot.index() as u64, slot, 400 + slot.index() as u16)
        });
        let replacement = Part { definition_key: 60, ..part(40, Slot::ArmRight, 0) };
        o.frames.get_mut(&1).unwrap().loadout = Loadout::Managed([None; 6]);
        o.bag = original_slots.to_vec();
        o.bag.push(replacement);
        let sibling = o.frames[&3].clone();
        for (i, part) in original_slots.iter().enumerate() {
            let q = Command { slot: part.slot, revision: 4 + i as u64,
                              old: None, new: Some(part.id), ..q() };
            assert_eq!(o.transfer_admitted(q, false), Ok(5 + i as u64));
        }
        assert_eq!(o.frames[&1].loadout, Loadout::Managed(original_slots.map(Some)));
        assert_eq!(o.bag, vec![replacement]);
        let displaced = original_slots[Slot::ArmRight.index()];
        assert_eq!(o.transfer_admitted(Command {
            revision: 10, old: Some(displaced.id), new: Some(replacement.id), ..q()
        }, false), Ok(11));
        let mut expected = original_slots;
        expected[Slot::ArmRight.index()] = replacement;
        assert_eq!(o.frames[&1].loadout, Loadout::Managed(expected.map(Some)));
        assert_eq!(o.bag, vec![displaced]);
        assert_eq!(o.frames[&3], sibling);
        o.check().unwrap();
    }

    #[test]
    fn removal_into_full_bag_is_atomic_but_occupied_swap_still_fits() {
        let mut o = owner();
        for i in o.bag.len()..BAG_LIMIT {
            o.bag.push(part(1_000 + i as u64, Slot::LegLeft, 0));
        }
        let before = snapshot(&o);
        assert_eq!(o.transfer_admitted(Command { new: None, ..q() }, false), Err(Error::Limits));
        assert_eq!(snapshot(&o), before);
        assert_eq!(o.transfer_admitted(q(), false), Ok(5));
        assert_eq!(o.bag.len(), BAG_LIMIT);
        assert_eq!(o.bag[0], part(1, Slot::ArmRight, 430));
        assert_eq!(&o.bag[1..], &before.0[1..]);
        o.check().unwrap();
    }
}
