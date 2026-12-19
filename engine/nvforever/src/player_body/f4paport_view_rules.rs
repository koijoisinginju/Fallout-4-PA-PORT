//! Camera-local policy. No global POV, layers or gameplay state is changed here.
use super::f4paport_source_handoff_rules::Phase;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Pilot,
    TransitionArm,
    LeftSleeve,
    TransitionTorso {
        slot: usize,
        left: bool,
        trunk: bool,
    },
    Device,
    UnboundDevice,
    Exterior,
    ViewArm,
    ViewItem,
    Inactive,
    Other,
}
impl Part {
    pub(super) fn torso(self) -> bool {
        matches!(self, Self::TransitionTorso { .. })
    }
    pub(super) fn arm(self) -> bool {
        matches!(self, Self::TransitionArm | Self::LeftSleeve)
    }
    pub(super) fn wrist(self) -> bool {
        matches!(self, Self::Device | Self::UnboundDevice)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Interaction { torso: bool, shell: bool },
    Interior,
    Worn,
}

// Passed by value once per camera list. Never carry a decision between calls.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Eye {
    pub pitch: Option<f32>,
    pub distance: Option<bool>,
    pub facing: Option<bool>,
    pub vertical_basis: Option<bool>,
    pub yaw: Option<bool>,
    pub rim: Option<bool>,
    pub center_visible: Option<bool>,
    pub shell: Option<bool>,
    // Some(mask) only when the stock guard needs per-draw disambiguation.
    pub safe: Option<u64>,
    // Wrist admission remains tied to the original (conservative) support.
    pub wrist_safe: Option<u64>,
    pub unavailable: usize,
    pub rejected: usize,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct View {
    pub phase: Phase,
    pub root: u64,
    pub carrier: u64,
    pub valid: bool,
    pub hidden: bool,
    pub reason: &'static str,
    pub mode: Mode,
    pub eye: Eye,
}
impl View {
    pub(super) fn safe(self, slot: usize) -> bool {
        self.eye
            .safe
            .is_none_or(|m| slot < 64 && m & (1u64 << slot) != 0)
    }
}

// The same boundaries as the paired face handoff, not wall clock offsets
// taken from the recording. No sticky state to survive a new use or reload.
pub(super) fn interaction(phase: Phase) -> bool {
    match phase {
        Phase::Entry(f) => (1.0..247.0).contains(&f),
        Phase::Exit(f) => f > 466.0 && f <= 580.0,
        Phase::Worn => false,
    }
}

pub(super) fn keep(
    part: Part,
    local: bool,
    first: bool,
    current: bool,
    view: Mode,
    supported: bool,
) -> bool {
    use Part::*;
    let eye = local && first;
    match part {
        Inactive => false,
        Other => true,
        ViewArm | ViewItem => eye && current && view == Mode::Worn,
        Pilot | UnboundDevice => !eye,
        Exterior => !eye || (current && matches!(view, Mode::Interaction { shell: true, .. })),
        TransitionTorso { .. } | TransitionArm | LeftSleeve | Device => {
            !eye || (current && supported && matches!(view, Mode::Interaction { torso: true, .. }))
        }
    }
}
// A camera-space sphere around the exposed neck seam is safe only when
// entirely outside at least one frustum plane. Bevy looks down -Z.
pub(super) fn outside_rim(
    [x, y, z]: [f32; 3],
    radius: f32,
    vertical: f32,
    aspect: f32,
    near: f32,
) -> bool {
    if !camera_ok(vertical, aspect, near)
        || !radius.is_finite()
        || radius <= 0.
        || ![x, y, z].into_iter().all(f32::is_finite)
    {
        return false;
    }
    let sy = (vertical * 0.5).tan();
    let sx = sy * aspect;
    let d = -z;
    d + radius < near
        || x.abs() - d * sx > radius * (1. + sx * sx).sqrt()
        || y.abs() - d * sy > radius * (1. + sy * sy).sqrt()
}

pub(super) fn camera_ok(vertical: f32, aspect: f32, near: f32) -> bool {
    vertical.is_finite()
        && (0.001..std::f32::consts::PI).contains(&vertical)
        && aspect.is_finite()
        && aspect > 0.
        && near.is_finite()
        && near > 0.
}
pub(super) fn admitted(x: f32, y: f32, depth: f32, vertical: f32, aspect: f32, near: f32) -> bool {
    if !camera_ok(vertical, aspect, near) || !depth.is_finite() || depth <= near {
        return false;
    }
    let h = depth * (vertical * 0.5).tan();
    x.abs() <= h * aspect && y.abs() <= h
}
// Require an actually bounded face. A single arm-weighted point may not drag
// a triangle from the chest, helmet, backpack or a different arm into 1P.
pub(super) fn arm_side(name: &str) -> Option<u8> {
    let (side, node) = if let Some(s) = name.strip_prefix("larm_") {
        (1, s)
    } else {
        (2, name.strip_prefix("rarm_")?)
    };
    let d = node.strip_prefix("finger").map(str::as_bytes);
    (matches!(node, "forearm1" | "hand") || matches!(d, Some([b'1'..=b'5', b'1'..=b'3'])))
        .then_some(side)
}
pub(super) fn triangle(parts: [u8; 3]) -> bool {
    matches!(parts[0], 1 | 2) && parts[0] == parts[1] && parts[1] == parts[2]
}
pub(super) fn grip_digit(name: &str, broad_first: bool) -> bool {
    let Some(local) = name.strip_prefix("Bip01 R ").or_else(|| {
        if broad_first {
            None
        } else {
            name.strip_prefix("Bip01 L ")
        }
    }) else {
        return false;
    };
    matches!(local.as_bytes(), b"Thumb1" | b"Thumb11" | b"Thumb12")
        || local
            .strip_prefix("Finger")
            .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'4'] | [b'1'..=b'4', b'1'..=b'2']))
}
#[cfg(test)]
mod tests {
    use super::*;
    use Part::*;
    const TORSO: Part = TransitionTorso {
        slot: 0,
        left: false,
        trunk: true,
    };

    #[test]
    fn fractional_transition_bounds_and_ordinary_return() {
        use Phase::*;
        for (x, entry, left, at, right) in [
            (1f32, true, false, true, true),
            (246., true, true, true, true),
            (247., true, true, false, false),
            (252., true, false, false, false),
            (253., true, false, false, false),
            (460., false, false, false, false),
            (466., false, false, false, true),
            (467., false, true, true, true),
            (580., false, true, true, false),
        ] {
            for (f, yes) in [
                (f32::from_bits(x.to_bits() - 1), left),
                (x, at),
                (f32::from_bits(x.to_bits() + 1), right),
            ] {
                assert_eq!(interaction(if entry { Entry(f) } else { Exit(f) }), yes);
            }
        }
        assert!(!interaction(Worn));
        assert!(Phase::clocks(None, false, None).is_none());
        for mode in [Mode::Worn, Mode::Interior] {
            for p in [Device, UnboundDevice, LeftSleeve, TORSO] {
                assert!(!keep(p, true, true, true, mode, true));
            }
        }
    }
    const INTERACTION: Mode = Mode::Interaction {
        torso: true,
        shell: true,
    };

    #[test]
    fn local_transition_partitions_are_inseparable() {
        for torso in [true, false] {
            for shell in [true, false] {
                for supported in [true, false] {
                    for same in [true, false] {
                        let local = |p| {
                            keep(
                                p,
                                true,
                                true,
                                same,
                                Mode::Interaction { torso, shell },
                                supported,
                            )
                        };
                        assert_eq!(local(TransitionArm), same && supported && torso);
                        assert_eq!(local(TORSO), local(TransitionArm));
                        assert_eq!(local(Exterior), same && shell);
                        assert!(!local(Pilot) && !local(ViewArm) && !local(ViewItem));
                        assert!(local(Other));
                    }
                }
            }
        }
    }
    #[test]
    fn never_hide_another_camera_or_parked_frame() {
        for view in [INTERACTION, Mode::Interior, Mode::Worn] {
            for (local, first) in [(false, true), (false, false), (true, false)] {
                for part in [Pilot, Exterior, TransitionArm, TORSO, Other] {
                    assert!(keep(part, local, first, true, view, false));
                }
                for part in [ViewArm, ViewItem, Inactive] {
                    assert!(!keep(part, local, first, true, view, true));
                }
            }
        }
    }
    #[test]
    fn toggles_without_a_sticky_mask() {
        for view in [
            INTERACTION,
            Mode::Interior,
            Mode::Worn,
            Mode::Interior,
            INTERACTION,
        ] {
            for first in [true, false, true, false] {
                let local = |p| keep(p, true, first, true, view, true);
                assert_eq!(local(Exterior), !first || view == INTERACTION);
                assert_eq!(local(Pilot), !first);
                assert_eq!(local(TransitionArm), !first || view == INTERACTION);
                assert_eq!(local(ViewArm), first && view == Mode::Worn);
                assert_eq!(local(ViewItem), local(ViewArm));
                assert!(!keep(ViewItem, true, first, false, view, true));
                assert!(local(Other));
            }
        }
    }
    #[test]
    fn both_edges_exclude_the_face_transfer_window() {
        use Phase::*;
        for f in [1., 108., 174., 246.99] {
            assert!(interaction(Entry(f)));
        }
        for f in [466.01, 507., 580.] {
            assert!(interaction(Exit(f)));
        }
        for phase in [
            Entry(f32::NAN),
            Entry(-0.1),
            Entry(247.),
            Entry(252.99),
            Worn,
            Exit(460.),
            Exit(466.),
            Exit(580.01),
            Exit(f32::NAN),
        ] {
            assert!(!interaction(phase));
        }
    }
    #[test]
    fn camera_space_seam_safety() {
        let f = std::f32::consts::FRAC_PI_2;
        for aspect in [0.75, 1., 16. / 9., 32. / 9.] {
            for p in [[0., 0., 6.], [0., -9., -4.], [9. * aspect + 3., 0., -4.]] {
                assert!(outside_rim(p, 1., f, aspect, 1.));
            }
            for p in [
                [0., 0., -2.],
                [0., -4., -4.],
                [0., 0., 0.],
                [f32::NAN, 0., 0.],
            ] {
                assert!(!outside_rim(p, 1., f, aspect, 1.));
            }
        }
    }
    #[test]
    fn lens_and_near() {
        let f = std::f32::consts::FRAC_PI_2;
        for aspect in [0.75, 1., 4. / 3., 16. / 9., 32. / 9.] {
            assert!(admitted(1.9 * aspect, 0., 2., f, aspect, 1.));
            for p in [
                (2.1 * aspect, 0., 2.),
                (0., 2.1, 2.),
                (0., 0., 1.),
                (0., 0., -2.),
            ] {
                assert!(!admitted(p.0, p.1, p.2, f, aspect, 1.));
            }
        }
        for bad in [0., -1., f32::INFINITY, f32::NAN] {
            assert!(!camera_ok(bad, 1., 1.) && !camera_ok(f, bad, 1.) && !camera_ok(f, 1., bad));
        }
    }
    #[test]
    fn narrow_left_and_broad_camera_grips() {
        for side in ["L", "R"] {
            let mut count = 0;
            for root in ["Thumb1", "Finger1", "Finger2", "Finger3", "Finger4"] {
                for joint in ["", "1", "2"] {
                    let name = format!("Bip01 {side} {root}{joint}");
                    assert!(grip_digit(&name, false));
                    assert_eq!(grip_digit(&name, true), side == "R");
                    count += 1;
                }
            }
            assert_eq!(count, 15);
        }
        for name in [
            "Bip01 NonAccum",
            "Camera1st",
            "Bip01 L Hand",
            "Bip01 R ForeTwist",
            "Bip01 R Finger1x",
        ] {
            assert!(!grip_digit(name, false));
        }
    }
    #[test]
    fn no_stale_props_in_any_camera() {
        for local in [true, false] {
            for first in [true, false] {
                assert!(!keep(Inactive, local, first, true, Mode::Worn, true));
            }
        }
    }
    #[test]
    fn no_torso_or_cross_arm_faces() {
        assert_eq!(arm_side("rarm_forearm1"), Some(2));
        assert_eq!(arm_side("larm_finger53"), Some(1));
        for s in [
            "chest",
            "rarm_finger61",
            "larm_finger0",
            "larm_upperarm",
            "larm_hand_extra",
        ] {
            assert_eq!(arm_side(s), None);
        }
        for p in [[0, 0, 0], [1, 0, 1], [1, 1, 2], [2, 0, 1]] {
            assert!(!triangle(p));
        }
        assert!(triangle([1, 1, 1]) && triangle([2, 2, 2]));
    }
}
