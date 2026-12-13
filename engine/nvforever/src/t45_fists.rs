// Presentation only. Gameplay still owns all inputs, strikes and recovery.
use super::{Clip, Gait, Pairs, Pose, PosePair, SECTORS};
use bevy::prelude::*;
use nvf_play::combat::Combat;

const DRAW: &str = "fists_draw";
const HOLSTER: &str = "fists_holster";
const IDLE: &str = "fists_idle";
const BLOCK: &str = "fists_block";
// The donor raises and lowers its guard in one clip, with no block markers.
// The source-arm comparison identifies this frame in the raised portion.
const BLOCK_HOLD: f32 = 0.4;
const BLEND: f32 = 0.18;
const DIR_NAMES: [&str; SECTORS] = [
    "forward",
    "forwardright",
    "right",
    "backwardright",
    "backward",
    "backwardleft",
    "left",
    "forwardleft",
];

#[derive(Clone, Copy, Default)]
pub(crate) struct Status {
    pub worn: bool,
    pub ready: bool,
    pub drawing: bool,
    pub holstering: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Down,
    Drawing,
    Ready,
    Holstering,
}

#[derive(Default)]
pub(super) struct Fists {
    pub(super) status: Status,
    phase: Phase,
    phase_t: f32,
    key: Option<String>,
    attack: u32,
    block_held: bool,
    guard_only: bool,
    t: f32,
    blend_t: f32,
    last: Option<PosePair>,
    from: Option<PosePair>,
}

fn sample(c: &Clip, t: f32) -> PosePair {
    let n = c.frames.len() - 1;
    let i = t.clamp(0., c.duration) / c.duration * n as f32;
    let a = (i.floor() as usize).min(n);
    let b = (a + 1).min(n);
    PosePair::key(c, a).blend(&PosePair::key(c, b), i.fract())
}

fn pilot_upper(n: &str) -> bool {
    matches!(n, "Bip01 Spine2" | "Bip01 Neck" | "Bip01 Neck1" | "Bip01 Head"
        | "Bip01 LUpArmTwistBone" | "Bip01 RUpArmTwistBone" | "Bip01 R ForeTwistDriver"
        | "Bip01 LPauldron" | "Bip01 RPauldron")
        || ["Bip01 L ", "Bip01 R "].into_iter().any(|side| {
            n.strip_prefix(side).is_some_and(|bone| {
                ["Clavicle", "UpperArm", "Forearm", "ForeTwist", "Hand", "Thumb", "Finger"]
                    .into_iter().any(|p| bone.starts_with(p))
            })
        })
}

fn object_upper(n: &str) -> bool {
    matches!(n, "T45_Spine2" | "T45_Chest" | "T45_Back_Armor" | "T45_Tank_Armor"
        | "T45_Wheel" | "T45_Pauldron_Armor")
        || n.starts_with("T45_LArm_") || n.starts_with("T45_RArm_")
}

fn native_upper(n: &str) -> bool {
    matches!(n, "spine2" | "chest" | "neck" | "head" | "l_pauldron" | "r_pauldron")
        || n.starts_with("larm_") || n.starts_with("rarm_")
}

fn overlay_local(bones: &[String], gait: &mut [Pose], fists: &[Pose], upper: impl Fn(&str) -> bool) {
    if bones.len() != gait.len() || gait.len() != fists.len() { return; }
    for ((name, gait), fists) in bones.iter().zip(gait).zip(fists) {
        if upper(name) { *gait = *fists; }
    }
}

fn overlay_native(bones: &[String], gait: &mut [Pose], fists: &[Pose]) {
    if bones.len() != gait.len() || gait.len() != fists.len() { return; }
    let Some(spine) = bones.iter().position(|n| n == "spine1") else { return };
    // Native frame keys are absolute, unlike the three local-pose streams.
    let gait_spine = gait[spine];
    let action_spine = fists[spine];
    let q = Quat::from_array(gait_spine.1) * Quat::from_array(action_spine.1).conjugate();
    let origin = Vec3::from_array(gait_spine.0);
    let from = Vec3::from_array(action_spine.0);
    for ((name, gait), fists) in bones.iter().zip(gait).zip(fists) {
        if native_upper(name) {
            gait.0 = (origin + q * (Vec3::from_array(fists.0) - from)).to_array();
            gait.1 = (q * Quat::from_array(fists.1)).normalize().to_array();
        }
    }
}

fn layer(d: &Pairs, mut gait: PosePair, fists: &PosePair) -> PosePair {
    overlay_local(&d.bones, &mut gait.object, &fists.object, object_upper);
    overlay_local(&d.pilot_bones, &mut gait.pilot, &fists.pilot, pilot_upper);
    overlay_local(&d.native_pilot_bones, &mut gait.native_pilot, &fists.native_pilot, pilot_upper);
    overlay_native(&d.native_bones, &mut gait.native_frame, &fists.native_frame);
    // Gait owns the floor, authoritative clock, lower pose and verified body bind.
    gait
}

fn visual_hit_time(elapsed: f32, hit: f32, end: f32, cue: f32, duration: f32) -> f32 {
    if elapsed <= hit {
        cue * (elapsed / hit.max(f32::EPSILON)).clamp(0., 1.)
    } else {
        cue + (duration - cue) * ((elapsed - hit) / (end - hit).max(f32::EPSILON)).clamp(0., 1.)
    }
}

fn move_family(intent: Vec2) -> &'static str {
    if intent.length_squared() < 0.01 {
        "standing"
    } else if intent.y.abs() >= intent.x.abs() {
        if intent.y > 0. { "forward" } else { "backward" }
    } else if intent.x > 0. {
        "right"
    } else {
        "left"
    }
}

fn strike_key(stem: &str, intent: Vec2, sprint: bool) -> String {
    match stem {
        "attackpower" => "fists_attack_power_standing".to_owned(),
        "attackforwardpower" => "fists_attack_power_forward".to_owned(),
        "attackbackpower" => "fists_attack_power_backward".to_owned(),
        "attackleftpower" => "fists_attack_power_left".to_owned(),
        "attackrightpower" => "fists_attack_power_right".to_owned(),
        _ if stem.contains("power") => "fists_attack_power_standing".to_owned(),
        _ if sprint && move_family(intent) == "forward" => "fists_attack_sprint".to_owned(),
        _ => {
            // FO4 standing A leads with the right arm; standing B with the left.
            let hand = if stem.starts_with("attackleft") {
                "b"
            } else {
                "a"
            };
            format!("fists_attack_{}_{hand}", move_family(intent))
        }
    }
}

impl Fists {
    pub(super) fn has_audio_clip(&self) -> bool { self.key.is_some() && !self.guard_only }

    // Only carry an already displayed, non-attacking stance. This is not
    // permission to attack in the air or to start a new draw on touchdown.
    fn carry_guard(&self, gait: Gait, want: bool, crouch: bool, busy: bool) -> bool {
        self.phase == Phase::Ready && want && !crouch && !busy
            && matches!(gait, Gait::Jump | Gait::Fall | Gait::Land)
            && self.key.as_deref().is_some_and(|key| {
                key == IDLE || key == "fists_sprint" || key.starts_with("fists_walk_")
                    || key.starts_with("fists_run_")
            })
    }

    pub(super) fn shown(&self) -> Option<&PosePair> {
        self.last.as_ref()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn step(
        &mut self,
        d: &Pairs,
        dt: f32,
        neutral: PosePair,
        combat: Option<&Combat>,
        want: bool,
        block: bool,
        serial: u32,
        gait: Gait,
        intent: Vec2,
        sector: usize,
        gait_phase: f32,
        grounded: bool,
        sprint: bool,
        crouch: bool,
        equip_rate: f32,
        strike_dt: f32,
        audio: &mut MessageWriter<crate::fo4_port::Cue>,
    ) -> PosePair {
        let capable = [
            DRAW,
            HOLSTER,
            IDLE,
            BLOCK,
            "fists_attack_standing_a",
            "fists_attack_standing_b",
        ]
        .into_iter()
        .all(|k| d.clips.contains_key(k));
        let bare = combat.filter(|c| c.fists_id().is_some() && c.fists_id() == c.player_weapon());
        let available = capable && bare.is_some();
        let want = want && available;
        if !available {
            self.phase = Phase::Down;
            self.phase_t = 0.;
        } else {
            let next = match (&self.phase, want) {
                (Phase::Down | Phase::Holstering, true) => Phase::Drawing,
                (Phase::Ready | Phase::Drawing, false) => Phase::Holstering,
                (Phase::Drawing, true) if self.phase_t >= d.clips[DRAW].duration => Phase::Ready,
                (Phase::Holstering, false) if self.phase_t >= d.clips[HOLSTER].duration => {
                    Phase::Down
                }
                (Phase::Down, _) => Phase::Down,
                (Phase::Drawing, _) => Phase::Drawing,
                (Phase::Ready, _) => Phase::Ready,
                (Phase::Holstering, _) => Phase::Holstering,
            };
            if next != self.phase {
                self.phase = next;
                self.phase_t = 0.;
            }
        }
        let active = grounded && !crouch && !gait.air() && !gait.landing();
        self.status = Status {
            worn: true,
            ready: active && self.phase == Phase::Ready,
            drawing: active && self.phase == Phase::Drawing,
            holstering: active && self.phase == Phase::Holstering,
        };
        // Keep airborne presentation separate from Status::ready (gameplay).
        // Reuse the normal upper-body layer and its clock; the original gait
        // still owns feet, landing compression, movement, and audio cues.
        self.guard_only = !active && self.carry_guard(gait, want, crouch,
            block || self.attack != serial || bare.and_then(Combat::t45_fists_swing).is_some());
        let mut target = self.guard_only.then(|| (IDLE.to_owned(), None, false));
        if active {
            match self.phase {
                Phase::Drawing => target = Some((DRAW.to_string(), Some(self.phase_t), false)),
                Phase::Holstering => {
                    target = Some((HOLSTER.to_string(), Some(self.phase_t), false))
                }
                Phase::Ready => {
                    if let Some((stem, elapsed, hit, end)) = bare.and_then(Combat::t45_fists_swing)
                    {
                        let key = if serial == self.attack {
                            self.key
                                .as_ref()
                                .filter(|k| k.starts_with("fists_attack_"))
                                .cloned()
                        } else {
                            None
                        }
                        .unwrap_or_else(|| strike_key(stem, intent, sprint));
                        let key = if d.clips.get(&key).is_some_and(|c| c.visual_hit.is_some()) {
                            key
                        } else {
                            "fists_attack_standing_a".to_owned()
                        };
                        if let Some(cue) = d.clips[&key].visual_hit {
                            // Physics draws before Activation's melee update. Sample
                            // the same clock advance that melee will consume.
                            let t = visual_hit_time(
                                elapsed + strike_dt,
                                hit,
                                end,
                                cue,
                                d.clips[&key].duration,
                            );
                            target = Some((key, Some(t), true));
                        }
                    }
                    if target.is_none() {
                        let continue_block = self.key.as_deref() == Some(BLOCK)
                            && self.t >= BLOCK_HOLD
                            && self.t < d.clips[BLOCK].duration;
                        if block || continue_block {
                            let t = if self.key.as_deref() != Some(BLOCK)
                                || (block && !self.block_held)
                            {
                                0.
                            } else if block {
                                (self.t + dt).min(BLOCK_HOLD)
                            } else {
                                self.t + dt
                            };
                            target = Some((BLOCK.to_owned(), Some(t), false));
                        } else {
                            let key = match gait {
                                Gait::Walk => format!("fists_walk_{}", DIR_NAMES[sector]),
                                Gait::Run => format!("fists_run_{}", DIR_NAMES[sector]),
                                Gait::Sprint if sector == 0 => "fists_sprint".to_owned(),
                                _ => IDLE.to_owned(),
                            };
                            let key = if d.clips.contains_key(&key) {
                                key
                            } else {
                                IDLE.to_owned()
                            };
                            // The lower body is not part of this action layer.
                            if !gait.crouched() {
                                target = Some((key, None, false));
                            }
                        }
                    }
                }
                Phase::Down => {}
            }
        }
        if active {
            self.phase_t += dt * equip_rate.max(0.01);
        }
        let key = target.as_ref().map(|(k, _, _)| k.as_str());
        let new_strike = target
            .as_ref()
            .is_some_and(|(_, _, attack)| *attack && self.attack != serial);
        let restart_block = key == Some(BLOCK) && block && !self.block_held;
        self.block_held = key == Some(BLOCK) && block;
        let changed = key != self.key.as_deref() || new_strike || restart_block;
        let old = if changed { -f32::EPSILON } else { self.t };
        if changed {
            self.from = self.last.clone();
            self.blend_t = 0.;
            self.key = key.map(str::to_owned);
            self.t = 0.;
        }
        self.attack = serial;
        // Neither a holster nor a cancelled punch may mask heavy touchdown.
        if gait == Gait::HardLand {
            self.from = None;
        }
        let is_attacking = target.as_ref().is_some_and(|(_, _, attack)| *attack);
        let blending_action = target.is_some() || self.from.is_some();
        let mut shown = if let Some((key, at, _)) = target {
            let c = &d.clips[&key];
            self.t = at.unwrap_or_else(|| {
                if key != IDLE && gait.distance_phase() {
                    gait_phase.rem_euclid(1.) * c.duration
                } else {
                    (self.t + dt).rem_euclid(c.duration)
                }
            });
            if !self.guard_only {
                super::playhead_cues(c, &key, old, self.t, at.is_none(), None, audio);
            }
            sample(c, self.t)
        } else {
            neutral.clone()
        };
        // A punch should never still be crossfading at its authoritative hit,
        // even with a high attack-speed multiplier or a short chained swing.
        if is_attacking {
            let (elapsed, hit) = bare
                .and_then(Combat::t45_fists_swing)
                .map_or((0., BLEND), |(_, t, h, _)| (t, h));
            self.blend_t = elapsed + strike_dt;
            self.apply_blend(&mut shown, 0., (hit * 0.5).clamp(f32::EPSILON, BLEND));
        } else {
            self.apply_blend(&mut shown, dt, BLEND);
        }
        let shown = if blending_action { layer(d, neutral, &shown) } else { neutral };
        self.last = Some(shown.clone());
        shown
    }

    fn apply_blend(&mut self, shown: &mut PosePair, dt: f32, span: f32) {
        if let Some(from) = &self.from {
            let u = (self.blend_t / span).clamp(0., 1.);
            *shown = from.blend(shown, u * u * (3. - 2. * u));
            self.blend_t += dt;
            if u >= 1. {
                self.from = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_air_keeps_only_an_existing_ready_layer() {
        let mut f = Fists { phase: Phase::Ready, ..Default::default() };
        for key in [IDLE, "fists_walk_left", "fists_run_forward", "fists_sprint"] {
            f.key = Some(key.into());
            for gait in [Gait::Jump, Gait::Fall, Gait::Land] {
                assert!(f.carry_guard(gait, true, false, false));
                assert!(!f.carry_guard(gait, false, false, false));
                assert!(!f.carry_guard(gait, true, true, false));
                assert!(!f.carry_guard(gait, true, false, true));
                f.key = Some(IDLE.into());
            }
            for gait in [Gait::HardLand, Gait::Idle, Gait::Walk, Gait::Run, Gait::CrouchIn] {
                assert!(!f.carry_guard(gait, true, false, false));
            }
        }
        f.guard_only = true;
        assert!(!f.has_audio_clip());
        f.guard_only = false;
        assert!(f.has_audio_clip());
        for key in [None, Some(DRAW), Some(BLOCK), Some(HOLSTER), Some("fists_attack_standing_a")] {
            f.key = key.map(str::to_owned);
            assert!(!f.carry_guard(Gait::Jump, true, false, false));
        }
        f.key = Some(IDLE.into());
        for phase in [Phase::Down, Phase::Drawing, Phase::Holstering] {
            f.phase = phase;
            assert!(!f.carry_guard(Gait::Land, true, false, false));
        }
    }

    #[test]
    fn upper_action_keeps_floor_and_rebases_absolute_fists() {
        let v = |x,y,z| Pose([x,y,z], Quat::IDENTITY.to_array());
        let names = ["pelvis", "lleg_foot", "spine1", "spine2", "larm_hand", "rleg_foot"]
            .map(str::to_owned);
        let mut gait = [v(0.,0.,70.),v(0.,3.,0.),v(0.,0.,90.),v(0.,0.,100.),v(0.,0.,110.),v(0.,-3.,0.)];
        let overlay = [v(50.,0.,50.),v(30.,0.,20.),v(10.,0.,10.),v(12.,0.,20.),v(19.,1.,20.),v(80.,0.,20.)];
        let before = gait;
        overlay_native(&names, &mut gait, &overlay);
        for i in [0, 1, 2, 5] { assert_eq!(gait[i].0, before[i].0); assert_eq!(gait[i].1, before[i].1); }
        assert_eq!(gait[3].0, [2.,0.,100.]);
        assert_eq!(gait[4].0, [9.,1.,100.]);
        assert!(!pilot_upper("Bip01 L Foot") && !object_upper("T45_Pelvis_Armor"));
        assert!(pilot_upper("Bip01 L ForeTwist") && object_upper("T45_RArm_ForeArm_Armor"));
    }

    #[test]
    fn animation_marker_is_read_only_and_matches_the_game_clock() {
        assert_eq!(visual_hit_time(0., 0.30, 1.43, 0.50, 1.77), 0.);
        assert_eq!(visual_hit_time(0.30, 0.30, 1.43, 0.50, 1.77), 0.50);
        assert_eq!(visual_hit_time(1.43, 0.30, 1.43, 0.50, 1.77), 1.77);
        assert_eq!(
            strike_key("attackleft_b", Vec2::ZERO, false),
            "fists_attack_standing_b"
        );
        assert_eq!(
            strike_key("attackright_a", -Vec2::Y, false),
            "fists_attack_backward_a"
        );
        assert_eq!(
            strike_key("attackforwardpower", Vec2::Y, true),
            "fists_attack_power_forward"
        );
    }
}
