//! Local profile settings and preparation receipts shared by launcher and engine.
#[path = "fo4_port_source_contract.rs"]
pub mod source_contract;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub const SETTINGS: &str = "fallout4-power-armor.txt";
pub const ARCHIVE: &str = "Fallout4 - Sounds.ba2";
pub const ENABLED: &str = "fallout4-power-armor-enabled.txt";
pub const MOD_FOLDER: &str = "F4PAPORT";
const LEGACY_MOD_FOLDER: &str = "T45 Stock Entry";
pub const TOOL_BUNDLE: &str = "tools/F4PAPORT";
pub const PLUGIN: &str = "F4PAPORT.esp";
const RECEIPT: &str = "F4PAPORT-prepare.json";
const REQUEST: &str = "f4paport-requested-build.txt";

const ARCHIVES: [(&str, &[u8; 4]); 5] = [
    ("Fallout4 - Meshes.ba2", b"GNRL"),
    ("Fallout4 - Materials.ba2", b"GNRL"),
    ("Fallout4 - Animations.ba2", b"GNRL"),
    (ARCHIVE, b"GNRL"),
    ("Fallout4 - Startup.ba2", b"GNRL"),
];

#[derive(serde::Deserialize)]
struct Receipt {
    package_abi: u32,
    build_id: String,
    prepare_id: String,
    asset_level: String,
    fo4_data: PathBuf,
    files: BTreeMap<String, FileReceipt>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct FileReceipt {
    // Canonical JSON is sorted by keys, including ordering within this struct.
    bytes: u64,
    sha256: String,
}

/// Managed through the port toggle, never through the generic mod list.
pub fn managed_mod_folder(name: &str) -> bool {
    [MOD_FOLDER, LEGACY_MOD_FOLDER, source_contract::STAGE, source_contract::activation::STORE]
        .iter()
        .any(|folder| name.eq_ignore_ascii_case(folder))
}

pub fn enabled(home: &Path) -> bool {
    fs::read_to_string(home.join(ENABLED)).is_ok_and(|value| value.trim() == "1")
}

fn write_setting(home: &Path, name: &str, value: &str) -> io::Result<()> {
    let path = home.join(name);
    crate::guard_write(&path, None).map_err(io::Error::other)?;
    fs::create_dir_all(home)?;
    crate::write_whole(&path, value.as_bytes()).map_err(io::Error::other)
}

pub fn set_enabled(home: &Path, enabled: bool) -> io::Result<()> {
    source_contract::activation::while_changing_profile(home, || write_setting(home, ENABLED, if enabled { "1" } else { "0" }))
}

/// Bind Play to the most recent Prepare attempt, even if that attempt failed.
pub fn request_build(home: &Path, prepare_id: &str) -> io::Result<()> {
    write_setting(home, REQUEST, prepare_id)
}

pub fn local_package(home: &Path) -> PathBuf {
    crate::EngineHome::new(home).mods().join(MOD_FOLDER)
}

pub fn root(home: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(home.join(SETTINGS)).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

pub fn save(home: &Path, root: &str) -> io::Result<()> {
    source_contract::activation::while_changing_profile(home, || write_setting(home, SETTINGS, root.trim()))
}

fn data_dir(root: &Path) -> Result<PathBuf, String> {
    if !root.is_absolute() {
        return Err("Select the full path of your Fallout 4 installation.".into());
    }
    crate::child_ci(root, "Data")
        .filter(|p| p.is_dir())
        .ok_or_else(|| "Fallout 4 Data folder is missing.".into())
}

pub fn sound_archive(root: &Path) -> Result<PathBuf, String> {
    let data = data_dir(root)?;
    if !crate::child_ci(&data, "Fallout4.esm").is_some_and(|p| p.is_file()) {
        return Err("Fallout4.esm is missing.".into());
    }
    crate::child_ci(&data, ARCHIVE)
        .filter(|p| p.is_file())
        .ok_or_else(|| format!("{ARCHIVE} is missing."))
}

pub fn validate_install(root: &Path) -> Result<PathBuf, String> {
    let data = data_dir(root)?;
    let master = crate::child_ci(&data, "Fallout4.esm").ok_or("Fallout4.esm is missing.")?;
    let mut signature = [0; 4];
    fs::File::open(master)
        .and_then(|mut f| f.read_exact(&mut signature))
        .map_err(|e| format!("Fallout4.esm: {e}"))?;
    if &signature != b"TES4" {
        return Err("Invalid Fallout4.esm.".into());
    }
    for (name, kind) in ARCHIVES {
        let archive = crate::child_ci(&data, name).ok_or_else(|| format!("{name} is missing."))?;
        let mut header = [0; 12];
        fs::File::open(archive)
            .and_then(|mut f| f.read_exact(&mut header))
            .map_err(|e| format!("{name}: {e}"))?;
        if &header[..4] != b"BTDX"
            || &header[8..12] != kind
            || !matches!(
                u32::from_le_bytes(header[4..8].try_into().unwrap()),
                1 | 7 | 8
            )
        {
            return Err(format!("Invalid or unsupported {name}."));
        }
    }
    Ok(data)
}

fn read_receipt(package: &Path) -> Result<Receipt, String> {
    if source_contract::managed_source_layer(package) {
        return Err("Source input is not a legacy F4PAPORT receipt".into());
    }
    let raw = fs::read_to_string(package.join(RECEIPT)).map_err(|_| {
        "No approved F4PAPORT preparation receipt for this profile. Run Prepare.".to_owned()
    })?;
    let receipt: Receipt = serde_json::from_str(&raw)
        .map_err(|_| "Unreadable F4PAPORT preparation receipt. Run Prepare.".to_owned())?;
    if !matches!((receipt.package_abi,receipt.asset_level.as_str()), (2,"approved-v2") | (3,"local-v2-vertical")) {
        return Err(
            "This F4PAPORT package is not the approved v2 pipeline output. Run Prepare.".into(),
        );
    }
    if receipt.build_id.len() != 64 || !receipt.build_id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("F4PAPORT package build identity is invalid. Run Prepare.".into());
    }
    Ok(receipt)
}

pub fn build_id(package: &Path) -> Result<String, String> {
    Ok(read_receipt(package)?.build_id)
}

fn reject_redirect(path: &Path) -> Result<fs::Metadata, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(windows)]
    let redirected = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x0000_0400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    };
    #[cfg(not(windows))]
    let redirected = meta.file_type().is_symlink();
    if redirected {
        return Err(format!(
            "Redirected F4PAPORT file or folder: {}",
            path.display()
        ));
    }
    Ok(meta)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let read_error = |e: io::Error| format!("{}: {e}", path.display());
    let mut file = fs::File::open(path).map_err(read_error)?;
    let mut digest = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let size = file.read(&mut buf).map_err(read_error)?;
        if size == 0 {
            break;
        }
        digest.update(&buf[..size]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// Hash every file being mounted and reject undeclared files. Use once at
/// startup, not every launcher repaint: new game assets may be sizeable.
pub fn verified_build_id(package: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    reject_redirect(package)?;
    reject_redirect(&package.join(RECEIPT))?;
    let receipt = read_receipt(package)?;
    let canonical = serde_json::to_vec(&receipt.files).map_err(|e| e.to_string())?;
    if format!("{:x}", Sha256::digest(&canonical)) != receipt.build_id {
        return Err(
            "F4PAPORT package identity does not match its payload manifest. Run Prepare.".into(),
        );
    }
    let mut dirs = vec![package.to_path_buf()];
    let mut verified = 0;
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            let metadata = reject_redirect(&path)?;
            if metadata.is_dir() {
                dirs.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(package)
                .map_err(|e| e.to_string())?
                .to_str()
                .ok_or("F4PAPORT package contains a non-UTF-8 filename.")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            if relative == RECEIPT {
                continue;
            }
            let expected = receipt.files.get(&relative).ok_or_else(|| {
                format!("F4PAPORT package contains an undeclared file: {relative}. Run Prepare.")
            })?;
            if !metadata.is_file()
                || metadata.len() != expected.bytes
                || sha256_file(&path)? != expected.sha256
            {
                return Err(format!(
                    "F4PAPORT package payload differs from its receipt: {relative}. Run Prepare."
                ));
            }
            verified += 1;
        }
    }
    if verified != receipt.files.len() {
        return Err("Some F4PAPORT files listed in the receipt are missing. Run Prepare.".into());
    }
    Ok(receipt.build_id)
}

pub fn check_port(home: &Path, root: &Path) -> Result<PathBuf, String> {
    if !LEGACY_APPROVED_SCENE_SUPPORTED {
        return Err("Legacy private package receipt is disabled. Turn off the port for ordinary Play.".into());
    }
    check_legacy_receipt(home, root)
}

// Retain the isolated historical receipt validator's regression tests.
fn check_legacy_receipt(home: &Path, root: &Path) -> Result<PathBuf, String> {
    if source_contract::has_selection(home) {
        return Err("Source mode is not the legacy .blend Prepare route.".into());
    }
    let data = validate_install(root)?;
    let package = local_package(home);
    let receipt = read_receipt(&package)?;
    if receipt.package_abi==3 {
        if !home.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.starts_with("qa-v2-")) {
            return Err("Select a dedicated qa-v2- profile for this local F4PAPORT test.".into());
        }
        for path in ["F4PAPORT-local-v2.json", "F4PAPORT-v2/approved-f4paport-scene.json"] {
            if !receipt.files.contains_key(path) {return Err("Local scene data missing. Run Prepare.".into());}
        }
    }
    let request = fs::read_to_string(home.join(REQUEST)).unwrap_or_default();
    if request.trim().is_empty() || request.trim() != receipt.prepare_id {
        return Err(
            "The latest Prepare has not produced this package. Previous builds are not loaded."
                .into(),
        );
    }
    let data = data
        .canonicalize()
        .map_err(|e| format!("Fallout 4 Data directory: {e}"))?;
    let receipt_data = receipt.fo4_data.canonicalize().map_err(
        |_| "The package was prepared from a different Fallout 4 installation. Run Prepare.",
    )?;
    if !crate::is_within(&data, &receipt_data) || !crate::is_within(&receipt_data, &data) {
        return Err(
            "The package was prepared from a different Fallout 4 installation. Run Prepare.".into(),
        );
    }
    for (name, label) in [
        (PLUGIN, "runtime plugin"),
        ("paired-poses.json", "paired animation tracks"),
        (
            "meshes/T45StockProbe/T45StockFrame.nif",
            "power armor frame mesh",
        ),
        ("meshes/t45worn/t45pilotskeleton.nif", "pilot skeleton"),
        ("textures/T45StockProbe/frame_d.dds", "frame color texture"),
        ("textures/T45StockProbe/frame_n.dds", "frame normal texture"),
        (
            "meshes/characters/_male/idleanims/nvft45pa/NVFT45Enter01.kf",
            "entry clip",
        ),
        (
            "meshes/characters/_male/idleanims/nvft45pa/NVFT45Exit01.kf",
            "exit clip",
        ),
        (
            "meshes/characters/_male/idleanims/t45stock/T45StockStand.kf",
            "standing clip",
        ),
    ] {
        if !receipt.files.get(name).is_some_and(|f| f.bytes > 0)
            || !fs::metadata(package.join(name)).is_ok_and(|m| m.is_file() && m.len() != 0)
        {
            return Err(format!(
                "Local F4PAPORT package is missing the {label}. Run Prepare."
            ));
        }
    }
    Ok(package)
}

/// Check only an opted-in caller. A damaged or inaccessible source pointer
/// still counts as a selection; never silently fall back to a legacy package.
pub fn source_selection_present(home:&Path)->bool{
    let p=home.join(source_contract::activation::CURRENT);
    fs::symlink_metadata(p).map_or_else(|e|e.kind()!=io::ErrorKind::NotFound,|_|true)
        || source_contract::has_selection(home)
}
/// A child may only narrow the accepted manifest. This value cannot enable the port.
pub const EXPECTED_MANIFEST: &str = "NVF_F4PAPORT_EXPECTED_MANIFEST";
/// Fast installation label for the current selection. Never a permission to mount.
pub fn installed_receipt(home:&Path,fnv:&Path)->Result<String,String>{
    if !enabled(home){return Err("F4PAPORT is off.".into());}
    let fo4=data_dir(&root(home).ok_or("Select the installed Fallout 4 folder.")?)?;
    source_contract::activation::installed_receipt(home,fnv,&fo4,|b|{
        use sha2::{Digest,Sha256}; format!("{:x}",Sha256::digest(b))
    })
}

pub fn installed_format_receipt(home:&Path,fnv:&Path)->Result<(String,bool),String>{
    if !enabled(home){return Err("F4PAPORT is off.".into());}
    let fo4=data_dir(&root(home).ok_or("Select the installed Fallout 4 folder.")?)?;
    source_contract::activation::installed_format_receipt(home,fnv,&fo4,|b|{
        use sha2::{Digest,Sha256}; format!("{:x}",Sha256::digest(b))
    })
}

/// The only production admission. Direct launch and launcher share this path.
pub fn admit_source(home:&Path,fnv:&Path)->Result<Option<(source_contract::Candidate,PathBuf,
    source_contract::activation::MountGuard)>,String>{
    if !enabled(home){return Ok(None);}
    let presenter=source_contract::activation::presenter_for(home)?;
    source_contract::activation::admit(home,fnv,presenter,sha256_file,|b|{
        use sha2::{Digest,Sha256}; format!("{:x}",Sha256::digest(b))
    }).map(Some)
}

/// Same explicit source selector for launcher and direct startup, both before VFS.
pub fn source_only_candidate(
    home: &Path, fnv_data: &Path,
) -> Result<Option<source_contract::Candidate>, String> {
    if !enabled(home){return Ok(None);}
    let hash=|b:&[u8]|{use sha2::{Digest,Sha256};format!("{:x}",Sha256::digest(b))};
    let current=home.join(source_contract::activation::CURRENT);
    if fs::symlink_metadata(&current).map_or_else(|e|e.kind()!=io::ErrorKind::NotFound,|_|true){
        let ready=source_contract::activation::presenter_for(home)?;
        let fo4=data_dir(&root(home).ok_or("Select the installed Fallout 4 Data source.")?)?;
        return source_contract::activation::read_candidate(&ready,true,home,fnv_data,&fo4,sha256_file,hash);
    }
    // A dry-check selection, a legacy receipt or a missing pointer never authorizes /2.
    Err("Prepare F4PAPORT in this profile before playing.".into())
}

/// Reopen the exact verified selection under the publication lock before use.
pub fn verified_source_layer(
    home: &Path, fnv: &Path, expected: &source_contract::Candidate,
) -> Result<Option<PathBuf>, String> {
    if !enabled(home) { return Ok(None); }
    let fo4 = data_dir(&root(home).ok_or("Select the installed Fallout 4 Data source.")?)?;
    source_contract::activation::verified_layer(home, fnv, &fo4, expected, sha256_file, |bytes| {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(bytes))
    })
}

/// Managed roots cannot bypass source or legacy receipts by using explicit layer aliases.
/// Pin the actual installed inputs at source job creation. No paths are
/// written to the generated runtime/1 manifest, only these content digests.
pub fn source_master_pair(fnv:&Path,fo4:&Path)->Result<[String;2],String>{
    Ok([sha256_file(&fnv.join("FalloutNV.esm"))?,sha256_file(&fo4.join("Fallout4.esm"))?])
}

/// Launcher source check: produce and reread only a private, inhibited runtime
/// wire; no profile/source/legacy selection is created by this function.
pub fn check_generated_source_job(job:&Path,fnv:&Path,fo4:&Path,nonce:&str,current:impl Fn()->bool)
    ->Result<source_contract::producer::PrivateCheck,String>{
    use sha2::{Digest,Sha256};
    source_contract::producer::make_private(job,fnv,fo4,nonce,current,sha256_file,|b|{
        format!("{:x}",Sha256::digest(b))
    })
}

/// Only checked local code is allowed to emit from the ordinary armor job.
pub fn check_armor_converter_bundle(importer:&Path)->Result<(),String>{
    for (name,want) in [
        ("armor_assets.py","f61a0f17227c47a26b1095f4f973091f5df138751940b454e0220af65c11b37a"),
        ("armor_convert.py","8e1bdcbec730abe1fcb0b954ae63689e4b09755342f5fe5a27083561d1fd12de"),
        ("armor_materials.py","4adbbf62b1a1291d6f336c0d404b43e6ebc7ba4de57d575b2707f0fd55a7f84e"),
        ("armor_neutral_fx.py","4cf1d3bfa2803bd7b4eb0fb085a0f64717d736f0074e8883060c608c28e52f1a"),
        ("armor_park_bind.py","fa42d193405cf8bfc7cfdc585837b235d9114463154c99bb6d9b5312e947ccd3"),
        ("armor_prepare.py","e0bb3af99e7ea69e9817a8d8596019d8f691e9a91cd001e544fe5030924b559f"),
        ("armor_roster.py","170dc19df1098b7b9b7160cf181231c433d1d378543bd63bb33ff90148952897"),
        ("armor_slots.py","1db15ff1343aaad63f26e0c6bd2187218be3946ebfc343b48f712c755efad3a8"),
        ("armor_supplements.py","d46bf002997052d8d74020d0a40eaacdf8505365f872f125fb22acb28ebca571"),
        ("armor_wire.py","7f96f9d0809fa5d6f94825e12025b804c7dc3763ff3c5484da951f445e3f723e"),
        ("prepare_inputs.py","b30ace0075869382fa3ee80afc48ae7c32e64749c67a4680ee2dafe1eda2f170"),
        ("verify_donors.py","551f9639fc55e74dacdf2d8a91e8a3d3bd2802d9f8a3b229b810f66cf90fd862"),
        ("worn_catalog.py","7bec7a9e739e9166bd34423a39e3ec9cd7e6d7005a9cf89dfbb017df58b3b279"),
        ("worn_catalog_recipe.tsv","536627c8e2f35c02263db75de1d47e52b25ff01e2a912b055ba575eaac8c2ebd"),
        ("worn_exterior.py","34c453917bec9ccb086248f660db596c9ce31d05bc0fd87b09aee8ab4b9e67bb"),
        ("worn_exterior_native.py","0d41166fce31629a3ad4e89abcc02781e97abea6ca1ec4f7f2b283076a70bfdf"),
        ("worn_exterior_recipes.py","e39eb7c7dd314e2d7eacccae857ed4de12b9737e3d873c71438f9d05bb01aef3"),
    ] {
        let path=importer.join(name);
        let metadata=fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if !metadata.is_file() || metadata.file_type().is_symlink()
            || !crate::is_within(&path,importer) || sha256_file(&path)?!=want {
            return Err(format!("Changed or foreign ordinary armor converter: {name}"));
        }
    }
    Ok(())
}

pub fn check_generated_armor_job(job:&Path,fnv:&Path,fo4:&Path,nonce:&str,
    stock:&source_contract::producer::PrivateCheck,current:impl Fn()->bool)
    ->Result<source_contract::producer::PrivateCheck,String>{
    use sha2::{Digest,Sha256};
    source_contract::producer::make_private_armor(job,fnv,fo4,nonce,stock,current,sha256_file,|b|{
        format!("{:x}",Sha256::digest(b))
    })
}

/// The source transaction is check-only and can never target a profile.
pub fn check_private_source_install(job: &Path, checked: &source_contract::producer::PrivateCheck,
    fnv: &Path, fo4: &Path, nonce: &str, current: impl Fn()->bool) -> Result<(), String>
{
    use sha2::{Digest,Sha256};
    source_contract::producer::check_private_install(job,checked,fnv,fo4,nonce,current,sha256_file,|b|{
        format!("{:x}",Sha256::digest(b))
    })
}

/// Future capability-gated profile publication, not the private dry check.
pub fn publish_source_job(
    presenter: &source_contract::activation::PresenterReady,
    home: &Path, job: &Path, checked: &source_contract::producer::PrivateCheck,
    fnv: &Path, fo4: &Path, nonce: &str, expected: Option<&[u8]>, current: impl Fn() -> bool,
) -> Result<source_contract::activation::Published, String> {
    use sha2::{Digest, Sha256};
    source_contract::activation::publish_verified(
        presenter, home, job, checked, fnv, fo4, nonce, expected, current,
        sha256_file, |bytes| format!("{:x}", Sha256::digest(bytes)),
    )
}

pub fn managed_mod_layer(path:&Path, mods:&Path)->bool {
    let name=|p:&Path|p.file_name().and_then(|n|n.to_str()).is_some_and(managed_mod_folder);
    name(path) || source_contract::managed_source_layer(path)
        || (path.file_name().is_some_and(|n|n.eq_ignore_ascii_case("Data"))
            && path.parent().is_some_and(name))
        || path.canonicalize().is_ok_and(|p|[MOD_FOLDER,LEGACY_MOD_FOLDER].into_iter().any(|n|
              mods.join(n).canonicalize().is_ok_and(|d|p.starts_with(d))))
}

/// Public source builds cannot consume a developer's private QA receipt.
pub const LEGACY_APPROVED_SCENE_SUPPORTED: bool = false;

pub fn active(home: &Path) -> Result<Option<(PathBuf, PathBuf)>, String> {
    if !enabled(home) {
        return Ok(None);
    }
    if source_selection_present(home) {
        return Err("Source mode does not use the legacy receipt or its activation.".into());
    }
    let root = root(home).ok_or("Set the Fallout 4 path on the F4PAPORT page.")?;
    let package = check_port(home, &root)?;
    Ok(Some((root, package)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        use std::time::{SystemTime, UNIX_EPOCH};
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("nvf-install-{}-{stamp}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn disabled_needs_no_fo4_path_or_package() {
        let home = tmp("f4paport-off");
        assert!(active(&home).unwrap().is_none());
    }

    #[test]
    fn rejects_a_changed_or_unlisted_payload() {
        use sha2::{Digest, Sha256};
        let home = tmp("f4paport-manifest");
        let package = local_package(&home);
        fs::create_dir_all(&package).unwrap();
        let payload = package.join("payload");
        fs::write(&payload, b"test").unwrap();
        let payload_hash = format!("{:x}", Sha256::digest(b"test"));
        let mut files = BTreeMap::new();
        files.insert(
            "payload",
            FileReceipt {
                bytes: 4,
                sha256: payload_hash,
            },
        );
        let id = format!("{:x}", Sha256::digest(serde_json::to_vec(&files).unwrap()));
        let receipt = serde_json::json!({
            "package_abi": 2,
            "build_id": id,
            "prepare_id": "test",
            "asset_level": "approved-v2",
            "fo4_data": home,
            "files": files
        });
        fs::write(package.join(RECEIPT), receipt.to_string()).unwrap();
        assert_eq!(verified_build_id(&package).unwrap(), id);
        fs::write(package.join("stale-sidecar"), b"extra").unwrap();
        assert!(
            verified_build_id(&package)
                .unwrap_err()
                .contains("undeclared file")
        );
        fs::remove_file(package.join("stale-sidecar")).unwrap();
        fs::write(&payload, b"oops").unwrap();
        assert!(
            verified_build_id(&package)
                .unwrap_err()
                .contains("differs from its receipt")
        );
    }

    #[test]
    fn reads_only_a_matching_profile_receipt() {
        let home = tmp("f4paport-receipt");
        let root = home.join("Fallout 4");
        let data = root.join("Data");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("Fallout4.esm"), b"TES4").unwrap();
        for (name, kind) in ARCHIVES {
            let mut fake = b"BTDX\x01\0\0\0".to_vec();
            fake.extend_from_slice(kind);
            fs::write(data.join(name), fake).unwrap();
        }
        save(&home, root.to_str().unwrap()).unwrap();
        set_enabled(&home, true).unwrap();
        assert!(check_legacy_receipt(&home,&root).unwrap_err().contains("receipt"));
        let package = local_package(&home);
        let legacy = package.with_file_name(LEGACY_MOD_FOLDER);
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join(PLUGIN), b"synthetic asset").unwrap();
        assert!(check_legacy_receipt(&home,&root).unwrap_err().contains("receipt"));

        fs::create_dir_all(&package).unwrap();
        let valid = serde_json::json!({
            "package_abi": 2,
            "build_id": "a".repeat(64),
            "prepare_id": "previous",
            "asset_level": "approved-v2",
            "fo4_data": data,
            "files": {}
        });
        fs::write(package.join(RECEIPT), valid.to_string()).unwrap();
        request_build(&home, "current").unwrap();
        assert!(check_legacy_receipt(&home,&root).unwrap_err().contains("latest Prepare"));
        request_build(&home, "previous").unwrap();
        assert!(
            check_legacy_receipt(&home,&root)
                .unwrap_err()
                .contains("missing the runtime plugin")
        );
        assert!(active(&home).unwrap_err().contains("disabled"));
        set_enabled(&home, false).unwrap();
        assert!(active(&home).unwrap().is_none());
    }
}
