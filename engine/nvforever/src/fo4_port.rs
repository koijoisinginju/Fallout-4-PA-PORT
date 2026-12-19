//! Original T-45 transitions and optional worn effects, read from the user's FO4 archive.
use bevy::prelude::*;
use bevy::audio::AudioSinkPlayback;
use nvf_play::{audio_out::SoundCategory, sfx::PcmSound};
use std::{collections::HashMap, fs::File, io::{Read, Seek, SeekFrom, Write}, path::{Path, PathBuf}, process::{Command, Stdio}, sync::OnceLock};

const ENTER: &str = "sound/fx/npc/human/powerarmor/npc_human_powerarmor_enter_01.xwm";
const EXIT: &str = "sound/fx/npc/human/powerarmor/npc_human_powerarmor_exit_01.xwm";
const MAX_FILE: usize = 8 * 1024 * 1024;
static ACTIVE: OnceLock<Option<(PathBuf, PathBuf)>> = OnceLock::new();

/// Resolve the profile's exact validated package once, before the world is opened.
pub(crate) fn configure() -> Result<(), String> {
    let pair = fnv_install::EngineHome::user()
        .map(|home| fnv_install::fo4_port::active(&home.root))
        .transpose()?
        .flatten();
    ACTIVE.set(pair).map_err(|_| "F4PAPORT was already configured".to_owned())
}

pub(crate) fn active() -> Option<&'static (PathBuf, PathBuf)> {
    ACTIVE.get().and_then(Option::as_ref)
}

/// Only constructed for an admitted /2 renderer. This is not an activation token.
/// Missing audio must never opt a /2 player into legacy assets or another install.
#[derive(Resource)]
pub(crate) struct SourceAudio(Option<PathBuf>);

impl SourceAudio {
    pub(crate) fn admitted(home: &Path) -> Self {
        Self(fnv_install::fo4_port::root(home).filter(|p| p.is_absolute()))
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Cue {
    Enter, Exit, StepRun, StepRunRight, StepSneak, StepSneakRight,
    // The first member of each pool also names the event or role.
    StepWalk, StepWalkRight, GrassL, GrassR, WaterL,
    WaterR, NearL, NearR, StepSprint, StepSprintRight,
    WaterSprintL, WaterSprintR, NearSprintL, NearSprintR, FootUp,
    Jump, JumpNear, JumpWaterLo, JumpWaterHi, Land,
    LandNear, LandMetal, LandWater, HardLand, HardLandShock,
    HardLandBody, HardLandConcrete, HardLandWood, HardLandWater, HardLandDirt,
    HardLandMetal, FistsDraw, FistsHolster, FistsSwing, FleshImpact,
    SolidImpact, FistsAttackA, FistsAttackB, FistsAttackC, FistsAttackD,
    Variation(u8),
}

// Installed descriptors, one entry per distinct BA2 member. Run and walk
// share their world and listener pools; sprint uses the run world bank.
const BANK: &[(Cue, &str)] = &[
    (Cue::Enter, ENTER), (Cue::Exit, EXIT),
    (Cue::StepWalk, "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_01.xwm"),
    (Cue::Variation(1), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_02.xwm"),
    (Cue::Variation(2), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_03.xwm"),
    (Cue::StepWalkRight, "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_04.xwm"),
    (Cue::Variation(3), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_05.xwm"),
    (Cue::Variation(4), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_06.xwm"),
    (Cue::GrassL, "sound/fx/fst/armorpower/fst_armorpower_grass_walk_3rd_01.xwm"),
    (Cue::Variation(5), "sound/fx/fst/armorpower/fst_armorpower_grass_walk_3rd_02.xwm"),
    (Cue::GrassR, "sound/fx/fst/armorpower/fst_armorpower_grass_walk_3rd_03.xwm"),
    (Cue::Variation(6), "sound/fx/fst/armorpower/fst_armorpower_grass_walk_3rd_04.xwm"),
    (Cue::WaterL, "sound/fx/fst/armorpower/water/fst_armorpower_water_walk_3rd_01.xwm"),
    (Cue::Variation(7), "sound/fx/fst/armorpower/water/fst_armorpower_water_walk_3rd_02.xwm"),
    (Cue::Variation(8), "sound/fx/fst/armorpower/water/fst_armorpower_water_walk_3rd_03.xwm"),
    (Cue::WaterR, "sound/fx/fst/armorpower/water/fst_armorpower_water_walk_3rd_04.xwm"),
    (Cue::Variation(9), "sound/fx/fst/armorpower/water/fst_armorpower_water_walk_3rd_05.xwm"),
    (Cue::Variation(10), "sound/fx/fst/armorpower/water/fst_armorpower_water_walk_3rd_06.xwm"),
    (Cue::NearL, "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_1st_01.xwm"),
    (Cue::Variation(11), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_1st_03.xwm"),
    (Cue::NearR, "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_1st_02.xwm"),
    (Cue::Variation(12), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_1st_04.xwm"),
    (Cue::StepSprint, "sound/fx/fst/armorpower/fst_armorpower_dirt_run_3rd_01.xwm"),
    (Cue::Variation(13), "sound/fx/fst/armorpower/fst_armorpower_dirt_run_3rd_02.xwm"),
    (Cue::Variation(14), "sound/fx/fst/armorpower/fst_armorpower_dirt_run_3rd_03.xwm"),
    (Cue::StepSprintRight, "sound/fx/fst/armorpower/fst_armorpower_dirt_run_3rd_04.xwm"),
    (Cue::Variation(15), "sound/fx/fst/armorpower/fst_armorpower_dirt_run_3rd_05.xwm"),
    (Cue::Variation(16), "sound/fx/fst/armorpower/fst_armorpower_dirt_run_3rd_06.xwm"),
    (Cue::WaterSprintL, "sound/fx/fst/armorpower/water/fst_armorpower_water_run_3rd_01.xwm"),
    (Cue::Variation(17), "sound/fx/fst/armorpower/water/fst_armorpower_water_run_3rd_02.xwm"),
    (Cue::Variation(18), "sound/fx/fst/armorpower/water/fst_armorpower_water_run_3rd_03.xwm"),
    (Cue::WaterSprintR, "sound/fx/fst/armorpower/water/fst_armorpower_water_run_3rd_04.xwm"),
    (Cue::Variation(19), "sound/fx/fst/armorpower/water/fst_armorpower_water_run_3rd_05.xwm"),
    (Cue::Variation(20), "sound/fx/fst/armorpower/water/fst_armorpower_water_run_3rd_06.xwm"),
    (Cue::NearSprintL, "sound/fx/fst/armorpower/fst_armorpower_dirt_sprint_1st_01.xwm"),
    (Cue::Variation(21), "sound/fx/fst/armorpower/fst_armorpower_dirt_sprint_1st_02.xwm"),
    (Cue::NearSprintR, "sound/fx/fst/armorpower/fst_armorpower_dirt_sprint_1st_03.xwm"),
    (Cue::Variation(22), "sound/fx/fst/armorpower/fst_armorpower_dirt_sprint_1st_04.xwm"),
    (Cue::FootUp, "sound/fx/fst/armorpower/fst_armorpower_dirt_walkup_3rd_01.xwm"),
    (Cue::Variation(23), "sound/fx/fst/armorpower/fst_armorpower_dirt_walkup_3rd_02.xwm"),
    (Cue::Variation(24), "sound/fx/fst/armorpower/fst_armorpower_dirt_walkup_3rd_03.xwm"),
    (Cue::Variation(25), "sound/fx/fst/armorpower/fst_armorpower_dirt_walkup_3rd_04.xwm"),
    (Cue::Jump, "sound/fx/fst/armorpower/fst_armorpower_jumpup_3rd_01.xwm"),
    (Cue::JumpNear, "sound/fx/fst/armorpower/fst_armorpower_jumpup_1stperson_01.xwm"),
    (Cue::Variation(26), "sound/fx/fst/armorpower/fst_armorpower_jumpup_1stperson_02.xwm"),
    (Cue::JumpWaterLo, "sound/fx/fst/armorpower/waterdeep/fst_armorpower_waterdeeplo_jumpup_3rd_01.xwm"),
    (Cue::JumpWaterHi, "sound/fx/fst/armorpower/waterdeep/fst_armorpower_waterdeephi_jumpup_3rd_01.xwm"),
    (Cue::Land, "sound/fx/fst/armorpower/fst_armorpower_dirt_jumpdown_3rd_01.xwm"),
    (Cue::Variation(27), "sound/fx/fst/armorpower/fst_armorpower_dirt_jumpdown_3rd_02.xwm"),
    (Cue::LandNear, "sound/fx/fst/armorpower/fst_armorpower_jumpdown_1stperson_01.xwm"),
    (Cue::Variation(28), "sound/fx/fst/armorpower/fst_armorpower_jumpdown_1stperson_02.xwm"),
    (Cue::LandMetal, "sound/fx/fst/armorpower/fst_armorpower_metal_jumpdown_3rd_01.xwm"),
    (Cue::Variation(29), "sound/fx/fst/armorpower/fst_armorpower_metal_jumpdown_3rd_02.xwm"),
    (Cue::LandWater, "sound/fx/fst/armorpower/water/fst_armorpower_water_jumpdown_3rd_01.xwm"),
    (Cue::Variation(30), "sound/fx/fst/armorpower/water/fst_armorpower_water_jumpdown_3rd_02.xwm"),
    (Cue::HardLand, "sound/fx/fst/armorpower/fst_armorpower_land_2d.xwm"),
    (Cue::HardLandShock, "sound/fx/fst/armorpower/fst_armorpower_land_1st_2d.xwm"),
    (Cue::HardLandBody, "sound/fx/fst/armorpower/fst_armorpower_land_3d.xwm"),
    (Cue::HardLandConcrete, "sound/fx/fst/armorpower/fst_armorpower_land_3d_concrete_01.xwm"),
    (Cue::Variation(31), "sound/fx/fst/armorpower/fst_armorpower_land_3d_concrete_02.xwm"),
    (Cue::Variation(32), "sound/fx/fst/armorpower/fst_armorpower_land_3d_concrete_03.xwm"),
    (Cue::HardLandWood, "sound/fx/fst/armorpower/fst_armorpower_land_3d_wood_01.xwm"),
    (Cue::Variation(33), "sound/fx/fst/armorpower/fst_armorpower_land_3d_wood_02.xwm"),
    (Cue::Variation(34), "sound/fx/fst/armorpower/fst_armorpower_land_3d_wood_03.xwm"),
    (Cue::HardLandWater, "sound/fx/fst/armorpower/fst_armorpower_land_3d_water_01.xwm"),
    (Cue::Variation(35), "sound/fx/fst/armorpower/fst_armorpower_land_3d_water_02.xwm"),
    (Cue::Variation(36), "sound/fx/fst/armorpower/fst_armorpower_land_3d_water_03.xwm"),
    (Cue::HardLandDirt, "sound/fx/fst/armorpower/fst_armorpower_land_3d_dirt_01.xwm"),
    (Cue::Variation(37), "sound/fx/fst/armorpower/fst_armorpower_land_3d_dirt_02.xwm"),
    (Cue::Variation(38), "sound/fx/fst/armorpower/fst_armorpower_land_3d_dirt_03.xwm"),
    (Cue::HardLandMetal, "sound/fx/fst/armorpower/fst_armorpower_land_3d_metal_01.xwm"),
    (Cue::Variation(39), "sound/fx/fst/armorpower/fst_armorpower_land_3d_metal_02.xwm"),
    (Cue::Variation(40), "sound/fx/fst/armorpower/fst_armorpower_land_3d_metal_03.xwm"),
    (Cue::FistsDraw, "sound/fx/wpn/handpowerarmor/wpn_hand_powerarmor_draw_01.wav"),
    (Cue::FistsHolster, "sound/fx/wpn/handpowerarmor/wpn_hand_powerarmor_sheathe_01.wav"),
    (Cue::FistsSwing, "sound/fx/wpn/handpowerarmor/wpn_hand_powerarmor_swing_01.wav"),
    (Cue::Variation(41), "sound/fx/wpn/handpowerarmor/wpn_hand_powerarmor_swing_02.wav"),
    (Cue::FleshImpact, "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_flesh_01.wav"),
    (Cue::Variation(42), "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_flesh_02.wav"),
    (Cue::Variation(43), "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_flesh_03.wav"),
    (Cue::Variation(44), "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_flesh_04.wav"),
    (Cue::SolidImpact, "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_default_01.wav"),
    (Cue::Variation(45), "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_default_02.wav"),
    (Cue::Variation(46), "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_default_03.wav"),
    (Cue::Variation(47), "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_default_04.wav"),
    (Cue::FistsAttackA, "sound/fx/wpn/handpowerarmor/attackab/wpn_hand_powerarmor_attack_a_01.wav"),
    (Cue::Variation(48), "sound/fx/wpn/handpowerarmor/attackab/wpn_hand_powerarmor_attack_a_02.wav"),
    (Cue::FistsAttackB, "sound/fx/wpn/handpowerarmor/attackab/wpn_hand_powerarmor_attack_b_01.wav"),
    (Cue::FistsAttackC, "sound/fx/wpn/handpowerarmor/attackab/wpn_hand_powerarmor_attack_c_01.wav"),
    (Cue::Variation(49), "sound/fx/wpn/handpowerarmor/attackab/wpn_hand_powerarmor_attack_c_02.wav"),
    (Cue::FistsAttackD, "sound/fx/wpn/handpowerarmor/attackab/wpn_hand_powerarmor_attack_d_01.wav"),
];

pub(crate) fn is_t45_frame(path: &str) -> bool {
    path.replace('\\', "/").to_ascii_lowercase().ends_with("/t45stockprobe/t45stockframe.nif")
        || path.replace('\\', "/").eq_ignore_ascii_case("t45stockprobe/t45stockframe.nif")
}

pub(crate) fn cue(group: &str) -> Option<(Cue, f32)> {
    // FO4 furniture-frame sound keys: opening motion starts at 0.33334 s on entry;
    // exit carries its cue at the beginning, before the cuffs pull away.
    if group.eq_ignore_ascii_case("Forward") { Some((Cue::Enter, 1.0 / 3.0)) }
    else if group.eq_ignore_ascii_case("Backward") { Some((Cue::Exit, 0.00001)) }
    else { None }
}

#[derive(Resource, Default)]
pub(crate) struct TransitionSounds(HashMap<Cue, Handle<PcmSound>>);

impl TransitionSounds {
    pub(crate) fn has(&self, cue: Cue) -> bool { self.0.contains_key(&cue) }

    // The two readers must agree before suppressing any vanilla event.
    // Require an available same-side default even if the surface changes.
    pub(crate) fn claims(&self, cue: Cue) -> bool {
        use Cue::*;
        match cue {
            StepWalk | StepSneak | StepRun => self.pick(StepWalk, 0).is_some(),
            StepWalkRight | StepSneakRight | StepRunRight => self.pick(StepWalkRight, 0).is_some(),
            HardLand => self.pick(HardLandConcrete, 0).or_else(|| self.pick(HardLandDirt, 0)).is_some(),
            FistsDraw | FistsHolster => self.has(FistsDraw) && self.has(FistsHolster),
            FleshImpact | SolidImpact => self.pick(FleshImpact, 0).is_some() && self.pick(SolidImpact, 0).is_some(),
            _ => self.pick(cue, 0).is_some(),
        }
    }

    fn pick(&self, role: Cue, seq: usize) -> Option<Cue> {
        use Cue::*;
        let pool: &[Cue] = match role {
            StepWalk => &[StepWalk, Variation(1), Variation(2)],
            StepWalkRight => &[StepWalkRight, Variation(3), Variation(4)],
            GrassL => &[GrassL, Variation(5)],
            GrassR => &[GrassR, Variation(6)],
            WaterL => &[WaterL, Variation(7), Variation(8)],
            WaterR => &[WaterR, Variation(9), Variation(10)],
            NearL => &[NearL, Variation(11)],
            NearR => &[NearR, Variation(12)],
            StepSprint => &[StepSprint, Variation(13), Variation(14)],
            StepSprintRight => &[StepSprintRight, Variation(15), Variation(16)],
            WaterSprintL => &[WaterSprintL, Variation(17), Variation(18)],
            WaterSprintR => &[WaterSprintR, Variation(19), Variation(20)],
            NearSprintL => &[NearSprintL, Variation(21)],
            NearSprintR => &[NearSprintR, Variation(22)],
            FootUp => &[FootUp, Variation(23), Variation(24), Variation(25)],
            JumpNear => &[JumpNear, Variation(26)],
            Land => &[Land, Variation(27)],
            LandNear => &[LandNear, Variation(28)],
            LandMetal => &[LandMetal, Variation(29)],
            LandWater => &[LandWater, Variation(30)],
            HardLandConcrete => &[HardLandConcrete, Variation(31), Variation(32)],
            HardLandWood => &[HardLandWood, Variation(33), Variation(34)],
            HardLandWater => &[HardLandWater, Variation(35), Variation(36)],
            HardLandDirt => &[HardLandDirt, Variation(37), Variation(38)],
            HardLandMetal => &[HardLandMetal, Variation(39), Variation(40)],
            FistsSwing => &[FistsSwing, Variation(41)],
            FleshImpact => &[FleshImpact, Variation(42), Variation(43), Variation(44)],
            SolidImpact => &[SolidImpact, Variation(45), Variation(46), Variation(47)],
            FistsAttackA => &[FistsAttackA, Variation(48)],
            FistsAttackC => &[FistsAttackC, Variation(49)],
            _ => return self.has(role).then_some(role),
        };
        (0..pool.len()).map(|n| pool[(seq % pool.len() + n) % pool.len()])
            .find(|&sample| self.has(sample))
    }

    // FOOT set 00021ADC: world layers are unconditional unless gated by POV;
    // near layers require the first-person branch. FNV provides surface families,
    // not FO4's complete material graph or a separate deep-water gait.
    fn layers(&self, event: Cue, surface: &str, first: bool, seq: usize) -> [Option<Cue>; 3] {
        use Cue::*;
        let pick = |role| self.pick(role, seq);
        let near = |role| if first { pick(role) } else { None };
        let right = matches!(event, StepWalkRight | StepSneakRight | StepRunRight | StepSprintRight);
        let side = |left, other| if right { other } else { left };
        match event {
            StepWalk | StepWalkRight | StepSneak | StepSneakRight | StepRun | StepRunRight => {
                let base = side(StepWalk, StepWalkRight);
                let world = match surface {
                    "Water" => side(WaterL, WaterR),
                    "Grass" => side(GrassL, GrassR),
                    _ => base,
                };
                [pick(world).or_else(|| pick(base)), near(side(NearL, NearR)), None]
            }
            StepSprint | StepSprintRight => {
                let base = side(StepSprint, StepSprintRight);
                let world = if surface == "Water" { side(WaterSprintL, WaterSprintR) } else { base };
                [pick(world).or_else(|| pick(base)), near(side(NearSprintL, NearSprintR)), None]
            }
            // Both FootUp descriptor branches point at the same four files.
            // Never add a second lift when toggling the camera.
            FootUp => [pick(FootUp), None, None],
            Jump => {
                if surface == "Water" {
                    if let (Some(lo), Some(hi)) = (pick(JumpWaterLo), pick(JumpWaterHi)) {
                        return [Some(lo), Some(hi), near(JumpNear)];
                    }
                }
                [pick(Jump), near(JumpNear), None]
            }
            Land => {
                let world = if surface.starts_with("Metal") { LandMetal }
                    else if surface == "Water" { LandWater } else { Land };
                [pick(world).or_else(|| pick(Land)), near(LandNear), None]
            }
            HardLand => {
                // IPDS 000477FA: fallback stone/concrete; water omits the
                // world body. Shock and body are opposite perspective gates.
                let role = if surface.starts_with("Metal") { HardLandMetal }
                    else if surface == "Wood" { HardLandWood }
                    else if surface == "Water" { HardLandWater }
                    else if matches!(surface, "Dirt" | "Grass" | "Snow" | "Sand") { HardLandDirt }
                    else { HardLandConcrete };
                let impact = pick(role).or_else(|| pick(HardLandConcrete)).or_else(|| pick(HardLandDirt));
                let body = if first { pick(HardLandShock) }
                    else if surface != "Water" { pick(HardLandBody) } else { None };
                [impact, pick(HardLand), body]
            }
            _ => [pick(event), None, None],
        }
    }
}

impl Cue {
    pub(crate) fn foot(self) -> Option<(fnv_actor::anim_sounds::Side, fnv_actor::anim_sounds::Gait)> {
        use fnv_actor::anim_sounds::{Gait, Side};
        use Cue::*;
        Some(match self {
            StepWalk => (Side::Left, Gait::Walk),
            StepWalkRight => (Side::Right, Gait::Walk),
            StepSneak => (Side::Left, Gait::Sneak),
            StepSneakRight => (Side::Right, Gait::Sneak),
            StepRun | StepSprint => (Side::Left, Gait::Run),
            StepRunRight | StepSprintRight => (Side::Right, Gait::Run),
            _ => return None,
        })
    }
}

fn le32(x: &[u8]) -> u32 { u32::from_le_bytes(x.try_into().expect("fixed 4-byte field")) }
fn le64(x: &[u8]) -> u64 { u64::from_le_bytes(x.try_into().expect("fixed 8-byte field")) }

fn original_sounds(path: &Path) -> Result<Vec<(Cue, Result<Vec<u8>,String>)>, String> {
    fn read(file: &mut File, bytes: &mut [u8]) -> Result<(), String> {
        file.read_exact(bytes).map_err(|e| e.to_string())
    }
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let size = f.metadata().map_err(|e| e.to_string())?.len();
    let mut h = [0; 24]; read(&mut f, &mut h)?;
    let count = le32(&h[12..16]);
    let names = le64(&h[16..24]);
    if &h[..4] != b"BTDX" || &h[8..12] != b"GNRL" || !matches!(le32(&h[4..8]), 1 | 7 | 8)
        || count > 1_000_000 || names < 24 + u64::from(count)*36 || names >= size
    { return Err("unsupported or invalid FO4 GNRL sound archive".into()); }
    f.seek(SeekFrom::Start(names)).map_err(|e| e.to_string())?;
    let mut found = vec![None; BANK.len()];
    let mut bytes = Vec::new();
    for i in 0..count {
        let mut len = [0;2]; read(&mut f,&mut len)?;
        bytes.resize(u16::from_le_bytes(len) as usize,0);read(&mut f,&mut bytes)?;
        let key = String::from_utf8_lossy(&bytes).replace('\\', "/");
        if let Some(slot) = BANK.iter().position(|(_, path)| key.eq_ignore_ascii_case(path)) {
            found[slot] = Some(i);
        }
        if found.iter().all(Option::is_some) { break; }
    }
    let mut take = |i: u32| -> Result<Vec<u8>, String> {
        f.seek(SeekFrom::Start(24+u64::from(i)*36)).map_err(|e|e.to_string())?;
        let mut r=[0;36];read(&mut f,&mut r)?;
        let off=le64(&r[16..24]);
        let packed=le32(&r[24..28]) as usize;
        let raw=le32(&r[28..32]) as usize;
        let len=if packed!=0 {packed} else {raw};
        if raw==0 || raw>MAX_FILE || len>MAX_FILE || off.checked_add(len as u64).is_none_or(|end|end>size) {
            return Err("FO4 sound record lies outside archive or exceeds the size limit".into());
        }
        f.seek(SeekFrom::Start(off)).map_err(|e|e.to_string())?;
        let mut v=vec![0;len];read(&mut f,&mut v)?;
        if packed!=0 {
            let mut out=Vec::with_capacity(raw);
            flate2::read::ZlibDecoder::new(&v[..]).take(raw as u64+1).read_to_end(&mut out).map_err(|e|e.to_string())?;
            if out.len()!=raw {return Err("invalid FO4 sound length".into())}
            return Ok(out);
        }
        Ok(v)
    };
    Ok(BANK.iter().zip(found).map(|(&(cue, path), index)| {
        (cue, index.ok_or_else(|| format!("original sound absent: {path}")).and_then(&mut take))
    }).collect())
}

// Rodio in this build cannot decode the archive's XWM format. The local FFmpeg
// decoder exchanges bytes through pipes, so no extracted file or cache is written.
fn decode(program: &Path, bytes: Vec<u8>) -> Result<PcmSound, String> {
    let mut cmd=Command::new(program);
    cmd.args(["-hide_banner","-loglevel","error","-protocol_whitelist","pipe","-i","pipe:0","-t","20","-f","f32le","-ac","2","-ar","48000","pipe:1"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child=cmd.spawn().map_err(|e|format!("cannot launch FFmpeg: {e}"))?;
    let mut input=child.stdin.take().ok_or("FFmpeg input pipe unavailable")?;
    let writer=std::thread::spawn(move || input.write_all(&bytes));
    let output=child.wait_with_output().map_err(|e|e.to_string())?;
    writer.join().map_err(|_| "FFmpeg input thread failed")?.map_err(|e| format!("FFmpeg input: {e}"))?;
    if !output.status.success() || output.stdout.is_empty() || output.stdout.len()%8!=0 {
        return Err(format!("FO4 XWM decode failed: {}",String::from_utf8_lossy(&output.stderr).trim()));
    }
    let samples: Vec<_> = output.stdout.chunks_exact(4)
        .map(|v| f32::from_le_bytes(v.try_into().unwrap())).collect();
    if !samples.iter().all(|s| s.is_finite()) || !samples.iter().any(|&s| s != 0.) {
        return Err("FFmpeg returned invalid or entirely silent PCM".into());
    }
    Ok(PcmSound::from_samples(samples, 2, 48_000))
}

pub(crate) fn load(mut state: ResMut<TransitionSounds>, assets: Option<ResMut<Assets<PcmSound>>>,
                   combat: Option<ResMut<nvf_play::combat::F4paCombatAudio>>,
                   source: Option<Res<SourceAudio>>, settings: Option<Res<nvf_play::sfx::SfxSettings>>) {
    let (root, decoder) = if let Some(source) = source.as_deref() {
        let Some(root) = source.0.as_deref() else {
            warn!("F4PAPORT /2 audio: selected installation missing; keeping ordinary sounds");
            return;
        };
        // The Windows builder ships its own decoder. Do not search the working
        // directory or PATH for an executable on the source route.
        let decoder = std::env::current_exe().ok().and_then(|exe| {
            Some(exe.parent()?.join("tools/F4PAPORT/ffmpeg/ffmpeg.exe"))
        });
        (root, decoder.filter(|p| p.is_file()))
    } else {
        let Some((root, _)) = active() else { return };
        (root.as_path(), Some(PathBuf::from("ffmpeg")))
    };
    if settings.as_deref().is_some_and(|s| !s.play) {
        info!("F4PAPORT audio disabled by game sound settings");
        return;
    }
    let Some(mut assets) = assets else {
        warn!("F4PAPORT audio: PCM assets unavailable");
        return;
    };
    let ready=(|| {
        let file=fnv_install::fo4_port::sound_archive(root)?;
        let data=file.parent().ok_or("FO4 sound archive has no parent directory")?;
        let master=fnv_install::child_ci(data,"Fallout4.esm").ok_or("Fallout4.esm is missing")?;
        let mut header=[0u8;24];
        File::open(master).and_then(|mut f|f.read_exact(&mut header)).map_err(|e|format!("Fallout4.esm: {e}"))?;
        if &header[..4]!=b"TES4" {return Err("Fallout4.esm does not have a TES4 header".to_owned());}
        info!("F4PAPORT audio: reading {} ({})", file.display(),
            if source.is_some() { "source /2" } else { "legacy" });
        original_sounds(&file)
    })();
    match ready {
        Ok(records) => {
            let Some(decoder) = decoder else {
                warn!("F4PAPORT audio: packaged FFmpeg missing; keeping ordinary sounds");
                return;
            };
            for (cue, bytes) in records {
                match bytes.and_then(|bytes| decode(&decoder, bytes)) {
                    Ok(pcm) => { state.0.insert(cue, assets.add(pcm)); }
                    Err(e) => warn!("F4PAPORT cue {cue:?} unavailable ({e}); keeping the available fallback"),
                }
            }
            if let Some(mut combat) = combat {
                combat.fists_handling = state.claims(Cue::FistsDraw);
                combat.fists_impact = state.claims(Cue::FleshImpact);
            }
            info!("F4PAPORT: {} original cues ready", state.0.len());
        }
        Err(e) => warn!("F4PAPORT audio unavailable ({e}); using normal NVForever playback"),
    }
}

pub(crate) fn trace_sound() -> bool {
    static TRACE: OnceLock<bool> = OnceLock::new();
    *TRACE.get_or_init(|| std::env::var_os("F4PAPORT_QA_SOUND_TRACE").as_deref()
        == Some(std::ffi::OsStr::new("1")))
}

// Standard SNDR BNAM static attenuation, hundredths of a decibel. Apply
// to the event rather than the selected variation. Independent of master,
// category and layer-count gain. No guessed distance or random variation.
fn descriptor_gain(event: Cue, source: bool) -> f32 {
    if !source { return 1.; }
    let cdb = match event {
        Cue::FistsAttackA => 1762, // 000566B1
        Cue::FistsAttackB => 1013, // 000566B3
        Cue::FistsAttackC => 2070, // 000566B2
        Cue::FistsAttackD => 1145, // 000769D1
        Cue::FistsDraw => 1101,    // 0007ED88
        Cue::FistsHolster => 1057, // 0007ED8A
        _ => return 1., // Includes swing and confirmed contacts (0 cB).
    };
    10f32.powf(-(cdb as f32) / 2000.)
}

#[derive(Message, Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OwnedTransitionCue {
    pub root: Entity,
    pub frame: u32,
    pub playback: u64,
    pub cue: Cue,
}

/// Transition instances follow the same virtual time switch as the frame's animation.
pub(crate) fn play_transition(
    mut commands: Commands,
    mut events: MessageReader<OwnedTransitionCue>,
    mut active: Query<(Entity, &OwnedTransitionCue, Option<&AudioSink>, &mut PlaybackSettings)>,
    rigs: Query<&crate::object_anims::GroupRig>,
    clock: Res<Time<Virtual>>,
    scene: Option<Res<State<nvf_play::PlayState>>>,
    seat: Option<Res<nvf_play::furniture::PlayerSeat>>,
    settings: Option<Res<nvf_play::sfx::SfxSettings>>,
    volumes: Option<Res<nvf_play::audio_out::SoundVolumes>>,
    bank: Res<TransitionSounds>,
) {
    let paused = clock.is_paused();
    let loading = scene.as_deref().is_some_and(|s| *s.get() == nvf_play::PlayState::Loading);
    let named_frame = seat.as_deref().and_then(|s| s.on);
    let accepts = |e: &OwnedTransitionCue| {
        !loading && rigs.get(e.root).ok()
            .and_then(|g| g.transition_audio_status(e.frame, e.playback))
            .is_some_and(|still_moving| {
                // Natural playback after normal completion can ring out. Abandoning an
                // active transition or using a different frame drops the sound source.
                if still_moving { named_frame == Some(e.frame) }
                else { named_frame.is_none_or(|f| f == e.frame) }
            })
    };
    let mut owned = Vec::new();
    for (entity, e, sink, mut playback) in &mut active {
        if !accepts(e) {
            commands.entity(entity).despawn();
            continue;
        }
        owned.push(*e);
        if playback.paused != paused {
            // Cover both existing sinks and deferred sinks not yet created by AudioOut.
            playback.paused = paused;
            if let Some(sink) = sink {
                if paused { sink.pause(); } else { sink.play(); }
            }
            if trace_sound() {
                info!("F4PAPORT_TRANSITION_AUDIO frame={:08X} playback={} cue={:?} paused={paused}", e.frame, e.playback, e.cue);
            }
        }
    }
    let category = SoundCategory::Effects;
    let level = settings.as_deref().map_or(1., |s| if s.play { s.volume.max(0.) } else { 0. });
    for e in events.read() {
        if !accepts(e) || owned.contains(e) || level <= 0.
            || volumes.as_deref().is_some_and(|v| v.gain(category) <= 0.) { continue; }
        let Some(handle) = bank.0.get(&e.cue) else { continue };
        let mut settings = PlaybackSettings::DESPAWN.with_volume(bevy::audio::Volume::Linear(level));
        settings.paused = paused;
        commands.spawn((AudioPlayer::<PcmSound>(handle.clone()), settings, category, *e));
        owned.push(*e);
        if trace_sound() {
            info!("F4PAPORT_TRANSITION_AUDIO frame={:08X} playback={} cue={:?} queued paused={paused}", e.frame, e.playback, e.cue);
        }
    }
}

pub(crate) fn play(mut commands: Commands, mut cues: MessageReader<Cue>, state: Res<TransitionSounds>,
                   impacts: Option<Res<Messages<nvf_play::combat::F4paFistsImpact>>>,
                   mut last: Local<bevy::ecs::message::MessageCursor<nvf_play::combat::F4paFistsImpact>>,
                   mut sequence: Local<HashMap<Cue, usize>>,
                   control: Option<Res<nvf_play::control::PlayerControl>>,
                   seat: Option<Res<nvf_play::furniture::PlayerSeat>>,
                   settings: Option<Res<nvf_play::sfx::SfxSettings>>,
                   volumes: Option<Res<nvf_play::audio_out::SoundVolumes>>,
                   frame: Option<Res<bevy::diagnostic::FrameCount>>,
                   source: Option<Res<SourceAudio>>,
                   (mut anim, mut phys, world, location): (
                       Option<ResMut<crate::anim_sounds::AnimSounds>>, Option<ResMut<nvf_play::phys::PhysState>>,
                       Option<Res<nvf_play::PlayWorld>>, Option<Res<nvf_play::Location>>,
                   )) {
    let mut effects: Vec<_> = cues.read().copied().collect();
    if let Some(impacts) = impacts.as_deref() {
        effects.extend(last.read(impacts).map(|e| {
            if e.flesh { Cue::FleshImpact } else { Cue::SolidImpact }
        }));
    }
    // Consume this frame even when muted. Never replay suppressed events later.
    if effects.is_empty() { return; }
    let level = settings.as_deref().map_or(1., |s| if s.play { s.volume.max(0.) } else { 0. });
    if level <= 0. { return; }
    let tick = frame.as_deref().map(|f| f.0);
    let first = control.as_deref().is_some_and(|p| !p.third_person_view());
    let mut seen = Vec::new();
    let mut cached_surface = None;
    for cue in effects {
        if matches!(cue, Cue::Enter | Cue::Exit) { continue; }
        // The player may have several overlay clocks but one body. Distinct
        // attack layers remain separate, as do real multiple impact events.
        if !matches!(cue, Cue::Enter | Cue::Exit | Cue::FleshImpact | Cue::SolidImpact) {
            if seen.contains(&cue) { continue; }
            seen.push(cue);
        }
        if !matches!(cue, Cue::Enter | Cue::Exit) && !seat.as_deref().is_some_and(|s| s.power_frame_worn) {
            continue;
        }
        if !state.claims(cue) {
            debug!("F4PAPORT audio: {cue:?} unclaimed, tick={tick:?}");
            continue;
        }
        let category = if source.is_some() && (cue.foot().is_some() || matches!(cue, Cue::FootUp | Cue::Jump | Cue::Land | Cue::HardLand)) {
            SoundCategory::Footstep
        } else {
            SoundCategory::Effects
        };
        if volumes.as_deref().is_some_and(|v| v.gain(category) <= 0.) {
            debug!("F4PAPORT audio: {cue:?} muted by {category:?}/master, tick={tick:?}");
            continue;
        }
        let surface = if cue.foot().is_some() || matches!(cue, Cue::Jump | Cue::Land | Cue::HardLand) {
            *cached_surface.get_or_insert_with(|| {
                match (anim.as_deref_mut(), phys.as_deref_mut(), world.as_deref(), location.as_deref()) {
                    (Some(anim), Some(phys), Some(world), Some(location)) => {
                        phys.player.as_ref().map(|p| (p.feet, p.key())).map_or("Dirt", |(feet, key)| {
                            crate::anim_sounds::ground(anim, phys, world, location.world, feet, vec![key]).0
                        })
                    }
                    _ => "Dirt",
                }
            })
        } else { "n/a" };
        let seq = sequence.entry(cue).or_default();
        let layers = state.layers(cue, surface, first, *seq);
        let count = layers.iter().flatten().count();
        if count == 0 { continue; }
        *seq = seq.wrapping_add(1);
        // One listener mix with conservative headroom, not an emulation of
        // Bethesda's distance curves. Count only actually available layers.
        let gain = level * descriptor_gain(cue, source.is_some()) / count as f32;
        if trace_sound() {
            info!("F4PAPORT MIX cue={cue:?} tick={tick:?} first={first} surface={surface} layers={layers:?} category={category:?} pre_bus_gain={gain:.7}");
        }
        for layer in layers.into_iter().flatten() {
            if let Some(handle) = state.0.get(&layer) {
                commands.spawn((AudioPlayer::<PcmSound>(handle.clone()),
                    PlaybackSettings::DESPAWN.with_volume(bevy::audio::Volume::Linear(gain)), category));
            }
        }
        debug!("F4PAPORT audio: queued {cue:?} tick={tick:?} first={first} surface={surface} layers={layers:?} gain={gain}");
    }
}

#[cfg(test)]
mod audio_contract {
    use super::*;
    use Cue::*;

    // In-memory silence controls and routing tests never touch a real device.
    fn bank(keys: &[Cue]) -> TransitionSounds {
        let mut bank = TransitionSounds::default();
        let mut assets = Assets::<PcmSound>::default();
        for &key in keys {
            let handle = assets.add(PcmSound::from_samples(vec![0.1, -0.1], 2, 48_000));
            assert!(assets.get(&handle).is_some());
            bank.0.insert(key, handle);
        }
        bank
    }

    #[test]
    fn only_source_powered_layers_use_descriptor_attenuation() {
        for (cue, db) in [(FistsAttackA,17.62), (FistsAttackB,10.13), (FistsAttackC,20.70),
                          (FistsAttackD,11.45), (FistsDraw,11.01), (FistsHolster,10.57)] {
            assert!((20. * descriptor_gain(cue,true).log10() + db).abs() < 0.0001);
            assert_eq!(descriptor_gain(cue,false), 1.);
        }
        for cue in [FistsSwing,FleshImpact,SolidImpact,Jump,Land,HardLand,StepWalk,FootUp,Enter,Exit] {
            assert_eq!(descriptor_gain(cue,true), 1.);
        }
    }

    #[test]
    fn independent_contacts_and_partial_bank() {
        let some = bank(&[StepWalk, StepSprint, Land, FistsDraw, SolidImpact]);
        assert!(some.claims(StepSneak) && some.claims(StepRun));
        assert!(!some.claims(StepWalkRight) && !some.claims(StepSprintRight) && !some.claims(StepRunRight));
        assert!(some.claims(Land) && !some.claims(HardLand));
        assert!(!some.claims(FistsDraw) && !some.claims(SolidImpact));
        assert_eq!(some.layers(StepRun, "Water", true, 0), [Some(StepWalk), None, None]);
        assert!(!TransitionSounds::default().claims(Enter));
    }

    #[test]
    fn conditional_branches_and_foot_identity() {
        let all = bank(&BANK.iter().map(|&(key, _)| key).collect::<Vec<_>>());
        let keys = |c, s, first| all.layers(c, s, first, 0);
        assert_eq!(keys(StepRunRight,"Grass",true), [Some(GrassR),Some(NearR),None]);
        assert_eq!(keys(StepSneakRight,"Water",false), [Some(WaterR),None,None]);
        assert_eq!(keys(StepSprintRight,"Dirt",true), [Some(StepSprintRight),Some(NearSprintR),None]);
        assert_eq!(keys(Jump,"Water",true), [Some(JumpWaterLo),Some(JumpWaterHi),Some(JumpNear)]);
        assert_eq!(keys(Land,"MetalSheet",true), [Some(LandMetal),Some(LandNear),None]);
        assert_eq!(keys(HardLand,"Unknown",false), [Some(HardLandConcrete),Some(HardLand),Some(HardLandBody)]);
        assert_eq!(keys(HardLand,"Water",true), [Some(HardLandWater),Some(HardLand),Some(HardLandShock)]);
        assert_eq!(keys(HardLand,"Water",false), [Some(HardLandWater),Some(HardLand),None]);
        assert_eq!(keys(FootUp,"Water",true),keys(FootUp,"Water",false));
        for s in ["Dirt","Grass","Water","MetalSolid"] {
            for (l,r) in [(StepWalk,StepWalkRight),(StepRun,StepRunRight),(StepSprint,StepSprintRight),(StepSneak,StepSneakRight)] {
                for a in 0..6 { for b in 0..6 {
                    let left = all.layers(l, s, true, a);
                    for right in all.layers(r, s, true, b).into_iter().flatten() {
                        assert!(!left.contains(&Some(right)));
                    }
                }}
            }
        }
    }

    #[test]
    fn frame_identity_and_clock() {
        assert!(is_t45_frame("meshes/T45StockProbe/T45StockFrame.nif"));
        assert!(!is_t45_frame("meshes/ordinary.nif"));
        assert_eq!(cue("Forward"), Some((Enter, 1. / 3.)));
        assert_eq!(cue("Backward"), Some((Exit, 0.00001)));
        assert!(cue("Idle").is_none());
    }
}
