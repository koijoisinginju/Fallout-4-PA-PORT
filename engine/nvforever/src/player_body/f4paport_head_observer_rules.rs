//! Build-gate diagnostic: pure ownership bookkeeping only. No ECS writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pin {
    pub cohort: [u8; 32],
    pub appearance: [u8; 32],
    pub frame_ref: u32,
    pub frame_entity: u64,
    pub actor: u64,
    pub serial: u32,
    pub epoch: u64,
}
impl Pin {
    fn valid(self) -> bool {
        self.cohort != [0;32] && self.appearance != [0;32] && self.frame_ref != 0
            && self.frame_entity != 0 && self.actor != 0 && self.epoch != 0
    }
    pub fn next_for_exit(self, exit: Self, seconds: f32) -> bool {
        self.valid() && exit.valid() && seconds.to_bits() == 0
            && self.cohort == exit.cohort && self.appearance == exit.appearance
            && self.frame_ref == exit.frame_ref && self.frame_entity == exit.frame_entity
            && self.actor != exit.actor && self.serial.checked_add(1) == Some(exit.serial)
            && self.epoch.checked_add(1) == Some(exit.epoch)
    }
}
pub(super) fn complete_face(current: [bool;7], unknown: usize, legacy: bool) -> bool {
    !legacy && unknown == 0 && current.into_iter().all(|x|x)
}

#[cfg(test)]
mod tests {
    use super::*;
    const W:Pin=Pin{cohort:[1;32],appearance:[8;32],frame_ref:1,frame_entity:81,actor:10,serial:7,epoch:90};
    const X:Pin=Pin{actor:11,serial:8,epoch:91,..W};
    #[test]
    fn no_stale_or_fake_getting_off_handoff() {
        assert!(W.next_for_exit(X,0.));
        assert!(!W.next_for_exit(X,0.016));
        assert!(!W.next_for_exit(X,f32::NAN));
        assert!(!W.next_for_exit(X,-0.));
        for p in [Pin{serial:7,..X}, Pin{epoch:92,..X}, Pin{actor:10,..X},Pin{frame_ref:2,..X},
            Pin{frame_entity:82,..X},Pin{appearance:[7;32],..X},Pin{cohort:[2;32],..X},
            Pin{appearance:[0;32],..X}] { assert!(!W.next_for_exit(p,0.)); }
        assert!(!Pin{epoch:u64::MAX,..W}.next_for_exit(Pin{epoch:1,..X},0.));
    }
    #[test]
    fn native_roster_never_accepts_a_legacy_proxy_or_partial_face() {
        assert!(complete_face([true;7],0,false));
        assert!(!complete_face([true;7],1,false));
        assert!(!complete_face([true;7],0,true));
        for i in 0..7 { let mut face=[true;7]; face[i]=false; assert!(!complete_face(face,0,false)); }
    }
}

