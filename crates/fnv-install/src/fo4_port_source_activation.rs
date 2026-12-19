//! Guarded /2 publication and selection. The launcher and game must come
//! from one local staging operation. Disposable diagnostics remain pin-only.
use super::{digest, failure, inspect_stage, read_small, regular, text, Candidate, Manifest,
    Selection, CONTRACT};
use super::producer::PrivateCheck;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
};

pub const STORE: &str = "f4paport-source-v2-managed";
pub const CURRENT: &str = "f4paport-source-current-v2.txt";
const LOCK: &str = "f4paport-source-publication.lock";
const HEADER: &str = "F4PAPORT-source-selection/2";

#[cfg(windows)]
#[path = "fo4_port_source_windows_armor_handoff.rs"]
mod windows_armor_handoff;
#[cfg(windows)]
pub use windows_armor_handoff::{
    ArmorHandoffOffer, admit_transferred_armor_lease, armor_handoff_lock_path,
};

/// Do not mint this from a setting, environment variable, or successful Prepare.
/// Grant only once the launcher/engine support the same guarded source presenter,
/// including process identity, opt-out checked before VFS and the reviewed joins.
pub struct PresenterReady {
    qa_home: Option<PathBuf>,
    #[cfg(test)]
    allow_structural_control: bool,
}
impl PresenterReady {
    fn check_profile(&self, home: &Path) -> Result<(), String> {
        match self.qa_home.as_ref() {
            Some(pinned) if qa_pin(home).as_ref() == Some(pinned) => Ok(()),
            None => Ok(()), // Verified production pair or a unit-test capability.
            _ => Err(failure("disposable source QA profile or token changed")),
        }
    }
    fn check_runtime(&self, candidate: &Candidate) -> Result<(), String> {
        #[cfg(test)]
        if self.allow_structural_control { return Ok(()); }
        if candidate.continuous_source_head().is_none() {
            return Err(failure("missing continuous head attachment for the /2 runtime; structural check only"));
        }
        Ok(())
    }
}
const PAIR: &str = "F4PAPORT-runtime-pair-v2.txt";
const HOSTS: [&str; 2] = ["nvforever-launcher.exe", "nvforever.exe"];

/// Detect accidental mix-and-match installs, not a signature or source of trust.
/// The actual data, opt-in and typed renderer still have independent checks.
fn paired_process(exe: &Path, hash: impl Fn(&Path) -> Result<String, String>) -> Result<(), String> {
    let dir = directory(exe.parent().ok_or("No executable directory")?)?;
    if !HOSTS.iter().any(|name| exe.file_name().is_some_and(|f| f.eq_ignore_ascii_case(name))) {
        return Err(failure("unexpected /2 host"));
    }
    let receipt = read_small(&dir.join(PAIR), 512)?;
    let mut expected = String::from("F4PAPORT-source-runtime/2 ABI3 Raider+FaceGen\n");
    for name in HOSTS {
        let path = dir.join(name);
        if !regular(&path)?.is_file() { return Err(failure("missing /2 executable")); }
        let sha = hash(&path)?;
        if !digest(&sha, 64) { return Err(failure("invalid /2 executable hash")); }
        expected.push_str(&format!("{name}\t{sha}\n"));
    }
    if expected.as_bytes() != receipt {
        return Err(failure("launcher and engine are not a matching /2 pair"));
    }
    Ok(())
}

/// A QA build must never fall back to production when its profile pin fails.
pub fn presenter_ready() -> Option<PresenterReady> {
    if !cfg!(windows) || cfg!(feature = "f4paport-source-qa") { return None; }
    paired_process(&std::env::current_exe().ok()?, super::super::sha256_file).ok()?;
    Some(PresenterReady {
        qa_home: None,
        #[cfg(test)]
        allow_structural_control: false,
    })
}

pub fn presenter_for(home: &Path) -> Result<PresenterReady, String> {
    presenter_ready_for_qa(home).or_else(presenter_ready)
        .ok_or_else(|| failure("use the matching launcher and game from the same local build"))
}

pub const QA_MARKER: &str = "f4paport-disposable-qa.txt";

#[cfg(feature = "f4paport-source-qa")]
fn qa_pin(home: &Path) -> Option<PathBuf> {
    let configured = directory(Path::new(option_env!("NVF_F4PAPORT_QA_PROFILE")?)).ok()?;
    let token = option_env!("NVF_F4PAPORT_QA_TOKEN")?;
    if !digest(token, 64) || !configured.file_name().and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("qa-f4paport-")) {
        return None;
    }
    let home = directory(home).ok()?;
    if path_id(&home).ok()? != path_id(&configured).ok()? { return None; }
    let expected = format!("F4PAPORT-disposable-qa/1\n{token}\n");
    (read_small(&home.join(QA_MARKER), 128).ok()? == expected.as_bytes()).then_some(home)
}

#[cfg(not(feature = "f4paport-source-qa"))]
fn qa_pin(_home: &Path) -> Option<PathBuf> { None }

/// Compile-time pin only; full scope is rechecked before every operation.
/// The regular production presenter remains off.
pub fn presenter_ready_for_qa(home: &Path) -> Option<PresenterReady> {
    Some(PresenterReady {
        qa_home: Some(qa_pin(home)?),
        #[cfg(test)] allow_structural_control: false,
    })
}

#[cfg(test)]
pub(crate) fn test_fixture_capability(allow_structural_control: bool) -> PresenterReady { PresenterReady { qa_home: None, allow_structural_control } }


struct Scope { home: PathBuf, job: PathBuf, fnv: PathBuf, fo4: PathBuf }

fn path_id(p: &Path) -> Result<String, String> {
    let s = p.to_str().ok_or_else(|| failure("non-UTF-8 activation path"))?;
    #[cfg(windows)]
    {
        let s = s.replace('\\', "/");
        Ok(s.strip_prefix("//?/").unwrap_or(&s).trim_end_matches('/').to_lowercase())
    }
    #[cfg(not(windows))]
    { Ok(s.trim_end_matches('/').to_owned()) }
}

fn within(a: &Path, b: &Path) -> Result<bool, String> {
    let (a, b) = (path_id(a)?, path_id(b)?);
    Ok(a == b || a.starts_with(&(b + "/")))
}

fn overlaps(a: &Path, b: &Path) -> Result<bool, String> {
    Ok(within(a, b)? || within(b, a)?)
}

/// Reject rather than follow Windows junctions/reparse points or symlinks
/// even when they happen to resolve inside the permitted tree.
fn directory(p: &Path) -> Result<PathBuf, String> {
    if !p.is_absolute() || p.components().any(|c| match c {
        Component::ParentDir | Component::CurDir => true,
        Component::Normal(n) => n.to_str().is_none_or(|n|
            n.ends_with('.') || n.ends_with(' ') || n.contains(':')),
        _ => false,
    }) || p.to_str().is_none_or(|s| s.replace('\\', "/").split('/')
        .any(|part| matches!(part, "." | ".."))) {
        return Err(failure("relative, aliased, or noncanonical activation path"));
    }
    #[cfg(windows)]
    if !matches!(p.components().next(), Some(Component::Prefix(n))
        if matches!(n.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_))) {
        return Err(failure("activation requires a local Windows volume"));
    }
    for a in p.ancestors() {
        if !regular(a)?.is_dir() { return Err(failure("activation ancestor is not a directory")); }
    }
    let real = p.canonicalize().map_err(|_| failure("activation directory disappeared"))?;
    if path_id(p)? != path_id(&real)? { return Err(failure("activation directory is an alias")); }
    Ok(real)
}

fn user_roots(home: &Path, fnv: &Path, fo4: &Path) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let (home, fnv, fo4) = (directory(home)?, directory(fnv)?, directory(fo4)?);
    for data in [&fnv, &fo4] {
        let installed = data.parent().ok_or_else(|| failure("installed game root missing"))?;
        if !data.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Data"))
            || overlaps(&home, installed)? {
            return Err(failure("source profile must be outside both game installations"));
        }
    }
    Ok((home, fnv, fo4))
}

fn scope(home: &Path, job: &Path, fnv: &Path, fo4: &Path) -> Result<Scope, String> {
    let (home, fnv, fo4) = user_roots(home, fnv, fo4)?;
    let job = directory(job)?;
    if !job.file_name().and_then(|n| n.to_str()).is_some_and(|n|
        n.starts_with("qa-source-f4paport-") && n.ends_with(".pending"))
        || overlaps(&home, &job)?
        || overlaps(&job, fnv.parent().expect("Data root"))?
        || overlaps(&job, fo4.parent().expect("Data root"))? {
        return Err(failure("source publication requires a distinct disposable generator job"));
    }
    Ok(Scope { home, job, fnv, fo4 })
}

fn selection(raw: &[u8]) -> Result<Selection, String> {
    let mut lines = text(raw)?.lines();
    let header = lines.next();
    let nonce = lines.next().and_then(|s| s.strip_prefix("nonce\t")).unwrap_or_default();
    let manifest = lines.next().and_then(|s| s.strip_prefix("manifest-sha256\t")).unwrap_or_default();
    if header != Some(HEADER) || !digest(nonce, 32) || !digest(manifest, 64)
        || lines.next().is_some() {
        return Err(failure("invalid source /2 profile pointer; no legacy fallback"));
    }
    Ok(Selection { nonce: nonce.into(), manifest: manifest.into() })
}

fn pointer(sel: &Selection) -> Vec<u8> {
    format!("{HEADER}\nnonce\t{}\nmanifest-sha256\t{}\n", sel.nonce, sel.manifest).into_bytes()
}

fn cohort(sel: &Selection) -> String { format!("{}-{}", sel.nonce, sel.manifest) }

/// Companion receipt outside the hashed VFS tree. It distinguishes normal
/// writer output from a disposable or manually copied cohort, not a security
/// boundary against replacing files as the same local account.
fn production_armor_receipt(store:&Path, sel:&Selection) -> PathBuf {
    store.join(format!(".{}.armor-prepare-v1",cohort(sel)))
}
fn production_armor_wire(sel:&Selection, manifest:&Manifest) -> String {
    format!("F4PAPORT-production-armor/1\nnonce\t{}\nmanifest-sha256\t{}\ninstalled\t{}\t{}\n",
        sel.nonce,sel.manifest,manifest.fnv,manifest.fo4)
}
fn pin_production_armor_receipt(home:&Path, sel:&Selection, manifest:&Manifest)
    -> Result<Option<(PathBuf,File)>,String> {
    if !manifest.files.contains_key(super::ARMOR_ROLE) { return Ok(None); }
    let p=production_armor_receipt(&directory(&home.join(STORE))?,sel);
    let f=pin(&p)?;
    if read_small(&p,384)? != production_armor_wire(sel,manifest).as_bytes() {
        return Err(failure("mount needs the exact ordinary Prepare armor receipt"));
    }
    Ok(Some((p,f)))
}

/// Snapshot only an exact parsed pointer. A bad pointer is never silently replaced.
pub fn stamp(home: &Path) -> Result<Option<Vec<u8>>, String> {
    let path = directory(home)?.join(CURRENT);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(failure("cannot inspect source /2 profile pointer")),
        Ok(_) => {
            let bytes = read_small(&path, 512)?;
            selection(&bytes)?;
            Ok(Some(bytes))
        }
    }
}

#[derive(Debug)]
pub struct Published { pub manifest: String }

fn explicit_opt_in(home: &Path) -> bool {
    read_small(&home.join(super::super::ENABLED), 16).is_ok_and(|b| b == b"1" || b == b"1\n")
}

// The receipt is a label, NOT an admission token. No role or game archive
// payloads are read here. The engine independently authenticates every byte.
fn receipt(home:&Path, bytes_digest:&impl Fn(&[u8])->String)
    ->Result<(Vec<u8>,Selection,PathBuf,Manifest),String> {
    receipt_for_manifest(home, bytes_digest, None)
}

fn receipt_for_manifest(home: &Path, bytes_digest: &impl Fn(&[u8])->String, only: Option<&str>)
    -> Result<(Vec<u8>, Selection, PathBuf, Manifest), String>
{
    if !explicit_opt_in(home) {return Err(failure("F4PAPORT is off"));}
    let raw=stamp(home)?.ok_or("Prepare F4PAPORT in this profile before playing.")?;
    let sel=selection(&raw)?;
    if only.is_some_and(|expected| expected != sel.manifest.as_str()) {
        return Err(failure("selection differs from the authenticated armor handoff"));
    }
    let stage=directory(&home.join(STORE).join(cohort(&sel)))?;
    let b=read_small(&stage.join(CONTRACT),128<<10)?;
    if bytes_digest(&b)!=sel.manifest {return Err(failure("stale /2 installation receipt"));}
    let manifest=Manifest::parse(&b,&sel)?;
    Ok((raw,sel,stage,manifest))
}

pub(crate) fn installed_receipt(home:&Path,fnv:&Path,fo4:&Path,bytes_digest:impl Fn(&[u8])->String)
    -> Result<String,String> {
    let (home,_,_)=user_roots(home,fnv,fo4)?;
    let (raw,sel,_,_)=receipt(&home,&bytes_digest)?;
    if stamp(&home)?.as_deref()!=Some(raw.as_slice()) || !explicit_opt_in(&home) {
        return Err(failure("package selection changed while reading receipt"));
    }
    Ok(sel.manifest)
}

/// Status metadata only, not permission to launch or skip actual VFS admission.
pub(crate) fn installed_format_receipt(home:&Path,fnv:&Path,fo4:&Path,bytes_digest:impl Fn(&[u8])->String)
    -> Result<(String,bool),String> {
    let (home,_,_)=user_roots(home,fnv,fo4)?;
    let (raw,sel,_,m)=receipt(&home,&bytes_digest)?;
    let armor=m.files.contains_key(super::ARMOR_ROLE);
    if armor && presenter_ready_for_qa(&home).is_none() {
        let _proof=pin_production_armor_receipt(&home,&sel,&m)?;
    }
    if stamp(&home)?.as_deref()!=Some(raw.as_slice()) || !explicit_opt_in(&home) {
        return Err(failure("package selection changed while reading receipt"));
    }
    Ok((sel.manifest,armor))
}

// Windows is the only production source presenter. Deny mutation or path
// replacement of each checked input until the new VFS has been confirmed.
fn pin(path:&Path)->Result<File,String>{
    if !regular(path)?.is_file(){return Err(failure("invalid /2 input"));}
    let mut opts=OpenOptions::new();
    opts.read(true);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1).custom_flags(0x0020_0000); // READ; OPEN_REPARSE_POINT
    }
    let file=opts.open(path).map_err(|e|failure(&format!("busy or missing /2 input: {e}")))?;
    let meta=file.metadata().map_err(|_|failure("cannot inspect /2 input"))?;
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400!=0 {return Err(failure("redirected /2 input"));}
    }
    if !meta.is_file(){return Err(failure("invalid /2 input type"));}
    Ok(file)
}

/// The /2 ESP is a small generated role. Never use this path to buffer another role.
const MAX_CHECKED_ESP: u64 = 32 << 10;

fn read_checked_esp(file: &File, n: u64, expected: &str) -> Result<Vec<u8>, String> {
    read_pinned_catalog_input(file, n, expected, MAX_CHECKED_ESP)
}

fn read_pinned_catalog_input(file: &File, n: u64, expected: &str, bound: u64) -> Result<Vec<u8>, String> {
    use sha2::{Digest, Sha256};
    if n == 0 || n > bound || !digest(expected, 64) {
        return Err(failure("invalid checked ESP size or digest"));
    }
    let meta = file.metadata().map_err(|_| failure("cannot inspect the checked ESP handle"))?;
    if !meta.is_file() || meta.len() != n {
        return Err(failure("checked ESP handle length differs from its role"));
    }
    let mut reader = file;
    let mut bytes = vec![0; n as usize];
    reader.seek(SeekFrom::Start(0))
        .and_then(|_| reader.read_exact(&mut bytes))
        .map_err(|_| failure("cannot read the checked ESP handle"))?;
    if reader.read(&mut [0; 1]).map_err(|_| failure("checked ESP end read failed"))? != 0 {
        return Err(failure("checked ESP length changed during read"));
    }
    if format!("{:x}", Sha256::digest(&bytes)) != expected {
        return Err(failure("checked ESP role digest changed"));
    }
    Ok(bytes)
}

/// This proof can only read roles already present in the selected manifest's
/// exact authenticated closure. It does not extend /2 or accept a loose sidecar.
pub struct CheckedArmorCatalogRole<'a> {
    guard: &'a MountGuard,
    bytes: Vec<u8>,
}
impl CheckedArmorCatalogRole<'_> {
    pub fn bytes(&self) -> &[u8] { &self.bytes }
    pub fn has_asset(&self, role: &str, digest: &str) -> bool {
        self.guard.inventory.files.get(role).is_some_and(|r| r.sha == digest)
            && self.guard.pinned.get(&self.guard.stage.join(role)).is_some_and(|(d,_)| d == digest)
    }
    pub fn checked_esp(&self) -> Result<Vec<u8>, String> {
        self.guard.read_inventory_input(super::super::PLUGIN, 512 << 10)
    }
}

pub struct MountGuard {
    home:PathBuf, stage:PathBuf, raw:Vec<u8>, inventory:Manifest,
    pinned:std::collections::BTreeMap<PathBuf,(String,File)>,
    _settings:Vec<File>, _lock:File, presenter:PresenterReady,
    production_armor_receipt:Option<(PathBuf,File)>,
}
impl MountGuard {
    pub fn has_armor_inventory(&self) -> bool { self.inventory.files.contains_key(super::ARMOR_ROLE) }
    pub fn armor_asset_roles(&self) -> impl Iterator<Item=&str> {
        self.inventory.files.keys().filter(|r| super::armor_role(r).is_some()).map(String::as_str)
    }

    /// Open only a named validated official master. No arbitrary directory,
    /// glob, path separator, or re-open after the verified handle is captured.
    pub fn checked_armor_source(&self, basename: &str, expected: &str) -> Result<File,String> {
        if !self.has_armor_inventory() || !digest(expected,64)
            || !matches!(basename, "fallout4.esm" | "dlcrobot.esm" | "dlcworkshop01.esm" |
                "dlccoast.esm" | "dlcworkshop02.esm" | "dlcworkshop03.esm" | "dlcnukaworld.esm" |
                "ccbgsfo4044-hellfirepowerarmor.esl" | "ccbgsfo4115-x02.esl" |
                "ccfsvfo4007-halloween.esl" | "ccotmfo4001-remnants.esl")
        { return Err(failure("not a declared official armor source")); }
        let root=super::super::root(&self.home).ok_or_else(||failure("no original Fallout 4 root"))?;
        let root=directory(&super::super::data_dir(&root)?)?;
        if basename=="fallout4.esm" {
            let (sha,file)=self.pinned.get(&root.join("Fallout4.esm")).ok_or_else(||failure("base armor source was not pinned"))?;
            if sha!=expected || self.inventory.fo4!=expected {
                return Err(failure("base armor source differs from the active cohort"));
            }
            return file.try_clone().map_err(|e|failure(&e.to_string()));
        }
        let mut hit=None;
        for row in fs::read_dir(&root).map_err(|e| failure(&e.to_string()))? {
            let row=row.map_err(|e| failure(&e.to_string()))?;
            if row.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(basename)) {
                if hit.replace(row.path()).is_some() { return Err(failure("ambiguous official source filename")); }
            }
        }
        let path=hit.ok_or_else(||failure(&format!("required source not installed: {basename}")))?;
        let f=pin(&path)?;
        let n=f.metadata().map_err(|e|failure(&e.to_string()))?.len();
        if n==0 || n> 1024<<20 { return Err(failure("invalid source master size")); }
        use sha2::{Digest,Sha256};
        let mut r=&f;
        let mut sha=Sha256::new();
        let mut buf=vec![0u8; 64*1024];
        let mut read=0u64;
        loop {
            let k=r.read(&mut buf).map_err(|e|failure(&e.to_string()))?;
            if k==0 { break; }
            read+=k as u64;
            if read>n { return Err(failure("official armor source length changed")); }
            sha.update(&buf[..k]);
        }
        if read!=n || format!("{:x}",sha.finalize())!=expected {
            return Err(failure(&format!("official armor source changed: {basename}")));
        }
        Ok(f)
    }
    /// /2 is deliberately missing this role. A future distinct importer/mount
    /// schema must approve an exact extended roster before this can succeed.
    pub fn checked_armor_catalog_role(&self) -> Result<CheckedArmorCatalogRole<'_>, String> {
        self.check_mount()?;
        let bytes = self.read_inventory_input("F4PAPORT-armor-catalog-v1.json", 2 << 20)?;
        Ok(CheckedArmorCatalogRole { guard: self, bytes })
    }

    /// Only a cohort selected by the verified normal launcher writer can be
    /// considered for production balancing rules. A QA build cannot use this.
    pub fn checked_production_armor_catalog_role(&self) -> Result<CheckedArmorCatalogRole<'_>,String> {
        if self.presenter.qa_home.is_some() || cfg!(feature="f4paport-source-qa") {
            return Err(failure("disposable QA is not a production armor source"));
        }
        let (receipt,_pin)=self.production_armor_receipt.as_ref()
            .ok_or_else(||failure("no pinned production armor receipt"))?;
        let sel=selection(&self.raw)?;
        if read_small(receipt,384)? != production_armor_wire(&sel,&self.inventory).as_bytes() {
            return Err(failure("production armor receipt changed"));
        }
        self.checked_armor_catalog_role()
    }

    /// Parked armor transforms come only from the exact pinned /3 package, not loose VFS.
    pub fn checked_armor_park_binds(&self) -> Result<Option<Vec<u8>>, String> {
        self.inventory.files.contains_key(super::ARMOR_PARK_BIND)
            .then(||self.read_inventory_input(super::ARMOR_PARK_BIND,16<<10)).transpose()
    }

    /// Read the ordinary Prepare stock-action role only through the
    /// selected pinned handle. No loose VFS path can satisfy this request.
    pub fn checked_worn_catalog_role(&self) -> Result<Vec<u8>, String> {
        if !self.inventory.files.contains_key(super::ARMOR_WORN_CATALOG) {
            return Err(failure("native worn-action catalog not prepared; run Prepare again"));
        }
        self.read_inventory_input(super::ARMOR_WORN_CATALOG, 2 << 20)
    }

    /// Read the exact exterior role from the selected pinned Prepare inventory.
    pub fn checked_worn_exterior_role(&self) -> Result<Vec<u8>, String> {
        if !self.inventory.files.contains_key(super::ARMOR_WORN_EXTERIOR) {
            return Err(failure("native exterior guides not prepared; run Prepare again"));
        }
        self.read_inventory_input(super::ARMOR_WORN_EXTERIOR, 1 << 20)
    }

    /// Cheap live selector check. Existing pinned handles protect file bytes;
    /// the full mount inventory still has to be revalidated at commit.
    pub fn check_armor_catalog_selection(&self) -> Result<(), String> {
        self.presenter.check_profile(&self.home)?;
        if !explicit_opt_in(&self.home) || stamp(&self.home)?.as_deref()!=Some(self.raw.as_slice()) {
            return Err(failure("selection changed before armor catalog use"));
        }
        Ok(())
    }

    fn read_inventory_input(&self, role: &str, cap: u64) -> Result<Vec<u8>, String> {
        let row = self.inventory.files.get(role).ok_or_else(|| failure("authenticated catalog input not declared"))?;
        let (digest, handle) = self.pinned.get(&self.stage.join(role))
            .ok_or_else(|| failure("authenticated catalog input is not pinned"))?;
        if &row.sha != digest { return Err(failure("catalog input pin differs from its manifest")); }
        read_pinned_catalog_input(handle, row.n, digest, cap)
    }

    // No consumer can obtain a guard from the UI receipt. This metadata walk
    // catches unknown VFS additions, even empty directories, during startup.
    /// Read only the selected ESP, not a caller-provided path or a second handle.
    /// The manifest size and actual handle size are checked before allocation.
    pub fn checked_esp(&self) -> Result<Vec<u8>, String> {
        let role = super::super::PLUGIN;
        let row = self.inventory.files.get(role).ok_or_else(|| failure("missing checked ESP role"))?;
        let (approved, file) = self.pinned.get(&self.stage.join(role))
            .ok_or_else(|| failure("missing checked ESP pin"))?;
        if approved != &row.sha {
            return Err(failure("ESP pin does not match the manifest role"));
        }
        read_checked_esp(file, row.n, &row.sha)
    }

    pub fn confirm(self)->Result<(),String>{
        self.check_mount()
    }

    /// Same mount check without dropping the explicitly held startup lease.
    /// The engine keeps it until it has verified the winning parsed object.
    pub fn check_mount(&self)->Result<(),String>{
        self.presenter.check_profile(&self.home)?;
        if !explicit_opt_in(&self.home) || stamp(&self.home)?.as_deref()!=Some(self.raw.as_slice()) {
            return Err(failure("selection changed before mount"));
        }
        directory(&self.stage)?;
        super::inspect_inventory(&self.stage,&self.inventory,|path,expected| {
            // Digest was taken under the still-live Windows deny-write handle.
            Ok(self.pinned.get(path).is_some_and(|(sha,_)|sha==expected))
        })
    }
}

pub(crate) fn admit(home:&Path, fnv:&Path, presenter:PresenterReady,
    hash:impl Fn(&Path)->Result<String,String>,bytes_digest:impl Fn(&[u8])->String)
    -> Result<(Candidate,PathBuf,MountGuard),String> {
    let home=directory(home)?;
    let lock=acquire(&home)?;
    admit_under_lock(home,fnv,presenter,hash,bytes_digest,lock)
}

fn admit_under_lock(home:PathBuf,fnv:&Path,presenter:PresenterReady,
    hash:impl Fn(&Path)->Result<String,String>,bytes_digest:impl Fn(&[u8])->String,lock:File)
    -> Result<(Candidate,PathBuf,MountGuard),String>{
    admit_selected_under_lock_for_schema(home,fnv,presenter,hash,bytes_digest,lock,None,false)
}

fn admit_selected_under_lock_for_schema(
    home: PathBuf, fnv: &Path, presenter: PresenterReady,
    hash: impl Fn(&Path)->Result<String,String>, bytes_digest: impl Fn(&[u8])->String,
    lock: File, only: Option<&str>, require_armor: bool,
) -> Result<(Candidate, PathBuf, MountGuard), String> {
    presenter.check_profile(&home)?;
    let mut files=vec![pin(&home.join(CURRENT))?,pin(&home.join(super::super::ENABLED))?,
        pin(&home.join(super::super::SETTINGS))?];
    let fo4=super::super::data_dir(&super::super::root(&home).ok_or("Select the installed Fallout 4 folder.")?)?;
    let (home,fnv,fo4)=user_roots(&home,fnv,&fo4)?;
    let (raw,sel,stage,inventory)=receipt_for_manifest(&home,&bytes_digest,only)?;
    if require_armor && !inventory.files.contains_key(super::ARMOR_ROLE) {
        return Err(failure("handoff requires the authenticated /3 armor manifest"));
    }
    let production_armor_receipt=if presenter.qa_home.is_none() {
        pin_production_armor_receipt(&home,&sel,&inventory)?
    } else {None};
    files.push(pin(&stage.join(CONTRACT))?);
    let pinned=std::cell::RefCell::new(std::collections::BTreeMap::new());
    // Both masters and all inventoried roles are pinned *before* hashing.
    let candidate=inspect_stage(&stage,&sel,&fnv,&fo4,&|path:&Path| {
        let file=pin(path)?;
        let sha=hash(path)?;
        if pinned.borrow_mut().insert(path.to_path_buf(),(sha.clone(),file)).is_some() {
            return Err(failure("duplicate /2 admission path"));
        }
        Ok(sha)
    },&bytes_digest)?;
    presenter.check_runtime(&candidate)?;
    presenter.check_profile(&home)?;
    if pinned.borrow().len()!=inventory.files.len()+2
        || !explicit_opt_in(&home) || stamp(&home)?.as_deref()!=Some(raw.as_slice()) {
        return Err(failure("incomplete or changed /2 cohort before mount"));
    }
    let guard=MountGuard{home,stage:stage.clone(),raw,inventory,pinned:pinned.into_inner(),_settings:files,
        _lock:lock,presenter,production_armor_receipt};
    Ok((candidate,stage,guard))
}

/// Both hosts recheck the selected source before startup. The caller must check opt-out
/// before even reading the marker, and still perform its typed runtime checks.
/// The candidate alone is insufficient: revalidate under lock before use.
pub fn read_candidate(
    presenter: &PresenterReady, enabled: bool, home: &Path, fnv: &Path, fo4: &Path,
    hash: impl Fn(&Path) -> Result<String, String>, bytes_digest: impl Fn(&[u8]) -> String,
) -> Result<Option<Candidate>, String> {
    if !enabled { return Ok(None); }
    presenter.check_profile(home)?;
    let (home, fnv, fo4) = user_roots(home, fnv, fo4)?;
    if !explicit_opt_in(&home) { return Ok(None); }
    let raw = stamp(&home)?.ok_or_else(|| failure("no verified source /2 publication"))?;
    let sel = selection(&raw)?;
    let stage = directory(&home.join(STORE).join(cohort(&sel)))?;
    let c = inspect_stage(&stage, &sel, &fnv, &fo4, &hash, &bytes_digest)?;
    if presenter.qa_home.is_none() {
        let manifest=Manifest::parse(&read_small(&stage.join(CONTRACT),128<<10)?,&sel)?;
        let _proof=pin_production_armor_receipt(&home,&sel,&manifest)?;
    }
    presenter.check_runtime(&c)?;
    presenter.check_profile(&home)?;
    if !explicit_opt_in(&home) { return Ok(None); }
    if stamp(&home)?.as_deref() != Some(raw.as_slice()) {
        return Err(failure("source /2 selection changed while reading"));
    }
    Ok(Some(c))
}


/// Resolve only the same checked cohort, never an arbitrary mod layer.
pub(crate) fn verified_layer(
    home: &Path, fnv: &Path, fo4: &Path, expected: &Candidate,
    hash: impl Fn(&Path) -> Result<String, String>, bytes_digest: impl Fn(&[u8]) -> String,
) -> Result<Option<PathBuf>, String> {
    let ready = presenter_for(home)?;
    if !explicit_opt_in(home) { return Ok(None); }
    let (home, fnv, fo4) = user_roots(home, fnv, fo4)?;
    crate::guard_write(&home.join(LOCK), None).map_err(|e| e.to_string())?;
    let _lock = acquire(&home)?;
    ready.check_profile(&home)?;
    if !explicit_opt_in(&home) { return Ok(None); }
    let raw = stamp(&home)?.ok_or_else(|| failure("no verified /2 selection"))?;
    let sel = selection(&raw)?;
    if sel.manifest != expected.manifest_digest {
        return Err(failure("/2 selection differs from the already verified candidate"));
    }
    let stage = directory(&home.join(STORE).join(cohort(&sel)))?;
    let candidate = inspect_stage(&stage, &sel, &fnv, &fo4, &hash, &bytes_digest)?;
    if ready.qa_home.is_none() {
        let manifest=Manifest::parse(&read_small(&stage.join(CONTRACT),128<<10)?,&sel)?;
        let _proof=pin_production_armor_receipt(&home,&sel,&manifest)?;
    }
    ready.check_runtime(&candidate)?;
    ready.check_profile(&home)?;
    if !explicit_opt_in(&home) { return Ok(None); }
    if stamp(&home)?.as_deref() != Some(raw.as_slice())
        || candidate.head_wire_digest != expected.head_wire_digest
        || candidate.expected_stock_head != expected.expected_stock_head {
        return Err(failure("/2 cohort changed before use"));
    }
    Ok(Some(stage))
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    OpenOptions::new().write(true).create_new(true).open(path)
        .and_then(|mut f| f.write_all(bytes).and_then(|_| f.sync_all()))
}

fn mkdir_exact(path: &Path) -> Result<PathBuf, String> {
    match fs::create_dir(path) {
        Ok(()) => {},
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {},
        Err(_) => return Err(failure("cannot create source /2 store")),
    }
    directory(path)
}

// Ownership is the live OS handle, not the presence or age of the empty file.
// Never unlink this path: another process may already own the next lock.
fn acquire(home: &Path) -> Result<File, String> {
    let path = home.join(LOCK);
    crate::guard_write(&path, None).map_err(|e| e.to_string())?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(not(windows))]
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.is_file() { return Err(failure("invalid /2 lock path")); }
    }
    let file = options.open(&path).map_err(|e| {
        #[cfg(windows)]
        if e.raw_os_error() == Some(32) { return failure("F4PAPORT is busy in another operation."); }
        failure(&format!("cannot open /2 lock: {e}"))
    })?;
    let meta = file.metadata().map_err(|e| failure(&format!("cannot inspect /2 lock: {e}")))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return Err(failure("redirected /2 lock")); }
    }
    if !meta.is_file() || meta.len() != 0 { return Err(failure("invalid /2 lock file")); }
    #[cfg(not(windows))]
    file.try_lock().map_err(|e| failure(&format!("cannot acquire /2 lock: {e}")))?;
    Ok(file)
}

/// Settings changing the source path or opt-in share the publication lock
/// with the reader and final pointer swap, even if a sibling EXE was replaced.
pub(crate) fn while_changing_profile<T>(
    home: &Path, action: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    if !home.exists() { return action(); }
    let home = directory(home).map_err(io::Error::other)?;
    let _lock = acquire(&home).map_err(io::Error::other)?;
    action()
}

fn commit_selection(
    home: &Path, sel: &Selection, still_current: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    let temp = home.join(format!(".f4paport-source-{}.pending", sel.nonce));
    write_new(&temp, &pointer(sel)).map_err(|_| failure("source /2 pointer staging collision"))?;
    still_current()?;
    // Same-directory rename, never truncate or remove the old pointer. A
    // failed rename leaves the previous committed selection usable.
    fs::rename(&temp, home.join(CURRENT))
        .map_err(|_| failure("could not publish source /2 pointer"))
}

/// Single publication point. To opt out, callers supply a false current check
/// and the reader refuses even an existing pointer. A failed attempt leaves
/// the old selection byte-for-byte intact. Payload never enters mods/Data.
/// The opt-in/path/cancel/selection accessors must be owned by the same host;
/// the active application must serialize changes with this final commit.
pub fn publish_verified(
    presenter: &PresenterReady, home: &Path, job: &Path, checked: &PrivateCheck,
    fnv: &Path, fo4: &Path, nonce: &str, expected: Option<&[u8]>,
    current: impl Fn() -> bool, hash: impl Fn(&Path) -> Result<String, String>,
    bytes_digest: impl Fn(&[u8]) -> String,
) -> Result<Published, String> {
    if !current() || !digest(nonce, 32) || !digest(&checked.manifest_sha, 64) {
        return Err(failure("opt-out, cancellation, or malformed source request"));
    }
    presenter.check_profile(home)?;
    let s = scope(home, job, fnv, fo4)?;
    let opted_in = || explicit_opt_in(&s.home);
    if !opted_in() { return Err(failure("explicit source /2 opt-in required")); }
    if checked.production_armor() && presenter.qa_home.is_some() {
        return Err(failure("QA presenter cannot publish ordinary armor"));
    }
    let prefix=if checked.production_armor() {"inhibited-armor-runtime"} else {"inhibited-runtime"};
    let src = directory(&s.job.join(format!("{prefix}-{nonce}")))?;
    if directory(&checked.directory)? != src {
        return Err(failure("source /2 candidate must be this exact private producer result"));
    }
    let sel = Selection { nonce: nonce.into(), manifest: checked.manifest_sha.clone() };
    // Reopen through the real /2 reader, not the data supplied in PrivateCheck.
    presenter.check_runtime(&inspect_stage(&src, &sel, &s.fnv, &s.fo4, &hash, &bytes_digest)?)?;
    let manifest_bytes = read_small(&src.join(CONTRACT), 128 << 10)?;
    if bytes_digest(&manifest_bytes) != sel.manifest {
        return Err(failure("validated source /2 manifest changed"));
    }
    let manifest = Manifest::parse(&manifest_bytes, &sel)?;
    if manifest.files.contains_key(super::ARMOR_ROLE)!=checked.production_armor()
        || manifest.files.len() != checked.roles {
        return Err(failure("validated source /2 role count changed"));
    }

    crate::guard_write(&s.home.join(CURRENT), None).map_err(|e| e.to_string())?;
    crate::guard_write(&s.home.join(STORE), None).map_err(|e| e.to_string())?;
    crate::guard_write(&s.home.join(LOCK), None).map_err(|e| e.to_string())?;
    let _lock = acquire(&s.home)?;
    let still_current = || -> Result<(), String> {
        presenter.check_profile(&s.home)?;
        if !current() || !opted_in() || stamp(&s.home)?.as_deref() != expected {
            return Err(failure("source /2 publication cancelled or replaced; previous selection kept"));
        }
        Ok(())
    };
    still_current()?;
    let id = cohort(&sel);
    let store = mkdir_exact(&s.home.join(STORE))?;
    let pending = store.join(format!(".{id}.pending"));
    let final_dir = store.join(&id);
    if fs::symlink_metadata(&final_dir).is_ok() {
        return Err(failure("source /2 cohort already exists"));
    }
    fs::create_dir(&pending).map_err(|_| failure("source /2 staging collision"))?;
    directory(&pending)?;
    for (role, record) in &manifest.files {
        still_current()?;
        let from = src.join(role);
        // Traverse the path under the verified tree again, not a link supplied
        // as a role. Foreign roles were denied by the shared parser.
        directory(from.parent().expect("canonical role parent"))?;
        let m = regular(&from)?;
        if !m.is_file() || m.len() != record.n {
            return Err(failure("source /2 role changed before copy"));
        }
        let to = pending.join(role);
        let parent = to.parent().expect("canonical role parent");
        let relative = parent.strip_prefix(&pending).expect("canonical role parent");
        let mut d = pending.clone();
        for part in relative.components() { d = mkdir_exact(&d.join(part))?; }
        if !within(&d, &pending)? {
            return Err(failure("source /2 role escaped staging"));
        }
        let mut input = File::open(&from).map_err(|_| failure("source /2 role disappeared"))?
            .take(record.n + 1);
        let mut dest = OpenOptions::new().write(true).create_new(true).open(&to)
            .map_err(|_| failure("source /2 destination is not exclusive"))?;
        if io::copy(&mut input, &mut dest).map_err(|_| failure("source /2 role copy failed"))? != record.n {
            return Err(failure("source /2 role changed during copy"));
        }
        dest.sync_all().map_err(|_| failure("cannot flush source /2 role"))?;
    }
    write_new(&pending.join(CONTRACT), &manifest_bytes)
        .map_err(|_| failure("cannot seal source /2 cohort"))?;
    // Rehash all copied files, recheck installed masters, and decode the same
    // stock liner and fitted inputs. Validate before either name is promoted.
    presenter.check_runtime(&inspect_stage(&pending, &sel, &s.fnv, &s.fo4, &hash, &bytes_digest)?)?;
    still_current()?;
    fs::rename(&pending, &final_dir).map_err(|_| failure("could not seal source /2 cohort directory"))?;
    if checked.production_armor() {
        let sidecar=production_armor_receipt(&store,&sel);
        crate::guard_write(&sidecar, None).map_err(|e| e.to_string())?;
        still_current()?;
        write_new(&sidecar,production_armor_wire(&sel,&manifest).as_bytes())
            .map_err(|_|failure("could not seal the ordinary armor receipt"))?;
    }
    commit_selection(&s.home, &sel, still_current)?;
    Ok(Published { manifest: sel.manifest })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(label: &str) -> PathBuf {
        use std::time::{SystemTime, UNIX_EPOCH};
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("nvf-source-activation-{label}-{}-{stamp}", std::process::id()));
        fs::create_dir(&p).unwrap();
        p
    }

    #[test]
    fn capability_and_optout_do_not_examine_a_profile() {
        assert!(presenter_ready().is_none());
        let never = |_: &Path| -> Result<String, String> { panic!("opt-out cannot hash") };
        let never_path = Path::new("must-not-be-read");
        assert!(read_candidate(&test_fixture_capability(false), false, never_path, never_path,
            never_path, never, |_| panic!("opt-out cannot read")).unwrap().is_none());
    }

    #[test]
    fn staged_pair_refuses_wrong_host_stale_hash_and_malformed_receipt() {
        let dir = fixture("pair");
        let receipt = dir.join(PAIR);
        let host = dir.join(HOSTS[0]);
        let hash = |_: &Path| Ok("a".repeat(64));
        assert!(paired_process(&host,hash).is_err());
        let mut bytes = String::from("F4PAPORT-source-runtime/2 ABI3 Raider+FaceGen\n");
        for name in HOSTS {
            write_new(&dir.join(name), b"test").unwrap();
            bytes.push_str(&format!("{name}\t{}\n","a".repeat(64)));
        }
        write_new(&receipt,bytes.as_bytes()).unwrap();
        for name in HOSTS { assert!(paired_process(&dir.join(name),hash).is_ok()); }
        assert!(paired_process(&dir.join("other.exe"),hash).is_err());
        assert!(paired_process(&host,|_|Ok("b".repeat(64))).is_err());
        fs::write(&receipt,b"wrong").unwrap();
        assert!(paired_process(&host,hash).is_err());
        fs::remove_file(receipt).unwrap();
        for name in HOSTS { fs::remove_file(dir.join(name)).unwrap(); }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn ordinary_armor_receipt_rejects_unsealed_or_different_cohort() {
        let home=fixture("production-armor-sidecar");
        let store=mkdir_exact(&home.join(STORE)).unwrap();
        let sel=Selection { nonce:"ab".repeat(16), manifest:"cd".repeat(32) };
        let mut manifest=Manifest {
            files:Default::default(), meshes:Vec::new(), stock_head:"12".repeat(32),
            fnv:"34".repeat(32), fo4:"56".repeat(32),
        };
        assert!(pin_production_armor_receipt(&home,&sel,&manifest).unwrap().is_none());
        manifest.files.insert(super::super::ARMOR_ROLE.to_owned(), super::super::Entry { n:12, sha:"ef".repeat(32) });
        assert!(pin_production_armor_receipt(&home,&sel,&manifest).is_err());
        let path=production_armor_receipt(&store,&sel);
        write_new(&path,production_armor_wire(&sel,&manifest).as_bytes()).unwrap();
        let receipt=pin_production_armor_receipt(&home,&sel,&manifest).unwrap().unwrap();
        assert_eq!(receipt.0,path);
        drop(receipt);
        let wrong=Selection{nonce:sel.nonce.clone(),manifest:"01".repeat(32)};
        assert!(pin_production_armor_receipt(&home,&wrong,&manifest).is_err());
        manifest.fo4="98".repeat(32);
        assert!(pin_production_armor_receipt(&home,&sel,&manifest).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(store).unwrap();
        fs::remove_dir(home).unwrap();
    }

    #[test]
    fn canonical_pointer_and_exclusive_lock() {
        let home = fixture("pointer");
        let s = Selection { nonce: "ab".repeat(16), manifest: "1b".repeat(32) };
        let b = pointer(&s);
        assert_eq!(cohort(&selection(&b).unwrap()), cohort(&s));
        assert!(selection(&[b.as_slice(), b"\n"].concat()).is_err());
        assert!(selection(&b"F4PAPORT-source-selection/1\nnonce\ta\n"[..]).is_err());
        assert!(stamp(&home).unwrap().is_none());
        // A previous abnormal exit may have left a zero-byte marker.
        write_new(&home.join(LOCK), b"").unwrap();
        let lock = acquire(&home).unwrap();
        assert!(while_changing_profile(&home, || Ok(())).is_err());
        assert!(acquire(&home).is_err());
        drop(lock);
        let later = acquire(&home).unwrap();
        drop(later);
        assert_eq!(fs::metadata(home.join(LOCK)).unwrap().len(), 0);
        while_changing_profile(&home, || Ok(())).unwrap();
        fs::remove_file(home.join(LOCK)).unwrap(); // disposable fixture only
        write_new(&home.join(LOCK), b"foreign").unwrap();
        assert!(acquire(&home).is_err());
        assert_eq!(fs::read(home.join(LOCK)).unwrap(), b"foreign");
        fs::remove_file(home.join(LOCK)).unwrap();
        write_new(&home.join(CURRENT), &b).unwrap();
        assert!(write_new(&home.join(CURRENT), b"wrong").is_err());
        assert_eq!(stamp(&home).unwrap().unwrap(), b);
        fs::remove_file(home.join(CURRENT)).unwrap();
        fs::remove_dir(home).unwrap();
    }

    #[test]
    fn cancelled_or_refused_rename_does_not_replace_old_selection() {
        let home = fixture("cancel-commit");
        let sel = |n: &str| Selection { nonce: n.repeat(32), manifest: "ab".repeat(32) };
        let old = sel("a");
        let rejected = sel("b");
        let collision = sel("c");
        let replacement = sel("d");
        write_new(&home.join(CURRENT), &pointer(&old)).unwrap();
        assert!(commit_selection(&home, &rejected, || Err("changed after flush".into())).is_err());
        assert_eq!(stamp(&home).unwrap().unwrap(), pointer(&old));
        let existing = home.join(format!(".f4paport-source-{}.pending", collision.nonce));
        write_new(&existing, b"foreign").unwrap();
        assert!(commit_selection(&home, &collision, || Ok(())).is_err());
        assert_eq!(fs::read(&existing).unwrap(), b"foreign");
        assert_eq!(stamp(&home).unwrap().unwrap(), pointer(&old));
        commit_selection(&home, &replacement, || Ok(())).unwrap();
        assert_eq!(stamp(&home).unwrap().unwrap(), pointer(&replacement));
        fs::remove_file(home.join(CURRENT)).unwrap();
        fs::remove_file(home.join(format!(".f4paport-source-{}.pending", rejected.nonce))).unwrap();
        fs::remove_file(existing).unwrap();
        fs::remove_dir(home).unwrap();
    }

    #[test]
    fn refuses_game_paths_and_lexical_aliases() {
        let home = fixture("path");
        let data = home.join("Data");
        fs::create_dir(&data).unwrap();
        assert!(user_roots(&home, &data, &data).is_err());
        assert!(directory(&data.join("..")).is_err());
        assert!(directory(&home.join(".").join("Data")).is_err());
        fs::remove_dir(data).unwrap();
        fs::remove_dir(home).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn pin_rejects_write_and_replacement_but_allows_hashing(){
        let home=fixture("pin");
        let path=home.join("owned");
        write_new(&path,b"original").unwrap();
        let held=pin(&path).unwrap();
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        assert!(fs::rename(&path,home.join("moved")).is_err());
        assert_eq!(fs::read(&path).unwrap(),b"original");
        drop(held);
        fs::remove_file(path).unwrap();
        fs::remove_dir(home).unwrap();
    }

    #[test]
    fn checked_esp_reads_the_exact_pinned_role_and_refuses_stale_cohort() {
        use sha2::{Digest, Sha256};
        let home = fixture("checked-esp");
        let role = super::super::super::PLUGIN;
        let path = home.join(role);
        let bytes = b"synthetic pinned role, not an installed plugin";
        let sha = format!("{:x}", Sha256::digest(bytes));
        write_new(&path, bytes).unwrap();
        let file = pin(&path).unwrap();
        let entry = super::super::Entry { n: bytes.len() as u64, sha: sha.clone() };
        let mut checked = MountGuard {
            home: home.clone(), stage: home.clone(), raw: Vec::new(),
            inventory: Manifest { files: [(role.into(), entry)].into(), meshes: Vec::new(),
                stock_head: String::new(), fnv: String::new(), fo4: String::new() },
            pinned: [(path.clone(), (sha.clone(), file))].into(),
            _settings: Vec::new(), _lock: acquire(&home).unwrap(),
            presenter: test_fixture_capability(false),
            production_armor_receipt:None,
        };
        assert_eq!(checked.checked_esp().unwrap().as_slice(), bytes);
        assert_eq!(checked.checked_esp().unwrap().as_slice(), bytes); // reads the same handle from zero each time
        #[cfg(windows)]
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        #[cfg(not(windows))]
        {
            let old = home.join("old-owned-role");
            fs::rename(&path, &old).unwrap();
            write_new(&path, b"same path, different file").unwrap();
            assert_eq!(checked.checked_esp().unwrap().as_slice(), bytes); // no path reopen
            fs::remove_file(old).unwrap();
        }

        let row = checked.inventory.files.get_mut(role).unwrap();
        row.n = MAX_CHECKED_ESP + 1;
        assert!(checked.checked_esp().unwrap_err().contains("invalid checked ESP size"));
        let row = checked.inventory.files.get_mut(role).unwrap();
        row.n = bytes.len() as u64 - 1;
        assert!(checked.checked_esp().unwrap_err().contains("handle length"));
        let row = checked.inventory.files.get_mut(role).unwrap();
        row.n = bytes.len() as u64;
        row.sha = "11".repeat(32);
        assert!(checked.checked_esp().unwrap_err().contains("pin does not match"));
        checked.pinned.get_mut(&path).unwrap().0 = "11".repeat(32);
        assert!(checked.checked_esp().unwrap_err().contains("role digest changed"));
        let row = checked.inventory.files.get_mut(role).unwrap();
        row.sha = "f".repeat(63);
        checked.pinned.get_mut(&path).unwrap().0 = "f".repeat(63);
        assert!(checked.checked_esp().unwrap_err().contains("invalid checked ESP size or digest"));

        drop(checked);
        fs::remove_file(path).unwrap();
        fs::remove_file(home.join(LOCK)).unwrap();
        fs::remove_dir(home).unwrap();
    }

    #[test]
    fn stale_receipt_or_wrong_nonce_never_yields_a_label(){
        let home=fixture("receipt");
        let sel=Selection{nonce:"ab".repeat(16),manifest:"ab".repeat(32)};
        let dir=home.join(STORE).join(cohort(&sel));
        fs::create_dir_all(&dir).unwrap();
        write_new(&home.join(super::super::super::ENABLED),b"1").unwrap();
        write_new(&home.join(CURRENT),&pointer(&sel)).unwrap();
        write_new(&dir.join(CONTRACT),b"wrong request").unwrap();
        assert!(receipt(&home,&|_|"00".repeat(32)).is_err());
        assert!(receipt(&home,&|_|sel.manifest.clone()).is_err());
        fs::remove_file(dir.join(CONTRACT)).unwrap();
        fs::remove_file(home.join(CURRENT)).unwrap();
        fs::remove_file(home.join(super::super::super::ENABLED)).unwrap();
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(home.join(STORE)).unwrap();
        fs::remove_dir(home).unwrap();
    }

    /// Optional offline replay. Never write into an actual profile, even for the lock.
    #[ignore = "requires locally installed source games and an idle prepared profile"]
    #[test]
    fn installed_receipt_and_real_single_admission(){
        use sha2::{Digest,Sha256};
        use std::time::Instant;
        let home=directory(&PathBuf::from(std::env::var_os("F4PA_REPLAY_HOME").unwrap())).unwrap();
        let input=PathBuf::from(std::env::var_os("F4PA_REPLAY_FNV_DATA").unwrap());
        let start=Instant::now();
        let display=super::super::super::installed_receipt(&home,&input).unwrap();
        let elapsed=start.elapsed();
        let fixture=fixture("mock-lock");
        let lock=acquire(&fixture).unwrap();
        let hashes=std::cell::Cell::new(0);
        let hash=|p:&Path|{hashes.set(hashes.get()+1);super::super::super::sha256_file(p)};
        let bsha=|b:&[u8]|format!("{:x}",Sha256::digest(b));
        let start=Instant::now();
        let (candidate,stage,guard)=admit_under_lock(home.clone(),&input,
            test_fixture_capability(false),hash,bsha,lock).unwrap();
        assert_eq!(candidate.manifest_digest,display);
        assert_eq!(hashes.get(),129); // 127 inventoried roles, 2 installed masters
        assert!(stage.starts_with(&home));
        guard.confirm().unwrap();
        assert_eq!(hashes.get(),129);
        eprintln!("receipt={elapsed:?} single-admission={:?} hashes={} manifest={display}",start.elapsed(),hashes.get());
        // Fault injection into the file hash only, no edits to a game or package.
        let damaged=|p:&Path| if p.starts_with(&stage) {Ok("00".repeat(32))}else{hash(p)};
        let why=admit_under_lock(home,&input,test_fixture_capability(false),damaged,bsha,
            acquire(&fixture).unwrap()).err().unwrap();
        assert!(why.contains("changed or duplicate role bytes"),"{why}");
        fs::remove_file(fixture.join(LOCK)).unwrap();
        fs::remove_dir(fixture).unwrap();
    }
}
