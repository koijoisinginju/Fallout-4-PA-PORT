//! Authenticated generated FO4 part catalog. An ordinary /2 pack cannot make this
//! resource: the new catalog role must be in a future exact, checked mount closure.
use super::checked_source_owner::{one_field, parse_owned, same_parse, winning};
use fnv_esm::{LoadOrder, Plugin, Record};
use fnv_install::fo4_port::source_contract::activation::MountGuard;
use fnv_sim::FormId;
use fnv_util::sha256;
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap,BTreeSet},fs::File,path::Path};

#[path = "checked_armor_dt.rs"]
mod checked_armor_dt;

const FORMAT: &str = "f4paport.armor-catalog/1";
const MAX_DEFS: usize = 2048;
const MAX_FRAMES: usize = 128;

const PARK_BIND_NAMES: [&str;34]=[
    "back_armor","chest","head","helmet_armor","l_pauldron","larm_forearm1",
    "larm_forearm_armor","larm_upperarm","larm_upperarm_armor","lleg_calf",
    "lleg_calf_armor1","lleg_calf_armor2","lleg_foot","lleg_thigh","lleg_thigh_armor","lleg_toe1",
    "pauldron_armor","pelvis","pelvis_armor","r_pauldron","rarm_forearm1","rarm_forearm_armor",
    "rarm_upperarm","rarm_upperarm_armor","rleg_calf","rleg_calf_armor1","rleg_calf_armor2",
    "rleg_foot","rleg_thigh","rleg_thigh_armor","rleg_toe1","spine1","spine2","tank_armor",
];
const PARK_BIND_SOURCES: [&str;2]=[
    "5d4bcd821eae64b8043bbfe76d81590c821c05ecb365a838057fa95eef03be1b",
    "4928f3317e970e3d5baf478fa1b7f1aa276b4e760d52381d83080ed63ac29b9b",
];
pub(crate) const PARK_BIND_CARRIER:&str="8665076fb84779fbeadd8358c1ea81be2f0a8ada3c7c0feca120392627602bc7";
pub(crate) type ParkBinds=BTreeMap<String,bevy::math::Mat4>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParkBindWire {
    schema:String, carrier:String, source_sha256:[String;2], mounts:Vec<ParkBindRow>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParkBindRow { bone:String, columns:[f32;9], translation:[f32;3] }
fn parse_park_binds(raw:&[u8])->Result<ParkBinds,String> {
    use bevy::math::{Mat4,Vec3};
    let wire:ParkBindWire=serde_json::from_slice(raw).map_err(|e|e.to_string())?;
    if wire.schema!="f4paport.armor-park-bind/1" || wire.carrier!=PARK_BIND_CARRIER
        || wire.source_sha256.iter().map(String::as_str).ne(PARK_BIND_SOURCES)
        || wire.mounts.len()!=PARK_BIND_NAMES.len()
    {return Err("armor parked bind input differs from its checked source".into());}
    let mut out=ParkBinds::new();
    for (row,expected) in wire.mounts.into_iter().zip(PARK_BIND_NAMES) {
        let t=Vec3::from_array(row.translation);
        let [a,b,c,d,e,f,g,h,i]=row.columns;
        let columns=[Vec3::new(a,b,c),Vec3::new(d,e,f),Vec3::new(g,h,i)];
        let [x,y,z]=columns;
        if row.bone!=expected || !t.is_finite() || t.length()>1.
            || !columns.iter().all(|v|v.is_finite()&&(v.length_squared()-1.).abs()<0.0003)
            || x.dot(y).abs()>0.0003 || y.dot(z).abs()>0.0003 || z.dot(x).abs()>0.0003
            || (x.cross(y).dot(z)-1.).abs()>0.0003 || a+e+i<2.98
        {return Err("invalid or unordered armor parked bind offset".into());}
        out.insert(row.bone,Mat4::from_cols(x.extend(0.),y.extend(0.),z.extend(0.),t.extend(1.)));
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub(crate) enum ArmorSlot { Head, Torso, ArmLeft, ArmRight, LegLeft, LegRight }
impl ArmorSlot {
    pub(crate) const ALL: [Self; 6] = [Self::Head, Self::Torso, Self::ArmLeft, Self::ArmRight, Self::LegLeft, Self::LegRight];
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Key {
    source: Origin, // official source ARMO
    variant: Option<Origin>, // optional checked official appearance OMOD
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Origin { plugin: String, local: u32 }

impl Key {
    /// Exact public spelling for the installed official key, never a form ID.
    pub(crate) fn console_name(&self) -> String {
        let encode = |o: &Origin| format!("{}:{:06X}", o.plugin, o.local);
        let base=encode(&self.source);
        self.variant.as_ref().map_or_else(||base.clone(), |v|format!("{base}+{}",encode(v)))
    }

    pub(crate) fn from_console(value:&str) -> Option<Self> {
        fn origin(value:&str) -> Option<Origin> {
            let (plugin, hex)=value.split_once(':')?;
            let plugin=plugin.to_ascii_lowercase();
            if !official(&plugin)||hex.is_empty()||hex.len()>6||!hex.bytes().all(|b|b.is_ascii_hexdigit()) {
                return None;
            }
            let local_id=u32::from_str_radix(hex,16).ok()?;
            local(local_id).then_some(Origin {plugin,local:local_id})
        }
        if value.len()>120 {return None;}
        let (src,variant)=match value.split_once('+') {
            Some((src,variant))=>(src,Some(origin(variant)?)),
            None=>(value,None),
        };
        let source=origin(src)?;
        if variant.as_ref()==Some(&source) {return None;}
        Some(Key {source,variant})
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Asset { role: String, sha256: String }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    key: Key,
    set_id: String,
    output_local: u32,
    slot: ArmorSlot,
    edid: String,
    label: String,
    mesh: Asset,
    materials: Vec<Asset>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameRow { placement_local:u32, base_local:u32, initial:Option<Initial> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Initial { source_furn:Origin, source_lvli:Origin, parts:[Option<Key>;6] }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: String,
    output_sha256: String,
    /// Only official inputs actually used by the local importer. Optional files
    /// are absent rather than encoded as empty or aliased forms.
    sources: Vec<String>,
    source_sha256: BTreeMap<String,String>,
    definitions: Vec<Row>,
    frames: Vec<FrameRow>,
}

pub(crate) struct Draft {
    header: Record,
    rows: Manifest,
    rated: bool,
    park_binds:Option<ParkBinds>,
    mount: MountGuard,
    sources: Vec<File>,
}

#[derive(Debug)]
pub(crate) struct Definition {
    pub(crate) native: FormId,
    pub(crate) slot: ArmorSlot,
    pub(crate) label: String,
    pub(crate) set_id: String,
    pub(crate) fingerprint: String,
    pub(crate) mesh_role: String,
    pub(crate) mesh_sha: String,
    pub(crate) texture_roles: Vec<String>,
    pub(crate) protection_dt: Option<u8>,
}

#[derive(Debug)]
pub(crate) struct AuthoredFrame {
    pub(crate) reference: u32,
    pub(crate) base: u32,
    pub(crate) provenance: String,
    pub(crate) initial: [Option<Key>;6],
}

pub(crate) struct Catalog {
    definitions: BTreeMap<Key, Definition>,
    pub(crate) rated: bool,
    frames: BTreeMap<u32, AuthoredFrame>, // stable plugin-local placement
    park_binds:Option<ParkBinds>,
    mount: MountGuard,
    _sources: Vec<File>,
}

fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}
fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}
fn local(n: u32) -> bool { n > 0 && n <= 0x00ff_ffff }
fn official(s: &str) -> bool {
    matches!(s, "fallout4.esm" | "dlcrobot.esm" | "dlcworkshop01.esm" | "dlccoast.esm" |
        "dlcworkshop02.esm" | "dlcworkshop03.esm" | "dlcnukaworld.esm" |
        "ccbgsfo4044-hellfirepowerarmor.esl" | "ccbgsfo4115-x02.esl" |
        "ccfsvfo4007-halloween.esl" | "ccotmfo4001-remnants.esl")
}
fn asset_ok(a: &Asset, mesh: bool) -> bool {
    let path = &a.role;
    path.len() <= 180 && path.split('/').all(|p| !p.is_empty() && p != "." && p != ".." &&
        p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.')))
        && (if mesh { path.starts_with("meshes/") && path.ends_with(".nif") }
           else { (path.starts_with("textures/") && path.ends_with(".dds"))
               || (path.starts_with("materials/") && path.ends_with(".bgsm")) })
        && digest(&a.sha256)
}
fn local_ref(rec: &Record) -> Option<u32> {
    let fields = rec.subrecords().ok()?;
    Some(u32::from_le_bytes(one_field(&fields, b"NAME")?.try_into().ok()?))
}
fn arm_wire(rec: &Record, d: &Row) -> bool {
    let Ok(v) = rec.subrecords() else { return false; };
    let exact = |tag, expected: &[u8]| one_field(&v, tag) == Some(expected);
    let nul = |s: &str| [s.as_bytes(), &[0]].concat();
    // No playable item, biped slots, script, enchantment or ordinary world model.
    rec.header.flags == 0 && v.len() == 4 && !v.iter().any(|f| f.extended)
        && exact(b"EDID", &nul(&d.edid)) && exact(b"FULL", &nul(&d.label))
        && exact(b"BMDT", &[0,0,0,0,0x60,0,0,0]) && exact(b"DATA", &[0; 12])
}
impl Manifest {
    fn all_calibrated(&self) -> bool {
        !self.definitions.is_empty() && self.definitions.iter().all(|d|
            checked_armor_dt::dt(&d.key, d.slot, &d.set_id).is_some())
    }

    fn parse(raw: &[u8], authorized_asset: impl Fn(&str, &str) -> bool) -> Result<Self, String> {
        if raw.is_empty() || raw.len() > 2 * 1024 * 1024 { return Err("armor catalog exceeds bounds".into()); }
        let m: Self = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
        if m.schema != FORMAT || !digest(&m.output_sha256) || m.sources.is_empty() || m.sources.len() > 11
            || m.definitions.is_empty() || m.definitions.len() > MAX_DEFS || m.frames.is_empty() || m.frames.len() > MAX_FRAMES
        { return Err("unrecognized armor catalog or empty roster".into()); }
        let sources = m.sources.iter().collect::<BTreeSet<_>>();
        if sources.len()!=m.sources.len() || sources.len()!=m.source_sha256.len()
            || m.sources.iter().any(|s| !official(s) || !m.source_sha256.get(s).is_some_and(|sha|digest(sha))) {
            return Err("ambiguous or non-official armor source".into());
        }
        let (mut keys, mut out, mut edids) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let origin = |o: &Origin| sources.contains(&o.plugin) && local(o.local);
        for r in &m.definitions {
            if !origin(&r.key.source) || r.key.variant.as_ref().is_some_and(|v| !origin(v) || v == &r.key.source)
                || !token(&r.set_id) || !local(r.output_local) || !token(&r.edid)
                || r.label.is_empty() || r.label.len() > 120 || r.label.chars().any(char::is_control)
                || !keys.insert(&r.key)
                || !out.insert(r.output_local) || !edids.insert(&r.edid) || r.materials.len() > 24
                || !asset_ok(&r.mesh, true) || !authorized_asset(&r.mesh.role, &r.mesh.sha256)
            { return Err("invalid, duplicate or unauthenticated armor definition".into()); }
            let mut names = BTreeSet::new();
            if r.materials.iter().any(|a| !asset_ok(a, false) || !names.insert(&a.role) || !authorized_asset(&a.role, &a.sha256)) {
                return Err("invalid or unpinned armor appearance dependency".into());
            }
        }
        for f in &m.frames {
            if !local(f.placement_local) || !local(f.base_local) || !out.insert(f.placement_local) {
                return Err("invalid or duplicate authored frame placement".into());
            }
        }
        let slots=m.definitions.iter().map(|r| (&r.key,r.slot)).collect::<BTreeMap<_,_>>();
        for f in &m.frames {
            if let Some(creation)=&f.initial {
                if !origin(&creation.source_furn) || !origin(&creation.source_lvli)
                    || creation.source_furn==creation.source_lvli
                    || ArmorSlot::ALL.into_iter().zip(&creation.parts).any(|(slot,key)|
                        key.as_ref().is_some_and(|k|slots.get(k)!=Some(&slot)))
                {return Err("invalid authored source fit or wrong anatomical side".into());}
            }
        }
        Ok(m)
    }
}

impl Draft {
    /// Return only the parser instance made directly from the same pinned ESP.
    /// Caller adds it to the actual load order, then consumes this draft with bind.
    pub(crate) fn prepare(guard: MountGuard) -> Result<(Plugin, Self), String> {
        let pin = guard.checked_production_armor_catalog_role()?;
        let rows = Manifest::parse(pin.bytes(), |p,s| pin.has_asset(p,s))?;
        // Production role already proves the ordinary writer, both masters and
        // the exact mounted cohort. Rate only official tuples covered by the
        // calibrated table; an incomplete subset is valid, an unknown row is not.
        let rated = rows.all_calibrated();
        if !rated {
            return Err("F4PAPORT catalog has an unrated or mis-slotted armor part".into());
        }
        let expected=rows.definitions.iter().flat_map(|r| std::iter::once(&r.mesh).chain(&r.materials))
            .map(|p|p.role.as_str()).collect::<BTreeSet<_>>();
        if expected!=guard.armor_asset_roles().collect::<BTreeSet<_>>() {
            return Err("unused or missing generated armor role".into());
        }
        let esp = pin.checked_esp()?;
        drop(pin);
        let park_wire=guard.checked_armor_park_binds()?.ok_or("Production armor catalog has no parked bind role")?;
        let park_binds=Some(parse_park_binds(&park_wire)?);
        if sha256::hex(&esp) != rows.output_sha256 { return Err("armor catalog ESP digest mismatch".into()); }
        let plugin = parse_owned(esp)?;
        let header = plugin.header_record().clone();
        let sources=rows.source_sha256.iter().map(|(n,h)|guard.checked_armor_source(n,h)).collect::<Result<Vec<_>,_>>()?;
        Ok((plugin, Self { header, rows, rated, park_binds, mount: guard, sources }))
    }

    pub(crate) fn verify_vfs(&self, vfs:&nvf_assets::GameData, package:&Path)->Result<(),String> {
        for relative in self.mount.armor_asset_roles() {
            let expected=package.join(relative).canonicalize().ok();
            let actual=vfs.vfs.loose_path(relative).and_then(|p|p.canonicalize().ok());
            if expected.is_none() || actual!=expected {return Err(format!("armor asset winner differs: {relative}"));}
        }
        Ok(())
    }

    pub(crate) fn bind(self, lo: &LoadOrder<'_>) -> Result<Catalog, String> {
        self.mount.check_mount()?;
        let mut owned = lo.plugins.iter().enumerate().filter(|(_, p)| same_parse(&self.header, p));
        let (slot, plugin) = owned.next().ok_or("armor catalog parsed owner absent")?;
        if owned.next().is_some() || plugin.header.is_master()
            || !plugin.name.eq_ignore_ascii_case(fnv_install::fo4_port::PLUGIN)
            || plugin.header.masters.len() != 1 || !plugin.header.masters[0].name.eq_ignore_ascii_case("FalloutNV.esm")
            || lo.records[slot].iter().filter(|r| r.header.sig == *b"ARMO").count() != self.rows.definitions.len()
        { return Err("armor catalog owned parser or armor roster differs".into()); }
        let owned_record = |n, sig| {
            let wire = (u32::from(plugin.self_index()) << 24) | n;
            let (global, rec) = winning(lo, slot, wire, sig)?;
            if lo.index.get(&global).is_none_or(|v| v.len() != 1) {
                return Err("armor catalog record has a peer override".into());
            }
            Ok::<_, String>((global, rec))
        };
        let mut definitions = BTreeMap::new();
        for d in self.rows.definitions {
            let (global, rec) = owned_record(d.output_local, b"ARMO")?;
            if !arm_wire(rec, &d) { return Err("armor catalog has an active or mismatched ARMO".into()); }
            // Runtime remapping and cosmetic display names cannot change the saved key.
            let ordered_assets = d.materials.iter().map(|a| (&a.role,&a.sha256)).collect::<BTreeMap<_,_>>();
            let fp = serde_json::to_vec(&(&d.key, d.slot, &d.mesh, ordered_assets)).map_err(|e| e.to_string())?;
            let protection_dt = if self.rated {
                Some(checked_armor_dt::dt(&d.key, d.slot, &d.set_id)
                    .ok_or("checked DT definition or slot mismatch")?)
            } else {
                None
            };
            definitions.insert(d.key, Definition {
                native: FormId(global), slot:d.slot,label:d.label,set_id:d.set_id,fingerprint:sha256::hex(&fp),
                mesh_role:d.mesh.role,mesh_sha:d.mesh.sha256,
                texture_roles:d.materials.into_iter().map(|a|a.role).collect(), protection_dt,
            });
        }
        let mut frames = BTreeMap::new();
        for f in self.rows.frames {
            let (reference, record) = owned_record(f.placement_local, b"REFR")?;
            let (base, model) = owned_record(f.base_local, b"FURN")?;
            let base_wire = (u32::from(plugin.self_index()) << 24) | f.base_local;
            if local_ref(record) != Some(base_wire) { return Err("armor frame does not link to checked furniture".into()); }
            let joined = [record.raw.as_ref(), model.raw.as_ref()].concat();
            frames.insert(f.placement_local, AuthoredFrame { reference, base, provenance: sha256::hex(&joined),
                initial:f.initial.map_or_else(||std::array::from_fn(|_|None),|initial|initial.parts) });
        }
        Ok(Catalog { definitions, rated: self.rated, frames, park_binds:self.park_binds, mount: self.mount, _sources:self.sources })
    }
}

impl Catalog {
    #[cfg(windows)]
    pub(crate) fn armor_handoff_offer(&self)
        -> Result<fnv_install::fo4_port::source_contract::activation::ArmorHandoffOffer<'_>,String>
    {
        self.mount.armor_handoff_offer()
    }
    pub(crate) fn park_binds(&self)->Option<&ParkBinds> {self.park_binds.as_ref()}
    pub(crate) fn selection_check(&self) -> Result<(), String> { self.mount.check_armor_catalog_selection() }
    pub(crate) fn live_check(&self) -> Result<(), String> { self.mount.check_mount() }
    pub(crate) fn definition(&self, k: &Key) -> Option<&Definition> { self.definitions.get(k) }
    pub(crate) fn frame(&self, k: u32) -> Option<&AuthoredFrame> { self.frames.get(&k) }
    pub(crate) fn authored_frames(&self)->impl Iterator<Item=(u32,&AuthoredFrame)> {
        self.frames.iter().map(|(k,v)|(*k,v))
    }
    pub(crate) fn by_mesh(&self,role:&str,sha:&str)->Option<&Definition> {
        let mut m=self.definitions.values().filter(|d|d.mesh_role==role && d.mesh_sha==sha);
        let one=m.next()?;
        m.next().is_none().then_some(one)
    }
    pub(crate) fn definition_keys(&self) -> impl Iterator<Item = &Key> { self.definitions.keys() }
    pub(crate) fn local_frame(&self, reference: u32) -> Option<(u32, &AuthoredFrame)> {
        self.frames.iter().find(|(_, f)| f.reference == reference).map(|(k,f)| (*k,f))
    }
}

#[cfg(test)]
#[path = "checked_armor_catalog_tests.rs"]
mod tests;
