
use bevy::prelude::*;
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

#[path = "t45_fists.rs"]
mod fists;
#[path = "t45_wear/inner_skin.rs"]
pub(crate) mod inner_skin;
#[path = "t45_wear/grounding_trace.rs"]
pub(crate) mod grounding_trace;
#[path = "t45_wear/panel_fit.rs"]
mod panel_fit;
#[path = "t45_wear/outer_skin.rs"]
mod outer_skin;
#[path = "t45_wear/armor_local13.rs"]
mod armor_local13;
pub(crate) use fists::Status as FistsStatus;

#[derive(Clone, Copy, PartialEq, Deserialize)]
struct Pose([f32; 3], [f32; 4]);

impl Pose {
    fn mix(self, rhs: Self, u: f32) -> Self {
        let t = Vec3::from_array(self.0).lerp(Vec3::from_array(rhs.0), u);
        let q = Quat::from_array(self.1).slerp(Quat::from_array(rhs.1), u).normalize();
        Self(t.to_array(), q.to_array())
    }
    fn apply(self, t: &mut Transform) {
        t.translation = self.0.into();
        t.rotation = Quat::from_array(self.1).normalize();
    }
    fn valid(self) -> bool {
        Vec3::from_array(self.0).is_finite()
            && Quat::from_array(self.1).is_finite()
            && (Quat::from_array(self.1).length_squared() - 1.).abs() < 0.01
    }
}

#[derive(Deserialize)]
struct Clip {
    duration: f32,
    frames: Vec<Vec<Pose>>,
    pilot_preview: Vec<Vec<Pose>>,
    root_motion_floor: Vec<[f32; 4]>,
    #[serde(default)]
    native_frame: Vec<Vec<Pose>>,
    #[serde(skip)]
    armor_local:Vec<[armor_local13::Local;armor_local13::WIDTH]>,
    #[serde(default)]
    native_pilot: Vec<Vec<Pose>>,
    #[serde(default)]
    native_thigh_lock: f32,
    visual_hit: Option<f32>,
    #[serde(default)]
    audio_keys: Vec<(f32, String)>,
}

#[derive(Deserialize)]
struct Pairs {
    schema: u32,
    bones: Vec<String>,
    pilot_bones: Vec<String>,
    #[serde(default)]
    native_bones: Vec<String>,
    #[serde(default)]
    native_pilot_bones: Vec<String>,
    clips: HashMap<String, Clip>,
}

fn parse_pairs(read: &[u8]) -> Option<Pairs> {
    let pack: Pairs = serde_json::from_slice(read).map_err(|e| warn!("F4PAPORT pairs: {e}")).ok()?;
    let required = ["armor_idle","armor_walk","armor_run","armor_sprint","crouch_idle","crouch_walk","jump_up","fall_loop","land"];
    if pack.schema != 1 || !required.iter().all(|k| pack.clips.contains_key(*k))
        || pack.bones.len() != 67 || pack.bones.iter().any(|n| !n.starts_with("T45_"))
        || pack.pilot_bones.iter().any(|n| !n.starts_with("Bip01"))
        || !pack.clips.values().all(|c| c.duration.is_finite() && c.duration > 0.
            && c.visual_hit.is_none_or(|t| t > 0. && t < c.duration)
            && c.audio_keys.iter().all(|(t, _)| t.is_finite() && *t >= 0. && *t <= c.duration)
            && c.frames.len() == c.pilot_preview.len() && c.frames.len() >= 2
            && c.frames.iter().all(|r| r.len() == pack.bones.len() && r.iter().all(|p| p.valid()))
            && c.pilot_preview.iter().all(|r| r.len() == pack.pilot_bones.len() && r.iter().all(|p| p.valid()))) {
        warn!("F4PAPORT pairs have invalid or incomplete pose tracks; using stationary frame");
        return None;
    }
    let native = &pack.native_bones;
    let native_ok = if native.is_empty() {
        pack.clips.values().all(|c| c.native_frame.is_empty())
    } else {
        native.len() <= 256
            && native.iter().collect::<std::collections::HashSet<_>>().len() == native.len()
            && native.iter().any(|name| name == "pelvis_armor")
            && pack.clips.values().all(|c| (0.0..=1.0).contains(&c.native_thigh_lock)
                && c.native_frame.len() == c.frames.len()
                && c.native_frame.iter().all(|row| row.len() == native.len() && row.iter().all(|p| p.valid())))
    };
    if !native_ok {
        warn!("F4PAPORT: incomplete native frame tracks");
        return None;
    }
    let pilot = &pack.native_pilot_bones;
    if !pilot.is_empty() && (pilot.len() > 256
        || pilot.iter().any(|n| !n.starts_with("Bip01"))
        || pilot.iter().collect::<std::collections::HashSet<_>>().len() != pilot.len()
        || pack.clips.values().any(|c| c.native_pilot.len() != c.frames.len()
            || c.native_pilot.iter().any(|row| row.len() != pilot.len() || row.iter().any(|p| !p.valid())))) {
        warn!("F4PAPORT: incomplete native wearer tracks");
        return None;
    }
    Some(pack)
}

/// Owns the exact validated /2 paired clips in memory, never a legacy package
/// path or a separately loaded playhead. This cannot register or mount a profile.
pub(crate) struct SourcePairs(Pairs,Option<inner_skin::SourceFrame>);
impl SourcePairs {
    pub(crate) fn verify(data: &[u8]) -> Result<Self, &'static str> {
        const NATIVE_ACTIONS: [&str;14] = [
            "armor_idle","armor_walk","armor_run","armor_sprint","armor_start","armor_stop",
            "crouch_idle","crouch_walk","crouch_in","crouch_out","jump_up","fall_loop","land","hard_land",
        ];
        let pairs=parse_pairs(data).ok_or("source paired clips failed the inventory/pose checks")?;
        if pairs.native_bones.len()!=64 || NATIVE_ACTIONS.iter().any(|n|
            pairs.clips.get(*n).is_none_or(|c|
                c.native_frame.len()!=c.frames.len() ||
                c.root_motion_floor.len()!=c.frames.len() ||
                c.root_motion_floor.iter().flatten().any(|x| !x.is_finite()))) {
            return Err("source paired clips lack the coherent native clock/root track");
        }
        Ok(Self(pairs,None))
    }
    pub(crate) fn for_surface(data:&fnv_install::fo4_port::source_contract::fitted::FittedInputs)->Result<Self,&'static str> {
        let mut pairs=Self::verify(&data.native_pair_document)?;
        if let Some(raw)=data.armor_worn_local13.as_deref() {
            armor_local13::bind(raw,&data.native_pair_document,&mut pairs.0)
                .ok_or("armor Worn local supplement did not match the selected clock")?;
        }
        pairs.1=Some(inner_skin::SourceFrame::verify(data,&pairs.0)
            .ok_or("source frame skin or closed pose failed validation")?);
        Ok(pairs)
    }

    /// Input is the selected action and elapsed endpoint of the source
    /// controller; current/fading pairs remain ordinary PosePair values.
    pub(crate) fn sample(&self, key:&str, elapsed:f32)->Option<PosePair> {
        let c=self.0.clips.get(key)?;
        if !elapsed.is_finite() || !(0. ..=c.duration).contains(&elapsed) {return None;}
        let idx=elapsed/c.duration*(c.frames.len()-1) as f32;
        let lo=(idx.floor() as usize).min(c.frames.len()-1);
        let hi=(lo+1).min(c.frames.len()-1);
        let low=PosePair::key(c,lo);
        if idx.fract()==0. || lo==hi { return Some(low); }
        Some(low.blend(&PosePair::key(c,hi),idx.fract()))
    }
}

fn data() -> Option<&'static Pairs> {
    static PAIRS: OnceLock<Option<Pairs>> = OnceLock::new();
    PAIRS.get_or_init(|| {
        let (_, package) = crate::fo4_port::active()?;
        let path = package.join("paired-poses.json");
        let read = std::fs::read(path).ok()?;
        let pack = parse_pairs(&read)?;
        if !pack.clips.contains_key("armor_walk_left") || !pack.clips.contains_key("fists_draw") {
            info!("F4PAPORT baseline package: use Prepare F4PAPORT to add directional and unarmed clips when available");
        }
        info!("F4PAPORT paired tracks: {} clips, two independent rigs", pack.clips.len());
        Some(pack)
    }).as_ref()
}

pub(crate) fn ready() -> bool { data().is_some() }
pub(crate) fn native_pilot_ready() -> bool { data().is_some_and(|d| !d.native_pilot_bones.is_empty()) }

// Same world-space stride used to advance the paired gait.
fn clip_stride(c: &Clip) -> f32 {
    c.root_motion_floor.last().map_or(0., |p| p[0].hypot(p[1]) * 0.9214)
}

pub(crate) fn normal_run_cap() -> Option<f32> {
    let c = data()?.clips.get("armor_run")?;
    let speed = clip_stride(c) / c.duration;
    (speed.is_finite() && speed > 1.).then_some(speed)
}

/// Clock sample for the verified F4PAPORT steady forward walk. Asset validation
/// happens separately in the optional, exact-reference renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RefSample {
    pub(crate) lower_frame: u16,
    pub(crate) upper_frame: u16,
    pub(crate) fraction: f32,
}
impl RefSample {
    fn native_walk(key: &str, clip: &Clip, lo: usize, hi: usize, u: f32) -> Option<Self> {
        let n = clip.frames.len();
        (key == "armor_walk" && (clip.duration - 1.6).abs() <= 0.0005 && n == 49
            && clip.native_frame.len() == n && clip.native_pilot.len() == n
            && lo <= hi && hi < n && hi - lo <= 1 && (0.0..=1.0).contains(&u))
            .then(|| Self { lower_frame: 315 + lo as u16, upper_frame: 315 + hi as u16, fraction: u })
    }
    fn recorded_edge(key: &str, clip: &Clip, lo: usize, hi: usize, u: f32) -> Option<Self> {
        let (base, count): (u16, usize) = match key {
            "armor_start" => (261, 54),
            "armor_stop" => (387, 66),
            _ => return None,
        };
        (clip.frames.len()==count && clip.native_frame.len()==count
            && (clip.duration - (count - 1) as f32 / 30.).abs() <= 0.0005
            && lo<=hi && hi<count && hi-lo<=1 && (0.0..=1.0).contains(&u))
            .then(|| Self { lower_frame:base+lo as u16, upper_frame:base+hi as u16, fraction:u })
    }
    fn blend(left: Option<Self>, right: Option<Self>, weight: f32) -> Option<Self> {
        if weight == 0.0 { left }
        else if weight == 1.0 { right }
        else { None }
    }
}

#[derive(Clone, Default)]
pub(crate) struct PosePair {
    source:Option<std::sync::Arc<SourcePairs>>,
    object: Vec<Pose>,
    pilot: Vec<Pose>,
    native_frame: Vec<Pose>,
    armor_local:Option<[armor_local13::Local;armor_local13::WIDTH]>,
    native_pilot: Vec<Pose>,
    native_thigh_lock: f32,
    pub(crate) worn_head: Transform,
    pub(crate) walk_sample: Option<RefSample>,
    pub(crate) authored_sample: Option<RefSample>,
    pub(crate) approved_fit: bool,
    pub(crate) motion_clip: Option<&'static str>,
    pub(crate) landing_trace_tick: Option<u16>,
}
impl PosePair {
    // Copy the actual controller-selected (possibly blended) owner lane, not
    // a re-sample guessed from wall time. Source admission verifies its order.
    pub(crate) fn is_selected_source(&self,expected:&std::sync::Arc<SourcePairs>)->bool {
        self.source.as_ref().is_some_and(|x|std::sync::Arc::ptr_eq(x,expected))
    }

    pub(crate) fn source_native_lane(&self) -> impl Iterator<Item=([f32;3],[f32;4])> + '_ {
        self.native_frame.iter().map(|p|(p.0,p.1))
    }

    // 01: keep the admitted source and every non-action channel intact.
    pub(crate) fn action_joint_names(&self) -> Option<&[String]> {
        Some(self.source.as_ref()?.0.native_bones.as_slice())
    }

    pub(crate) fn with_action_lane(&self, lane: &[([f32; 3], [f32; 4])]) -> Option<Self> {
        if self.action_joint_names()?.len() != 64 || self.native_frame.len() != 64
            || lane.len() != 64 || !lane.iter().all(|&(t, q)| Pose(t, q).valid())
        {
            return None;
        }
        let mut result = self.clone();
        for (out, &(t, q)) in result.native_frame.iter_mut().zip(lane) {
            *out = Pose(t, q);
        }
        Some(result)
    }

    fn same_render_pose(&self, rhs: &Self) -> bool {
        let same = |a: &[Pose], b: &[Pose]| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.0 == b.0 && a.1 == b.1)
        };
        same(&self.object, &rhs.object) && same(&self.pilot, &rhs.pilot)
            && same(&self.native_frame, &rhs.native_frame) && same(&self.native_pilot, &rhs.native_pilot)
            && self.armor_local==rhs.armor_local
            && self.native_thigh_lock == rhs.native_thigh_lock
    }

    fn key(c: &Clip, i: usize) -> Self {
        Self {
            source:None,
            object: c.frames[i].clone(), pilot: c.pilot_preview[i].clone(),
            native_frame: c.native_frame.get(i).cloned().unwrap_or_default(),
            armor_local:c.armor_local.get(i).copied(),
            native_pilot: c.native_pilot.get(i).cloned().unwrap_or_default(),
            native_thigh_lock: c.native_thigh_lock,
            worn_head: Transform::IDENTITY,
            walk_sample: None,
            authored_sample: None,
            approved_fit: false,
            motion_clip: None,
            landing_trace_tick: None,
        }
    }
    fn blend(&self, rhs: &Self, u: f32) -> Self {
        let mix = |a: &[Pose], b: &[Pose]| a.iter().zip(b).map(|(x,y)| x.mix(*y,u)).collect();
        Self {
            source:self.source.clone().or_else(||rhs.source.clone()),
            object: mix(&self.object,&rhs.object), pilot: mix(&self.pilot,&rhs.pilot),
            native_frame: mix(&self.native_frame,&rhs.native_frame),
            armor_local:self.armor_local.zip(rhs.armor_local).map(|(a,b)|
                std::array::from_fn(|i|a[i].blend(b[i],u))),
            native_pilot: mix(&self.native_pilot,&rhs.native_pilot),
            native_thigh_lock: self.native_thigh_lock + (rhs.native_thigh_lock - self.native_thigh_lock) * u,
            worn_head: crate::player_body::f4pa_head::blend(self.worn_head, rhs.worn_head, u),
            walk_sample: RefSample::blend(self.walk_sample, rhs.walk_sample, u),
            authored_sample: RefSample::blend(self.authored_sample, rhs.authored_sample, u),
            approved_fit: self.approved_fit || rhs.approved_fit,
            motion_clip: if u < 0.5 { self.motion_clip } else { rhs.motion_clip },
            landing_trace_tick: None,
        }
    }
    pub(crate) fn pilot(&self, native: bool, mut apply: impl FnMut(&str,&mut dyn FnMut(&mut Transform))) {
        let Some(p) = self.source.as_ref().map(|x|&x.0) .or_else(||data()) else { return };
        let (bones,poses) = if native { (&p.native_pilot_bones,&self.native_pilot) } else { (&p.pilot_bones,&self.pilot) };
        for (n,v) in bones.iter().zip(poses) {
            // The capsule already owns the locomotion root; never apply it twice.
            if n != "Bip01" { apply(n,&mut |t| v.apply(t)); }
        }
    }
    fn frame(&self, rig: &crate::object_anims::GroupRig, ts: &mut Query<(&mut Transform,Option<&mut Visibility>)>) {
        let Some(p) = self.source.as_ref().map(|x|&x.0) .or_else(||data()) else { return };
        for (n,v) in p.bones.iter().zip(&self.object) {
            if let Some(e) = rig.node(n) {
                if let Ok((mut t,_)) = ts.get_mut(e) { v.apply(&mut t); }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Gait { #[default] Idle, Walk, Run, Sprint, CrouchIdle, CrouchWalk, Jump, Fall, Land, HardLand, WalkStart, WalkStop, CrouchIn, CrouchOut }
impl Gait {
    fn name(self) -> &'static str {
        match self {
            Self::Idle=>"armor_idle",Self::Walk=>"armor_walk",Self::Run=>"armor_run",
            Self::Sprint=>"armor_sprint",Self::CrouchIdle=>"crouch_idle",Self::CrouchWalk=>"crouch_walk",
            Self::Jump=>"jump_up",Self::Fall=>"fall_loop",Self::Land=>"land",Self::HardLand=>"hard_land",
            Self::WalkStart=>"armor_start",Self::WalkStop=>"armor_stop",
            Self::CrouchIn=>"crouch_in",Self::CrouchOut=>"crouch_out",
        }
    }
    fn looped(self) -> bool { !matches!(self, Self::Jump | Self::Land | Self::HardLand | Self::WalkStart | Self::WalkStop | Self::CrouchIn | Self::CrouchOut) }
    fn crouched(self) -> bool { matches!(self, Self::CrouchIdle | Self::CrouchWalk) }
    fn transition(self) -> bool { matches!(self, Self::WalkStart | Self::WalkStop | Self::CrouchIn | Self::CrouchOut) }
    fn air(self) -> bool { matches!(self, Self::Jump | Self::Fall) }
    fn landing(self) -> bool { matches!(self, Self::Land | Self::HardLand) }
    fn distance_phase(self) -> bool { matches!(self, Self::Walk | Self::Run | Self::Sprint | Self::CrouchWalk) }
}

// NVForever fallback, not a verified numeric threshold from Fallout 4.
fn touchdown_gait(speed: Option<f32>, has_hard_land: bool) -> Gait {
    if has_hard_land && speed.is_some_and(|v| v.is_finite() && v >= nvf_play::inertia::LANDING_HARD_SPEED) {
        Gait::HardLand
    } else {
        Gait::Land
    }
}

// Keep the initial compression, then allow a moving player to leave ordinary land.
const LAND_WALK_HANDOFF: f32 = 0.35;
// Native MT/JumpRunLand, jumpEndToRun annotation in original seconds.
const LAND_RUN_HANDOFF: f32 = 0.30001;

fn moving_landing(key: &str) -> bool {
    matches!(key, "land_walk" | "land_run")
}

/// Reject relocation spikes rather than making them synthetic steps. Allow
/// normal sprint travel on slow frames; never consume a whole cycle at once.
fn stride_advance(distance: f32, dt: f32, stride: f32) -> f32 {
    if !(dt.is_finite() && dt > 0.0 && stride.is_finite() && stride > 1.0
        && distance.is_finite() && distance >= 0.0 && distance < stride
        && distance <= (1024.0 * dt.min(0.1)).max(24.0)) {
        return 0.0;
    }
    distance / stride
}

/// Presentation only. Compare achieved movement, not a toggle or the FO4
/// root rate. Both thresholds are in retargeted world units/second; use
/// hysteresis to avoid restarting the pair when a speed modifier oscillates.
fn fast_sneak(speed: f32, walking: bool, was_fast: bool) -> bool {
    !walking && speed.is_finite() && speed >= if was_fast { 100.0 } else { 132.0 }
}


// Measured horizontal travel at the shared gait clock, never requested speed.
fn overlay_speed(distance: f32, dt: f32) -> f32 {
    if !(dt.is_finite() && dt > 0.0) { return 0.0; }
    let speed = distance / dt;
    if speed.is_finite() { speed.max(0.0) } else { 0.0 }
}

fn landing_selection(
    gait: Gait, elapsed: f32, duration: f32, touchdown: Option<f32>, has_hard_land: bool, moving: bool,
    incidental: bool,
) -> Option<Gait> {
    if !incidental && (touchdown.is_some() || gait.air()) {
        Some(touchdown_gait(touchdown, has_hard_land))
    } else if gait.landing() && elapsed < duration
        && !(gait == Gait::Land && moving && elapsed >= LAND_WALK_HANDOFF) {
        Some(gait)
    } else {
        None
    }
}

fn ground_selection(
    previous: Gait, desired: Gait, active: bool, forward: bool, reversed: bool,
    has: impl Fn(Gait) -> bool,
) -> Gait {
    use Gait::*;
    let candidate = match (previous, desired) {
        // Interrupt either stationary transition on movement. The capsule
        // has already accepted or rejected the stance in sync_sneak_heights.
        (a, b) if b.distance_phase() && (a.crouched() != b.crouched()
            || matches!(a, CrouchIn | CrouchOut)) => b,
        (CrouchIn, x) if !x.crouched() => CrouchOut,
        (CrouchOut, x) if x.crouched() => CrouchIn,
        (CrouchIn, _) if active => CrouchIn,
        (CrouchOut, _) if active => CrouchOut,
        (CrouchIn | CrouchOut, _) => desired,
        (x, y) if x.crouched() && !y.crouched() => CrouchOut,
        (x, y) if !x.crouched() && y.crouched() => CrouchIn,
        (WalkStart, Walk) if active && forward && !reversed => WalkStart,
        (WalkStop, Idle) if active => WalkStop,
        (Idle, Walk) if forward => WalkStart,
        (Walk | WalkStart, Idle) => WalkStop,
        _ => desired, // Direct run and sprint, without an unmatched walk donor.
    };
    if has(candidate) { candidate } else { desired }
}

// Keep one phase for both rigs when returning from a transition to a
// travel loop. Compare the entire leg chain, not just ankle orientation.
fn leg_cost(names: &[String], a: &[Pose], b: &[Pose]) -> f32 {
    names.iter().zip(a.iter().zip(b)).filter(|(n, _)|
        ["Thigh", "Calf", "Foot", "Toe0", "Toe1"].iter().any(|x| n.ends_with(*x))
    ).map(|(_, (a, b))| {
        let d = Vec3::from_array(a.0) - Vec3::from_array(b.0);
        let q = Quat::from_array(a.1).dot(Quat::from_array(b.1)).abs().clamp(0., 1.);
        d.length_squared() + 900. * (1. - q)
    }).sum()
}

fn match_leg_phase(d: &Pairs, c: &Clip, from: &PosePair) -> f32 {
    let n = c.frames.len() - 1;
    let best = (0..n).min_by(|&a, &b| {
        let cost = |i: usize| leg_cost(&d.bones, &from.object, &c.frames[i])
            + leg_cost(&d.pilot_bones, &from.pilot, &c.pilot_preview[i]);
        cost(a).total_cmp(&cost(b))
    }).unwrap_or(0);
    best as f32 / n as f32 * c.duration
}

// Sector boundaries in Courier-local (right, forward), not camera space.
const SECTORS: usize = 8;
const WALK_DIRECTIONS: [&str; SECTORS] = [
    "armor_walk", "armor_walk_forwardright", "armor_walk_right", "armor_walk_backwardright",
    "armor_walk_backward", "armor_walk_backwardleft", "armor_walk_left", "armor_walk_forwardleft",
];
const CROUCH_DIRECTIONS: [&str; SECTORS] = [
    "crouch_walk", "crouch_walk_forwardright", "crouch_walk_right", "crouch_walk_backwardright",
    "crouch_walk_backward", "crouch_walk_backwardleft", "crouch_walk_left", "crouch_walk_forwardleft",
];

const READY_RUN: [&str; SECTORS] = [
    "fists_run_forward", "fists_run_forwardright", "fists_run_right", "fists_run_backwardright",
    "fists_run_backward", "fists_run_backwardleft", "fists_run_left", "fists_run_forwardleft",
];
const SNEAK_RUN: [&str; SECTORS] = [
    "crouch_run", "crouch_run_forwardright", "crouch_run_right", "crouch_run_backwardright",
    "crouch_run_backward", "crouch_run_backwardleft", "crouch_run_left", "crouch_run_forwardleft",
];

fn sector(local: Vec2, previous: usize) -> usize {
    use std::f32::consts::{FRAC_PI_4, PI, TAU};
    let angle = local.x.atan2(local.y);
    let old = previous as f32 * FRAC_PI_4;
    let difference = (angle - old + PI).rem_euclid(TAU) - PI;
    // Keep a narrow guard band to avoid restarting at the sector boundary.
    if difference.abs() < (26.5_f32).to_radians() { return previous; }
    ((angle / FRAC_PI_4).round() as i32).rem_euclid(SECTORS as i32) as usize
}

pub(crate) fn local_travel(delta: Vec2, heading: f32) -> Vec2 {
    let (s, c) = heading.sin_cos();
    Vec2::new(c * delta.x - s * delta.y, s * delta.x + c * delta.y)
}

// Camera/controller heading still turns the whole suit in furniture::wear_draw.
// No second step-turn animation is layered on stationary camera motion.
fn movement_clip(gait: Gait, direction: usize) -> &'static str {
    match gait {
        Gait::Walk => WALK_DIRECTIONS[direction],
        Gait::CrouchWalk => CROUCH_DIRECTIONS[direction],
        _ => gait.name(),
    }
}

/// Keep the donor fixed throughout a one-shot even if the keys change.
/// On landing re-evaluate travel, not the takeoff request. MT has no
/// sideways jump recovery here: never play a forward one over a strafe.
#[allow(clippy::too_many_arguments)]
fn native_motion_key(
    gait: Gait, direction: usize, ready_fists: bool, fast: bool,
    advancing: bool, walk: bool, previous: Gait, prev_key: &'static str, touchdown: bool,
    has: impl Fn(&str) -> bool,
) -> &'static str {
    let ordinary = movement_clip(gait, direction);
    let candidate = match gait {
        Gait::Run if ready_fists => READY_RUN[direction],
        Gait::CrouchWalk if fast => SNEAK_RUN[direction],
        Gait::Jump | Gait::Fall | Gait::Land if previous == gait && !touchdown => prev_key,
        Gait::Jump if advancing => if walk { "jump_walk" } else { "jump_run" },
        Gait::Fall if previous == Gait::Jump => match prev_key {
            "jump_walk" => "fall_walk",
            "jump_run" => "fall_run",
            _ => ordinary,
        },
        Gait::Fall if advancing => if walk { "fall_walk" } else { "fall_run" },
        Gait::Land if advancing => if walk { "land_walk" } else { "land_run" },
        _ => ordinary,
    };
    if has(candidate) { candidate } else if has(ordinary) { ordinary } else { gait.name() }
}

/// Play cues crossed by the displayed pair, including a loop boundary.
fn playhead_cues(clip: &Clip, key: &str, old: f32, now: f32, looped: bool,
                 step: Option<crate::fo4_port::Cue>, out: &mut MessageWriter<crate::fo4_port::Cue>) {
    use crate::fo4_port::Cue;
    if old == now { return; }
    let mut emit = |at, name: &str| {
        let crossed = if now < old { looped && (at > old || at <= now) }
            else { old < at && at <= now };
        if !crossed { return; }
        let cue = match name {
            "FootRight" => step.map(|cue| match cue {
                Cue::StepRun => Cue::StepRunRight,
                Cue::StepSprint => Cue::StepSprintRight,
                Cue::StepSneak => Cue::StepSneakRight,
                _ => Cue::StepWalkRight,
            }),
            "FootLeft" => step,
            "FootSprintLeft" => step.map(|_| Cue::StepSprint),
            "FootSprintRight" => step.map(|_| Cue::StepSprintRight),
            "PowerArmorHardLanding" => Some(Cue::HardLand),
            "JumpDown" if key == "land" || moving_landing(key) => Some(Cue::Land),
            "JumpUp" if matches!(key, "jump_up" | "jump_walk" | "jump_run") => Some(Cue::Jump),
            "FootUp" if matches!(step, Some(Cue::StepWalk | Cue::StepRun | Cue::StepSneak)) => Some(Cue::FootUp),
            "SoundPlay.WPNHandPowerArmorAttackA" if key.starts_with("fists_attack_") => Some(Cue::FistsAttackA),
            "SoundPlay.WPNHandPowerArmorAttackB" if key.starts_with("fists_attack_") => Some(Cue::FistsAttackB),
            "SoundPlay.WPNHandPowerArmorAttackC" if key.starts_with("fists_attack_") => Some(Cue::FistsAttackC),
            "SoundPlay.WPNHandPowerArmorAttackD" if key.starts_with("fists_attack_") => Some(Cue::FistsAttackD),
            "SoundPlay.WPNUnarmedDraw" => Some(Cue::FistsDraw),
            "SoundPlay.WPNUnarmedSheathe" => Some(Cue::FistsHolster),
            "weaponSwing" => Some(Cue::FistsSwing),
            _ => None,
        };
        if let Some(cue) = cue {
            if crate::fo4_port::trace_sound() {
                info!("F4PAPORT MARKER clip={key} native={at:.7} from={old:.7} to={now:.7} marker={name} cue={cue:?}");
            }
            out.write(cue);
        }
    };
    if !clip.audio_keys.is_empty() {
        let mut last = None;
        for (at,name) in &clip.audio_keys {
            if last != Some((*at,name.as_str())) { emit(*at,name); }
            last = Some((*at,name.as_str()));
        }
        return;
    }
    // Marker times directly verified in these donors; old prepared packages
    // do not carry annotations. Leave unknown legacy clips silent.
    let marks: &[(f32, &str)] = match key {
        "armor_walk" => &[(0.53334,"FootRight"),(1.33334,"FootLeft")],
        "armor_run" => &[(0.33334,"FootRight"),(0.83334,"FootLeft")],
        "armor_sprint" => &[(0.30001,"FootSprintRight"),(0.73334,"FootSprintLeft")],
        "land" => &[(0.10001,"JumpDown")],
        "hard_land" => &[(0.03334,"PowerArmorHardLanding")],
        "fists_draw" => &[(0.03334,"SoundPlay.WPNUnarmedDraw")],
        "fists_holster" => &[(0.03334,"SoundPlay.WPNUnarmedSheathe")],
        "fists_attack_standing_a" => &[(0.33334,"weaponSwing")],
        _ => &[],
    };
    for &(at,name) in marks { emit(at,name); }
}

// Ordinary /2 touchdown only. The planted result is the first idle pose,
// not an invitation to rotate both feet into an unrelated default stance.
// Keep this below fists; it never authors Ready, hits, jump, or heavy impact.
struct LandedIdle {
    stance: PosePair,
    idle: PosePair,
}

fn keep_landing_stance(previous: Gait, next: Gait, moving: bool, distance: f32) -> bool {
    previous == Gait::Land && next == Gait::Idle && !moving && distance <= 0.001
}

fn planted_frame_bone(name: &str) -> bool {
    matches!(name,"pelvis"|"pelvis_armor") || name.starts_with("lleg_") || name.starts_with("rleg_")
}

impl LandedIdle {
    fn apply(&self, d: &Pairs, target: &mut PosePair) {
        // Current source draws both mechanical surface and pilot from native_frame.
        // Leave the concealed stock player and provenance/phase stamps alone.
        for (((name,p),base),stance) in d.native_bones.iter().zip(&mut target.native_frame)
                .zip(&self.idle.native_frame).zip(&self.stance.native_frame) {
            if planted_frame_bone(name) {
                *p=*stance;
            } else {
                let delta = Quat::from_array(p.1) * Quat::from_array(base.1).inverse();
                p.0=(Vec3::from_array(stance.0)+(Vec3::from_array(p.0)-Vec3::from_array(base.0))).to_array();
                p.1=(delta*Quat::from_array(stance.1)).normalize().to_array();
            }
        }
    }
}

/// Authoritative post-physics sample; travel is right/forward displacement in
/// game units. An impact names its selected clip only on the triggering update.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WornMotion {
    pub(crate) tick: u32,
    pub(crate) wearer: u32,
    pub(crate) frame: u32,
    pub(crate) travel: Vec2,
    pub(crate) sneak: bool,
    pub(crate) grounded: bool,
    pub(crate) incidental: bool,
    pub(crate) impact: Option<&'static str>,
    pub(crate) key: &'static str,
    pub(crate) phase: f32,
}

#[derive(Default)]
pub(crate) struct Clock {
    impact: Option<&'static str>,
    source:Option<std::sync::Arc<SourcePairs>>,
    gait: Gait,
    t: f32,
    blend: f32,
    last: Option<PosePair>,
    from: Option<PosePair>,
    started: bool,
    last_intent: Vec2,
    clip_key: Option<&'static str>,
    direction: usize,
    travel_speed: f32,
    startup_trace_elapsed: f32,
    entry_age: f32,
    exit_elapsed: f32,
    exit_from: Option<PosePair>,
    fists: fists::Fists,
    landing_trace: Option<(u16, f32)>,
    landed_idle: Option<LandedIdle>,
}
impl Clock {
    pub(crate) const EXIT_SETTLE: f32 = 0.23;
    pub(crate) fn source(motion:std::sync::Arc<SourcePairs>)->Self {Self{source:Some(motion),..Self::default()}}
    pub(crate) fn run_cap(&self)->Option<f32> {
        let Some(source)=&self.source else{return normal_run_cap();};
        let c=source.0.clips.get("armor_run")?;
        let speed=clip_stride(c)/c.duration;
        (speed.is_finite() && speed>1.).then_some(speed)
    }
    pub(crate) fn exit_pair(&mut self, dt: f32) -> Option<PosePair> {
        let source=self.source.clone();
        let d = source.as_ref().map(|m|&m.0) .or_else(||data())?;
        let c = &d.clips["armor_idle"];
        let mut at = PosePair::key(c, 0);
        at.source=source.clone();
        at.approved_fit = inner_skin::fit_key(&mut at, "armor_idle", 0);
        if source.is_none(){
            at.worn_head = crate::player_body::f4pa_head::placement("armor_idle", 0, c.frames.len(), c.duration).0;
        }
        if self.exit_from.is_none() { self.exit_from = self.fists.shown().or(self.last.as_ref()).cloned(); }
        let u = (self.exit_elapsed / Self::EXIT_SETTLE).clamp(0.,1.);
        self.exit_elapsed += dt.max(0.);
        let show = self.exit_from.as_ref().map_or_else(|| at.clone(), |from|from.blend(&at,u*u*(3.-2.*u)));
        Some(show)
    }
    pub(crate) fn exit_settled(&self) -> bool { self.exit_elapsed >= Self::EXIT_SETTLE + 0.05 }
    pub(crate) fn exit_observation_elapsed(&self)->f32 {self.exit_elapsed}
    pub(crate) fn fists_status(&self) -> FistsStatus { self.fists.status }

    pub(crate) fn has_jump_marker(&self) -> bool {
        let Some(source) = &self.source else { return false; };
        let selected = self.clip_key.filter(|_| self.gait == Gait::Jump).unwrap_or("jump_up");
        source.0.clips.get(selected).is_some_and(|clip| clip.audio_keys.iter().any(|(_, s)| s == "JumpUp"))
    }

    pub(crate) fn holds_landing_movement(&self) -> bool {
        self.gait == Gait::Land && !self.clip_key.is_some_and(moving_landing)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn motion(&self, tick: u32, wearer: u32, frame: u32, travel: Vec2,
                         sneak: bool, grounded: bool, incidental: bool) -> Option<WornMotion> {
        let d = self.source.as_ref().map(|m| &m.0).or_else(|| data())?;
        let key = self.clip_key.unwrap_or_else(|| self.gait.name());
        let phase = (self.t / d.clips.get(key)?.duration).clamp(0.0, 1.0);
        Some(WornMotion { tick, wearer, frame, travel, sneak, grounded, incidental,
            impact: self.impact, key, phase })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(&mut self, dt: f32, travel: Vec2, intent: Vec2, walk: bool,
                       sprint: bool, crouch: bool, grounded: bool, vertical: f32, touchdown: Option<f32>,
                       incidental: bool,
                       combat: Option<&nvf_play::combat::Combat>, weapon: &nvf_play::combat::WeaponAnim,
                       control: &nvf_play::control::PlayerControl, strike_dt: f32, audio: &mut MessageWriter<crate::fo4_port::Cue>) -> Option<PosePair> {
        let source=self.source.clone();
        let d = source.as_ref().map(|m|&m.0) .or_else(||data())?;
        self.impact = None;
        let touchdown = touchdown.filter(|_| !incidental);
        if !self.started {
            self.started = true;
            // Keep the exact first seated pose even with movement held.
            let c = &d.clips["armor_idle"];
            let mut at = PosePair::key(c, 0);
            at.source=source.clone();
            if inner_skin::intro_frame(&mut at, 0.).is_none() && source.is_some() {return None;}
            if source.is_none(){
            at.worn_head = crate::player_body::f4pa_head::placement("armor_idle", 0, c.frames.len(), c.duration).0;
        }
            self.last = Some(at.clone());
            debug!("F4PAPORT worn sample: armor_idle t=0, seated object and pilot pose");
            if at.worn_head != Transform::IDENTITY {
                info!("F4PAPORT worn head: seated Blender frame 281, delta={:?}, rotation={:?}", at.worn_head.translation, at.worn_head.rotation);
            }
            return Some(at);
        }
        self.entry_age += dt.max(0.);
        let moving = intent.x.abs() + intent.y.abs() > 0.01;
        let distance = travel.length();
        let speed = overlay_speed(distance, dt);
        // A smoothed *measurement* keeps crouch and airborne clip selection
        // stable when a rendered update contains zero or multiple fixed steps.
        let alpha = 1.0 - (-dt.max(0.0) / 0.055).exp();
        let measured = if speed <= 1024.0 && moving { speed } else { 0.0 };
        self.travel_speed += (measured - self.travel_speed) * alpha;
        let direction = if distance > 0.001 { travel } else { intent };
        if direction.length_squared() > 0.000001 {
            self.direction = sector(direction, self.direction);
        }
        let forward = self.direction == 0 && intent.y > 0.01;
        let reversed = intent.dot(self.last_intent) < -0.01;
        // The authored post-close first step is a short prelude, not a stationary
        // pose. Use it only for a real held-forward Walk at the handoff.
        let intro = self.entry_age * 30.;
        if grounded && !incidental && touchdown.is_none() && !self.gait.air() && !self.gait.landing()
            && walk && forward && !sprint && !crouch && !reversed
            && !control.weapon_out && !control.aiming && intro < 8.0
        {
            let c=&d.clips["armor_idle"];
            let mut at=PosePair::key(c,0);
            at.source=source.clone();
            if inner_skin::intro_frame(&mut at,intro.min(7.)).is_some() {
                self.last=Some(at.clone());
                return Some(at);
            }
        }
        let desired = if crouch {
            if moving { Gait::CrouchWalk } else { Gait::CrouchIdle }
        } else if !moving { Gait::Idle }
        else if sprint { Gait::Sprint }
        else if walk { Gait::Walk }
        else { Gait::Run };
        let previous = self.gait;
        let prev_key = self.clip_key.unwrap_or_else(|| previous.name());
        let duration = d.clips[prev_key].duration;
        let duration = if prev_key == "land_run" && moving {
            duration.min(LAND_RUN_HANDOFF)
        } else { duration };
        // During a passive descent inside the capsule step envelope continue
        // the current stride. No Fall -> Land fallback after the seam either.
        let gait = if !grounded && !incidental {
            if previous == Gait::Fall || vertical <= 0. { Gait::Fall } else { Gait::Jump }
        } else if let Some(landing) = landing_selection(
            previous, self.t, duration, touchdown, d.clips.contains_key("hard_land"), moving, incidental,
        ) {
            if !incidental && (touchdown.is_some() || previous.air()) {
                self.impact = Some(landing.name());
                info!("F4PAPORT touchdown: speed {:?} units/s, clip {}", touchdown, landing.name());
            }
            landing
        } else {
            let previous = if previous == Gait::Walk && prev_key != previous.name() && desired == Gait::Idle {
                Gait::Idle // No forward walk-stop on a strafe or backward cycle.
            } else { previous };
            ground_selection(previous, desired, self.t < duration, forward, reversed,
                |g| d.clips.contains_key(g.name()))
        };
        self.last_intent = intent;
        let ready_fists = control.weapon_out && combat.is_some_and(|c|
            c.fists_id().is_some() && c.fists_id() == c.player_weapon());
        let fast = fast_sneak(self.travel_speed, walk, prev_key.starts_with("crouch_run"));
        let advancing = forward && !crouch && self.travel_speed > 1.0;
        let key = native_motion_key(gait, self.direction, ready_fists, fast,
            advancing, walk, previous, prev_key, touchdown.is_some(), |name| d.clips.contains_key(name));
        let c = &d.clips[key];
        let changed = gait != previous || key != prev_key || (grounded && touchdown.is_some());
        let old_t = self.t;
        if changed {
            info!("F4PAPORT shared gait: {:?} ({})",gait,key);
            // The first impact compression is within the usual 180 ms
            // locomotion blend. Do not blend the heavy impact under freefall.
            self.from = if gait == Gait::HardLand { None } else { self.last.clone() };
            self.landed_idle = if source.is_some() && prev_key == "land" && keep_landing_stance(previous,gait,moving,distance) {
                self.last.as_ref().filter(|p|p.approved_fit).and_then(|stance|{
                    let mut idle=PosePair::key(c,0);
                    idle.source=source.clone();
                    inner_skin::fit_key(&mut idle,key,0).then(||LandedIdle{stance:stance.clone(),idle})
                })
            }else{None};
            self.t = if gait.distance_phase() && (previous.transition() || previous == Gait::Land
                || previous.crouched() != gait.crouched()
                || (previous.distance_phase() && prev_key != key && (previous == gait || key != gait.name()))) {
                self.from.as_ref().map_or(0., |from| match_leg_phase(d, c, from))
            } else { 0. };
            self.blend = 0.;
            self.gait = gait;
            self.clip_key = Some(key);
        } else {
            let stride = clip_stride(c);
            let dt = if gait.distance_phase() && stride > 1. {
                stride_advance(distance, dt, stride) * c.duration
            } else { dt };
            self.t += dt;
            self.t = if gait.looped() { self.t.rem_euclid(c.duration) } else { self.t.min(c.duration) };
        }
        self.startup_trace_elapsed += dt;
        if self.startup_trace_elapsed <= 0.4 || changed {
            debug!("F4PAPORT worn sample: clip={key}, t={:.4}, distance={distance:.3}, changed={changed}", self.t);
        }
        let index = self.t/c.duration*(c.frames.len()-1) as f32;
        let a = (index.floor() as usize).min(c.frames.len()-1);
        let b = (a+1).min(c.frames.len()-1);
        let mut at = PosePair::key(c, a);
        let mut next = PosePair::key(c, b);
        at.source=source.clone();
        next.source=source.clone();
        at.approved_fit = inner_skin::fit_key(&mut at,key,a);
        next.approved_fit = inner_skin::fit_key(&mut next,key,b);
        at.motion_clip = Some(key);
        next.motion_clip = Some(key);
        let (head, frame) = if source.is_some(){(Transform::IDENTITY,0)}else{
            crate::player_body::f4pa_head::placement(key, a, c.frames.len(), c.duration)
        };
        at.worn_head = head;
        if source.is_none(){
            next.worn_head = crate::player_body::f4pa_head::placement(key, b, c.frames.len(), c.duration).0;
        }
        if changed && frame != 0 {
            debug!("F4PAPORT worn head: clip={key}, sample={a}, Blender frame={frame}, delta={:?}, rotation={:?}", head.translation, head.rotation);
        }
        let mut shown = at.blend(&next,index.fract());
        shown.walk_sample = RefSample::native_walk(key, c, a, b, index.fract());
        if shown.approved_fit {
            shown.authored_sample = RefSample::recorded_edge(key, c, a, b, index.fract());
        }
        if let Some(settled)=&self.landed_idle {
            settled.apply(d,&mut shown);
        }
        let mut blend_weight = 1.;
        if let Some(from) = &self.from {
            let u = (self.blend / 0.18).clamp(0.,1.);
            blend_weight = u*u*(3.-2.*u);
            shown = from.blend(&shown,blend_weight);
            self.blend += dt.max(0.);
            if u >= 1. { self.from = None; }
        }
        self.last = Some(shown.clone());
        let worn_head = shown.worn_head;
        let mut shown = self.fists.step(d,dt,shown,combat,control.weapon_out,control.aiming,weapon.attacks,
            gait,intent,self.direction,self.t/c.duration,speed,grounded || incidental,sprint,crouch,
            if weapon.equip_rate > 0. { weapon.equip_rate } else { 1. },strike_dt,audio);
        shown.worn_head = worn_head;
        shown.source=source.clone();
        let exact = self.last.as_ref().filter(|before| before.same_render_pose(&shown));
        shown.walk_sample = exact.and_then(|p| p.walk_sample);
        shown.authored_sample = exact.and_then(|p| p.authored_sample);
        // Opt-in Local ABI 3 QA, never an animation policy or a camera override.
        static TRACE_LANDING: OnceLock<bool> = OnceLock::new();
        if shown.approved_fit && *TRACE_LANDING.get_or_init(|| {
            std::env::var_os("F4PAPORT_QA_LANDING_TRACE").as_deref() == Some(std::ffi::OsStr::new("1"))
        }) {
            if gait == Gait::Land && (previous != Gait::Land || touchdown.is_some()) {
                self.landing_trace = Some((0, 0.));
            }
            if let Some((tick, age)) = self.landing_trace {
                shown.landing_trace_tick = Some(tick);
                let donor_root_sample = c.root_motion_floor.get(a);
                info!("F4PAPORT LANDTRACE tick={tick} clock dt={dt:.7} age={age:.6} grounded={grounded} vertical={vertical:.4} touchdown={touchdown:?} hold={} prev={prev_key}@{old_t:.6} clip={key}@{:.6} index={index:.6} blend={blend_weight:.6} intent={intent:?} travel={travel:?} donor_root_sample={donor_root_sample:?} thigh_lock={:.3} walk={:?}",
                    grounded && self.holds_landing_movement(), self.t, shown.native_thigh_lock, shown.walk_sample);
                let next_age = age + dt.max(0.);
                self.landing_trace = (tick < 239 && next_age < 1.40 && grounded).then_some((tick+1, next_age));
            }
        }
        // A guard clip cannot own a landing marker. Keep physical contact
        // (not the provisional airborne step) as the footfall gate.
        if gait == Gait::Jump || gait.landing() || !self.fists.has_audio_clip() || (grounded && distance > 0.001) {
            use crate::fo4_port::Cue;
            let step = (grounded && distance > 0.001 && (gait.distance_phase()
                || matches!(gait, Gait::WalkStart | Gait::WalkStop) || moving_landing(key))).then_some(match gait {
                Gait::Sprint => Cue::StepSprint,
                Gait::Run => Cue::StepRun,
                Gait::Land if key == "land_run" => Cue::StepRun,
                Gait::CrouchWalk => Cue::StepSneak,
                _ => Cue::StepWalk,
            });
            let old = if !changed { old_t } else if self.t == 0. { -f32::EPSILON } else { self.t };
            playhead_cues(c,key,old,self.t,gait.looped(),step,audio);
        }
        Some(shown)
    }
}

pub(crate) fn draw(
    state: Res<crate::furniture::PlayerUse>,
    rigs: Query<(Entity, &crate::object_anims::GroupRig), With<crate::furniture::frames::Managed>>,
    mut ts: Query<(&mut Transform,Option<&mut Visibility>)>,
) {
    let Some((id,_,_,_,_,phase)) = state.wear_draw() else { return };
    let Some(at) = state.frame_pose() else { return };
    let Some((entity,rig))=rigs.iter().find(|(_,r)|r.form_id==id) else {return};
    if let Ok((mut root,_))=ts.get_mut(entity) { *root=at.render(); }
    if let Some(pose)=phase { pose.frame(rig,&mut ts); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_travel_sectors() {
        use std::f32::consts::FRAC_PI_2;
        assert!(local_travel(Vec2::X, FRAC_PI_2).abs_diff_eq(Vec2::Y, 1e-6));
        assert!(local_travel(-Vec2::Y, FRAC_PI_2).abs_diff_eq(Vec2::X, 1e-6));
        for (n, (right, forward)) in [(0.,1.),(1.,1.),(1.,0.),(1.,-1.),(0.,-1.),(-1.,-1.),(-1.,0.),(-1.,1.)].into_iter().enumerate() {
            assert_eq!(sector(Vec2::new(right, forward), 0), n);
        }
        let v = |a: f32| Vec2::new(a.to_radians().sin(), a.to_radians().cos());
        assert_eq!(sector(v(24.), 0), 0);
        assert_eq!(sector(v(28.), 0), 1);
        assert_eq!(sector(v(21.), 1), 1);
    }

    #[test]
    fn ready_run_and_sneak_resolve_actual_sector_without_changing_relaxed_route() {
        let select = |gait, d, raised, fast| native_motion_key(
            gait, d, raised, fast, false, false, Gait::Idle, "armor_idle", false, |_| true,
        );
        for d in 0..SECTORS {
            assert_eq!(select(Gait::Run, d, false, false), "armor_run");
            assert_eq!(select(Gait::Run, d, true, false), READY_RUN[d]);
            assert_eq!(select(Gait::CrouchWalk, d, false, true), SNEAK_RUN[d]);
            assert_eq!(select(Gait::CrouchWalk, d, true, false), CROUCH_DIRECTIONS[d]);
            assert_eq!(select(Gait::Sprint, d, true, false), "armor_sprint");
            assert_eq!(native_motion_key(Gait::CrouchWalk,d,false,true,false,false,
                Gait::CrouchWalk,"crouch_walk",false,|k| !k.starts_with("crouch_run")), CROUCH_DIRECTIONS[d]);
        }
        assert!(fast_sneak(156.0, false, false));
        assert!(!fast_sneak(156.0, true, true));
        assert!(!fast_sneak(118.0, false, false));
        assert!(fast_sneak(118.0, false, true));
        assert!(!fast_sneak(45.0, false, true));
        assert!(!fast_sneak(f32::NAN, false, true));
    }

    #[test]
    fn travel_recovers_through_native_one_shots_without_rearming() {
        use Gait::*;
        for (walk, takeoff, air, contact) in [(true, "jump_walk", "fall_walk", "land_walk"),
                                               (false, "jump_run", "fall_run", "land_run")] {
            let pick = |g, adv, prev, key, landed| native_motion_key(
                g, 0, false, false, adv, walk, prev, key, landed, |_| true);
            assert_eq!(pick(Jump, true, Walk, "armor_walk", false), takeoff);
            assert_eq!(pick(Jump, false, Jump, takeoff, false), takeoff);
            assert_eq!(pick(Fall, false, Jump, takeoff, false), air);
            assert_eq!(pick(Land, true, Fall, air, true), contact);
            assert_eq!(pick(Land, false, Land, contact, false), contact);
            assert_eq!(pick(Land, false, Fall, air, true), "land");
            assert_eq!(pick(HardLand, true, Fall, air, true), "hard_land");
            assert!(moving_landing(contact));
            assert!(!moving_landing("land"));
            assert_eq!(native_motion_key(Land,0,false,false,true,walk,Fall,air,true,
                |k| k == "land"), "land");
        }
        assert_eq!(landing_selection(Land,0.299, LAND_RUN_HANDOFF, None,true,true,false),Some(Land));
        assert_eq!(landing_selection(Land,0.301, LAND_RUN_HANDOFF, None,true,true,false),None);
    }

    #[test]
    fn distance_phase_preserves_low_fps_travel_but_rejects_warps() {
        for fps in [15, 30, 60, 144] {
            let dt = 1.0 / fps as f32;
            let progress: f32 = (0..fps).map(|_| stride_advance(495.0 * dt, dt, 397.0)).sum();
            assert!((progress - 495.0/397.0).abs() < 1e-5);
        }
        for distance in [f32::NAN, f32::INFINITY, -1., 500., 2048.] {
            assert_eq!(stride_advance(distance, 1.0/60.0, 287.0), 0.);
        }
        assert_eq!(stride_advance(12., 0., 287.), 0.);
    }

    #[test]
    fn stationary_camera_facing_does_not_pick_body_turns() {
        for direction in 0..SECTORS {
            assert_eq!(movement_clip(Gait::Idle, direction), "armor_idle");
            assert_eq!(movement_clip(Gait::CrouchIdle, direction), "crouch_idle");
            assert_eq!(movement_clip(Gait::Walk, direction), WALK_DIRECTIONS[direction]);
            assert_eq!(movement_clip(Gait::CrouchWalk, direction), CROUCH_DIRECTIONS[direction]);
        }
        assert_eq!(movement_clip(Gait::Jump, 3), "jump_up");
        assert_eq!(movement_clip(Gait::Land, 5), "land");
    }

    #[test]
    fn ground_transitions_are_one_shots_and_interruptible() {
        use Gait::*;
        let pick = |a, b, running, forward, reversed| ground_selection(a, b, running, forward, reversed, |_| true);
        assert_eq!(pick(Idle, Walk, false, true, false), WalkStart);
        assert_eq!(pick(WalkStart, Walk, true, true, false), WalkStart);
        assert_eq!(pick(WalkStart, Walk, false, true, false), Walk);
        assert_eq!(pick(WalkStart, Idle, true, false, false), WalkStop);
        assert_eq!(pick(WalkStart, Walk, true, false, true), Walk);
        assert_eq!(pick(WalkStop, Walk, true, true, false), Walk);
        assert_eq!(pick(WalkStop, Idle, false, false, false), Idle);
        assert_eq!(pick(Walk, CrouchWalk, false, true, false), CrouchWalk);
        assert_eq!(pick(CrouchWalk, Run, true, true, false), Run);
        assert_eq!(pick(CrouchOut, CrouchWalk, true, false, true), CrouchWalk);
        assert_eq!(pick(CrouchIn, CrouchWalk, true, true, false), CrouchWalk);
        assert_eq!(pick(Idle, CrouchIdle, false, false, false), CrouchIn);
        assert_eq!(pick(CrouchIdle, Idle, false, false, false), CrouchOut);
        assert_eq!(pick(CrouchIn, Walk, true, true, false), Walk);
        assert_eq!(pick(CrouchOut, CrouchIdle, true, false, false), CrouchIn);
        assert_eq!(pick(CrouchIn, CrouchWalk, false, true, false), CrouchWalk);
        assert_eq!(pick(CrouchOut, Sprint, false, true, false), Sprint);
        assert_eq!(pick(Idle, Sprint, false, true, false), Sprint);
        assert_eq!(pick(Idle, Run, false, true, false), Run);
        assert_eq!(ground_selection(Idle, Walk, false, true, false, |g| g == Walk), Walk);
    }

    #[test]
    fn overlay_takes_attained_speed_and_stays_finite() {
        assert_eq!(overlay_speed(5.0, 0.25), 20.0);
        assert_eq!(overlay_speed(0.0, 0.01), 0.0);
        for dt in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            assert_eq!(overlay_speed(5.0, dt), 0.0);
        }
        for distance in [-1.0, f32::NAN, f32::INFINITY, f32::MAX] {
            assert_eq!(overlay_speed(distance, 0.01), 0.0);
        }
    }

    #[test]
    fn passive_contacts_cannot_start_either_landing_path() {
        for gait in [Gait::Fall, Gait::Jump, Gait::Walk] {
            for speed in [None, Some(150.)] {
                assert_eq!(landing_selection(gait, 0., 1., speed, true, true, true), None);
            }
        }
        assert_eq!(landing_selection(Gait::Land, 0.2, 0.97, None, true, true, true), Some(Gait::Land));
    }

    #[test]
    fn normal_jumps_and_short_drops_keep_the_ordinary_landing() {
        for (air, speed) in [(Gait::Jump, 291.), (Gait::Fall, 291.), (Gait::Fall, 523.)] {
            assert_eq!(landing_selection(air, 0., 1., Some(speed), true, false, false), Some(Gait::Land));
        }
        assert_eq!(landing_selection(Gait::Fall, 0., 1., None, true, false, false), Some(Gait::Land));
    }

    #[test]
    fn ordinary_landing_recovers_early_only_with_movement_input() {
        let h = LAND_WALK_HANDOFF;
        assert_eq!(landing_selection(Gait::Land, h - 0.01, 0.97, None, true, true, false), Some(Gait::Land));
        assert_eq!(landing_selection(Gait::Land, h, 0.97, None, true, true, false), None);
        assert_eq!(landing_selection(Gait::Land, h, 0.97, None, true, false, false), Some(Gait::Land));
        assert_eq!(landing_selection(Gait::Land, 0.97, 0.97, None, true, false, false), None);
        assert_eq!(landing_selection(Gait::HardLand, h, 1.23, None, true, true, false), Some(Gait::HardLand));
        assert_eq!(landing_selection(Gait::Land, h, 0.97, Some(290.), true, true, false), Some(Gait::Land));
    }

    #[test]
    fn hard_landing_uses_its_own_duration_and_rearms_on_a_new_touchdown() {
        assert_eq!(touchdown_gait(Some(899.99), true), Gait::Land);
        assert_eq!(touchdown_gait(Some(900.), true), Gait::HardLand);
        assert_eq!(touchdown_gait(Some(900.01), true), Gait::HardLand);
        assert_eq!(touchdown_gait(Some(1200.), false), Gait::Land);
        assert_eq!(touchdown_gait(Some(f32::NAN), true), Gait::Land);
        assert_eq!(landing_selection(Gait::Idle, 0., 1., Some(1200.), true, false, false), Some(Gait::HardLand));
        assert_eq!(landing_selection(Gait::HardLand, 1.1, 1.23, None, true, false, false), Some(Gait::HardLand));
        assert_eq!(landing_selection(Gait::HardLand, 1.23, 1.23, None, true, false, false), None);
        assert_eq!(landing_selection(Gait::HardLand, 1.23, 1.23, Some(291.), true, false, false), Some(Gait::Land));
        assert_eq!(landing_selection(Gait::Idle, 1.5, 1.5, None, true, false, false), None);
    }
}
