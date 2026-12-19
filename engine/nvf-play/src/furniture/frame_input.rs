//! One occupied reference, not the furniture base and not the player's seated state.
//! Physics publishes the owner and consumes a request; Activation samples *this*
//! frame's target after the camera, quick loot and grab have decided what E means.

#[derive(Default, Clone, Copy, Debug, PartialEq)]
enum Hold {
    #[default]
    Blocked,
    Ready,
    Timing(f32),
    Requested,
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct FrameInput {
    owner: Option<u32>,
    nearby: Option<u32>,
    enabled: bool,
    hold: Hold,
}

impl FrameInput {
    pub fn owner(&self) -> Option<u32> {
        self.owner
    }
    /// Exact parked frame already proven by the furniture owner, not a nearest scan.
    pub fn nearby(&self) -> Option<u32> {
        self.nearby.filter(|_|self.owner.is_none())
    }

    /// Keep the old near-parked-frame fallback, but only for an unclaimed press.
    pub fn parked(&mut self, nearby: Option<u32>) {
        *self = Self { nearby, ..Self::default() };
    }

    /// Run once per physics tick, including while a menu suspends activation.
    /// Never carry a timer or a request across ownership or eligibility changes.
    pub fn occupy(&mut self, id: u32, eligible: bool) -> bool {
        let same = self.owner == Some(id);
        let exit = same && eligible && matches!(self.hold, Hold::Requested);
        self.owner = Some(id);
        self.nearby = None;
        self.enabled = eligible && !exit;
        if !same || !self.enabled {
            self.hold = Hold::Blocked;
        }
        exit
    }

    /// Returns a parked interaction only. Exiting is committed on the next
    /// physics tick with the owner and ground state rechecked.
    pub fn sample(&mut self, free: bool, edge: bool, down: bool, dt: f32) -> Option<u32> {
        if self.owner.is_none() {
            return self.nearby().filter(|_| free && edge);
        }
        self.hold = match self.hold {
            _ if !self.enabled => Hold::Blocked,
            _ if !down => Hold::Ready,
            _ if !free => Hold::Blocked,
            // The press frame's delta predates the edge. Never credit that time.
            Hold::Ready if edge => Hold::Timing(0.0),
            Hold::Timing(t) if !edge => {
                let elapsed = t + dt.clamp(0.0, 0.1);
                if elapsed >= 0.5 { Hold::Requested } else { Hold::Timing(elapsed) }
            }
            _ => Hold::Blocked,
        };
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 0x14000800;

    fn armed() -> FrameInput {
        let mut f = FrameInput::default();
        assert!(!f.occupy(A, true));
        f.sample(true, false, false, 0.016);
        f
    }

    fn press(f: &mut FrameInput) {
        assert!(f.sample(true, true, true, 0.75).is_none());
    }

    fn hold(f: &mut FrameInput, n: usize) {
        for _ in 0..n {
            assert!(!f.occupy(A, true));
            f.sample(true, false, true, 0.05);
        }
    }

    #[test]
    fn edge_is_not_elapsed_time_and_one_hold_exits_once() {
        let mut f = armed();
        press(&mut f);
        hold(&mut f, 9); // 450 ms
        assert!(!f.occupy(A, true));
        f.sample(true, false, true, 0.05);
        assert!(f.occupy(A, true));
        hold(&mut f, 15);
        assert!(!f.occupy(A, true));
    }

    #[test]
    fn release_before_threshold_never_accumulates_between_taps() {
        let mut f = armed();
        for _ in 0..5 {
            press(&mut f);
            hold(&mut f, 9);
            f.sample(true, false, false, 0.05);
            assert!(!f.occupy(A, true));
        }
    }

    #[test]
    fn looking_off_a_target_does_not_repurpose_that_press() {
        let mut f = armed();
        f.sample(false, true, true, 0.016);
        hold(&mut f, 12);
        f.sample(true, false, false, 0.01);
        press(&mut f);
        hold(&mut f, 7);
        f.sample(false, false, true, 0.016); // world target / consumed input
        hold(&mut f, 12);
        f.sample(true, false, false, 0.01);
        press(&mut f);
        hold(&mut f, 10);
        assert!(f.occupy(A, true));
    }

    #[test]
    fn menu_airborne_and_transitions_cancel_even_when_activation_skips_ticks() {
        let mut f = armed();
        press(&mut f);
        hold(&mut f, 8);
        assert!(!f.occupy(A, false));
        hold(&mut f, 15);
        // The entry edge carried through closure also cannot start a hold.
        f.occupy(A, false);
        press(&mut f);
        hold(&mut f, 15);
        assert!(!f.occupy(A, true));
    }

    #[test]
    fn queued_exit_must_still_be_grounded_and_on_the_same_reference() {
        for (owner, eligible) in [(A, false), (A + 1, true)] {
            let mut f = armed();
            press(&mut f);
            hold(&mut f, 10);
            assert!(!f.occupy(owner, eligible));
            assert!(!f.occupy(A, true));
        }
    }

    #[test]
    fn parked_fallback_only_takes_a_free_edge_and_never_survives_travel() {
        let mut f = armed();
        f.parked(Some(A));
        assert_eq!(f.owner(), None);
        assert_eq!(f.sample(false, true, true, 0.016), None);
        assert_eq!(f.sample(true, false, true, 0.016), None);
        assert_eq!(f.sample(true, true, true, 0.016), Some(A));
        f.parked(None);
        assert_eq!(f.sample(true, true, true, 0.016), None);
    }
}
