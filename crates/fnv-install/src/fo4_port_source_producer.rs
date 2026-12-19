//! Canonical source-runtime/2 structural writer. This can only publish into
//! a caller-owned disposable scratch job, never a profile or active VFS layer.
use super::{Manifest,ARMOR_ROLE,ARMOR_WORN_LOCAL,ARMOR_PARK_BIND,ARMOR_WORN_CATALOG,ARMOR_WORN_EXTERIOR,bytes_head_ok,digest,failure,inspect_stage,regular,roster,source_core_header,Selection,BODY,CONTRACT,CORE,HEAD,RUNTIME_SCHEMA,STARTUP};
use std::{collections::{BTreeMap,BTreeSet},fs,io::{self,Read,Write},path::{Path,PathBuf}};

const STOCK_HEAD:&str="b48c4ad89a78ec4819983e80d833c13f4ffe9ded3a2b13887ee371b385a05d97";
pub const SEED:&str="runtime-source-seed";
const LIMIT:u64=128<<20;
const TOTAL:u64=650<<20;
pub struct PrivateCheck {
    pub directory:PathBuf,
    pub manifest_sha:String,
    pub roles:usize,
    production_armor:bool,
}
impl PrivateCheck {
    pub(super) fn production_armor(&self) -> bool { self.production_armor }
}
fn roles()->BTreeSet<String>{
    let mut r=roster();r.extend([HEAD.to_owned(),STARTUP.to_owned()]);r
}
fn check_under(root:&Path, p:&Path)->Result<(),String>{
    let p=p.canonicalize().map_err(|_|failure("source role disappeared"))?;
    if !p.starts_with(root)||p==root {return Err(failure("source role redirected outside its job"));}
    Ok(())
}
pub fn first_missing(job:&Path)->Result<Option<String>,String>{
    let path=job.join(SEED);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind()==io::ErrorKind::NotFound => return Ok(Some("F4PAPORT.esp".into())),
        Err(_) => return Err(failure("cannot inspect source runtime seed")),
        Ok(_) => {}
    }
    let want=roles();
    seed_roster(&path,&want)?;
    // Even an incomplete seed must only contain known roles. Validate any
    // supplied core role before returning the precise next missing role.
    for core in CORE {
        let source=path.join(format!("{core}.nvqa"));
        match fs::symlink_metadata(&source) {
            Err(e) if e.kind()==io::ErrorKind::NotFound => {}
            Err(_) => return Err(failure("cannot inspect generated core role")),
            Ok(_) => source_core_header(core,&source)?,
        }
    }
    Ok(want.into_iter().find(|role|!path.join(format!("{role}.nvqa")).is_file()))
}
fn seed_roster(root:&Path, want:&BTreeSet<String>)->Result<(),String>{
    if !regular(root)?.is_dir(){return Err(failure("expected a private generator seed directory"));}
    let canonical=root.canonicalize().map_err(|_|failure("generator seed root disappeared"))?;
    let mut dirs=vec![root.to_owned()];
    let mut seen=BTreeSet::new();
    while let Some(dir)=dirs.pop(){
        for p in fs::read_dir(dir).map_err(|_|failure("cannot enumerate generator seed"))? {
            let p=p.map_err(|_|failure("cannot inspect generated role"))?.path();
            let m=regular(&p)?;
            check_under(&canonical,&p)?;
            let n=p.strip_prefix(root).ok().and_then(Path::to_str)
                .ok_or_else(||failure("noncanonical generated role"))?.replace(std::path::MAIN_SEPARATOR,"/");
            if m.is_dir(){
                if !want.iter().any(|r|r.starts_with(&format!("{n}/"))) {
                    return Err(failure("foreign directory in generator seed"));
                }
                dirs.push(p);
            } else {
                let role=n.strip_suffix(".nvqa").ok_or_else(||failure("legacy/cache or foreign file in generator seed"))?;
                if !m.is_file() || !want.contains(role) || !seen.insert(role.to_owned()) {
                    return Err(failure("foreign or duplicate generated runtime role"));
                }
            }
        }
    }
    Ok(())
}
fn stock(path:&Path, name:&str, hash:&impl Fn(&Path)->Result<String,String>)->Result<String,String>{
    if !path.is_absolute() || !regular(path)?.is_dir() || !regular(&path.join(name))?.is_file() {
        return Err(failure("original installed master was not found"));
    }
    let id=hash(&path.join(name))?;
    if !digest(&id,64){return Err(failure("invalid installed base identity"));}
    Ok(id)
}
fn line(s:&mut String, fields:impl IntoIterator<Item=String>){
    use std::fmt::Write;
    for (i,f) in fields.into_iter().enumerate(){
        if i!=0 {let _=s.write_char('\t');}
        let _=s.write_str(&f);
    }
    let _=s.write_char('\n');
}
fn encoded(nonce:&str,fnv:&str,fo4:&str, files:&BTreeMap<String,(u64,String)>)->Result<String,String>{
    let mut m=format!("{RUNTIME_SCHEMA}\nabi\t3\nnonce\t{nonce}\nclock\t30\t2\t1\t253\t460\t580\t503\ninstalled\t{fnv}\t{fo4}\t{STOCK_HEAD}\n");
    m.push_str("skin\t18x110-source-native\t18:2237:2:1\t19:1529:29:414\t20:106:4:1\nhandoffs\t65\t252:12\t459:10\nhand-neutral\t18:0\t003:base\t004:normal\thand-color:neutral\nlive-tint\t18:0:hand\t19:0:body\t19:1:body\nhead\t5\t6\t460\tnative-settled-owner\n");
    m.push_str(super::raider::DESCRIPTOR);
    m.push('\n');
    for i in 0..21{
        let size=|e|files.get(&format!("{BODY}/mesh-cache/mesh-{i:02}.{e}")).map(|r|r.0).ok_or_else(||failure("missing generated mesh shape"));
        let (p,t,u)=(size("p6")?,size("tri")?,size("uv")?);
        let at=24*if (7..=17).contains(&i){745}else if i==18{415}else{414};
        if p%at!=0 || t%28!=0 || u%8!=0{return Err(failure("nonintegral generated mesh shape"));}
        line(&mut m,["mesh".into(),format!("{i:02}"),(p/at).to_string(),(t/28).to_string(),
            (u/8).to_string(),(if i==19{2}else{1}).to_string()]);
    }
    for (role,(n,d)) in files{
        line(&mut m,["file".into(),role.clone(),n.to_string(),d.clone()]);
    }
    Ok(m)
}

/// Exact source-runtime/2 structural producer. Only the code-owned generator
/// may create SEED inside this *same* scratch. No input paths from a profile,
/// no saved scene, no old cache, no selection/request file or production receipt.
pub fn make_private(job:&Path,fnv:&Path,fo4:&Path,nonce:&str,check_current:impl Fn()->bool,
    hash:impl Fn(&Path)->Result<String,String>, sha:impl Fn(&[u8])->String)->Result<PrivateCheck,String>{
    if !check_current(){return Err(failure("opted out, cancelled, or replaced source Prepare request"));}
    if !digest(nonce,32) || !job.file_name().and_then(|n|n.to_str())
        .is_some_and(|n|n.starts_with("qa-source-f4paport-")&&n.ends_with(".pending"))
        || !regular(job)?.is_dir(){return Err(failure("source Prepare needs its own disposable job"));}
    let job_path=job.canonicalize().map_err(|_|failure("private job disappeared"))?;
    for base in [fnv,fo4] {
        let base=base.canonicalize().map_err(|_|failure("missing installed source root"))?;
        if job_path.starts_with(&base) || base.starts_with(&job_path) {
            return Err(failure("disposable job must be outside both game installations"));
        }
    }
    if let Some(role)=first_missing(job)?{return Err(failure(&format!("generator has not produced runtime role {role}")));}
    let orig=job.join(SEED);let spec=roles();
    seed_roster(&orig,&spec)?;
    let (f,n)=(stock(fnv,"FalloutNV.esm",&hash)?,stock(fo4,"Fallout4.esm",&hash)?);
    let pending=job.join(format!(".wire-{nonce}.pending"));
    let final_path=job.join(format!("inhibited-runtime-{nonce}"));
    if fs::symlink_metadata(&final_path).is_ok() {return Err(failure("private runtime output already exists"));}
    fs::create_dir(&pending).map_err(|_|failure("private runtime output is already in use"))?;
    let mut entries=BTreeMap::new();let mut sum=0u64;
    for role in &spec{
        if !check_current(){return Err(failure("source Prepare stopped while copying a generated role"));}
        let old=orig.join(format!("{role}.nvqa"));
        let m=regular(&old)?;
        if !m.is_file() || m.len()==0 || m.len()>LIMIT || sum+m.len()>TOTAL {
            return Err(failure(&format!("invalid generated role length: {role}")));
        }
        let want=hash(&old)?;
        let out=pending.join(role);
        fs::create_dir_all(out.parent().expect("canonical role")).map_err(|_|failure("cannot stage role directory"))?;
        let source=fs::File::open(&old).map_err(|_|failure("cannot open generated role"))?;
        let mut dest=fs::OpenOptions::new().write(true).create_new(true).open(&out)
            .map_err(|_|failure("cannot stage exclusive role output"))?;
        let got=io::copy(&mut source.take(m.len()+1),&mut dest).map_err(|_|failure("generated role copy failed"))?;
        // Many roles contain format signatures already checked by the actual
        // shared reader. Explicitly deny an accidentally renamed Blender file
        // before letting signatures/typed checks see it.
        dest.flush().map_err(|_|failure("cannot finish role copy"))?;
        let mut head=[0;7];
        let mut start=fs::File::open(&out).map_err(|_|failure("copied role disappeared"))?;
        if start.read(&mut head).map_err(|_|failure("cannot read candidate role"))?==7 && &head==b"BLENDER" {
            return Err(failure("a generated runtime role is a Blender document"));
        }
        if got!=m.len() || !digest(&want,64) || hash(&out)?!=want || hash(&old)?!=want{
            return Err(failure(&format!("generated role changed while copying: {role}")));
        }
        if CORE.contains(&role.as_str()){source_core_header(role,&out)?;}
        entries.insert(role.clone(),(got,want));sum+=got;
    }
    let manifest=encoded(nonce,&f,&n,&entries)?;
    let dig=sha(manifest.as_bytes());
    let selection=Selection{nonce:nonce.into(),manifest:dig.clone()};
    let mut file=fs::OpenOptions::new().create_new(true).write(true).open(pending.join(CONTRACT))
        .map_err(|_|failure("cannot stage canonical manifest"))?;
    file.write_all(manifest.as_bytes()).and_then(|_|file.sync_all()).map_err(|_|failure("cannot write complete canonical manifest"))?;
    drop(file);
    // Use the same real direct/launcher consumer, not a writer-specific approximation.
    let c=inspect_stage(&pending,&selection,fnv,fo4,&hash,&sha)?;
    if !bytes_head_ok(&c.head_wire) || c.manifest_digest!=dig || !check_current(){
        return Err(failure("source receipt or opt-in changed before private promotion"));
    }
    // No profile pointer is created. Even if a process exits during preparation,
    // the unfinished sibling stays private and name-ineligible.
    fs::rename(&pending,&final_path).map_err(|_|failure("cannot promote isolated source check"))?;
    Ok(PrivateCheck{directory:final_path,manifest_sha:dig,roles:entries.len(),production_armor:false})
}

/// Isolated armor candidate only. Compare to this same job's actual verified
/// stock core; never use a selected profile, old package, or diagnostic receipt.
pub fn make_private_armor(job:&Path,fnv:&Path,fo4:&Path,nonce:&str,stock:&PrivateCheck,
    check_current:impl Fn()->bool,
    hash:impl Fn(&Path)->Result<String,String>, sha:impl Fn(&[u8])->String)->Result<PrivateCheck,String> {
    if !check_current() || !digest(nonce,32) || stock.production_armor
        || !job.file_name().and_then(|n|n.to_str())
            .is_some_and(|n|n.starts_with("qa-source-f4paport-")&&n.ends_with(".pending")) {
        return Err(failure("production armor requires the current ordinary Prepare job"));
    }
    let root=job.canonicalize().map_err(|_|failure("source job disappeared"))?;
    if !regular(job)?.is_dir() || stock.directory!=job.join(format!("inhibited-runtime-{nonce}")) {
        return Err(failure("not this job's verified stock core"));
    }
    let pending=job.join(format!("armor-wire-{nonce}.pending"));
    let final_path=job.join(format!("inhibited-armor-runtime-{nonce}"));
    for p in [&stock.directory,&pending] {
        if !regular(p)?.is_dir() { return Err(failure("missing private armor producer output")); }
        check_under(&root,p)?;
    }
    let stock_select=Selection{nonce:nonce.into(),manifest:stock.manifest_sha.clone()};
    inspect_stage(&stock.directory,&stock_select,fnv,fo4,&hash,&sha)?;
    let b=super::read_small(&stock.directory.join(CONTRACT),128<<10)?;
    let old=Manifest::parse(&b,&stock_select)?;
    let b=super::read_small(&pending.join(CONTRACT),128<<10)?;
    let d=sha(&b);
    let select=Selection{nonce:nonce.into(),manifest:d.clone()};
    let armor=Manifest::parse(&b,&select)?;
    if ![ARMOR_ROLE,ARMOR_WORN_LOCAL,ARMOR_PARK_BIND,ARMOR_WORN_CATALOG,ARMOR_WORN_EXTERIOR].iter().all(|r|armor.files.contains_key(*r))
        || old.files.contains_key(ARMOR_ROLE)
        || old.files.len()!=stock.roles
        || old.fnv!=armor.fnv || old.fo4!=armor.fo4 || old.stock_head!=armor.stock_head
        || old.files.iter().any(|(role,was)| role!="F4PAPORT.esp" &&
            !armor.files.get(role).is_some_and(|now|now.n==was.n&&now.sha==was.sha)) {
        return Err(failure("armor candidate does not extend the same stock roles"));
    }
    inspect_stage(&pending,&select,fnv,fo4,&hash,&sha)?;
    if !check_current() || fs::symlink_metadata(&final_path).is_ok() {
        return Err(failure("source armor job changed or already promoted"));
    }
    fs::rename(&pending,&final_path).map_err(|_|failure("could not promote checked private armor wire"))?;
    Ok(PrivateCheck{directory:final_path,manifest_sha:d,roles:armor.files.len(),production_armor:true})
}

/// Dry install using the actual shared request selector and consumer. The only
/// destination this API can construct is inside the same disposable job; no
/// profile path, live records, or presenter activation capability is accepted.
pub fn check_private_install(job: &Path, checked: &PrivateCheck, fnv: &Path, fo4: &Path,
    nonce: &str, current: impl Fn() -> bool, hash: impl Fn(&Path) -> Result<String, String>,
    sha: impl Fn(&[u8]) -> String) -> Result<(), String>
{
    if !current() { return Err(failure("source Prepare request is no longer current")); }
    let source = job.join(format!("inhibited-runtime-{nonce}"));
    if !digest(nonce, 32) || !digest(&checked.manifest_sha, 64)
        || !job.file_name().and_then(|n| n.to_str()).is_some_and(|n|
            n.starts_with("qa-source-f4paport-") && n.ends_with(".pending"))
        || !regular(job)?.is_dir() || checked.directory != source || !regular(&source)?.is_dir()
    {
        return Err(failure("dry install requires this job's validated runtime"));
    }
    let root = job.canonicalize().map_err(|_| failure("private job disappeared"))?;
    check_under(&root, &source)?;
    for game in [fnv, fo4] {
        let game = game.canonicalize().map_err(|_| failure("original data root disappeared"))?;
        if root.starts_with(&game) || game.starts_with(&root) {
            return Err(failure("dry install must be outside installed games"));
        }
    }
    let pending = job.join(format!(".source-install-check-{nonce}.pending"));
    let done = job.join(format!("inhibited-install-check-{nonce}"));
    if fs::symlink_metadata(&done).is_ok() { return Err(failure("dry install already retained")); }
    fs::create_dir(&pending).map_err(|_| failure("exclusive dry install workspace unavailable"))?;
    let stage = pending.join(super::STAGE);
    let stamp = format!("F4PAPORT-source-selection/1\nnonce\t{nonce}\nmanifest-sha256\t{}\n", checked.manifest_sha);
    let write = |n, b: &[u8]| fs::OpenOptions::new().write(true).create_new(true)
        .open(pending.join(n)).and_then(|mut f| f.write_all(b).and_then(|_| f.sync_all()))
        .map_err(|_| failure("could not stage private source transaction metadata"));
    let mut moved = false;
    let validated = (|| {
        write(super::REQUEST, format!("{nonce}\n").as_bytes())?;
        write(super::SELECTOR, stamp.as_bytes())?;
        if !current() { return Err(failure("source Prepare revoked before dry staging")); }
        fs::rename(&source, &stage).map_err(|_| failure("could not stage private runtime atomically"))?;
        moved = true;
        let super::Mode::Source(selection) = super::choose(&pending, true)? else {
            return Err(failure("dry source selector did not select its own request"));
        };
        let result = super::inspect(&pending, &selection, fnv, fo4, &hash, &sha)?;
        if result.manifest_digest != checked.manifest_sha
            || !super::managed_source_layer(&stage)
            || !matches!(super::choose(&pending, false)?, super::Mode::Off)
        {
            return Err(failure("dry source selector, cohort, or opt-out changed"));
        }
        // The engine still rejects this source presenter before VFS registration.
        if !current() { return Err(failure("source Prepare revoked before dry commit")); }
        fs::rename(&pending, &done).map_err(|_| failure("could not retain dry install check"))
    })();
    if validated.is_err() {
        if moved && fs::rename(&stage, &source).is_err() {
            return Err(failure("dry install failed; output quarantined in private pending workspace"));
        }
        // Only the two records minted above; never recursively clean a failed transaction.
        if regular(&pending).is_ok_and(|m| m.is_dir()) && check_under(&root, &pending).is_ok() {
            for name in [super::REQUEST, super::SELECTOR] { let _ = fs::remove_file(pending.join(name)); }
            let _ = fs::remove_dir(&pending);
        }
    }
    validated
}
