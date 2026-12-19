//! Local motion catalog, scoped to supported animation pairs in a live worn frame.
//! Pose sampling may not invent events, apply an item lookup globally, or treat
//! a merely attached object as a proof of the active view.
use std::sync::{Arc, OnceLock};
// This role exists only in the user's verified local Prepare package.
static CATALOG: OnceLock<VerifiedWornCatalog> = OnceLock::new();

pub struct VerifiedWornCatalog(Box<str>);

/// The engine receives bytes from the pinned MountGuard handle, not an
/// arbitrary loose path. The independent reference digest also rules out a
/// self-consistent but unapproved manifest/data pair.
pub fn verify_worn_catalog(bytes: Vec<u8>) -> Result<VerifiedWornCatalog, String> {
    if bytes.len()!=1_248_468 || fnv_util::sha256::hex(&bytes)!=DIGEST {
        return Err("native worn-action catalog differs from the approved stock recipe; run Prepare".into());
    }
    let text=String::from_utf8(bytes).map_err(|_|"native worn-action catalog is not UTF-8")?;
    let header=format!("WORN_V1\t{BASE}");
    if text.lines().next()!=Some(header.as_str()) {
        return Err("native worn-action catalog schema differs; run Prepare".into());
    }
    Ok(VerifiedWornCatalog(text.into_boxed_str()))
}

/// Every admitted instance is byte-identical. Repeat admission (e.g. in
/// test harnesses) cannot replace it with a different title/edition table.
pub fn install_worn_catalog(catalog: VerifiedWornCatalog) {
    let _ = CATALOG.set(catalog);
}

const BASE: &str = "4bd77cb84e87e6590bf94deb78dd7b93629221d70d6023f53f20d76455d1fa31";
const DIGEST: &str = "c231cc3448e1dd249d752e4f057679d19d61190cbb9feea265b2c49a8aca98d9";

#[derive(Clone, Debug, PartialEq)]
struct Track {
    route: String,
    sneak: bool,
    role: String,
    variant: String,
    path: String,
    hash: String,
    duration: f32,
    priority: Vec<u8>,
    parent: String,
    events: Vec<(f32, String)>,
}
impl Track {
    fn time(&self, names: &[&str]) -> Option<f32> {
        self.events
            .iter()
            .find(|(_, key)| names.iter().any(|s| key.trim().eq_ignore_ascii_case(s)))
            .map(|e| e.0)
    }
    fn hit(&self) -> Option<f32> {
        self.time(&["hit", "fire", "release"])
    }
    // Only authored Fire..Loop segments may cycle, never a name containing "loop".
    fn repeated_segment(&self) -> Option<(f32, f32)> {
        let (start, end) = (self.time(&["fire"])?, self.time(&["loop"])?);
        (start < end && end <= self.duration).then_some((start, end))
    }
    fn next(&self) -> Option<(f32, &str)> {
        self.events.iter().find_map(|(t, k)| {
            k.split_once(':')
                .filter(|(k, _)| k.trim().eq_ignore_ascii_case("a"))
                .map(|(_, v)| (*t, v.trim()))
        })
    }
}
#[derive(Clone, Debug)]
struct View {
    profile: String,
    model: String,
    model_hash: String,
    attack: String,
    reload: String,
    multiplier: f32,
    wave: u8,
    clips: Vec<Track>,
    has_glove: bool,
    bipl_only: bool,
    female: Option<(String, String)>,
}
#[derive(Clone, Debug)]
struct Pair {
    form: u32,
    mask: u8,
    views: [View; 2],
}

fn checked_rate(x: f32) -> Option<f32> {
    (x.is_finite() && x > 0.0).then_some(x)
}
fn valid_path(s: &str, ext: &str) -> bool {
    s.starts_with("meshes/")
        && s.ends_with(ext)
        && !s.contains([':', '\\'])
        && !s.split('/').any(|c| matches!(c, "." | ".." | ""))
}
fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
impl Pair {
    fn parse(data: &str, key: &str) -> Option<Self> {
        let (form, mask) = key.split_once(':')?;
        let form = u32::from_str_radix(form, 16).ok()?;
        let mask = mask.parse::<u8>().ok()?;
        if form == 0
            || form == 0x1f4
            || mask > 7
            || key != format!("{form:08X}:{mask}")
            || data.lines().next()? != format!("WORN_V1\t{BASE}")
        {
            return None;
        }
        let read = |name: &str| -> Option<View> {
            let mut matches = data
                .lines()
                .filter(|l| l.starts_with("S\t"))
                .map(|l| l.split('\t').collect::<Vec<_>>())
                .filter(|c| c.len() == 11 && c[1] == key && c[2] == name);
            let state = matches.next()?;
            if matches.next().is_some()
                || !state[4].split(';').all(|s| valid_path(s, ".nif"))
                || !state[5].split(';').all(digest)
                || state[4].split(';').count() != state[5].split(';').count()
            {
                return None;
            }
            let mut clips = Vec::new();
            let prefix = format!("R\t{}\t", state[3]);
            for l in data.lines().filter(|l| l.starts_with(&prefix)) {
                let r = l.split('\t').collect::<Vec<_>>();
                if r.len() != 13 || r[3] != name || !valid_path(r[7], ".kf") || !digest(r[8]) {
                    return None;
                }
                if !matches!(r[4], "stand" | "sneak") && !(r[4] == "all" && r[5] == "grip") {
                    continue;
                }
                let duration = checked_rate(r[9].parse().ok()?)?;
                let mut events = Vec::new();
                let mut prev = 0.;
                for e in r[12].split('|').filter(|v| !v.is_empty()) {
                    let (t, key) = e.split_once(':')?;
                    let t = t.parse::<f32>().ok()?;
                    if !t.is_finite() || t < prev || t > duration + 0.00001 {
                        return None;
                    }
                    prev = t;
                    events.push((t.min(duration), key.to_owned()));
                }
                clips.push(Track {
                    route: r[2].into(),
                    sneak: r[4] == "sneak",
                    role: r[5].into(),
                    variant: r[6].into(),
                    path: r[7].into(),
                    hash: r[8].into(),
                    duration,
                    priority: r[10]
                        .split(';')
                        .map(str::parse)
                        .collect::<Result<_, _>>()
                        .ok()?,
                    parent: r[11].into(),
                    events,
                });
            }
            let multiplier =
                checked_rate(state[8].parse::<f32>().ok()? * state[9].parse::<f32>().ok()?)?;
            let attack = if state[6] == "default" {
                "attackright"
            } else {
                state[6]
            };
            let mut garment = data
                .lines()
                .filter(|l| l.starts_with("G\t"))
                .map(|l| l.split('\t').collect::<Vec<_>>())
                .filter(|c| c.len() == 6 && c[1] == key && c[2] == name);
            let info = garment.next();
            if garment.next().is_some() {
                return None;
            }
            let has_glove = info.is_some();
            let bipl_only = info.as_ref().is_some_and(|q| q[3] == "skin");
            let mut female = None;
            if let Some(g) = info {
                if !matches!(g[3], "skin" | "dual") || (g[3] == "dual" && !state[4].contains(';')) {
                    return None;
                }
                if !g[4].is_empty() {
                    if !g[4].split(';').all(|s| valid_path(s, ".nif"))
                        || !g[5].split(';').all(digest)
                        || g[4].split(';').count() != g[5].split(';').count()
                        || g[4].split(';').count() != state[4].split(';').count()
                    {
                        return None;
                    }
                    female = Some((g[4].into(), g[5].into()));
                }
            }
            Some(View {
                has_glove,
                bipl_only,
                female,
                profile: state[3].into(),
                model: state[4].into(),
                model_hash: state[5].into(),
                attack: attack.into(),
                reload: state[7].into(),
                wave: state[10].parse().ok()?,
                multiplier,
                clips,
            })
        };
        let views = [read("1P")?, read("3P")?];
        if views[0].wave != views[1].wave || views[0].wave > 5 {
            return None;
        }
        Some(Pair { form, mask, views })
    }

    fn local(form: u32, mask: u8) -> Option<Self> {
        let catalog = CATALOG.get()?;
        let p = Self::parse(&catalog.0, &format!("{form:08X}:{mask}"))?;
        for v in &p.views {
            if v.clips.iter().filter(|c| c.role == "grip").count() > 1 {
                return None;
            }
            for sneak in [false, true] {
                for aimed in [false, true] {
                    let st = State {
                        aimed,
                        sneak,
                        ..State::default()
                    };
                    for a in [Action::Equip, Action::Aim, Action::Attack, Action::Unequip] {
                        v.clip(&st, a)?;
                    }
                    if v.wave == 4 {
                        v.clip(&st, Action::Block)?;
                    }
                    let a = v.clip(&st, Action::Attack)?;
                    if v.wave == 5 && !(a.time(&["release"])? < a.time(&["attach"])?) {
                        return None;
                    }
                    v.timing(&st)?;
                }
            }
        }
        Some(p)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub path: String,
    pub sha256: String,
    pub seconds: f32,
    pub duration: f32,
    pub route: String,
    pub priority: Vec<u8>,
}
impl Track {
    fn at(&self, seconds: f32) -> Clip {
        Clip {
            path: self.path.clone(),
            sha256: self.hash.clone(),
            seconds: seconds.clamp(0., self.duration),
            duration: self.duration,
            route: self.route.clone(),
            priority: self.priority.clone(),
        }
    }
    /// Native clock remains authoritative. Only landmarks present in both
    /// KFs may adjust the companion; event crossing always stays on the clock.
    fn mapped(&self, to: &Track, t: f32) -> (f32, f32) {
        if self.hash == to.hash {
            return (t.min(to.duration), 1.);
        }
        let mut lower = (0., 0.);
        let mut upper = (self.duration, to.duration);
        let anchors = |c: &Track| {
            [
                c.time(&["hold"]),
                c.hit(),
                c.time(&["detach"]),
                c.time(&["attach"]),
                c.next().map(|a| a.0),
            ]
        };
        for (x, y) in anchors(self).into_iter().zip(anchors(to)) {
            let Some((x, y)) = x.zip(y) else { continue };
            if x <= lower.0 || y <= lower.1 || x >= upper.0 || y >= upper.1 {
                continue;
            }
            if t < x {
                upper = (x, y)
            } else {
                lower = (x, y)
            }
        }
        let slope = (upper.1 - lower.1) / (upper.0 - lower.0);
        (
            (lower.1 + (t - lower.0) * slope).clamp(lower.1, upper.1),
            slope,
        )
    }
    fn drawn(&self, action: Action, t: f32, held: bool) -> (bool, bool) {
        match action {
            Action::Equip => (self.time(&["attach"]).is_some_and(|a| t >= a), false),
            Action::Unequip => (self.time(&["detach"]).is_some_and(|a| t < a), false),
            Action::Attack => {
                let out = !held
                    && self.time(&["release"]).is_some_and(|a| t >= a)
                    && self.time(&["attach"]).is_none_or(|a| t < a);
                (!out, out)
            }
            _ => (true, false),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Signals {
    pub counts: [u32; 6],
    pub held: bool,
    pub swing: Option<String>,
    pub attack_rate: f32,
    pub reload_rate: f32,
    pub equip_rate: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Action {
    Equip,
    #[default]
    Aim,
    Attack,
    Reload,
    ReloadOpen,
    Round,
    Jam,
    Unequip,
    Block,
}
impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Equip => "equip",
            Self::Aim => "aim",
            Self::Attack => "attack",
            Self::Unequip => "unequip",
            Self::Block => "block",
            Self::Reload | Self::ReloadOpen | Self::Round | Self::Jam => "reload",
        }
    }
    fn looping(self) -> bool {
        matches!(self, Self::Aim | Self::Block)
    }
}
#[derive(Clone, Debug, Default)]
struct State {
    action: Action,
    aimed: bool,
    sneak: bool,
    swing: Option<String>,
}
impl View {
    fn find(&self, s: &State, role: &str, variant: &str) -> Option<&Track> {
        let f = |sneak| {
            self.clips
                .iter()
                .find(|r| r.sneak == sneak && r.role == role && r.variant == variant)
        };
        f(s.sneak).or_else(|| if s.sneak { f(false) } else { None })
    }
    fn clip(&self, s: &State, a: Action) -> Option<&Track> {
        let f = |role: &str, v: &str| self.find(s, role, v);
        let aim = |role: &str, v: &str| {
            if s.aimed {
                if let Some(c) = f(role, &format!("IS:{v}")) {
                    return Some(c);
                }
            }
            f(role, &format!("hip:{v}"))
        };
        match a {
            Action::Equip | Action::Unequip => f(a.name(), "base"),
            Action::Aim => aim("aim", "level"),
            Action::Block => f("block", "hold"),
            Action::Attack => {
                let stem = s.swing.as_deref().unwrap_or(&self.attack);
                let group = stem
                    .strip_suffix("_a")
                    .or_else(|| stem.strip_suffix("_b"))
                    .unwrap_or(stem);
                let role = if group.ends_with("power") {
                    "power"
                } else {
                    "attack"
                };
                if let Some(c) = aim(role, stem) {
                    return Some(c);
                }
                if group != stem {
                    if let Some(c) = aim(role, group) {
                        return Some(c);
                    }
                }
                if group.starts_with("attackcustom") {
                    if let Some(c) = aim("power", "attackpower") {
                        return Some(c);
                    }
                }
                aim(role, &format!("{group}_a"))
                    .or_else(|| aim("attack", "attackright"))
                    .or_else(|| aim("attack", "attackright_a"))
            }
            Action::Reload => f("reload", &self.reload),
            Action::ReloadOpen => f("reload_open", &self.reload),
            Action::Round => f("reload_stage", &format!("round:{}", self.reload)),
            Action::Jam => f("jam", &self.reload),
        }
    }
    // One native clip contains both the round and its close tail. Report the
    // tail route after the marker without restarting the clip or its events.
    fn route_at<'a>(&'a self, s: &State, active: &'a Track, seconds: f32) -> &'a Track {
        if s.action == Action::Round && active.hit().is_some_and(|t| seconds >= t) {
            if let Some(tail) = self.find(s, "reload_stage", &format!("close_tail:{}", self.reload)) {
                if tail.hash == active.hash && tail.path == active.path && tail.duration == active.duration
                    && tail.events == active.events && tail.parent == active.parent && tail.priority == active.priority
                {
                    return tail;
                }
            }
        }
        active
    }
    fn pitched(&self, s: &State, track: &Track, seconds: f32, dir: &str) -> Option<Clip> {
        let (role, variant) = match track.role.as_str() {
            "aim" => ("aim", format!("{}:{dir}", track.variant.split_once(':')?.0)),
            "attack" => ("attack_pitch", format!("{}:{dir}", track.variant)),
            _ => return None,
        };
        let t = self.find(s, role, &variant)?;
        Some(t.at(track.mapped(t, seconds).0))
    }
    fn timing(&self, s: &State) -> Option<Timing> {
        let attack = self.clip(s, Action::Attack)?;
        let reload = self.clip(s, Action::Reload);
        if !self.reload.is_empty() && reload.is_none() {
            return None;
        }
        let hit = attack.hit();
        let spin = hit.zip(attack.time(&["loop"])).is_some_and(|(h, l)| h < l);
        Some(Timing {
            attack: (attack.duration, hit, spin),
            reload: reload.map(|r| (r.duration, r.hit())),
            open: self.clip(s, Action::ReloadOpen).map(|r| r.duration),
            next: attack.next().map(|(t, v)| (t, v.to_owned())),
            attach: attack.time(&["attach"]),
            jam: self.clip(s, Action::Jam).map(|r| r.duration),
            stem: s.swing.as_ref().unwrap_or(&self.attack).clone(),
            eject: attack.time(&["eject"]).is_some(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Timing {
    attack: (f32, Option<f32>, bool),
    reload: Option<(f32, Option<f32>)>,
    open: Option<f32>,
    next: Option<(f32, String)>,
    attach: Option<f32>,
    jam: Option<f32>,
    stem: String,
    eject: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub wearer: u32,
    pub frame: u32,
    pub form: u32,
    pub mask: u8,
    pub third_person: bool,
    pub profile: String,
    pub role: String,
    pub clip_hash: String,
    pub model_hash: String,
    pub attachment: String,
    pub serial: u64,
    pub seconds: f32,
    pub phase: f32,
    pub rate: f32,
    pub supported: bool,
    pub reason: &'static str,
    pub crossings: Vec<String>,
    pub clip_path: String,
    pub model_path: String,
    pub variant: String,
    pub priority: Vec<u8>,
    pub duration: f32,
    pub route: String,
    /// Action clock remains in the originating view. A mirrored pose has no events.
    pub clock_route: String,
    pub clock_seconds: f32,
    pub clock_third_person: bool,
    pub draw: Clip,
    pub has_glove: bool,
    pub bipl_only: bool,
    pub grip: Option<Clip>,
    pub pitch_up: Option<Clip>,
    pub pitch_down: Option<Clip>,
    pub underlay: Option<Clip>,
    pub aim_up: Option<Clip>,
    pub aim_down: Option<Clip>,
    pub attached: bool,
    pub released: bool,
    pub components: Vec<(String, String)>,
    pub blocking: bool,
    timing: Timing,
    generation: u64,
    presentation_only: bool,
    reload_audio: Option<ReloadAudioSpan>,
}

impl Record {
    /// Visual recovery for a consumed item; not a reusable equip or combat receipt.
    pub fn presentation_only(&self) -> bool { self.presentation_only }
    pub fn generation(&self) -> u64 { self.generation }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReloadAudioSpan {
    pub generation: u64,
    pub from: Option<f32>,
    pub to: f32,
    pub origin_hash: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SpentTail {
    selection: (u32, u8),
    owner: (u32, u32),
    serial: u64,
    attacks: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Dispatch {
    female: bool,
    selected: Option<(u32, u8)>,
    pair: Option<Arc<Pair>>,
    started: bool,
    generation: u64,
    serial: u64,
    wearer: Option<(u32, u32)>,
    counts: Option<[u32; 6]>,
    drawn: bool,
    blocking: bool,
    clock: Option<State>,
    origin: bool,
    elapsed: f32,
    waiting_release: bool,
    since_pulse: Option<f32>,
    closing_round: Option<u32>,
    pending: Option<Box<[Record; 2]>>,
    confirmed: bool,
    confirmed_gap: bool,
    previous: Option<(u32, u32, u32, u8, bool, u64)>,
    receipt: bool,
    last_eject: Option<u64>,
    last_reload_audio: Option<u64>,
    spent_tail: Option<SpentTail>,
    heavy_trace_state: Option<&'static str>,
    // Consumer validation and a camera-only miss are distinct from a draw receipt.
    paired: bool,
    culled: Option<u64>,
    admitted: Option<Admission>,
}

// Only Started after an ordinary permission check can mint this token.
// attacks counts simulation starts. The next sample creates a new presentation
// serial, even if its camera differs from the one that admitted the input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Admission {
    owner: (u32, u32),
    selection: (u32, u8),
    attacks: u32,
    serial: u64,
}

#[derive(Debug)]
pub(super) enum MeleeGate {
    Open,
    Continue(super::ClipTiming),
    Closed(&'static str),
}

fn action_trace() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("F4PAPORT_TRACE_VIEWS").as_deref() == Some(std::ffi::OsStr::new("1")))
}

pub(super) fn tracing() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("F4PAPORT_TRACE_MELEE").as_deref() == Some(std::ffi::OsStr::new("1")))
}

impl Dispatch {
    pub(super) fn trace_melee(&self, detail: std::fmt::Arguments<'_>) {
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        static LEFT: AtomicU32 = AtomicU32::new(4096);
        if !tracing() || LEFT.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_err() {
            return;
        }
        let r = self.pending.as_ref().map(|p| &p[0]);
        bevy::prelude::info!(
            "F4PAPORT_MELEE generation={} owner={:?} serial={} paired={} receipt={} culled={:?} admitted={:?} sample={:?} {}",
            self.generation, self.wearer, self.serial, self.paired, self.receipt, self.culled,
            self.admitted, r.map(|x| (x.third_person, x.form, x.mask, &x.profile, &x.role, &x.clock_route,
                x.clock_third_person, x.clock_seconds, x.phase, &x.timing.stem, x.rate)), detail
        );
    }

    pub(super) fn remember_melee(&mut self, attacks: u32) {
        self.admitted = self.pending.as_ref().filter(|p| {
            self.paired && self.drawn && self.permits(Some(p[0].form), p[0].mask)
                && self.pair.as_ref().is_some_and(|v| v.views[0].wave == 4)
                && self.counts.is_some_and(|v| v[0].wrapping_add(1) == attacks)
        }).map(|p| Admission {
            owner: (p[0].wearer, p[0].frame),
            selection: (p[0].form, p[0].mask),
            attacks,
            serial: self.serial.wrapping_add(1),
        });
    }

    pub(super) fn forget_melee(&mut self) {
        self.admitted = None;
    }

    fn continued_timing(&self, selection: (u32, u8), attacks: u32, stem: &str) -> Option<super::ClipTiming> {
        let r = &self.pending.as_ref()?[0];
        let owner = (r.wearer, r.frame);
        // The only allowed discontinuities: an explicitly withheld last draw,
        // or a validated camera change on the first sample of this exact swing.
        let camera_miss = self.culled.is_some_and(|g| g.wrapping_add(1) == self.generation)
            || self.previous == Some((r.wearer, r.frame, r.form, r.mask, !r.third_person, r.serial.wrapping_sub(1)));
        if !camera_miss || self.receipt || self.confirmed || self.started || !self.paired
            || self.admitted != Some(Admission { owner, selection, attacks, serial: r.serial })
            || self.wearer != Some(owner) || (r.form, r.mask) != selection
            || self.selected != Some(selection) || !self.drawn || self.counts?[0] != attacks
            || r.generation != self.generation || r.serial != self.serial || !r.supported
            || r.role != "attack" || !r.attached || r.released || !r.phase.is_finite()
            || self.clock.as_ref()?.action != Action::Attack
            || self.clock.as_ref()?.swing.as_deref()? != stem || r.timing.stem != stem
        {
            return None;
        }
        // No publication to WeaponAnim, no ejects and no draw confirmation.
        let t = &r.timing;
        Some(super::clip_timing(Some(t.attack), None, None,
            t.next.as_ref().map(|(time, key)| (*time, key.as_str())), None))
    }

    /// Discard transient authority even when a subsequent item reuses the same FormID.
    #[track_caller]
    pub fn invalidate(&mut self) {
        if self.admitted.is_some() && tracing() {
            let site = std::panic::Location::caller();
            self.trace_melee(format_args!("invalidate at={}:{}", site.file().rsplit(['/', '\\']).next().unwrap_or("?"), site.line()));
        }
        let pair = self.pair.take();
        *self = Self {
            pair,
            female: self.female,
            selected: self.selected,
            generation: self.generation.wrapping_add(1),
            serial: self.serial,
            heavy_trace_state: self.heavy_trace_state,
            ..Self::default()
        };
    }
    // Called only after the simulation accepted the release and removed the last item.
    pub(super) fn remember_last_release(&mut self, form: u32, mask: u8, attacks: u32) {
        let Some(a) = self.pending.as_ref().map(|v| &v[0]) else { return };
        let owner = (a.wearer, a.frame);
        let selection = (form, mask);
        let matches = self.wearer == Some(owner) && self.selected == Some(selection)
            && (a.form, a.mask) == selection && self.drawn && self.receipt
            && a.role == "attack" && a.generation == self.generation
            && self.counts.is_some_and(|c| c[0].wrapping_add(1) == attacks)
            && self.clock.as_ref().and_then(|s| self.pair.as_ref()?.views[self.origin as usize].clip(s, Action::Attack))
                .and_then(|t| t.time(&["release"])).is_some();
        if matches {
            self.spent_tail = Some(SpentTail { selection, owner, serial: a.serial, attacks });
        }
    }

    // The stock inventory already picked fists. Keep only old pose authority in that case.
    pub(super) fn selection_changed(&mut self, old: Option<(u32, u8)>, now_empty: bool, attacks: u32) {
        if !self.spent_tail.is_some_and(|tail| Some(tail.selection) == old && now_empty && tail.attacks == attacks) {
            self.invalidate();
        } else {
            self.receipt = false;
            self.admitted = None;
        }
    }

    pub(super) fn trace_heavy_combat(&mut self, form: Option<u32>, mask: u8, out: bool, ready: bool) {
        if !action_trace() || form != Some(0x0000433f) { return; }
        let reason = match self.pending.as_ref().map(|p| &p[0]) {
            None => "no-pending",
            Some(r) if r.generation != self.generation => "generation",
            Some(r) if r.form != 0x0000433f || r.mask != mask => "wrong-selection",
            Some(r) if !r.supported || r.presentation_only => "no-action",
            Some(r) if matches!(r.role.as_str(), "equip" | "unequip") => "draw-transition",
            Some(_) if !self.receipt => "no-draw-receipt",
            Some(_) if !ready => "not-ready",
            Some(_) => "cycle",
        };
        if self.heavy_trace_state.replace(reason) != Some(reason) {
            bevy::prelude::info!("F4PAPORT_ACTION gate={reason} gen={} serial={} owner={:?} form=0000433F:{mask} out={out} ready={ready} paired={} confirmed={} receipt={} active={:?}",
                self.generation, self.serial, self.wearer, self.paired, self.confirmed, self.receipt,
                self.pending.as_ref().map(|p| (&p[0].profile, &p[0].role, p[0].third_person, p[0].phase)));
        }
    }

    pub fn begin_frame(&mut self, worn: bool) {
        if !worn {
            self.invalidate();
            return;
        }
        if self.started || (self.pending.is_some() && !self.confirmed) {
            self.invalidate();
        }
        self.previous = self.pending.take().filter(|_| self.confirmed && !self.confirmed_gap).map(|p| {
            (
                p[0].wearer,
                p[0].frame,
                p[0].form,
                p[0].mask,
                p[0].third_person,
                p[0].serial,
            )
        });
        self.paired = false;
        self.confirmed = false;
        self.confirmed_gap = false;
        self.started = true;
        self.blocking = false;
        self.generation = self.generation.wrapping_add(1);
        self.receipt = false;
    }
    pub fn set_female(&mut self, female: bool) {
        if self.female != female {
            let started = self.started;
            self.invalidate();
            self.started = started;
            self.female = female;
        }
    }
    pub fn set_blocking(&mut self, blocking: bool) {
        self.blocking = blocking
    }
    pub fn permits(&self, form: Option<u32>, mask: u8) -> bool {
        self.receipt
            && self.pending.as_ref().is_some_and(|p| {
                !p[0].presentation_only
                    && p[0].generation == self.generation
                    && Some(p[0].form) == form
                    && p[0].mask == mask
                    && p[0].supported
                    && !matches!(p[0].role.as_str(), "equip" | "unequip")
            })
    }
    pub fn companion(&self, r: &Record) -> Option<Record> {
        self.pending
            .as_ref()
            .filter(|p| &p[0] == r)
            .map(|p| p[1].clone())
    }
    /// Revalidate continuity after the view owner has checked both samples. A
    /// view switch never authorises an unrelated owner, action or stale draw.
    pub fn paired_ready(&mut self, a: &Record, b: &Record) {
        if self
            .pending
            .as_ref()
            .is_none_or(|p| &p[0] != a || &p[1] != b)
            || !a.supported
            || !b.supported
            || a.serial != b.serial
            || a.third_person == b.third_person
        {
            return;
        }
        self.paired = true;
        if !a.presentation_only && self.previous == Some((a.wearer, a.frame, a.form, a.mask, b.third_person, a.serial)) {
            self.receipt = true;
        }
    }
    // The close portion is selected on the last round only. A new round or
    // owner cannot inherit this marker.
    pub(super) fn mark_closing_round(&mut self, round: u32) {
        self.closing_round = Some(round);
    }
    /// Valid, paired, sampled poses missed only the active camera's visibility list.
    /// Unlike a bad owner or bad hash, that is not a new draw. Keep the clock
    /// but discard both samples and all authority, including same-view carry.
    pub fn withhold_draw(&mut self, active: &Record, companion: &Record) -> bool {
        if self.confirmed || self.started || self.pending.as_ref()
            .is_none_or(|p| &p[0] != active || &p[1] != companion)
        {
            self.invalidate();
            return false;
        }
        self.culled = self.paired.then_some(self.generation);
        if self.admitted.is_some() && tracing() {
            self.trace_melee(format_args!("withhold reason=missing-visible-part"));
        }
        self.paired = false;
        self.pending = None;
        self.previous = None;
        self.receipt = false;
        true
    }
    /// No authorisation from an attachment, companion, stale request or hidden camera.
    /// The exact sampled equip clip may deliberately hide every handheld entity for
    /// a short authored interval after Attach (e.g. the base minigun). Keep its clock
    /// without turning a hidden part into a successful draw or a combat receipt.
    pub fn confirm_authored_draw_gap(&mut self, active: &Record, companion: &Record) -> bool {
        if self.confirmed || self.started || !self.paired
            || active.generation != self.generation || !active.supported
            || active.role != "equip" || active.presentation_only
            || !active.attached || active.released
            || self.pending.as_ref().is_none_or(|p| &p[0] != active || &p[1] != companion)
        { return false; }
        self.confirmed = true;
        self.confirmed_gap = true;
        self.receipt = false;
        true
    }

    pub fn confirm(
        &mut self,
        r: &Record,
        actual_clip_hash: &str,
        actual_model_hash: &str,
        actual_role: &str,
        camera_third: bool,
        fov_degrees: f32,
    ) -> bool {
        if self.confirmed {
            return false;
        }
        let ok = self.pending.as_ref().is_some_and(|p| &p[0] == r)
            && r.supported
            && actual_clip_hash == r.clip_hash
            && actual_model_hash == r.model_hash
            && r.role == actual_role
            && camera_third == r.third_person
            && fov_degrees.is_finite()
            && fov_degrees > 0.
            && fov_degrees < 180.;
        if !ok {
            self.invalidate();
            return false;
        }
        self.culled = None;
        self.confirmed = true;
        self.receipt = !r.presentation_only;
        true
    }

    fn sample(
        &mut self,
        wearer: u32,
        frame: u32,
        form: u32,
        mask: u8,
        third: bool,
        drawn: bool,
        aiming: bool,
        sneak: bool,
        dt: f32,
        sig: Signals,
    ) -> Option<Record> {
        if !self.started {
            return None;
        }
        let now_fists = form == 0x1f4;
        let tail = self.spent_tail.filter(|t| now_fists && drawn
            && t.owner == (wearer, frame) && t.serial == self.serial
            && sig.counts[0] == t.attacks && !sig.held);
        if now_fists && self.spent_tail.is_some() && tail.is_none() {
            return None;
        }
        let presentation_only = tail.is_some();
        let (form, mask) = tail.map_or((form, mask), |t| t.selection);
        if self.selected != Some((form, mask)) {
            self.invalidate();
            self.selected = Some((form, mask));
            self.pair = Pair::local(form, mask).map(Arc::new);
            self.started = true;
        }
        let pair = self.pair.as_ref()?.clone();
        if !self.started
            || wearer == 0
            || frame == 0
            || form != pair.form
            || mask != pair.mask
            || !dt.is_finite()
            || !(0.0..=1.0).contains(&dt)
        {
            return None;
        }
        self.started = false;
        if self.wearer != Some((wearer, frame)) {
            self.admitted = None;
            self.culled = None;
            self.wearer = Some((wearer, frame));
            self.clock = None;
            self.counts = None;
            self.drawn = false;
            self.waiting_release = false;
        }
        let current = &pair.views[third as usize];
        let [attack, reload, round, jam, wind, spin] =
            self.counts.replace(sig.counts).unwrap_or(sig.counts);
        let hits = attack != sig.counts[0];
        let begin = wind != sig.counts[4] || spin != sig.counts[5];
        let armed = begin || self.waiting_release;
        if begin {
            self.waiting_release = true
        }
        if hits {
            self.waiting_release = false
        }
        let wanted = if self.blocking || (current.wave == 4 && aiming) {
            Action::Block
        } else {
            Action::Aim
        };
        let state = State {
            action: wanted,
            aimed: aiming && current.wave != 4,
            sneak,
            swing: sig.swing.map(|s| s.to_ascii_lowercase()),
        };
        let old = self.clock.as_ref().map(|s| s.action);
        let ended = if let Some(s) = &self.clock {
            let c = pair.views[self.origin as usize].clip(s, s.action)?;
            self.elapsed >= c.duration
        } else {
            true
        };
        // Match player_body's native repeat rule for the catalog's continuous
        // non-melee tracks. New starts, stance/aim changes, and other actions
        // interrupt; repeated pulses on the same track do not replay the intro.
        let repeating = if current.wave != 4 && !ended && !begin {
            self.clock.as_ref()
                .filter(|s| s.action == Action::Attack && s.aimed == state.aimed && s.sneak == sneak)
                .and_then(|s| pair.views[self.origin as usize].clip(s, Action::Attack))
                .and_then(Track::repeated_segment)
        } else {
            None
        };
        let start = if presentation_only {
            // No new action, repeat, attach, or inventory authority for the old selection.
            if ended || old != Some(Action::Attack) { return None; }
            None
        } else if self.drawn != drawn {
            self.drawn = drawn;
            self.waiting_release = false;
            Some(if drawn {
                Action::Equip
            } else {
                Action::Unequip
            })
        } else if !drawn {
            if old != Some(Action::Unequip) || ended {
                return None;
            }
            None
        } else if jam != sig.counts[3] {
            Some(Action::Jam)
        } else if round != sig.counts[2] {
            Some(Action::Round)
        } else if reload != sig.counts[1] {
            Some(if current.clip(&state, Action::ReloadOpen).is_some() {
                Action::ReloadOpen
            } else {
                Action::Reload
            })
        } else if begin || (hits && !armed && repeating.is_none()) {
            Some(Action::Attack)
        } else if ended {
            Some(wanted)
        } else if old.is_some_and(Action::looping)
            && self
                .clock
                .as_ref()
                .is_some_and(|s| s.action != wanted || s.aimed != state.aimed || s.sneak != sneak)
        {
            Some(wanted)
        } else {
            None
        };
        if let Some(action) = start {
            self.since_pulse = None;
            self.serial = self.serial.wrapping_add(1);
            self.origin = third;
            self.elapsed = 0.;
            if action != Action::Attack {
                self.waiting_release = false
            }
            self.clock = Some(State { action, ..state });
        }
        let s = self.clock.as_ref()?;
        let origin = &pair.views[self.origin as usize];
        let c = origin.clip(s, s.action)?;
        let timing = origin.timing(s)?;
        let (raw, base) = match s.action {
            Action::Equip | Action::Unequip => (sig.equip_rate, 1.0),
            Action::Attack => (sig.attack_rate, origin.multiplier),
            Action::Reload | Action::ReloadOpen | Action::Round | Action::Jam => {
                (sig.reload_rate, 1.0)
            }
            _ => (1.0, 1.0),
        };
        let rate = checked_rate(if raw == 0. { base } else { raw })?;
        let prev = self.elapsed;
        let mut upper = c.duration;
        let holding = !presentation_only && s.action == Action::Attack && sig.held && !hits;
        if holding {
            // A held item must not visually release or cross its event key.
            let hit = c.hit()?;
            upper = f32::from_bits(hit.to_bits().saturating_sub(1)).max(prev);
        }
        self.elapsed = (prev + dt * rate).min(upper);
        if s.action == Action::Attack && hits && (armed || presentation_only) {
            if let Some(hit) = c.hit() {
                self.elapsed = self.elapsed.max(hit);
            }
        }
        // This is a visual clock only. A wrap must not issue a new Fire
        // marker, reset the action serial or extend gameplay permission.
        if presentation_only {
            let release = c.time(&["release"])?;
            self.elapsed = self.elapsed.max(release);
            if self.elapsed >= c.duration { return None; }
        }
        let mut crossed_to = self.elapsed;
        if !presentation_only && s.action == Action::Attack && origin.wave != 4 {
            if hits {
                self.since_pulse = Some(0.);
            }
            if let Some(age) = &mut self.since_pulse {
                *age += dt;
                if let Some((from, to)) = c.repeated_segment() {
                    // Same hold as nvforever/player_body.rs::LOOP_HOLD.
                    if *age <= 0.25 && self.elapsed >= to {
                        crossed_to = to;
                        self.elapsed = from + (prev + dt * rate - to).rem_euclid(to - from);
                    }
                }
            }
        }
        let phase = (self.elapsed / c.duration).clamp(0., 1.);
        let make = |view: bool, mirror: bool| -> Option<Record> {
            let v = &pair.views[view as usize];
            let active = v.clip(s, s.action)?;
            let (seconds, slope) = c.mapped(active, self.elapsed);
            let closing = self.closing_round == Some(sig.counts[2]) && s.action == Action::Round;
            let active = if closing { v.route_at(s, active, seconds) } else { active };
            let aim = v.clip(s, Action::Aim)?;
            let under_t = if s.action == Action::Aim {
                seconds
            } else {
                self.elapsed.rem_euclid(aim.duration)
            };
            let underlay = (s.action == Action::Attack).then(|| aim.at(under_t));
            let grip = v
                .clips
                .iter()
                .find(|a| a.role == "grip")
                .map(|g| g.at(seconds.min(g.duration)));
            let (attached, released) = if presentation_only { (false, true) } else { c.drawn(s.action, self.elapsed, holding) };
            let (model, model_hash) =
                if let Some((p, h)) = v.female.as_ref().filter(|_| self.female) {
                    (p, h)
                } else {
                    (&v.model, &v.model_hash)
                };
            let components = model
                .split(';')
                .zip(model_hash.split(';'))
                .map(|(p, h)| (p.to_owned(), h.to_owned()))
                .collect();
            let crossings = if mirror || presentation_only {
                Vec::new()
            } else {
                c.events
                    .iter()
                    .filter(|(t, _)| {
                        (*t > prev || (start.is_some() && *t == 0.)) && *t <= crossed_to
                    })
                    .map(|(t, k)| format!("{t}:{k}"))
                    .collect()
            };
            // Empty PRN means inherit the native action's drawn parent, not an arbitrary bone.
            let socket = if s.action == Action::Unequip && attached {
                aim
            } else {
                active
            };
            let parent = if !socket.parent.is_empty() {
                &socket.parent
            } else if !aim.parent.is_empty() {
                &aim.parent
            } else {
                &v.clip(s, Action::Equip)?.parent
            };
            let attachment = parent.split(" -at ").next()?.trim().to_owned();
            Some(Record {
                wearer,
                frame,
                form,
                mask,
                third_person: view,
                profile: v.profile.clone(),
                role: s.action.name().into(),
                clip_hash: active.hash.clone(),
                model_hash: model_hash.clone(),
                attachment,
                serial: self.serial,
                seconds,
                phase,
                rate: rate * slope,
                supported: true,
                reason: if mirror {
                    "display-only"
                } else {
                    "exact paired route, draw required"
                },
                crossings,
                clip_path: active.path.clone(),
                model_path: model.clone(),
                variant: active.variant.clone(),
                priority: active.priority.clone(),
                duration: active.duration,
                route: active.route.clone(),
                clock_route: if closing { origin.route_at(s, c, self.elapsed) } else { c }.route.clone(),
                clock_seconds: self.elapsed,
                clock_third_person: self.origin,
                draw: v.clip(s, Action::Equip)?.at(0.),
                has_glove: v.has_glove,
                bipl_only: v.bipl_only,
                grip,
                pitch_up: v.pitched(s, active, seconds, "up"),
                pitch_down: v.pitched(s, active, seconds, "down"),
                aim_up: underlay
                    .as_ref()
                    .and_then(|_| v.pitched(s, aim, under_t, "up")),
                aim_down: underlay
                    .as_ref()
                    .and_then(|_| v.pitched(s, aim, under_t, "down")),
                underlay,
                attached,
                released,
                components,
                blocking: s.action == Action::Block,
                timing: timing.clone(),
                generation: self.generation,
                presentation_only,
                reload_audio: (!mirror && !presentation_only
                    && matches!(s.action, Action::Reload | Action::ReloadOpen | Action::Round))
                    .then(|| ReloadAudioSpan {
                        generation: self.generation,
                        from: start.is_none().then_some(prev),
                        to: self.elapsed,
                        origin_hash: c.hash.clone(),
                    }),
            })
        };
        let active = make(third, false)?;
        let companion = make(!third, true)?;
        self.receipt = !presentation_only && self.previous.is_some_and(|(w, f, item, m, t, _)| {
            (w, f, item, m, t) == (wearer, frame, form, mask, third)
        });
        self.pending = Some(Box::new([active.clone(), companion]));
        Some(active)
    }
}

#[cfg(test)]
mod action_contract {
    use super::*;

    // Synthetic clocks exercise contracts independently of installed
    // games. Exact local-game parity is checked by the Prepare producer.
    fn fixture_pair(form: u32) -> Pair {
        let track = |role: &str, variant: &str, keys: &[(f32, &str)]| Track {
            route: format!("test-{role}"), sneak: false, role: role.into(),
            variant: variant.into(), path: format!("meshes/test/{role}.kf"),
            hash: "a".repeat(64), duration: 1., priority: vec![20],
            parent: "Weapon".into(),
            events: keys.iter().map(|(t,k)|(*t,(*k).to_owned())).collect(),
        };
        let views = std::array::from_fn(|i| View {
            profile: format!("synthetic-{i}"), model: "meshes/test/item.nif".into(),
            model_hash: "b".repeat(64), attack: "attackright".into(),
            reload: "synthetic-reload".into(), multiplier: 1.,
            wave: if matches!(form,0x4330|0x433c) {5} else {1},
            has_glove:false, bipl_only:false, female:None,
            clips: vec![
                track("equip","base",&[(0.4,"attach")]),
                track("unequip","base",&[(0.6,"detach")]),
                track("aim","hip:level",&[]),
                track("attack","hip:attackright",&[(0.15,"release"),(0.35,"attach")]),
                track("reload","synthetic-reload",&[(0.7,"hit")]),
            ],
        });
        Pair { form, mask:0, views }
    }

    #[test]
    fn noncanonical_external_catalog_is_never_admitted() {
        assert!(verify_worn_catalog(b"WORN_V1".to_vec()).is_err());
        assert!(verify_worn_catalog(vec![0;1_248_468]).is_err());
    }

    fn state(form: u32, action: Action) -> Dispatch {
        Dispatch {
            selected: Some((form, 0)),
            pair: Some(Arc::new(fixture_pair(form))),
            started: true,
            generation: 1,
            serial: 7,
            wearer: Some((0x14, 0xff000002)),
            counts: Some([2, 0, 0, 0, 0, 0]),
            drawn: true,
            clock: Some(State { action, ..State::default() }),
            ..Dispatch::default()
        }
    }

    #[test]
    fn consumed_items_keep_only_the_empty_pose_after_attach() {
        for form in [0x4330, 0x433c] {
            let mut d = state(form, Action::Attack);
            let t = d.pair.as_ref().unwrap().views[0].clip(d.clock.as_ref().unwrap(), Action::Attack).unwrap();
            d.elapsed = t.time(&["attach"]).unwrap();
            d.spent_tail = Some(SpentTail { selection: (form, 0), owner: (0x14, 0xff000002), serial: 7, attacks: 3 });
            let sig = Signals { counts: [3, 0, 0, 0, 0, 0], ..Signals::default() };
            let r = d.sample(0x14, 0xff000002, 0x1f4, 0, true, true, false, false, 0.01, sig.clone()).unwrap();
            let peer = d.companion(&r).unwrap();
            d.paired_ready(&r, &peer);
            assert!(d.confirm(&r, &r.clip_hash, &r.model_hash, &r.role, true, 65.));
            assert!(r.presentation_only() && r.released && !r.attached);
            assert!(r.crossings.is_empty() && peer.crossings.is_empty());
            assert!(!d.permits(Some(form), 0) && !d.permits(Some(0x1f4), 0));
            d.begin_frame(true);
            let sig = Signals { counts: [4, 0, 0, 0, 0, 0], ..sig };
            assert!(d.sample(0x14, 0xff000002, 0x1f4, 0, false, true, false, false, 0.01, sig).is_none());
        }
    }

    #[test]
    fn authored_equip_gap_advances_clock_but_never_carries_a_receipt() {
        let mut d = state(0x433f, Action::Equip);
        d.elapsed = 0.49;
        let sig = Signals { counts: [2, 0, 0, 0, 0, 0], ..Signals::default() };
        let a = d.sample(0x14, 0xff000002, 0x433f, 0, true, true, false, false, 0.025, sig.clone()).unwrap();
        let b = d.companion(&a).unwrap();
        assert!(a.attached && a.role == "equip");
        d.paired_ready(&a, &b);
        assert!(d.confirm_authored_draw_gap(&a, &b));
        assert!(!d.permits(Some(0x433f), 0));
        d.begin_frame(true);
        let shown = d.sample(0x14, 0xff000002, 0x433f, 0, true, true, false, false, 0.035, sig).unwrap();
        assert_eq!(a.serial, shown.serial);
        assert!(shown.clock_seconds > 0.5333 && d.previous.is_none());
        assert!(!d.receipt);
    }

    #[test]
    fn reload_origin_does_not_change_when_the_player_changes_view() {
        let mut d = state(0xcd53a, Action::Aim);
        let sig = Signals { counts: [2, 1, 0, 0, 0, 0], reload_rate: 1., ..Signals::default() };
        let a = d.sample(0x14, 0xff000002, 0xcd53a, 0, true, true, false, false, 0.13, sig.clone()).unwrap();
        assert!(a.clock_third_person);
        assert!(a.reload_audio.as_ref().unwrap().from.is_none());
        assert!(d.confirm(&a, &a.clip_hash, &a.model_hash, &a.role, true, 65.));
        d.begin_frame(true);
        let b = d.sample(0x14, 0xff000002, 0xcd53a, 0, false, true, false, false, 0.64, sig).unwrap();
        let span = b.reload_audio.as_ref().unwrap();
        assert!(!b.third_person && b.clock_third_person);
        assert_eq!(a.serial, b.serial);
        assert_eq!(span.from, Some(a.clock_seconds));
        assert_eq!(span.origin_hash, a.clip_hash);
        assert!(d.companion(&b).unwrap().reload_audio.is_none());
    }
}

impl super::WeaponAnim {
    pub(super) fn melee_gate(&self, selection: (u32, u8), worn_item: bool, drawn: bool,
        broken: bool, live: Option<&str>) -> MeleeGate {
        use MeleeGate::*;
        if !worn_item {
            return if self.ready { Open } else { Closed("not-ready") };
        }
        if !drawn || broken || self.drawing || self.holstering {
            return Closed("interrupted");
        }
        if self.worn_action.permits(Some(selection.0), selection.1) {
            return if self.ready { Open } else { Closed("not-ready") };
        }
        // The preliminary body.ready is the bare-fists flag, not item readiness.
        // Require a validated drawn item and the current swing; never accept it
        // as authority to start or chain an attack.
        if let Some(stem) = live.filter(|s| Some(*s) == self.swing.as_deref()) {
            if let Some(timing) = self.worn_action.continued_timing(selection, self.attacks, stem) {
                return Continue(timing);
            }
        }
        Closed("no-matching-admission")
    }


    /// Update::BodySet only, once per active worn frame. The game remains
    /// authoritative for action starts, cadence, inventory and interruptions.
    #[allow(clippy::too_many_arguments)]
    pub fn worn_request(
        &mut self,
        wearer: u32,
        frame: u32,
        form: u32,
        mask: u8,
        third_person: bool,
        drawn: bool,
        aiming: bool,
        sneak: bool,
        dt: f32,
    ) -> Option<Record> {
        let sig = Signals {
            counts: [
                self.attacks,
                self.reloads,
                self.reload_rounds,
                self.jams,
                self.wind_ups,
                self.spin_ups,
            ],
            held: self.throw_held,
            swing: self.swing.clone(),
            attack_rate: self.attack_rate,
            reload_rate: self.reload_rate,
            equip_rate: self.equip_rate,
        };
        let result = if self.t45_bare_fists_only {
            self.worn_action.sample(
                wearer,
                frame,
                form,
                mask,
                third_person,
                drawn,
                aiming,
                sneak,
                dt,
                sig,
            )
        } else {
            None
        };
        if result.is_none() {
            self.worn_action.invalidate()
        }
        result
    }

    /// Idempotent timing readback. Only an actually confirmed, active draw can
    /// advance a presentation event counter; no mirrored or gameplay events.
    pub fn has_worn_empty_tail(&self) -> bool {
        self.t45_bare_fists_only && self.worn_action.spent_tail.is_some()
    }

    pub fn take_confirmed_worn_reload_audio(&mut self, r: &Record) -> Option<ReloadAudioSpan> {
        let d = &mut self.worn_action;
        let span = r.reload_audio.as_ref()?;
        if !self.t45_bare_fists_only || !d.confirmed || r.presentation_only
            || d.generation != span.generation || d.last_reload_audio == Some(span.generation)
            || d.pending.as_ref().is_none_or(|p| &p[0] != r)
        { return None; }
        let clips_are_exact = d.pending.as_ref()?.iter().any(|v|
            v.third_person == r.clock_third_person && v.clip_hash == span.origin_hash);
        if !clips_are_exact { return None; }
        d.last_reload_audio = Some(span.generation);
        Some(span.clone())
    }

    pub fn worn_apply_timing(&mut self, r: &Record) {
        if !self.t45_bare_fists_only
            || !self.worn_action.receipt
            || !self
                .worn_action
                .pending
                .as_ref()
                .is_some_and(|p| &p[0] == r)
        {
            return;
        }
        let t = &r.timing;
        self.timing = super::clip_timing(
            Some(t.attack),
            t.reload,
            t.open,
            t.next.as_ref().map(|(t, v)| (*t, v.as_str())),
            t.attach,
        );
        self.timing.jam_len = t.jam;
        self.timed = Some(t.stem.clone());
        self.ejects_on_key = t.eject;
        self.drawing = r.role == "equip";
        self.holstering = r.role == "unequip";
        self.ready = !self.drawing && !self.holstering;
        if self.worn_action.confirmed
            && self.worn_action.last_eject != Some(r.generation)
            && r.role == "attack"
        {
            let n = r
                .crossings
                .iter()
                .filter(|e| {
                    e.split_once(':')
                        .is_some_and(|(_, k)| k.trim().eq_ignore_ascii_case("eject"))
                })
                .count();
            self.ejects = self.ejects.wrapping_add(n as u32);
            self.worn_action.last_eject = Some(r.generation);
        }
    }
}
