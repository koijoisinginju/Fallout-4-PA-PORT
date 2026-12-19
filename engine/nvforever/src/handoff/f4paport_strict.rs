//! Scoped /3 save handoff wiring. Ordinary reloads keep stock handoff.
use super::{f4paport_transport as transport, WinitSettings};
use std::{fs::{File, OpenOptions}, io::Read, os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf}, process::Command};
use fnv_install::fo4_port::source_contract::activation;

const SAVE_LIMIT: u64 = 64 << 20;

struct PinnedSave { path:PathBuf, data:Vec<u8>, digest:[u8;32], _hold:File }
impl PinnedSave {
    fn read(path:&Path) -> Result<Self,String> {
        let home=fnv_install::EngineHome::user().ok_or("no installed armor home")?;
        let lease_path=activation::armor_handoff_lock_path(&home.root)?;
        let checked_home=lease_path.parent().ok_or("missing canonical armor home")?;
        let saves=checked_home.join("saves");
        let sm=saves.symlink_metadata().map_err(|e|e.to_string())?;
        if !sm.is_dir() || sm.file_attributes() & 0x400 != 0 ||
            saves.canonicalize().map_err(|e|e.to_string())? != saves {
            return Err("F4PAPORT handoff refuses redirected saves directory".into());
        }
        let p=path.canonicalize().map_err(|e|e.to_string())?;
        if p.parent()!=Some(saves.as_path()) || p.extension().and_then(|v|v.to_str())!=Some(fnv_save::EXTENSION)
            || path.symlink_metadata().map_err(|e|e.to_string())?.file_attributes() & 0x400 != 0 {
            return Err("F4PAPORT handoff requires a regular save in this exact profile".into());
        }
        // Only permit peer readers: held by old and successor through Commit.
        let f=OpenOptions::new().read(true).share_mode(1).custom_flags(0x00200000).open(&p).map_err(|e|e.to_string())?;
        let m=f.metadata().map_err(|e|e.to_string())?;
        if !m.is_file() || m.file_attributes() & 0x400 != 0
            || m.len()==0 || m.len()>SAVE_LIMIT {
            return Err("invalid F4PAPORT handoff save file".into());
        }
        let actual = transport::canonical_file_handle_path(&f).map_err(|e| e.to_string())?;
        if actual!=p { return Err("F4PAPORT handoff save changed identity while opening".into()); }
        let mut bytes=Vec::new();
        (&f).take(SAVE_LIMIT+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
        if bytes.len() as u64!=m.len() { return Err("F4PAPORT handoff save changed length".into()); }
        let digest=fnv_util::sha256::digest(&bytes);
        Ok(Self {path:p,data:bytes,digest,_hold:f})
    }

    fn is_armor(&self) -> Result<bool,String> {
        let f=fnv_save::decode(&self.path,&self.data,true).map_err(|e|e.to_string())?;
        #[derive(serde::Deserialize)] struct Version {format:String}
        let v:Version=serde_json::from_slice(&f.body).map_err(|e|e.to_string())?;
        Ok(v.format=="nvf.save.body/2-f4paport-inventory")
    }
}

pub(super) struct StrictWaiting {
    parent:transport::Parent, _save:PinnedSave,
    pub(super) settings: WinitSettings, commit_sent:bool,
}
impl StrictWaiting {
    pub(super) fn launch(cmd:&mut Command, catalog:&crate::furniture::frames::InstalledCatalog,
        path:&Path, settings:WinitSettings) -> Result<Option<Self>,String> {
        let save=PinnedSave::read(path)?;
        if !save.is_armor()? { return Err("a legacy save cannot take over a live /3 mount; close the game first".into()); }
        let offer=catalog.armor_handoff_offer()?;
        let binding=transport::Binding{mount:offer.manifest_digest(),save:save.digest};
        let parent=transport::Parent::spawn(cmd,offer.lease(),binding).map_err(|e|e.to_string())?;
        Ok(Some(Self{parent,_save:save,settings,commit_sent:false}))
    }
    pub(super) fn cancel_and_confirm(&mut self)->Result<bool,String> {
        self.parent.cancel_and_confirm().map_err(|e|e.to_string())
    }
    pub(super) fn cancelled_child_ended(&mut self)->Result<bool,String> {
        self.parent.cancelled_child_ended().map_err(|e|e.to_string())
    }
    pub(super) fn expired(&self)->bool {self.parent.expired()}
    pub(super) fn poll(&mut self) -> Result<bool,String> {
        if !self.commit_sent {
            if self.parent.poll_prepared().map_err(|e|e.to_string())? {
                self.parent.request_commit().map_err(|e|e.to_string())?;
                self.commit_sent=true;
            }
            return Ok(false);
        }
        self.parent.poll_commit_received().map_err(|e|e.to_string())
    }
}

pub(crate) struct StrictChild { grant:transport::GrantedChild, save:PinnedSave }
impl StrictChild {
    pub(crate) fn requested()->bool {std::env::var_os(transport::CHILD_TOKEN).is_some()}
    pub(crate) fn open(parent_marker:Option<&Path>, load:Option<&str>) -> Result<Option<Self>,String> {
        let Some(token)=std::env::var_os(transport::CHILD_TOKEN) else { return Ok(None); };
        let token=token.to_str().ok_or("non-UTF8 armor handoff token")?;
        let p=parent_marker.and_then(super::old_pid).ok_or("armor handoff missing parent PID")?;
        let path=load.ok_or("armor handoff missing exact saved path")?;
        let home=fnv_install::EngineHome::user().ok_or("missing armor handoff home")?;
        let lock_path=activation::armor_handoff_lock_path(&home.root)?;
        let grant=transport::GrantedChild::connect(token,p,&lock_path).map_err(|e|e.to_string())?;
        let save=PinnedSave::read(Path::new(path))?;
        if grant.binding().save!=save.digest || !save.is_armor()? {
            return Err("armor handoff save does not match parent-owned bytes".into());
        }
        Ok(Some(Self{grant,save}))
    }
    pub(crate) fn save(&self)->(&Path,&[u8]) {(&self.save.path,&self.save.data)}
    pub(crate) fn mount(&mut self,home:&Path,fnv:&Path)
        -> Result<(fnv_install::fo4_port::source_contract::Candidate,PathBuf,activation::MountGuard),String>
    {
        let lease=self.grant.take_lease().map_err(|e|e.to_string())?;
        // SAFETY: exact same-executable live pipe parent, duplicated OS lease,
        // ordinary local verified selected path, exact bound parent save bytes.
        unsafe { activation::admit_transferred_armor_lease(home,fnv,self.grant.binding().mount,lease) }
    }
    pub(crate) fn authorize_graphics(self, current_manifest:[u8;32]) -> Result<(),String> {
        self.grant.acknowledge_and_wait(transport::Binding{mount:current_manifest,save:self.save.digest})
            .map_err(|e|e.to_string())?;
        // Do not open a reused parent PID or touch the legacy .gpu marker.
        super::OLD_RUN_ENDED.store(true,std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
}
