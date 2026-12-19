//! Prospective save ownership block; not a SaveBody writer or attach-on-load hook.
//! An old ordinary save never enters this decoder. Any unresolved named definition
//! or frame refuses the *whole* staged owner before the caller can publish it.
use crate::world::checked_armor_catalog::{ArmorSlot, Catalog, Key};
use super::InstalledCatalog;
use serde::{Deserialize, Serialize};
use bevy::prelude::*;
use std::collections::BTreeSet;

const SCHEMA: &str = "f4paport.frame-inventory/1";
const SPAWNED_SCHEMA: &str = "f4paport.frame-inventory/2";
const FRAME_TEMPLATE: u32 = 0x800;
const MAX_BYTES: usize = 1024 * 1024;
const BAG_LIMIT:usize=512;
#[derive(Debug, Clone, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SavedPart {
    pub(super) id: u64,
    pub(super) definition: Key,
    pub(super) fingerprint: String,
    pub(super) condition_milli: u16,
}

#[derive(Debug, Clone, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SavedFrame {
    /// /1: approved plugin-local authored placement. /2 additionally permits
    /// the save-owned FF reference of a tagged spawn, with the checked template
    /// provenance below. A spawned key never aliases an authored slot owner.
    pub(super) local_ref: u32,
    pub(super) authored: String,
    pub(super) revision: u64,
    pub(super) slots: [Option<SavedPart>; 6],
}

#[derive(Debug, Clone, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ownership {
    schema: String,
    pub(super) next_id: u64,
    pub(super) frames: Vec<SavedFrame>,
    pub(super) bag: Vec<SavedPart>,
}

/// Unconstructible from decoded JSON, ordinary inventory, or a view/select action.
pub(super) struct Staged(Ownership);

impl Staged {
    pub(super) fn into_owned(self) -> Ownership { self.0 }
}

/// Give this the actual staged World only, not untrusted saved runtime FormIDs.
/// No callbacks acquire ordinary stacks or perform a transfer.
pub(super) fn stage(raw:&[u8],registry:&Catalog,world:&fnv_sim::World<'_>) -> Result<Staged,String> {
    stage_world(raw,registry,world,SpawnChange::None)
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum SpawnChange { None, Insert(u32), Remove(u32) }

fn exact_spawn_enrollment(s:&Staged, world_ids:impl IntoIterator<Item=u32>) -> Result<(),String> {
    let rows:BTreeSet<_>=s.0.frames.iter().map(|f|f.local_ref)
        .filter(|&id|fnv_sim::FormId(id).is_dynamic()).collect();
    let mut marked=BTreeSet::new();
    for id in world_ids {
        if !fnv_sim::FormId(id).is_dynamic() || !marked.insert(id) {
            return Err("Duplicate or non-created typed frame marker.".into());
        }
    }
    if rows!=marked {return Err("Typed frame enrollment differs from the saved World.".into());}
    Ok(())
}

fn stage_world(raw:&[u8],registry:&Catalog,world:&fnv_sim::World<'_>,change:SpawnChange) -> Result<Staged,String> {
    registry.selection_check()?;
    let staged=stage_with(raw,
        |k| registry.definition(k).map(|d| (d.slot, d.fingerprint.as_str())),
        |local| resolve_key(registry,local),
        |r,b| match change {
            SpawnChange::Insert(id) if id==r=>world.preview_power_frame_spawn(fnv_sim::FormId(b))==Some(fnv_sim::FormId(r)),
            SpawnChange::Remove(id) if id==r=>false,
            _=>world_has_frame(world,r,b),
        })?;
    let expected=world.frame_inventory_spawns().map(|id|id.0)
        .filter(|&id|change!=SpawnChange::Remove(id))
        .chain(match change {SpawnChange::Insert(id)=>Some(id),_=>None});
    exact_spawn_enrollment(&staged,expected)?;
    if staged.0.schema==SPAWNED_SCHEMA {
        let authored:BTreeSet<_>=staged.0.frames.iter().map(|f|f.local_ref)
            .filter(|&id|!fnv_sim::FormId(id).is_dynamic()).collect();
        if authored!=registry.authored_frames().map(|(id,_)|id).collect::<BTreeSet<_>>() {
            return Err("Spawned ownership is missing its checked authored frame roster.".into());
        }
    }
    Ok(staged)
}

/// An unmarked legacy spawn is never a typed target, even if the base matches.
/// A marker without a matching full ledger is also not an interaction capability.
pub(super) fn spawn_menu_enrolled(registry:&Catalog,world:&fnv_sim::World<'_>,id:u32) -> bool {
    world.peek(fnv_sim::FormId(id)).is_some_and(|s|s.f4pa_typed_owner)
        && world.frame_inventory()
            .and_then(|raw|stage(raw.as_bytes(),registry,world).ok())
            .is_some_and(|s|s.0.frames.iter().any(|f|f.local_ref==id))
}

fn stage_with<'a>(
    raw: &[u8],
    lookup: impl Fn(&Key) -> Option<(ArmorSlot, &'a str)>,
    frame: impl Fn(u32) -> Option<(u32,u32,&'a str)>,
    present: impl Fn(u32,u32) -> bool,
) -> Result<Staged, String> {
    if raw.is_empty() || raw.len() > MAX_BYTES { return Err("PA ownership exceeds bounds".into()); }
    let s: Ownership = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    let schema=if s.frames.iter().any(|f|fnv_sim::FormId(f.local_ref).is_dynamic()) { SPAWNED_SCHEMA } else { SCHEMA };
    if s.schema != schema || s.next_id == 0 || s.frames.len() > 128 || s.bag.len() > BAG_LIMIT {
        return Err("invalid PA ownership format or bounds".into());
    }
    let mut ids = BTreeSet::new();
    let mut part = |p: &SavedPart, slot: Option<ArmorSlot>| -> Result<(), String> {
        let (expected, fp) = lookup(&p.definition).ok_or("PA ownership references a missing armor definition or expansion")?;
        if p.id == 0 || p.id >= s.next_id || !ids.insert(p.id) || p.condition_milli > 1000
            || fp != p.fingerprint.as_str() || slot.is_some_and(|a| a != expected)
        { return Err("PA ownership duplicates, alters or mis-slots a part".into()); }
        Ok(())
    };
    let (mut locals, mut globals) = (BTreeSet::new(), BTreeSet::new());
    for f in &s.frames {
        let (reference, base, authored) = frame(f.local_ref).ok_or("PA ownership lost its checked frame")?;
        if fnv_sim::FormId(f.local_ref).is_dynamic() && reference != f.local_ref {
            return Err("PA ownership spawn aliases another reference".into());
        }
        if f.local_ref == 0 || !locals.insert(f.local_ref) || !globals.insert(reference)
            || authored != f.authored.as_str() || !present(reference, base)
        { return Err("PA ownership frame identity differs from the actual staged World".into()); }
        for (slot, p) in ArmorSlot::ALL.into_iter().zip(&f.slots) {
            if let Some(p) = p { part(p, Some(slot))?; }
        }
    }
    for p in &s.bag { part(p, None)?; }
    Ok(Staged(s))
}

/// Codec only. A real writer must create this snapshot from the already-admitted
/// live owner in the same exclusive GameSnapshot transaction, not from raw JSON.
pub(super) fn encode_verified_snapshot(
    next_id:u64, frames:Vec<SavedFrame>, bag:Vec<SavedPart>, registry:&Catalog, world:&fnv_sim::World<'_>,
) -> Result<Vec<u8>,String> {
    encode_staged(next_id,frames,bag,registry,world,SpawnChange::None)
}

fn encode_staged(next_id:u64,frames:Vec<SavedFrame>,bag:Vec<SavedPart>,
    registry:&Catalog,world:&fnv_sim::World<'_>,change:SpawnChange) -> Result<Vec<u8>,String> {
    let schema=if frames.iter().any(|f|fnv_sim::FormId(f.local_ref).is_dynamic()) { SPAWNED_SCHEMA } else { SCHEMA };
    let raw = serde_json::to_vec(&Ownership { schema:schema.into(),next_id,frames,bag }).map_err(|e| e.to_string())?;
    stage_world(&raw,registry,world,change)?;
    Ok(raw)
}

#[cfg(test)]
#[path = "armor_ownership_tests.rs"]
mod tests;

pub(super) fn resolve_key(registry:&Catalog, key:u32) -> Option<(u32,u32,&str)> {
    if fnv_sim::FormId(key).is_dynamic() {
        let template=registry.frame(FRAME_TEMPLATE)?;
        Some((key,template.base,&template.provenance))
    } else {
        let frame=registry.frame(key)?;
        Some((frame.reference,frame.base,&frame.provenance))
    }
}

/// A key candidate alone never grants ownership. Stage/check against the real world.
pub(super) fn key_for_reference(registry:&Catalog, reference:u32) -> Option<u32> {
    if fnv_sim::FormId(reference).is_dynamic() {
        registry.frame(FRAME_TEMPLATE).map(|_|reference)
    } else {
        registry.local_frame(reference).map(|(key,_)|key)
    }
}

pub(super) fn world_has_frame(world: &fnv_sim::World<'_>, reference: u32, base: u32) -> bool {
    let reference=fnv_sim::FormId(reference);
    let base=fnv_sim::FormId(base);
    if world.forms.sig(base)!=Some(*b"FURN") || !world.is_enabled(reference).unwrap_or(false) {return false;}
    if reference.is_dynamic() {
        world.peek(reference).is_some_and(|r| r.f4pa_spawned && r.f4pa_typed_owner && !r.deleted() && r.base==base)
    } else {
        world.placed.get(reference).is_some_and(|p| p.base==base)
            && world.peek(reference).is_none_or(|r| !r.deleted() && r.base==base)
    }
}

pub(super) fn stage_spawn_change(registry:&Catalog, world:&fnv_sim::World<'_>, id:fnv_sim::FormId, insert:bool)
    -> Result<String,String>
{
    registry.live_check()?;
    if !id.is_dynamic() {return Err("Only a created F4PAPORT frame can change its owner row.".into());}
    let (_,base,proof)=resolve_key(registry,id.0).ok_or("Missing checked F4PAPORT frame template.")?;
    let raw=world.frame_inventory().ok_or("No typed armor inventory in this save. Load a compatible /3 save or start a fresh game.")?;
    let mut staged=stage(raw.as_bytes(),registry,world)?.into_owned();
    let change=if insert {
        if world.preview_power_frame_spawn(fnv_sim::FormId(base))!=Some(id) {
            return Err("The exact checked frame spawn is no longer available.".into());
        }
        staged.frames.push(SavedFrame {local_ref:id.0,authored:proof.to_owned(),revision:0,slots:Default::default()});
        staged.frames.sort_by_key(|f|f.local_ref);
        SpawnChange::Insert(id.0)
    } else {
        let f=world.peek(id).filter(|f|f.f4pa_spawned && !f.deleted() && f.base.0==base)
            .ok_or("Wrong or missing spawned F4PAPORT owner.")?;
        if !f.f4pa_typed_owner {
            return Err("A legacy frame has no typed owner to remove.".into());
        }
        let i=staged.frames.iter().position(|f|f.local_ref==id.0)
            .ok_or("Missing enrolled frame ownership.")?;
        if staged.frames[i].slots.iter().any(Option::is_some) {
            return Err("Remove the armor parts from this frame before despawning it.".into());
        }
        staged.frames.remove(i);
        SpawnChange::Remove(id.0)
    };
    let bytes=encode_staged(staged.next_id,staged.frames,staged.bag,registry,world,change)?;
    String::from_utf8(bytes).map_err(|e|e.to_string())
}

pub(crate) fn validate_world(registry:&Catalog, raw:&str, world:&fnv_sim::World<'_>) -> Result<(),String> {
    registry.live_check()?;
    stage(raw.as_bytes(),registry,world).map(|_|())
}

/// Append only to a staged owner. Allocation, size and validation failures
/// cannot spend an ID on the live world or publish a partially updated bag.
fn append_console_part(staged:&mut Ownership, definition:&Key, fingerprint:&str) -> Result<u64,&'static str> {
    if staged.bag.len()>=BAG_LIMIT {return Err("F4PAPORT part inventory is full.");}
    let id=staged.next_id;
    let next=id.checked_add(1).filter(|_|id>0).ok_or("No more F4PAPORT part instance IDs.")?;
    staged.bag.push(SavedPart {id,definition:definition.clone(),fingerprint:fingerprint.into(),condition_milli:1000});
    staged.next_id=next;
    Ok(id)
}

pub(super) fn console_add(registry:&Catalog, world:&mut fnv_sim::World<'_>, key:&Key) -> Result<u64,String> {
    registry.live_check()?;
    let d=registry.definition(key).ok_or("That exact key is not installed. Run f4palist for this profile.")?;
    let raw=world.frame_inventory().ok_or("No typed armor inventory in this save. Load a compatible /3 save or start a fresh game.")?;
    let mut staged=stage(raw.as_bytes(),registry,world)?.into_owned();
    let id=append_console_part(&mut staged,key,&d.fingerprint)?;
    let bytes=encode_verified_snapshot(staged.next_id,staged.frames,staged.bag,registry,world)?;
    let new=String::from_utf8(bytes).map_err(|e|e.to_string())?;
    // Only now publish one in-memory inventory; no save command or loose item.
    world.replace_frame_inventory(Some(new));
    Ok(id)
}

pub(crate) fn initialize(
    catalog: Res<InstalledCatalog>, mut sim: ResMut<nvf_play::sim::SimState>,
    script: Res<nvf_play::script::ScriptState>, state: Res<State<nvf_play::PlayState>>,
    cover: Option<Res<nvf_play::loading::StartCover>>, mut once: Local<bool>,
    uses: Option<Res<super::PlayerUse>>,
) {
    if *once || cover.is_some() || *state.get()!=nvf_play::PlayState::Playing {
        return;
    }
    let Some(runtime)=script.rt.as_ref() else { return; };
    // A typed save installs its existing ledger during restore, before this system.
    // A startup admission is usable only after that exact legacy restore succeeds.
    *once = true;
    let legacy = catalog.legacy.filter(|_| runtime.restored_from_save);
    let fresh = catalog.fresh && !runtime.restored_from_save;
    if (!fresh && legacy.is_none()) || sim.world.frame_inventory().is_some() {
        return;
    }
    let result = (|| {
        catalog.registry.live_check()?;
        if let Some(admission) = legacy {
            if !super::admitted()
                || uses.as_deref().is_none_or(|u| u.using.is_some() || u.last_frame.is_some())
            {
                return Err("the restored frame lifecycle is not idle".into());
            }
            admission.check_live(&sim.world)?;
            if runtime
                .game
                .furniture_use(fnv_sim::FormId::PLAYER_REF)
                .is_some_and(|u| admission.port_ref(u.reference))
            {
                return Err("the player is using prior F4PAPORT furniture".into());
            }
            for (_, frame) in catalog.registry.authored_frames() {
                let id = fnv_sim::FormId(frame.reference);
                let placed = sim.refs.get(id).ok_or("checked authored frame vanished")?;
                if sim.world.peek(id).is_some_and(|r| {
                    r.deleted()
                        || !r.enabled()
                        || r.base != placed.base
                        || r.cell != placed.cell
                        || r.pos != placed.pos
                        || r.rot != placed.rot
                        || r.scale.is_some_and(|s| s != placed.scale.unwrap_or(1.0))
                        || r.inventory.is_some()
                }) {
                    return Err("the checked authored frame is no longer untouched".into());
                }
            }
        }
        let mut frames=Vec::new();
        let mut next_id=1u64;
        for (local_ref, frame) in catalog.registry.authored_frames() {
            let mut slots=std::array::from_fn(|_|None);
            for (i, key) in frame.initial.iter().enumerate() {
                if let Some(key)=key {
                    let d=catalog.registry.definition(key).ok_or("initial armor definition missing")?;
                    slots[i]=Some(SavedPart { id:next_id, definition:key.clone(), fingerprint:d.fingerprint.clone(),condition_milli:1000 });
                    next_id=next_id.checked_add(1).ok_or("initial armor count overflow")?;
                }
            }
            frames.push(SavedFrame {local_ref,authored:frame.provenance.clone(), revision:0, slots});
        }
        // Only the verified default authored slots, never a player grant or
        // a new placement. This does not write a save or an auxiliary file.
        let bag = Vec::new();
        let bytes=encode_verified_snapshot(next_id,frames,bag,&catalog.registry,&sim.world)?;
        String::from_utf8(bytes).map_err(|e|e.to_string())
    })();
    match result {
        Ok(raw) => {
            sim.world.replace_frame_inventory(Some(raw));
            if legacy.is_some() {
                info!("F4PAPORT legacy inventory initialized: checked authored frames only; player bag empty; original save unchanged");
            }
        }
        Err(reason) => error!("F4PAPORT inventory initialization refused: {reason}"),
    }
}
