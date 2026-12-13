//! Original T-45 transitions and optional worn effects, read from the user's FO4 archive.
use bevy::prelude::*;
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

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Cue {
    Enter, Exit, StepWalk, StepRun, StepRunRight, StepSprint, Jump, Land, HardLand,
    HardLandBody, HardLandShock, HardLandDirt, HardLandConcrete, HardLandMetal, HardLandWood, HardLandWater,
    FistsDraw, FistsHolster, FistsSwing, FleshImpact, SolidImpact,
    // Archive assets used by the paired normal-run contact events.
    RunSample(u8),
    StepWalkRight, StepSneak, StepSneakRight, StepSprintRight,
}

// Verified entries, not a full material graph. Dirt is the initial
// footstep set; sprint uses the first-person asset at the listener.
const BANK: &[(Cue, &str)] = &[
    (Cue::Enter, ENTER), (Cue::Exit, EXIT),
    (Cue::StepWalk, "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_01.xwm"),
    // Player dirt-run descriptors use these left/right layers; dirt_run_3rd is the NPC bank.
    (Cue::StepRun, "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_03.xwm"),
    (Cue::StepRunRight, "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_04.xwm"),
    (Cue::RunSample(0), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_02.xwm"),
    (Cue::RunSample(1), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_05.xwm"),
    (Cue::RunSample(2), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_3rd_06.xwm"),
    (Cue::RunSample(3), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_1st_01.xwm"),
    (Cue::RunSample(4), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_1st_03.xwm"),
    (Cue::RunSample(5), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_1st_02.xwm"),
    (Cue::RunSample(6), "sound/fx/fst/armorpower/fst_armorpower_dirt_walk_1st_04.xwm"),
    (Cue::RunSample(7), "sound/fx/fst/armorpower/fst_armorpower_grass_walk_3rd_01.xwm"),
    (Cue::RunSample(8), "sound/fx/fst/armorpower/fst_armorpower_grass_walk_3rd_02.xwm"),
    (Cue::RunSample(9), "sound/fx/fst/armorpower/fst_armorpower_grass_walk_3rd_03.xwm"),
    (Cue::RunSample(10), "sound/fx/fst/armorpower/fst_armorpower_grass_walk_3rd_04.xwm"),
    (Cue::StepSprint, "sound/fx/fst/armorpower/fst_armorpower_dirt_sprint_1st_01.xwm"),
    (Cue::Jump, "sound/fx/fst/armorpower/fst_armorpower_jumpup_3rd_01.xwm"),
    (Cue::Land, "sound/fx/fst/armorpower/fst_armorpower_dirt_jumpdown_3rd_01.xwm"),
    (Cue::HardLand, "sound/fx/fst/armorpower/fst_armorpower_land_2d.xwm"),
    (Cue::HardLandBody, "sound/fx/fst/armorpower/fst_armorpower_land_3d.xwm"),
    (Cue::HardLandShock, "sound/fx/fst/armorpower/fst_armorpower_land_1st_2d.xwm"),
    (Cue::HardLandDirt, "sound/fx/fst/armorpower/fst_armorpower_land_3d_dirt_01.xwm"),
    (Cue::HardLandConcrete, "sound/fx/fst/armorpower/fst_armorpower_land_3d_concrete_01.xwm"),
    (Cue::HardLandMetal, "sound/fx/fst/armorpower/fst_armorpower_land_3d_metal_01.xwm"),
    (Cue::HardLandWood, "sound/fx/fst/armorpower/fst_armorpower_land_3d_wood_01.xwm"),
    (Cue::HardLandWater, "sound/fx/fst/armorpower/fst_armorpower_land_3d_water_01.xwm"),
    (Cue::FistsDraw, "sound/fx/wpn/unarmed/wpn_unarmed_draw_01.wav"),
    (Cue::FistsHolster, "sound/fx/wpn/unarmed/wpn_unarmed_sheathe_01.wav"),
    (Cue::FistsSwing, "sound/fx/wpn/handpowerarmor/wpn_hand_powerarmor_swing_01.wav"),
    (Cue::FleshImpact, "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_flesh_01.wav"),
    (Cue::SolidImpact, "sound/fx/wpn/impact/handpowerarmor/wpn_impact_handpowerarmor_default_01.wav"),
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

    // Replacing ordinary steps and emitting a port step must agree even
    // when an incomplete BA2 or missing decoder loaded only some cues.
    pub(crate) fn paired_steps_ready(&self) -> bool {
        [Cue::StepWalk, Cue::StepRun, Cue::StepRunRight, Cue::StepSprint]
            .into_iter().chain((0..11).map(Cue::RunSample)).all(|cue| self.has(cue))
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

// Fallout4.esm FSTArmorPowerRunL/RImpactSet (00021AE5/6).
// The ordinary dirt impact is also used on the confirmed hard materials;
// the foliage branch uses its grass variants and the same listener layer.
fn run_layers(right: bool, grass: bool, i: usize) -> [Cue; 2] {
    use Cue::*;
    let near = if right { [RunSample(6), RunSample(5)] } else { [RunSample(3), RunSample(4)] };
    let world: &[Cue] = match (right, grass) {
        (false, false) => &[StepRun, StepWalk, RunSample(0)],
        (true, false) => &[RunSample(2), StepRunRight, RunSample(1)],
        (false, true) => &[RunSample(7), RunSample(8)],
        (true, true) => &[RunSample(9), RunSample(10)],
    };
    [world[i % world.len()], near[i % near.len()]]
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
fn decode(bytes: Vec<u8>) -> Result<PcmSound, String> {
    let mut cmd=Command::new("ffmpeg");
    cmd.args(["-hide_banner","-loglevel","error","-i","pipe:0","-t","20","-f","f32le","-ac","2","-ar","48000","pipe:1"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child=cmd.spawn().map_err(|_|"FFmpeg with XWM decoding is not on PATH".to_owned())?;
    let mut input=child.stdin.take().ok_or("FFmpeg input pipe unavailable")?;
    let writer=std::thread::spawn(move || input.write_all(&bytes));
    let output=child.wait_with_output().map_err(|e|e.to_string())?;
    let _=writer.join();
    if !output.status.success() || output.stdout.is_empty() || output.stdout.len()%8!=0 {
        return Err(format!("FO4 XWM decode failed: {}",String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(PcmSound::from_samples(output.stdout.chunks_exact(4).map(|v| f32::from_le_bytes(v.try_into().unwrap())).collect(),2,48_000))
}

pub(crate) fn load(mut state: ResMut<TransitionSounds>, assets: Option<ResMut<Assets<PcmSound>>>,
                   combat: Option<ResMut<nvf_play::combat::F4paCombatAudio>>) {
    let Some((root, _)) = active() else { return };
    let Some(mut assets)=assets else {return};
    let ready=(|| {
        let file=fnv_install::fo4_port::sound_archive(root)?;
        let data=file.parent().ok_or("FO4 sound archive has no parent directory")?;
        let master=fnv_install::child_ci(data,"Fallout4.esm").ok_or("Fallout4.esm is missing")?;
        let mut header=[0u8;24];
        File::open(master).and_then(|mut f|f.read_exact(&mut header)).map_err(|e|format!("Fallout4.esm: {e}"))?;
        if &header[..4]!=b"TES4" {return Err("Fallout4.esm does not have a TES4 header".to_owned());}
        original_sounds(&file)
    })();
    match ready {
        Ok(records) => {
            for (cue, bytes) in records {
                match bytes.and_then(decode) {
                    Ok(pcm) => { state.0.insert(cue, assets.add(pcm)); }
                    Err(e) => warn!("F4PAPORT cue {cue:?} unavailable ({e}); keeping the available fallback"),
                }
            }
            if let Some(mut combat) = combat {
                combat.fists_handling = state.has(Cue::FistsDraw) && state.has(Cue::FistsHolster);
                combat.fists_impact = state.has(Cue::FleshImpact) && state.has(Cue::SolidImpact);
            }
            info!("F4PAPORT: {} original cues ready", state.0.len());
        }
        Err(e) => warn!("F4PAPORT audio unavailable ({e}); using normal NVForever playback"),
    }
}

pub(crate) fn play(mut commands: Commands, mut cues: MessageReader<Cue>, state: Res<TransitionSounds>,
                   impacts: Option<Res<Messages<nvf_play::combat::F4paFistsImpact>>>,
                   mut last: Local<bevy::ecs::message::MessageCursor<nvf_play::combat::F4paFistsImpact>>,
                   mut run_step: Local<[usize; 2]>,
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
    for cue in effects {
        if cue.foot().is_some() && !state.paired_steps_ready() {
            continue; // anim_sounds plays this same contact through the vanilla bank
        }
        let cue = match cue {
            Cue::StepWalkRight | Cue::StepSneak | Cue::StepSneakRight => Cue::StepWalk,
            Cue::StepSprintRight => Cue::StepSprint,
            _ => cue,
        };
        if matches!(cue, Cue::StepRun | Cue::StepRunRight | Cue::HardLand) {
            let surface = match (anim.as_deref_mut(), phys.as_deref_mut(), world.as_deref(), location.as_deref()) {
                (Some(anim), Some(phys), Some(world), Some(location)) => {
                    phys.player.as_ref().map(|p| (p.feet,p.key())).map_or("Dirt", |(feet,key)| {
                        crate::anim_sounds::ground(anim, phys, world, location.world, feet, vec![key]).0
                    })
                }
                _ => "Dirt",
            };
            if matches!(cue, Cue::StepRun | Cue::StepRunRight) {
                let right = cue == Cue::StepRunRight;
                let seq = &mut run_step[usize::from(right)];
                let layers = run_layers(right, surface == "Grass", *seq);
                *seq = seq.wrapping_add(1);
                // Two samples for a single contact; use headroom, not a second
                // footstep event. Spatial rolloff and stock mixer remain separate.
                for layer in layers {
                    if let Some(handle) = state.0.get(&layer) {
                        commands.spawn((AudioPlayer::<PcmSound>(handle.clone()),
                            PlaybackSettings::DESPAWN.with_volume(bevy::audio::Volume::Linear(0.5)),
                            SoundCategory::Effects));
                    }
                }
                debug!("F4PAPORT: run contact {cue:?}, surface {surface}, layers {layers:?}");
                continue;
            }
            let impact = if surface.starts_with("Conc") { Cue::HardLandConcrete }
                else if surface.starts_with("Metal") { Cue::HardLandMetal }
                else if surface == "Wood" { Cue::HardLandWood }
                else if surface == "Water" { Cue::HardLandWater }
                else { Cue::HardLandDirt };
            // Original player descriptors layer shock, surface impact, body and sizzle.
            // Playback uses conservative headroom; FO4's spatial attenuation is not emulated.
            let impact = if state.has(impact) { impact } else { Cue::HardLandDirt };
            let layers = [Cue::HardLandShock, impact, Cue::HardLandBody, Cue::HardLand];
            let count = layers.iter().filter(|&&layer| state.has(layer)).count().max(1);
            let gain = bevy::audio::Volume::Linear(1. / count as f32);
            for layer in layers {
                if let Some(handle) = state.0.get(&layer) {
                    commands.spawn((AudioPlayer::<PcmSound>(handle.clone()),PlaybackSettings::DESPAWN.with_volume(gain),SoundCategory::Effects));
                }
            }
            debug!("F4PAPORT: queued HardLand on {surface}");
            continue;
        }
        if let Some(handle) = state.0.get(&cue) {
            commands.spawn((AudioPlayer::<PcmSound>(handle.clone()),PlaybackSettings::DESPAWN,SoundCategory::Effects));
            debug!("F4PAPORT: queued {cue:?}");
        }
    }
}
