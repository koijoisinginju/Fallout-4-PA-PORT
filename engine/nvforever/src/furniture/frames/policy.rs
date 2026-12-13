//! Pure rules shared by activation, parking, drawing and the two frame commands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Anchor {
    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub scale: f32,
}

impl Anchor {
    pub fn valid(&self) -> bool {
        self.pos.iter().chain(&self.rot).all(|n| n.is_finite()) && self.scale.is_finite() && self.scale > 0.
    }

    /// Game heading is clockwise about Z. Never apply this delta to the
    /// previous tick: start from the exact shell at this use's activation.
    pub fn carried(mut self, start: [f32; 3], start_heading: f32, now: [f32; 3], heading: f32) -> Self {
        let turn = heading - start_heading;
        let (s, c) = turn.sin_cos();
        let x = self.pos[0] - start[0];
        let y = self.pos[1] - start[1];
        self.pos = [
            now[0] + (x * c + y * s),
            now[1] + (y * c - x * s),
            now[2] + (self.pos[2] - start[2]),
        ];
        self.rot[2] += turn;
        self
    }
}

/// Neither the ESP nor a selected but unvalidated path is an activation receipt.
pub(crate) fn package_admitted(play: bool, verified_source_renderer: bool, legacy_active: bool) -> bool {
    play && (verified_source_renderer || legacy_active)
}

pub(crate) fn candidates(feet: [f32; 3], heading: f32) -> impl Iterator<Item = [f32; 3]> {
    [0., -0.46, 0.46, -0.92, 0.92].into_iter().map(move |a| {
        let (s, c) = (heading + a).sin_cos();
        [feet[0] + s * 128., feet[1] + c * 128., feet[2]]
    })
}

pub(crate) fn safe_ground(feet_z: f32, levels: [f32; 5]) -> bool {
    levels
        .iter()
        .all(|&z| z.is_finite() && (z - feet_z).abs() <= 22. && (z - levels[0]).abs() <= 5.)
}

pub(crate) fn removable(
    selected: Option<u32>,
    id: u32,
    owned: bool,
    nearby: bool,
    busy: bool,
    empty: bool,
) -> Result<(), &'static str> {
    if selected != Some(id) || !owned {
        return Err("Select a frame created by f4paspawn. Placed objects are protected.");
    }
    if !nearby {
        return Err("Select a nearby frame in this area.");
    }
    if busy {
        return Err("That frame is in use. Finish exiting it first.");
    }
    if !empty {
        return Err("Cannot remove a frame with items, parts or extra data.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;
    fn near(a: [f32; 3], b: [f32; 3]) {
        for (x, y) in a.into_iter().zip(b) {
            assert!((x - y).abs() < 1e-4, "{x} != {y}")
        }
    }
    fn frame(pos: [f32; 3]) -> Anchor {
        Anchor {
            pos,
            rot: [0., 0., 0.],
            scale: 1.,
        }
    }
    #[test]
    fn source_v2_is_admitted_without_a_legacy_package() {
        assert!(package_admitted(true, true, false));
        assert!(package_admitted(true, false, true));
        assert!(!package_admitted(true, false, false));
        assert!(!package_admitted(false, true, false));
        assert!(!package_admitted(false, false, true));
    }
    #[test]
    fn first_use_starts_at_live_not_plugin_anchor() {
        let at = frame([150., 0., 60.]);
        let seated = [153., 5., 62.];
        assert_eq!(at, at.carried(seated, 1., seated, 1.));
        let exit = at.carried(seated, 1., [163., 10., 67.], 1.);
        near(exit.pos, [160., 5., 65.]);
    }
    #[test]
    fn turning_keeps_shell_offset_and_does_not_compound() {
        let bind = frame([50., 60., 7.]);
        let now = [10., 20., 40.];
        let start = [50., 40., 9.];
        let parked = bind.carried(start, 0., now, FRAC_PI_2);
        near(parked.pos, [30., 20., 38.]);
        assert_eq!(parked.rot[2], FRAC_PI_2);
        assert_eq!(parked, bind.carried(start, 0., now, FRAC_PI_2));
        near(parked.carried(now, FRAC_PI_2, start, 0.).pos, bind.pos);
    }
    #[test]
    fn alternating_uses_rebind_to_their_own_shell() {
        let mut a = frame([18., 10., 0.]);
        let mut b = frame([-200., 0., 1.]);
        a = a.carried([20., 10., 1.], 0., [80., 10., 1.], 0.);
        b = b.carried([-201., 0., 0.], 0., [-215., 0., 0.], 0.);
        a = a.carried([80., 10., 1.], 0., [81., 12., 1.], 0.);
        near(a.pos, [79., 12., 0.]);
        near(b.pos, [-214., 0., 1.]);
    }
    #[test]
    fn spawn_looks_forward_and_rejects_unsafe_surfaces() {
        let feet = [20., 10., 1.];
        near(candidates(feet, 0.).next().unwrap(), [20., 138., 1.]);
        near(candidates(feet, FRAC_PI_2).next().unwrap(), [148., 10., 1.]);
        assert!(safe_ground(0., [0., 1., -2., 3., 0.]));
        assert!(!safe_ground(0., [0., 1., 6., 0., 0.]));
        assert!(!safe_ground(0., [30.; 5]));
        assert!(!safe_ground(0., [f32::NAN; 5]));
        assert!(!frame([f32::NAN, 0., 0.]).valid());
    }
    #[test]
    fn only_the_explicit_same_eligible_frame_is_removable() {
        let id = 0xFF00_0012;
        for mask in 0..32 {
            let sel = if mask & 1 != 0 { Some(id) } else { Some(id + 1) };
            assert_eq!(
                removable(sel, id, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0, mask & 16 != 0).is_ok(),
                mask == 23
            );
        }
        assert!(removable(None, id, true, true, false, true).is_err());
    }
}
