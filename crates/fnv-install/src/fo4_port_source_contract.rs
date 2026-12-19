//! Source-only F4PAPORT validation shared by the launcher and the engine.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufReader, Read},
    path::{Path, PathBuf},
};

pub const SELECTOR: &str = "f4paport-source-selection-v1.txt";
pub const REQUEST: &str = "f4paport-source-last-request-v1.txt";
pub const STAGE: &str = "f4paport-source-v1";
pub const CONTRACT: &str = "F4PAPORT-source-manifest-v1.txt";
pub const HEAD: &str = "source-v1/weighted-head.f4ph";
pub const STARTUP: &str = "source-v1/native-startup.f4bind";
const RUNTIME_SCHEMA: &str = "F4PAPORT-source-runtime/2";
const ARMOR_SCHEMA: &str = "F4PAPORT-source-runtime/3-armor";
const ARMOR_ROLE: &str = "F4PAPORT-armor-catalog-v1.json";
const ARMOR_WORN_LOCAL: &str = "source-v1/armor-worn-local13.f4wo";
const ARMOR_PARK_BIND: &str = "source-v1/armor-park-bind-v1.json";
const ARMOR_WORN_CATALOG: &str = "source-v1/worn-catalog-v1.tsv";
const ARMOR_WORN_CATALOG_SHA: &str = "c231cc3448e1dd249d752e4f057679d19d61190cbb9feea265b2c49a8aca98d9";
const ARMOR_WORN_EXTERIOR: &str = "source-v1/worn-exterior-guide-v1.tsv";
const ARMOR_WORN_EXTERIOR_SHA: &str = "48ae7b36096b412cd54022a5fe006ba5c9b4b19a64081c480558b44d9948d2d1";
const BODY: &str = "F4PAPORT-v2";
const TINT: [(&str, usize, usize); 3] = [
    ("hands", 512, 37219),
    ("body", 640, 224781),
    ("neck", 640, 15061),
];
const CORE: [&str; 12] = [
    "F4PAPORT.esp",
    "inner-worn-skin.json",
    "paired-poses.json",
    "meshes/T45StockProbe/T45StockFrame.nif",
    "meshes/characters/_male/idleanims/nvft45pa/NVFT45Enter01.kf",
    "meshes/characters/_male/idleanims/nvft45pa/NVFT45Exit01.kf",
    "meshes/characters/_male/idleanims/t45stock/T45StockStand.kf",
    "meshes/t45worn/f4paport-transition.nif",
    "meshes/t45worn/f4paport-worn-native.nif",
    "meshes/t45worn/t45pilotskeleton.nif",
    "textures/T45StockProbe/frame_d.dds",
    "textures/T45StockProbe/frame_n.dds",
];

#[path = "fo4_port_source_fitted.rs"]
pub mod fitted;
#[path = "fo4_port_source_raider.rs"]
pub mod raider;
#[path = "fo4_port_source_producer.rs"]
pub mod producer;
#[path = "fo4_port_source_activation.rs"]
pub mod activation;

pub enum Mode {
    Legacy,
    Off,
    Source(Selection),
}
pub struct Selection {
    nonce: String,
    manifest: String,
}
/// This type is not a mount token and does not expose a path to mount.
pub struct Candidate {
    pub manifest_digest: String,
    pub expected_stock_head: String,
    pub head_wire_digest: String,
    pub head_wire: Vec<u8>,
    fitted: fitted::FittedInputs,
    raider_liner: raider::RaiderLiner,
    head_attachment: Option<HeadAttachment>,
}
#[derive(Clone, Copy)]
pub struct HeadAttachment {
    pub local_rigid: [[f32;4];3],
    pub model_z: f32,
}
impl Candidate {
    pub fn continuous_source_head(&self)->Option<HeadAttachment>{ self.head_attachment }
    /// Existing 18/19/20 bind/clock/FaceGen witnesses, not the closed liner draw roster.
    pub fn fitted_spawn_inputs(&self) -> &fitted::FittedInputs { &self.fitted }
    /// The only approved closed body liner in the source /2 contract.
    pub fn closed_raider_liner(&self) -> &raider::RaiderLiner { &self.raider_liner }
}
struct Entry {
    n: u64,
    sha: String,
}
struct Mesh {
    vertices: usize,
    tri: usize,
    uv: usize,
    slots: usize,
}
struct Manifest {
    files: BTreeMap<String, Entry>,
    meshes: Vec<Mesh>,
    stock_head: String,
    fnv: String,
    fo4: String,
}

fn failure(s: &str) -> String {
    format!("F4PAPORT source v1: {s}")
}
fn digest(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}
fn count(s: &str) -> Result<usize, String> {
    let n: usize = s.parse().map_err(|_| failure("bad role count"))?;
    (n > 0 && n.to_string() == s)
        .then_some(n)
        .ok_or_else(|| failure("noncanonical role count"))
}
fn fields(s: &str) -> Vec<&str> {
    s.split('\t').collect()
}
fn text(b: &[u8]) -> Result<&str, String> {
    let s = std::str::from_utf8(b).map_err(|_| failure("invalid UTF-8"))?;
    if !s.ends_with('\n') || s.bytes().any(|x| x == 0 || x == b'\r') {
        return Err(failure("expected canonical LF format"));
    }
    Ok(s)
}
fn regular(p: &Path) -> Result<fs::Metadata, String> {
    let f =
        fs::symlink_metadata(p).map_err(|_| failure("required file or directory is missing"))?;
    #[cfg(windows)]
    let link = {
        use std::os::windows::fs::MetadataExt;
        f.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let link = f.file_type().is_symlink();
    if link {
        return Err(failure("redirected source path"));
    }
    Ok(f)
}
fn read_small(p: &Path, cap: u64) -> Result<Vec<u8>, String> {
    let f = regular(p)?;
    if !f.is_file() || f.len() > cap {
        return Err(failure("oversize/non-file role"));
    }
    let mut b = Vec::with_capacity(f.len() as usize);
    fs::File::open(p)
        .and_then(|i| i.take(cap + 1).read_to_end(&mut b))
        .map_err(|_| failure("role read failed"))?;
    if b.len() as u64 != f.len() {
        return Err(failure("changed role during read"));
    }
    Ok(b)
}
pub fn has_selection(home: &Path) -> bool {
    fs::symlink_metadata(home.join(SELECTOR))
        .map_or_else(|e| e.kind() != std::io::ErrorKind::NotFound, |_| true)
}
pub fn choose(home: &Path, enabled: bool) -> Result<Mode, String> {
    if !enabled {
        return Ok(Mode::Off);
    } // no package or source IO when opted out
    if !has_selection(home) {
        return Ok(Mode::Legacy);
    }
    let b = read_small(&home.join(SELECTOR), 512)?;
    let mut x = text(&b)?.lines();
    if x.next() != Some("F4PAPORT-source-selection/1") {
        return Err(failure("unrecognized selection; no legacy fallback"));
    }
    let a = fields(x.next().unwrap_or_default());
    let b = fields(x.next().unwrap_or_default());
    if a.len() != 2
        || a[0] != "nonce"
        || !digest(a[1], 32)
        || b.len() != 2
        || b[0] != "manifest-sha256"
        || !digest(b[1], 64)
        || x.next().is_some()
    {
        return Err(failure("bad selection; no legacy fallback"));
    }
    if read_small(&home.join(REQUEST), 64)? != format!("{}\n", a[1]).as_bytes() {
        return Err(failure("stale Prepare request"));
    }
    Ok(Mode::Source(Selection {
        nonce: a[1].into(),
        manifest: b[1].into(),
    }))
}
pub fn managed_source_layer(path: &Path) -> bool {
    let matches = |p: &Path| {
        p.ancestors().any(|a| {
            a.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(STAGE) || n.eq_ignore_ascii_case(activation::STORE))
                || fs::symlink_metadata(a.join(CONTRACT)).is_ok()
        })
    };
    matches(path) || path.canonicalize().is_ok_and(|p| matches(&p))
}
fn roster() -> BTreeSet<String> {
    let mut v = CORE
        .into_iter()
        .map(str::to_string)
        .collect::<BTreeSet<_>>();
    for i in 0..=20 {
        for e in ["tri", "uv", "p6"] {
            v.insert(format!("{BODY}/mesh-cache/mesh-{i:02}.{e}"));
        }
        if (7..=18).contains(&i) {
            v.insert(format!("{BODY}/handoffs/f252-mesh-{i:02}.p6"));
        }
        if !(7..=17).contains(&i) {
            v.insert(format!("{BODY}/handoffs/f459-mesh-{i:02}.p6"));
        }
    }
    for i in 18..=20 {
        for e in ["bp32", "ib32", "w32"] {
            v.insert(format!("{BODY}/armored-bind/mesh-{i:02}.{e}"));
        }
    }
    for i in 0..=9 {
        v.insert(format!("{BODY}/mesh-cache/image-{i:03}.png"));
    }
    v.insert(format!("{BODY}/worn-skin/hand-color.png"));
    for (slot, _, _) in TINT {
        v.insert(format!("{BODY}/worn-skin/live-tint/{slot}.uvmap"));
    }
    v.extend(raider::ROLES.into_iter().map(str::to_string));
    v
}
impl Manifest {
    fn parse(raw: &[u8], sel: &Selection) -> Result<Self, String> {
        let mut l = text(raw)?.lines();
        let schema=l.next();
        if !matches!(schema, Some(RUNTIME_SCHEMA | ARMOR_SCHEMA))
            || l.next() != Some("abi\t3")
            || l.next() != Some(format!("nonce\t{}", sel.nonce).as_str())
            || l.next() != Some("clock\t30\t2\t1\t253\t460\t580\t503")
        {
            return Err(failure(
                "wrong source contract version, request or phase clocks",
            ));
        }
        let ids = fields(l.next().unwrap_or_default());
        if ids.len() != 4 || ids[0] != "installed" || !ids[1..].iter().all(|x| digest(x, 64)) {
            return Err(failure("missing source identities"));
        }
        for expected in [
            "skin\t18x110-source-native\t18:2237:2:1\t19:1529:29:414\t20:106:4:1",
            "handoffs\t65\t252:12\t459:10",
            "hand-neutral\t18:0\t003:base\t004:normal\thand-color:neutral",
            "live-tint\t18:0:hand\t19:0:body\t19:1:body",
            "head\t5\t6\t460\tnative-settled-owner",
            raider::DESCRIPTOR,
        ] {
            if l.next() != Some(expected) {
                return Err(failure("an upgraded role descriptor is absent"));
            }
        }
        let mut meshes = Vec::new();
        for i in 0..=20 {
            let a = fields(l.next().unwrap_or_default());
            if a.len() != 6 || a[0] != "mesh" || a[1] != format!("{i:02}") {
                return Err(failure("missing, repeated or out-of-order mesh"));
            }
            let vertices = count(a[2])?;
            let tri = count(a[3])?;
            let uv = count(a[4])?;
            let slots = count(a[5])?;
            if vertices > 16384
                || tri > 16384
                || uv > 16384
                || slots > 8
                || (i >= 18 && vertices != [2237, 1529, 106][i - 18])
                || (i == 19 && slots != 2)
                || (i != 19 && slots != 1)
            {
                return Err(failure("mesh shape/material role mismatch"));
            }
            meshes.push(Mesh {
                vertices,
                tri,
                uv,
                slots,
            });
        }
        let mut required = roster();
        debug_assert_eq!(required.len(), 120 + raider::ROLES.len());
        required.extend([HEAD.into(), STARTUP.into()]);
        let mut files = BTreeMap::new();
        let mut sum = 0u64;
        for role in required {
            let a = fields(l.next().unwrap_or_default());
            if a.len() != 4 || a[0] != "file" || a[1] != role || !digest(a[3], 64) {
                return Err(failure(
                    "foreign, legacy, partial or unordered payload inventory",
                ));
            }
            let n = count(a[2])? as u64;
            if n > 128 << 20 || sum + n > 650 << 20 {
                return Err(failure("oversized payload"));
            }
            sum += n;
            files.insert(
                role,
                Entry {
                    n,
                    sha: a[3].into(),
                },
            );
        }
        if schema==Some(ARMOR_SCHEMA) {
            let h=fields(l.next().unwrap_or_default());
            if h.len()!=4 || h[0]!="file" || h[1]!=ARMOR_ROLE || !digest(h[3],64) {
                return Err(failure("missing exact armor catalog role"));
            }
            let n=count(h[2])? as u64;
            if n>2<<20 {return Err(failure("oversized armor catalog"));}
            files.insert(ARMOR_ROLE.into(),Entry {n,sha:h[3].into()});
            let mut l=l.peekable();
            if l.peek().is_some_and(|s|s.split('\t').nth(1)==Some(ARMOR_WORN_LOCAL)) {
                let x=fields(l.next().expect("peeked Worn role"));
                if x.len()!=4||x[0]!="file"||!digest(x[3],64) {return Err(failure("invalid Worn supplemental role"));}
                let n=count(x[2])? as u64;
                if n>3<<20 {return Err(failure("oversized Worn supplemental role"));}
                files.insert(ARMOR_WORN_LOCAL.into(),Entry {n,sha:x[3].into()});
            }
            if l.peek().is_some_and(|s|s.split('\t').nth(1)==Some(ARMOR_PARK_BIND)) {
                let x=fields(l.next().expect("peeked parked bind role"));
                if x.len()!=4||x[0]!="file"||!digest(x[3],64) {return Err(failure("invalid parked bind supplemental role"));}
                let n=count(x[2])? as u64;
                if n==0||n>16<<10 {return Err(failure("oversized parked bind supplemental role"));}
                files.insert(ARMOR_PARK_BIND.into(),Entry {n,sha:x[3].into()});
            }
            if l.peek().is_some_and(|s|s.split('\t').nth(1)==Some(ARMOR_WORN_CATALOG)) {
                let x=fields(l.next().expect("peeked worn catalog role"));
                if x.len()!=4 || x[0]!="file" || x[3]!=ARMOR_WORN_CATALOG_SHA {
                    return Err(failure("invalid native worn-action catalog role"));
                }
                let n=count(x[2])? as u64;
                if n!=1_248_468 { return Err(failure("native worn-action catalog length differs")); }
                files.insert(ARMOR_WORN_CATALOG.into(),Entry {n,sha:x[3].into()});
            }
            if l.peek().is_some_and(|s|s.split('\t').nth(1)==Some(ARMOR_WORN_EXTERIOR)) {
                let x=fields(l.next().expect("peeked worn exterior role"));
                if x.len()!=4 || x[0]!="file" || x[3]!=ARMOR_WORN_EXTERIOR_SHA {
                    return Err(failure("invalid native worn exterior guide role"));
                }
                let n=count(x[2])? as u64;
                if n!=292_717 { return Err(failure("native worn exterior guide length differs")); }
                files.insert(ARMOR_WORN_EXTERIOR.into(),Entry {n,sha:x[3].into()});
            }
            if files.contains_key(ARMOR_WORN_CATALOG)!=files.contains_key(ARMOR_WORN_EXTERIOR) {
                return Err(failure("incomplete pair of native motion roles"));
            }
            let mut prev="";
            let mut extra=0u64;
            let mut roles=0;
            for row in l {
                let t=fields(row);
                if t.len()!=4 || t[0]!="file" || t[1]<=prev || !digest(t[3],64) {
                    return Err(failure("invalid, duplicate or unordered armor role"));
                }
                let n=count(t[2])? as u64;
                let cap=armor_role(t[1]).ok_or_else(||failure("foreign armor payload path"))?;
                extra=extra.checked_add(n).ok_or_else(||failure("overflowing armor input size"))?;
                roles+=1;
                if n>cap || extra>4u64<<30 || roles>4096 || files.contains_key(t[1]) {
                    return Err(failure("oversize or duplicate armor asset"));
                }
                files.insert(t[1].into(),Entry {n,sha:t[3].into()});
                prev=t[1];
            }
            if roles==0 {return Err(failure("unavailable armor asset roster"));}
        } else if l.next().is_some() {
            return Err(failure("extra manifest role/legacy activation declaration"));
        }
        Ok(Self {
            files,
            meshes,
            fnv: ids[1].into(),
            fo4: ids[2].into(),
            stock_head: ids[3].into(),
        })
    }
}
impl Manifest {
    fn fitted_inputs(&self, cohort: &str, locate: &impl Fn(&str) -> PathBuf,
        bytes_digest: &impl Fn(&[u8]) -> String) -> Result<fitted::FittedInputs,String> {
        let mut fitted=fitted::FittedInputs::read(cohort, |role, cap| {
            let e = self.files.get(role).ok_or_else(||failure("missing fitted spawn role"))?;
            let bytes = read_small(&locate(role),cap)?;
            if bytes.len() as u64 != e.n || bytes_digest(&bytes) != e.sha {
                return Err(failure("changed fitted spawn bytes after tree verification"));
            }
            Ok(bytes)
        })?;
        if let Some(role)=self.files.get(ARMOR_WORN_LOCAL) {
            let data=read_small(&locate(ARMOR_WORN_LOCAL),3<<20)?;
            if data.len() as u64!=role.n || bytes_digest(&data)!=role.sha {
                return Err(failure("Worn supplemental role bytes changed"));
            }
            fitted.armor_worn_local13=Some(data);
        }
        Ok(fitted)
    }
}

fn verify_tree(
    stage: &Path,
    c: &Manifest,
    hash: &impl Fn(&Path) -> Result<String, String>,
) -> Result<(), String> {
    inspect_inventory(stage, c, |path,expected| Ok(hash(path)?==expected))
}

// Callers without a hashing callback can only check inventory, never admit a layer.
fn inspect_inventory(
    stage: &Path, c: &Manifest, check: impl Fn(&Path, &str) -> Result<bool, String>,
) -> Result<(), String> {
    if !regular(stage)?.is_dir() {
        return Err(failure("invalid source stage"));
    }
    let mut dirs = vec![stage.to_path_buf()];
    let mut seen = BTreeSet::new();
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(d).map_err(|_| failure("inventory scan failed"))? {
            let p = e.map_err(|_| failure("bad inventory entry"))?.path();
            let f = regular(&p)?;
            let a = p
                .strip_prefix(stage)
                .map_err(|_| failure("outside stage"))?
                .to_str()
                .ok_or_else(|| failure("non-UTF8 role"))?
                .replace(std::path::MAIN_SEPARATOR, "/");
            if f.is_dir() {
                if !c.files.keys().any(|b| b.starts_with(&format!("{a}/"))) {
                    return Err(failure("out-of-contract folder"));
                }
                dirs.push(p);
                continue;
            }
            if a == CONTRACT {
                continue;
            }
            let row = c
                .files
                .get(&a)
                .ok_or_else(|| failure("foreign or legacy payload"))?;
            if !f.is_file() || f.len() != row.n || !check(&p,&row.sha)? || !seen.insert(a) {
                return Err(failure("changed or duplicate role bytes"));
            }
        }
    }
    if seen.len() != c.files.len() {
        return Err(failure("incomplete input tree"));
    }
    Ok(())
}
fn u32l(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().expect("bounded record"))
}
fn f32l(b: &[u8], i: usize) -> f32 {
    f32::from_bits(u32l(b, i))
}
fn records(
    p: &Path,
    n: usize,
    w: usize,
    mut verify: impl FnMut(&[u8]) -> bool,
) -> Result<(), String> {
    let f = regular(p)?;
    if w > 64
        || !f.is_file()
        || f.len()
            != n.checked_mul(w)
                .ok_or_else(|| failure("role size overflow"))? as u64
    {
        return Err(failure("missing/invalid exact role record size"));
    }
    let mut f = BufReader::new(fs::File::open(p).map_err(|_| failure("open typed role"))?);
    let mut b = [0u8; 64];
    for _ in 0..n {
        f.read_exact(&mut b[..w])
            .map_err(|_| failure("truncated typed role"))?;
        if !verify(&b[..w]) {
            return Err(failure("invalid typed geometry/skin record"));
        }
    }
    if f.read(&mut b[..1]).map_err(|_| failure("typed role end"))? != 0 {
        return Err(failure("unexpected bytes after typed role"));
    }
    Ok(())
}
fn p6(b: &[u8]) -> bool {
    (0..3).all(|i| f32l(b, i * 4).abs() <= 10000.)
        && (0.95..=1.05).contains(&(3..6).map(|i| f32l(b, 4 * i).powi(2)).sum::<f32>())
}
// Required core wire types. Pair/bind/material consumers do stricter
// structural checks; this also prevents rehashing an arbitrary file as a core
// game asset just because its runtime path is legal.
fn source_core_header(role:&str,path:&Path)->Result<(),String>{
    let m=regular(path)?;
    if !m.is_file() {return Err(failure("invalid core source role"));}
    let mut b=[0;40];
    let n=fs::File::open(path).and_then(|mut f|f.read(&mut b))
        .map_err(|_|failure("cannot read required core source header"))?;
    let h=&b[..n];
    let ok=if role=="F4PAPORT.esp"{
        h.len()>=30 && h.starts_with(b"TES4") && &h[24..28]==b"HEDR"
          && u64::from(u32l(h,4))<=m.len()-24
    } else if role.ends_with(".nif") || role.ends_with(".kf"){
        h.starts_with(b"Gamebryo File Format, Version 20.2.")
    } else if role.ends_with(".dds"){
        h.len()>=24 && h.starts_with(b"DDS ") && u32l(h,4)==124
          && m.len()>128 && [u32l(h,12),u32l(h,16)].into_iter().all(|x|(1..=4096).contains(&x))
    } else if role.ends_with(".json"){
        h.iter().copied().find(|b|!b.is_ascii_whitespace())==Some(b'{')
    } else {false};
    if !ok {return Err(failure(&format!("wrong generated core type: {role}")));}
    Ok(())
}
fn verify_geometry(c: &Manifest, locate: &impl Fn(&str) -> PathBuf) -> Result<(), String> {
    for (i, m) in c.meshes.iter().enumerate() {
        verify_geometry_slot(i, m, locate)?;
    }
    Ok(())
}
fn verify_geometry_slot(i: usize, m: &Mesh, locate: &impl Fn(&str) -> PathBuf) -> Result<(), String> {
        let res = |e: &str| locate(&format!("{BODY}/mesh-cache/mesh-{i:02}.{e}"));
        let mut collar_faces = 0usize;
        records(&res("tri"), m.tri, 28, |b| {
            let slot = u32l(b, 24) as usize;
            collar_faces += usize::from(slot == 1);
            (0..3).all(|j| (u32l(b, j * 4) as usize) < m.vertices)
                && (3..6).all(|j| (u32l(b, j * 4) as usize) < m.uv)
                && slot < m.slots
        })?;
        // Version 1 wires split only the original 311 native collar faces
        // into material slot 1. A same-shape all-body source TRI would wrongly
        // bypass the separate native tint lookup declared above.
        if i == 19 && (m.tri != 2688 || collar_faces != 311) {
            return Err(failure("source mesh-19 collar ownership differs"));
        }
        records(&res("uv"), m.uv, 8, |b| {
            (0..2).all(|j| f32l(b, j * 4).is_finite())
        })?;
        let rows = if (7..=17).contains(&i) {
            745
        } else if i == 18 {
            415
        } else {
            414
        };
        records(&res("p6"), m.vertices * rows, 24, p6)?;
        verify_owned_boundary_slots(i, m.vertices, locate)
}
fn verify_owned_boundary_slots(i: usize, vertices: usize, locate: &impl Fn(&str) -> PathBuf) -> Result<(), String> {
    for f in [252, 459] {
        if (f == 252 && (7..=18).contains(&i)) || (f == 459 && !(7..=17).contains(&i)) {
            records(&locate(&format!("{BODY}/handoffs/f{f}-mesh-{i:02}.p6")), vertices * 65, 24, p6)?;
        }
    }
    Ok(())
}
fn weights(b: &[u8], v: usize, slots: usize) -> bool {
    b.len() == v * 4 * slots
        && b.chunks_exact(4 * slots).all(|p| {
            let w = |i| f32l(p, i * 4);
            (0..slots).all(|i| (0. ..=1.).contains(&w(i)))
                && ((0..slots).map(w).sum::<f32>() - 1.).abs() <= 1e-6
        })
}
fn bind(b: &[u8]) -> bool {
    let a = |x: usize, y: usize| f32l(b, 4 * (x * 4 + y));
    let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1))
        - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0))
        + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
    (0..16).all(|i| f32l(b, 4 * i).is_finite())
        && det > 1e-8
        && (0..3).all(|i| a(3, i).abs() <= 0.00001)
        && (a(3, 3) - 1.).abs() <= 0.00001
}
fn verify_startup(p: &Path) -> Result<(), String> {
    let b = read_small(p, 1 << 20)?;
    // A real bank of 18x110 finite T/Q samples, not a renamed QA marker.
    // The eventual source fitted reader must still compare donor axes and
    // independently replay common f253/walk anchors; this is not that proof.
    if b.len() != 8 + 18 * 110 * 28
        || &b[..8] != b"F4PBSR1\0"
        || b[8..].chunks_exact(28).any(|a| {
            !(0..3).all(|i| f32l(a, i * 4).abs() <= 10000.)
                || !(0.999..=1.001).contains(&(3..7).map(|i| f32l(a, i * 4).powi(2)).sum::<f32>())
        })
    {
        return Err(failure("bad source startup bank"));
    }
    Ok(())
}
fn verify_skin_tables(c: &Manifest, locate: &impl Fn(&str) -> PathBuf) -> Result<(), String> {
    for (i, slots, rows) in [(18, 2, 1), (19, 29, 414), (20, 4, 1)] {
        let v = c.meshes[i].vertices;
        let path = |e: &str| locate(&format!("{BODY}/armored-bind/mesh-{i:02}.{e}"));
        records(&path("bp32"), v * rows, 12, |b| {
            (0..3).all(|j| f32l(b, 4 * j).abs() <= 10000.)
        })?;
        if !weights(&read_small(&path("w32"), 1 << 20)?, v, slots) {
            return Err(failure("bad source skin weights"));
        }
        records(&path("ib32"), slots, 64, bind)?;
    }
    Ok(())
}
fn png(p: &Path) -> Result<[u8; 13], String> {
    if !regular(p)?.is_file() {
        return Err(failure("PNG not regular"));
    }
    let mut b = [0; 29];
    fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|_| failure("short PNG header"))?;
    png_header(&b)
}
fn png_header(b: &[u8]) -> Result<[u8; 13], String> {
    if b.len()<29 { return Err(failure("short PNG header")); }
    let u = |i| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    if b[..8] != [137, 80, 78, 71, 13, 10, 26, 10]
        || u(8) != 13
        || &b[12..16] != b"IHDR"
        || ![u(16), u(20)].into_iter().all(|d| (1..=4096).contains(&d))
        || b[24] != 8
        || !matches!(b[25], 2 | 6)
        || b[26..29] != [0, 0, 0]
    {
        return Err(failure("bad source PNG format"));
    }
    Ok(b[16..29].try_into().unwrap())
}
fn tint_map(b: &[u8], w: usize, writes: usize) -> bool {
    if b.len() != 12 + 4 * w * w
        || &b[..8] != b"F4PATUV1"
        || u16::from_le_bytes([b[8], b[9]]) as usize != w
        || u16::from_le_bytes([b[10], b[11]]) as usize != w
    {
        return false;
    }
    let mut valid = 0;
    for p in b[12..].chunks_exact(4) {
        let a = u16::from_le_bytes([p[0], p[1]]) == 65535;
        let b = u16::from_le_bytes([p[2], p[3]]) == 65535;
        if a != b {
            return false;
        }
        if !a {
            valid += 1;
        }
    }
    valid == writes
}
fn verify_material(c: &Manifest, locate: &impl Fn(&str) -> PathBuf) -> Result<(), String> {
    let img = |i| format!("{BODY}/mesh-cache/image-{i:03}.png");
    for i in 0..=9 {
        png(&locate(&img(i)))?;
    }
    let neutral = format!("{BODY}/worn-skin/hand-color.png");
    let base = img(3);
    let normal = img(4);
    if png(&locate(&neutral))? != png(&locate(&base))?
        || c.files[&neutral].sha == c.files[&base].sha
        || c.files[&base].sha == c.files[&normal].sha
        || c.files[&neutral].sha == c.files[&normal].sha
    {
        return Err(failure("bad original/normal/neutral hand cohort"));
    }
    for (slot, writes, covered) in TINT {
        let b = read_small(
            &locate(&format!("{BODY}/worn-skin/live-tint/{slot}.uvmap")),
            2 << 20,
        )?;
        if !tint_map(&b, writes, covered) {
            return Err(failure("bad actual three-slot EGT projection map"));
        }
    }
    Ok(())
}
/// Both callers validate exact bytes before any layer or plugin. This does
/// not return an activatable stage, and does not prove rendering or clearances.
pub fn inspect(
    home: &Path,
    selection: &Selection,
    fnv_data: &Path,
    fo4_data: &Path,
    hash: impl Fn(&Path) -> Result<String, String>,
    bytes_digest: impl Fn(&[u8]) -> String,
) -> Result<Candidate, String> {
    inspect_stage(&home.join(STAGE),selection,fnv_data,fo4_data,&hash,&bytes_digest)
}
fn read_head_attachment(b:&[u8])->Option<HeadAttachment> {
    if b.len()!=30848 || !b.starts_with(b"F4PHSR2\0"){return None;}
    let local_rigid:[[f32;4];3]=std::array::from_fn(|i|std::array::from_fn(|j|f32l(b,30796+16*i+4*j)));
    let model_z=f32l(b,30844);
    let [a,c,d]=local_rigid;
    let det=a[0]*(c[1]*d[2]-c[2]*d[1])-a[1]*(c[0]*d[2]-c[2]*d[0])+a[2]*(c[0]*d[1]-c[1]*d[0]);
    let ok=local_rigid.iter().flatten().all(|v|v.is_finite())
        && (det-1.).abs()<0.000015 && (-12. ..12.).contains(&model_z) && model_z > -12.
        && local_rigid.iter().map(|r|r[3]*r[3]).sum::<f32>()<144.
        && (0..3).all(|i|(0..3).all(|j|{
            let x=(0..3).map(|k|local_rigid[k][i]*local_rigid[k][j]).sum::<f32>();
            (x-if i==j{1.}else{0.}).abs()<0.000015
        }));
    ok.then_some(HeadAttachment{local_rigid,model_z})
}
/// Bind the new continuous recipe to the already accepted source pose bank.
/// A new manifest hash alone cannot authorize a rigid but wrong face offset.
fn continuous_head_matches(head:&[u8], fitted:&fitted::FittedInputs, attachment:HeadAttachment)->bool {
    // Native Head slot is verified again by the live engine rig calibration.
    let Some([x,y,z,a,b,c,w])=fitted.startup_pose(259).and_then(|mut row|row.nth(13)) else{return false;};
    let q=[a as f64,b as f64,c as f64,w as f64];
    let len=q.iter().map(|v|v*v).sum::<f64>().sqrt();
    if !(0.999..=1.001).contains(&len){return false;}
    let [a,b,c,w]=q.map(|v|v/len);
    let native=[
        [1.-2.*(b*b+c*c), 2.*(a*b-c*w), 2.*(a*c+b*w),x as f64],
        [2.*(a*b+c*w), 1.-2.*(a*a+c*c), 2.*(b*c-a*w),y as f64],
        [2.*(a*c-b*w), 2.*(b*c+a*w), 1.-2.*(a*a+b*b),z as f64],
    ];
    let mut f259=head[12..30796].chunks_exact(296).filter(|r|r[0]==1 && f32l(r,4).to_bits()==259_f32.to_bits());
    let Some(row)=f259.next() else{return false;};
    if f259.next().is_some(){return false;}
    native.iter().enumerate().all(|(i,axis)|(0..4).all(|j|{
        let rotation=(0..3).map(|k|axis[k]*attachment.local_rigid[k][j] as f64).sum::<f64>();
        let world=rotation+if j==3 {axis[3]+if i==2 {attachment.model_z as f64}else{0.}}else{0.};
        (world-f32l(row,8+16*i+4*j) as f64).abs()<0.00012
    }))
}
fn bytes_head_ok(b:&[u8])->bool{
    // The original fully verified /2 remains readable as a dry control.
    // Only /2 with a continuous source Head attachment is potentially live.
    b.len()==30796 && b.starts_with(b"F4PHSR1\0") || read_head_attachment(b).is_some()
}
fn inspect_stage(
    stage:&Path, selection:&Selection, fnv_data:&Path, fo4_data:&Path,
    hash:&impl Fn(&Path)->Result<String,String>, bytes_digest:&impl Fn(&[u8])->String,
)->Result<Candidate,String>{
    if !regular(&stage)?.is_dir() {
        return Err(failure("missing separate source stage"));
    }
    let b = read_small(&stage.join(CONTRACT), 128 << 10)?;
    if bytes_digest(&b) != selection.manifest {
        return Err(failure("manifest does not match selected request"));
    }
    let c = Manifest::parse(&b, selection)?;
    for (base, name, value) in [
        (fnv_data, "FalloutNV.esm", &c.fnv),
        (fo4_data, "Fallout4.esm", &c.fo4),
    ] {
        if !base.is_absolute() || !regular(base)?.is_dir() {
            return Err(failure("missing original canonical Data root"));
        }
        let p = base.join(name);
        if !regular(&p)?.is_file() || hash(&p)? != *value {
            return Err(failure("original master identity changed"));
        }
    }
    verify_tree(&stage, &c, &hash)?;
    let locate = |k: &str| stage.join(k);
    for role in CORE {source_core_header(role,&locate(role))?;}
    for role in c.files.keys().filter(|r| armor_role(r).is_some() && !r.ends_with(".bgsm")) {
        source_core_header(role,&locate(role))?;
    }
    verify_geometry(&c, &locate)?;
    verify_startup(&locate(STARTUP))?;
    verify_skin_tables(&c, &locate)?;
    verify_material(&c, &locate)?;
    let head = read_small(&stage.join(HEAD), 32 << 10)?;
    if !bytes_head_ok(&head) || bytes_digest(&head) != c.files[HEAD].sha
    {
        return Err(failure("missing typed source head track or QA header"));
    }
    let fitted = c.fitted_inputs(&selection.manifest, &locate, &bytes_digest)?;
    let raider_liner = c.raider_liner(&locate, bytes_digest)?;
    let head_attachment=read_head_attachment(&head);
    if head_attachment.is_some_and(|a|!continuous_head_matches(&head,&fitted,a)) {
        return Err(failure("continuous source FaceGen attachment differs from original f259 pose"));
    }
    Ok(Candidate {
        manifest_digest: selection.manifest.clone(),
        expected_stock_head: c.stock_head,
        head_wire_digest: c.files[HEAD].sha.clone(),
        head_wire: head,
        fitted,
        raider_liner,
        head_attachment,
    })
}

#[cfg(test)]
mod real_qa_roles {
    use super::*;
    #[test]
    fn genuine_distinct_source_roles_decode_without_installing_a_tree() {
        let root = PathBuf::from(std::env::var_os("F4PA_OWNED_CONTRACT_TEST_ROOT").unwrap());
        let text = fs::read_to_string(root.join("ROLE-TABLE-CANONICAL-SYNTAX-ONLY.txt"))
            .unwrap()
            .replace("{REQUEST_NONCE}", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        let s = Selection {
            nonce: "b".repeat(32),
            manifest: "a".repeat(64),
        };
        // The old private QA descriptor only provides geometry/material witnesses.
        // Never use it as a /1 production parser or as a source of the new liner.
        assert!(Manifest::parse(text.as_bytes(), &s).is_err());
        let (desc, rows) = text.split_once("\nfile\t").unwrap();
        let desc = desc.replacen("F4PAPORT-source-runtime/1", RUNTIME_SCHEMA, 1);
        let mut roles: BTreeMap<String,String> = ("file\t".to_owned()+rows).lines()
            .map(|line|(fields(line)[1].into(), line.into())).collect();
        for role in raider::ROLES {
            let row = format!("file\t{role}\t1\t{}", "a".repeat(64));
            assert!(roles.insert(role.into(),row).is_none());
        }
        let desc = desc.replacen("\nmesh\t00\t",
            &format!("\n{}\nmesh\t00\t",raider::DESCRIPTOR),1);
        let text = format!("{desc}\n{}\n",
            roles.into_values().collect::<Vec<_>>().join("\n"));
        let mut c = Manifest::parse(text.as_bytes(), &s).unwrap();
        let t = fs::read_to_string(root.join("PRIVATE-INPUTS-ONLY.tsv")).unwrap();
        let mut paths = BTreeMap::<String, PathBuf>::new();
        for l in t.lines() {
            let r = fields(l);
            assert_eq!(r.len(), 3);
            assert!(paths.insert(r[0].into(), PathBuf::from(r[2])).is_none());
            c.files.get_mut(r[0]).unwrap().sha = r[1].into();
        }
        assert_eq!(paths.len(), 120);
        let at = |k: &str| paths[k].clone();
        verify_geometry(&c, &at).expect("read real 21 source meshes and their 22 boundary banks");
        verify_skin_tables(&c, &at).expect("read real three source skin role tables");
        verify_material(&c, &at).expect("read actual source images and three EGT tables");
        assert!(!paths.contains_key(STARTUP) && !paths.contains_key(HEAD));
        println!(
            "Real source structure read: 21 mesh groups + 22 edge banks, 3 skin palettes, 11 PNG and 3 EGT. No manifest/HEAD/startup or package on disk."
        );
    }
}

fn armor_role(path: &str) -> Option<u64> {
    if path.len() > 180 || !path.split('/').all(|p| !p.is_empty() && p != "." && p != ".."
        && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.')))
    { return None; }
    if path.starts_with("meshes/f4paport/parts/") && path.ends_with(".nif") { Some(32 << 20) }
    else if path.starts_with("textures/f4paport/parts/") && path.ends_with(".dds") { Some(128 << 20) }
    else if path.starts_with("materials/f4paport/parts/") && path.ends_with(".bgsm") { Some(1 << 20) }
    else { None }
}
