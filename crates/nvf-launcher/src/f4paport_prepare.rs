//! F4PAPORT preparation uses installed Python and Blender with the local converter bundle.
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

#[path = "f4paport_source_preflight.rs"]
mod source_preflight;


struct PrepareArmor {
    python: PathBuf,
    blender: PathBuf,
    importer: PathBuf,
    addon: PathBuf,
    neutral_static_fx: bool,
}
impl PrepareArmor {
    fn run(&self,scratch:&source_preflight::Scratch,fnv:&Path,fo4:&Path,nonce:&str,expected:&str,
        current:impl Fn()->bool)->Result<(),String>{
        use fnv_install::fo4_port as port;
        if !current(){return Err("Ordinary armor request was cancelled".into());}
        port::check_armor_converter_bundle(&self.importer)?;
        let mut motion=Command::new(&self.blender);
        motion.current_dir(scratch.root())
            .args(["--factory-startup","--disable-autoexec","-b","--python-exit-code","1","--python"])
            .arg(self.importer.join("worn_exterior.py")).arg("--")
            .arg("--job").arg(scratch.root()).arg("--fnv").arg(fnv)
            .arg("--nonce").arg(nonce).arg("--stock-digest").arg(expected)
            .env("BLENDER_USER_CONFIG",scratch.root()).env("BLENDER_USER_SCRIPTS",scratch.root())
            .env("TEMP",scratch.root()).env("TMP",scratch.root());
        self.wait_worker(motion,scratch,&current,"Native motion generation","")?;
        port::check_armor_converter_bundle(&self.importer)?;

        let mut cmd=Command::new(&self.python);
        cmd.current_dir(scratch.root()).arg("-I").arg("-B")
            .arg(self.importer.join("armor_prepare.py"))
            .arg("--job").arg(scratch.root())
            .arg("--fnv").arg(fnv).arg("--fo4").arg(fo4).arg("--addon").arg(&self.addon)
            .arg("--nonce").arg(nonce).arg("--stock-digest").arg(expected);
        if self.neutral_static_fx {cmd.arg("--neutral-static-fx");}
        let hint=if self.neutral_static_fx {""} else {
            " If Tesla or Overboss effects are unsupported, you can explicitly select the static models without glow or electricity."
        };
        self.wait_worker(cmd,scratch,&current,"Ordinary armor converter",hint)?;
        port::check_armor_converter_bundle(&self.importer)?;
        Ok(())
    }

    fn wait_worker(&self,mut cmd:Command,scratch:&source_preflight::Scratch,
        current:&impl Fn()->bool,label:&str,hint:&str)->Result<(),String>{
        if !current() {return Err(format!("{label} was cancelled before starting."));}
        let log=fs::OpenOptions::new().append(true).open(scratch.log()).map_err(|e|e.to_string())?;
        let stderr=log.try_clone().map_err(|e|e.to_string())?;
        cmd.stdin(Stdio::null()).stdout(log).stderr(stderr)
            .env_remove("PYTHONPATH").env_remove("PYTHONHOME")
            .env_remove("PYTHONSTARTUP").env_remove("PYTHONOPTIMIZE");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child=cmd.spawn().map_err(|e|format!("Could not run {label}: {e}"))?;
        let start=std::time::Instant::now();
        loop {
            if !current() || start.elapsed()>std::time::Duration::from_secs(900) {
                let _=child.kill();
                let _=child.wait();
                return Err(format!("{label} was cancelled or timed out. Nothing installed."));
            }
            match child.try_wait() {
                Ok(Some(s)) if s.success()=>break,
                Ok(Some(s))=>return Err(format!("{label} failed ({s}). Previous selection unchanged.{hint}")),
                Ok(None)=>std::thread::sleep(std::time::Duration::from_millis(100)),
                Err(err)=>{
                    let _=child.kill();
                    let _=child.wait();
                    return Err(format!("{label} did not complete: {err}"));
                }
            }
        }
        if !current(){return Err(format!("{label} request changed after conversion"));}
        Ok(())
    }
}

struct SourceJob {
    scratch:source_preflight::Scratch,
    home:PathBuf,
    fnv:PathBuf,
    fo4:PathBuf,
    nonce:String,
    selector:Option<Vec<u8>>,
    master_pair:[String;2],
    activation_stamp:Option<Vec<u8>>,
    armor:Option<PrepareArmor>,
}
fn source_selector_stamp(home:&Path)->Result<Option<Vec<u8>>,String>{
    use fnv_install::fo4_port::source_contract::{SELECTOR,REQUEST};
    let read=|rel:&str|->Result<Vec<u8>,String>{
        let p=home.join(rel);
        let m=fs::symlink_metadata(&p).map_err(|_|"No current source request selected".to_owned())?;
        if !m.is_file() || m.len()>512 {return Err("Invalid private source request file".into());}
        let b=fs::read(p).map_err(|_|"Source request could not be checked".to_owned())?;
        if b.len() as u64!=m.len(){return Err("Source request changed while reading".into());}
        Ok(b)
    };
    if !fnv_install::fo4_port::source_contract::has_selection(home) {return Ok(None);}
    let mut b=read(SELECTOR)?;
    b.push(0);b.extend(read(REQUEST)?);
    Ok(Some(b))
}

const TOOL_PATHS_FILE: &str = "f4pa-tool-paths.json";

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(crate) struct ToolPaths {
    pub(crate) python: String,
    pub(crate) blender: String,
}

impl ToolPaths {
    pub(crate) fn load(home: &Path) -> Self {
        fs::read(home.join(TOOL_PATHS_FILE))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save(&self, home: &Path) -> Result<(), String> {
        let paths = Self {
            python: self.python.trim().to_owned(),
            blender: self.blender.trim().to_owned(),
        };
        fnv_install::guard_write(&home.join(TOOL_PATHS_FILE), None).map_err(|e| e.to_string())?;
        let data = serde_json::to_vec_pretty(&paths).map_err(|e| e.to_string())?;
        fs::create_dir_all(home)
            .and_then(|()| fs::write(home.join(TOOL_PATHS_FILE), data))
            .map_err(|e| format!("Could not save F4PAPORT tool paths: {e}"))
    }
}

pub(crate) struct Job {
    child: Child,
    log: PathBuf,
    cancel: PathBuf,
    pub(crate) cancelled: bool,
    source: Option<SourceJob>,
}

fn installed_program(support: &Path, manual: &str, override_var: &str, binary: &str,
                     roots: &[PathBuf], folder_prefix: &str, label: &str) -> Result<PathBuf, String> {
    let bundled = support.canonicalize().map_err(|e| format!("Cannot locate the F4PAPORT tools folder: {e}"))?;
    let accepted = |path: &Path| {
        path.is_absolute() && path.is_file() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case(std::ffi::OsStr::new("exe")))
            && !path.components().any(|x| x.as_os_str().eq_ignore_ascii_case(std::ffi::OsStr::new("WindowsApps")))
            && path.canonicalize().is_ok_and(|p| !p.starts_with(&bundled))
    };
    let manual = manual.trim();
    if !manual.is_empty() {
        let path = PathBuf::from(manual);
        if accepted(&path) && path.file_name().is_some_and(|name| name.eq_ignore_ascii_case(std::ffi::OsStr::new(binary))) {
            return Ok(path);
        }
        return Err(format!("The {label} path in F4PAPORT is invalid. Select the installed {binary}, or clear the field to use automatic detection."));
    }
    if let Some(value) = std::env::var_os(override_var).filter(|value| !value.is_empty()) {
        let path = PathBuf::from(value);
        return if accepted(&path) { Ok(path) } else {
            Err(format!("{override_var} must point to the installed {label} executable, outside the F4PAPORT tools folder."))
        };
    }
    // Prefer ordinary installs over shell aliases; never search the working directory.
    for root in roots {
        if !root.is_absolute() { continue; }
        let direct = root.join(binary);
        if accepted(&direct) { return Ok(direct); }
        let mut versions: Vec<_> = fs::read_dir(root).into_iter().flatten().flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(folder_prefix))
            .map(|e| e.path().join(binary))
            .filter(|p| accepted(p))
            .collect();
        versions.sort();
        if let Some(path) = versions.pop() { return Ok(path); }
    }
    if let Some(path) = std::env::var_os("PATH").into_iter().flat_map(|v| {
        std::env::split_paths(&v).map(|dir| dir.join(binary)).collect::<Vec<_>>()
    }).find(|p| accepted(p)) {
        return Ok(path);
    }
    Err(format!("Install {label} to use Prepare F4PAPORT. If it is already installed, select {binary} in the F4PAPORT settings."))
}

fn external_programs(support: &Path, paths: &ToolPaths) -> Result<(PathBuf, PathBuf), String> {
    let dirs = |vars: &[&str], sub: &str| -> Vec<PathBuf> {
        vars.iter().filter_map(|v| std::env::var_os(v)).map(|p| PathBuf::from(p).join(sub)).collect()
    };
    let mut python_roots = dirs(&["LOCALAPPDATA"], "Programs/Python");
    python_roots.extend(dirs(&["ProgramW6432", "ProgramFiles"], ""));
    let mut blender_roots = dirs(&["ProgramW6432", "ProgramFiles"], "Blender Foundation");
    blender_roots.extend(dirs(&["LOCALAPPDATA"], "Programs/Blender Foundation"));
    let python = installed_program(support, &paths.python, "F4PA_PYTHON", "python.exe", &python_roots, "Python312", "Python 3.12 (64-bit)")?;
    let blender = installed_program(support, &paths.blender, "F4PA_BLENDER", "blender.exe", &blender_roots, "Blender ", "Blender (64-bit)")?;
    Ok((python, blender))
}

impl Job {
    pub(crate) fn start(home: &Path, fnv: &Path, fo4: &Path, paths: &ToolPaths, approved_blend: &Path) -> Result<Self, String> {
        if !home.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.starts_with("qa-v2-")) {
            return Err("This test build needs a separate profile named qa-v2-…".into());
        }
        if !approved_blend.is_absolute() || !approved_blend.is_file()
            || !approved_blend.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("blend")) {
            return Err("Select the exact approved local .blend file.".into());
        }

        if !cfg!(windows) {
            return Err("This build does not include a F4PAPORT preparation bundle for this platform.".into());
        }
        use fnv_install::fo4_port as port;
        let game = fnv_install::GameInstall::open(fnv).map_err(|e| format!("Fallout: New Vegas: {e}"))?;
        let fo4_data = port::validate_install(fo4)?;
        let fo4_root = fo4_data.parent().ok_or("Fallout 4 Data folder is missing.")?;
        if !home.is_absolute() || fnv_install::is_within(home, fo4_root) || game.contains(home) {
            return Err("Select an NVForever profile outside both original game installations.".into());
        }
        for output in [home.join("logs"), home.join("mods"), port::local_package(home)] {
            fnv_install::guard_write(&output, Some(&game)).map_err(|e| e.to_string())?;
            if fnv_install::is_within(&output, fo4_root) {
                return Err("Profile output must not redirect into Fallout 4.".into());
            }
        }
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_nanos();
        let prepare_id = format!("v2-{}-{stamp}", std::process::id());
        port::request_build(home, &prepare_id).map_err(|e| format!("Could not mark Prepare for this profile: {e}"))?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let bin = exe.parent().ok_or("Cannot locate the launcher folder.")?;
        let support = bin.join(fnv_install::fo4_port::TOOL_BUNDLE);
        let required = |relative: &str| {
            let path = support.join(relative);
            if path.is_file() { Ok(path) } else {
                Err(format!("The F4PAPORT tools are incomplete: missing {relative}. Use the complete NVForever build."))
            }
        };
        let script = required("importer/prepare_runtime.py")?;
        let cli = required("fnvtool.exe")?;
        let addon = required("io_scene_nifly/__init__.py")?;
        required("ffmpeg/ffmpeg.exe")?;
        let (python, blender) = external_programs(&support, paths)?;
        paths.save(home)?;
        fs::create_dir_all(home.join("logs")).map_err(|e| format!("Profile log folder: {e}"))?;
        let log = home.join("logs").join(format!("f4paport-prepare-{}-{stamp}.log", std::process::id()));
        let cancel = log.with_extension("cancel");
        let stdout = File::options().create_new(true).write(true).open(&log).map_err(|e| e.to_string())?;
        let stderr = stdout.try_clone().map_err(|e| e.to_string())?;
        let mut command = Command::new(python);
        command.current_dir(&support);
        command.arg("-B").arg(script)
            .arg("--fnv").arg(fnv).arg("--fo4").arg(&fo4_data)
            .arg("--fnvtool").arg(cli).arg("--blender").arg(blender)
            .arg("--addon").arg(addon.parent().ok_or("Cannot locate PyNifly.")?)
            .arg("--home").arg(home).arg("--cancel").arg(&cancel).arg("--isolated-next").arg("--commit").arg("--prepare-id").arg(prepare_id).arg("--approved-blend").arg(approved_blend)
            .stdin(Stdio::null()).stdout(stdout).stderr(stderr);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let child = command.spawn().map_err(|e| format!("Could not start the F4PAPORT importer: {e}"))?;
        Ok(Self { child, log, cancel, cancelled: false, source: None })
    }

    pub(crate) fn start_source_preflight(
        home: &Path, fnv: &Path, fo4: &Path, paths: &ToolPaths,
    ) -> Result<Self, String> {
        Self::start_source_request(home,fnv,fo4,paths,None)
    }

    /// Explicit ordinary /3 lane. Wiring the user-facing opt-in remains a
    /// release decision: never silently choose neutral effects for the user.
    pub(crate) fn start_source_armor(home:&Path,fnv:&Path,fo4:&Path,paths:&ToolPaths,neutral_static_fx:bool)
        ->Result<Self,String>{
        Self::start_source_request(home,fnv,fo4,paths,Some(neutral_static_fx))
    }

    fn start_source_request(home:&Path,fnv:&Path,fo4:&Path,paths:&ToolPaths,armor_policy:Option<bool>)
        ->Result<Self,String>{
        if !cfg!(windows) || !fnv_install::fo4_port::enabled(home) {
            return Err("Source-only F4PAPORT preflight is not enabled.".into());
        }
        use fnv_install::fo4_port as port;
        let saved=port::root(home).ok_or("Save the Fallout 4 path before preparing source files.")?;
        if saved.as_path()!=fo4 {return Err("Save the displayed Fallout 4 path before preparing source files.".into());}
        let selector=source_selector_stamp(home)?;
        if selector.is_some(){port::source_contract::choose(home,true)?;}
        port::source_contract::activation::presenter_for(home)?;
        let activation_stamp = port::source_contract::activation::stamp(home)?;
        let nonce=format!("{:032x}",SystemTime::now().duration_since(UNIX_EPOCH)
            .map_err(|_|"Cannot time this source job")?.as_nanos() ^ (u128::from(std::process::id())<<64));
        let game = fnv_install::GameInstall::open(fnv).map_err(|e| format!("Fallout: New Vegas: {e}"))?;
        let fo4_data = port::validate_install(fo4)?;
        let fo4_root = fo4_data.parent().ok_or("Fallout 4 Data folder is missing.")?;
        let master_pair=port::source_master_pair(fnv,&fo4_data)?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let support = exe.parent().ok_or("Cannot locate the launcher folder.")?.join(port::TOOL_BUNDLE);
        let required = |rel: &str| {
            let path = support.join(rel);
            if path.is_file() && fnv_install::is_within(&path, &support) {
                Ok(path)
            } else {
                Err(format!("Source preflight support is incomplete: missing {rel}."))
            }
        };
        let script = required("importer/source_only/prepare_source_only.py")?;
        let cli = required("fnvtool.exe")?;
        let addon = required("io_scene_nifly/__init__.py")?;
        let (python, blender) = external_programs(&support, paths)?;
        let armor=if let Some(neutral_static_fx)=armor_policy{
            if port::source_contract::activation::presenter_ready_for_qa(home).is_some() {
                return Err("A disposable QA host cannot start ordinary armor Prepare".into());
            }
            let importer=support.join("importer");
            port::check_armor_converter_bundle(&importer)?;
            Some(PrepareArmor{python:python.clone(),blender:blender.clone(),importer,
                addon:addon.parent().ok_or("Cannot locate PyNifly.")?.to_owned(),neutral_static_fx})
        }else{None};
        let temp = std::env::temp_dir().canonicalize().map_err(|e| format!("Temporary folder: {e}"))?;
        if !home.is_absolute() || fnv_install::is_within(&temp, home) || game.contains(&temp)
            || fnv_install::is_within(&temp, fo4_root) || fnv_install::is_within(&temp, &support)
        {
            return Err("Source preflight needs a temporary folder outside both games, the profile and the converter bundle.".into());
        }
        let scratch = source_preflight::Scratch::new(&temp).map_err(|e| format!("Isolated source preflight folder: {e}"))?;
        let log = scratch.log();
        let cancel = scratch.cancel();
        let stdout = File::options().create_new(true).write(true).open(&log).map_err(|e| e.to_string())?;
        let stderr = stdout.try_clone().map_err(|e| e.to_string())?;
        let mut command = scratch.command(&python, &script, fnv, &fo4_data, &cli, &blender,
            addon.parent().ok_or("Cannot locate PyNifly.")?);
        command.stdin(Stdio::null()).stdout(stdout).stderr(stderr);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let child = command.spawn().map_err(|e| format!("Could not start F4PAPORT source preflight: {e}"))?;
        Ok(Self { child, log, cancel, cancelled: false, source: Some(SourceJob{scratch,home:home.into(),fnv:fnv.into(),fo4:fo4_data,nonce,selector,master_pair,activation_stamp,armor}) })
    }

    pub(crate) fn is_source_preflight(&self) -> bool { self.source.is_some() }

    fn finish_source_preflight(&mut self, current_home:Option<&Path>, current_fnv:Option<&Path>,
        cancelled: &std::sync::atomic::AtomicBool) -> Result<String,String> {
        let source=self.source.as_mut().ok_or("Not a source Prepare job")?;
        let active=|root:&Path, pinned_home:&Path,pinned_fnv:&Path,pinned_fo4:&Path,pinned:&Option<Vec<u8>>| {
            use fnv_install::fo4_port as port;
            !cancelled.load(std::sync::atomic::Ordering::Acquire)
              && current_home==Some(pinned_home) && current_fnv==Some(pinned_fnv)
              && port::enabled(pinned_home) && !root.join("cancel").exists()
              && port::root(pinned_home).and_then(|p|port::validate_install(&p).ok()).as_deref()==Some(pinned_fo4)
              && source_selector_stamp(pinned_home).is_ok_and(|now| &now==pinned)
        };
        if self.cancelled || !active(source.scratch.root(),&source.home,&source.fnv,&source.fo4,&source.selector){
            return Err("Source Prepare changed profile, data path, opt-in or request. Nothing was installed.".into());
        }
        source.scratch.validate().map_err(|e|e.to_string())?;
        use fnv_install::fo4_port as port;
        if let Some(missing)=port::source_contract::producer::first_missing(source.scratch.root())? {
            // Keep only a motion-QA report. This is an explicit blocked Prepare,
            // not an old build, substituted legacy scene or new runtime receipt.
            if !active(source.scratch.root(),&source.home,&source.fnv,&source.fo4,&source.selector){
                return Err("Source Prepare revoked before retaining any result.".into());
            }
            let saved=source.scratch.finish().map_err(|e|e.to_string())?;
            return Err(format!("Source animations checked. Prepare cannot install: the source generator has not output runtime role {missing}. Nothing installed. Check files: {}",saved.display()));
        }
        if port::source_master_pair(&source.fnv,&source.fo4)?!=source.master_pair {
            return Err("Original game masters changed during Source Prepare. Nothing was installed.".into());
        }
        let current=|| active(source.scratch.root(),&source.home,&source.fnv,&source.fo4,&source.selector);
        let stock=port::check_generated_source_job(source.scratch.root(),&source.fnv,&source.fo4,&source.nonce,&current)?;
        let outcome=if let Some(armor)=source.armor.as_ref(){
            armor.run(&source.scratch,&source.fnv,&source.fo4,&source.nonce,&stock.manifest_sha,&current)?;
            port::check_generated_armor_job(source.scratch.root(),&source.fnv,&source.fo4,&source.nonce,&stock,&current)?
        }else{stock};
        if !active(source.scratch.root(),&source.home,&source.fnv,&source.fo4,&source.selector){
            return Err("Source Prepare was revoked after structural validation. Nothing installed.".into());
        }
        let presenter = port::source_contract::activation::presenter_for(&source.home)?;
        let installed = port::publish_source_job(
            &presenter, &source.home, source.scratch.root(), &outcome,
            &source.fnv, &source.fo4, &source.nonce, source.activation_stamp.as_deref(),
            || active(source.scratch.root(), &source.home, &source.fnv, &source.fo4, &source.selector),
        )?;
        // Only the explicitly pinned diagnostic route retains duplicate intermediate data.
        // The ordinary job owns its scratch directory; Drop releases it after publication.
        if port::source_contract::activation::presenter_ready_for_qa(&source.home).is_some() {
            let _ = source.scratch.finish();
        }
        let format=if source.armor.is_some(){"/3"}else{"/2"};
        Ok(format!("Installed: {format}. {} verified files, manifest {}", outcome.roles, installed.manifest))
    }

    pub(crate) fn phase(&self) -> &'static str {
        if self.cancelled { return "Cancelling…"; }
        let line = self.progress().unwrap_or_default();
        match line.split_whitespace().next().unwrap_or("") {
            "SOURCE_PREFLIGHT_STARTED" if line.ends_with("entry") => "Preparing entry…",
            "SOURCE_PREFLIGHT_STARTED" if line.ends_with("worn") => "Preparing movement…",
            "SOURCE_PREFLIGHT_STARTED" if line.ends_with("exit") => "Preparing exit…",
            "SOURCE_PREFLIGHT_CORE_FINISHED" => "Fitting the character…",
            "SOURCE_PREFLIGHT_REVIEWED_FIT_FINISHED" => "Building transitions…",
            "SOURCE_PREFLIGHT_FROZEN_BANKS_FINISHED" => "Preparing materials…",
            "SOURCE_PREFLIGHT_NATIVE_MATERIALS_FINISHED" => "Preparing the face…",
            "SOURCE_PREFLIGHT_FINAL_NATIVE_ROLES_FINISHED" => "Preparing the liner…",
            "SOURCE_PREFLIGHT_CLOSED_RAIDER_FINISHED" | "Source" => "Checking the package…",
            _ => "Checking game files…",
        }
    }

    pub(crate) fn cancel(&mut self) -> Result<(), String> {
        fs::write(&self.cancel, []).map_err(|e| format!("Could not cancel F4PAPORT preparation: {e}"))?;
        self.cancelled = true;
        Ok(())
    }

    pub(crate) fn poll(&mut self) -> std::io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() && self.cancelled {
            let _ = fs::remove_file(&self.cancel);
        }
        Ok(status)
    }

    pub(crate) fn progress(&self) -> Option<String> {
        let mut file = File::open(&self.log).ok()?;
        let len = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(4096))).ok()?;
        let mut bytes = Vec::new();
        file.take(4096).read_to_end(&mut bytes).ok()?;
        let log = String::from_utf8_lossy(&bytes);
        log.lines().rev().find(|line| !line.trim().is_empty()).map(str::to_owned)
    }

    pub(crate) fn log(&self) -> &Path { &self.log }
}

/// Do the comparatively slow hash/readback/atomic commit off the GUI thread.
pub(crate) struct Finishing {
    thread: std::thread::JoinHandle<Result<String, String>>,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    home: Option<PathBuf>,
    data: Option<PathBuf>,
}
impl Finishing {
    pub(crate) fn begin(mut job: Job, home: Option<PathBuf>, data: Option<PathBuf>) -> Result<Self, String> {
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (flag, h, d) = (cancelled.clone(), home.clone(), data.clone());
        let thread = std::thread::Builder::new().name("F4PAPORT install".into()).spawn(move || {
            job.finish_source_preflight(h.as_deref(), d.as_deref(), &flag)
        }).map_err(|e| e.to_string())?;
        Ok(Self { thread, cancelled, home, data })
    }
    pub(crate) fn cancel(&self) { self.cancelled.store(true, std::sync::atomic::Ordering::Release); }
    pub(crate) fn cancelled(&self) -> bool { self.cancelled.load(std::sync::atomic::Ordering::Acquire) }
    pub(crate) fn poll(&self, home: Option<&Path>, data: Option<&Path>) -> bool {
        if home != self.home.as_deref() || data != self.data.as_deref() { self.cancel(); }
        self.thread.is_finished()
    }
    pub(crate) fn finish(self) -> Result<String,String> {
        self.thread.join().unwrap_or_else(|_| Err("F4PAPORT installation interrupted".into()))
    }
}
