//! Reissue a completed-exit witness in the restored world. No transfer, spawn,
//! movement, sidecar or positional fallback. Old saves without a certificate
//! stay on the original authored/same-epoch path.
use super::{armor_ownership, Anchor, InstalledCatalog, PlayerUse};
use bevy::prelude::*;
use nvf_play::{coop_progress::{CoopProgress, Role}, save::SaveHook, script::ScriptState, sim::SimState};
use serde_json::{json, Value};

const LOCAL: u32 = 0x800;
type Witness = (u64, u32, Anchor, u32);
pub(super) const HOOK: SaveHook = SaveHook {
    key: "f4paport.authored-frame.completed-park/1",
    save: capture, load: restore, remap: None,
};

// All evidence comes from the current validated world, never from IDs or positions
// in an extension. The original renderer/menu still validate actual root, collision,
// reach, visible cell, ownership, and absence of scripted/user interaction.
fn checked(world: &World) -> Option<(Witness, Value)> {
    if !super::admitted() || world.get_resource::<CoopProgress>().is_some_and(|p| p.role != Role::Solo) {
        return None;
    }
    let use_state = world.get_resource::<PlayerUse>()?;
    if use_state.using.is_some() { return None; }
    let catalog = &world.get_resource::<InstalledCatalog>()?.registry;
    let f = catalog.frame(LOCAL)?;
    let sim = world.get_resource::<SimState>()?;
    let id = fnv_sim::FormId(f.reference);
    let placed = sim.refs.get(id)?;
    let changed = sim.world.peek(id)?;
    if id.is_dynamic() || placed.sig != *b"REFR" || placed.base.0 != f.base ||
        changed.base.0 != f.base || !sim.present(f.reference) { return None; }
    let cell = changed.cell?.0;
    let at = Anchor { pos: changed.pos, rot: changed.rot, scale: sim.ref_scale(f.reference) };
    if !at.valid() { return None; }
    let raw = sim.world.frame_inventory()?;
    let owner=armor_ownership::stage(raw.as_bytes(),catalog,&sim.world).ok()?.into_owned();
    let saved = owner.frames.iter().find(|v| v.local_ref == LOCAL && v.authored == f.provenance)?;
    let proof = json!({"local":LOCAL,"reference":f.reference,"base":f.base,"authored":&f.provenance,
        "revision":saved.revision,"ledger_sha256":fnv_util::sha256::hex(raw.as_bytes()),"cell":cell,
        "pos_bits":at.pos.map(f32::to_bits),"rot_bits":at.rot.map(f32::to_bits),"scale_bits":at.scale.to_bits()});
    Some(((sim.world.created_epoch(),f.reference,at,cell),proof))
}

fn capture(world: &World) -> Option<Value> {
    let (current, proof) = checked(world)?;
    // This field is set only on a completed exit, or by a matching restore below.
    (world.get_resource::<PlayerUse>()?.last_frame == Some(current)).then_some(proof)
}

fn restore(world: &mut World, stored: &Value) {
    if !world.get_resource::<ScriptState>().and_then(|s| s.rt.as_ref()).is_some_and(|rt|rt.restored_from_save) {
        return;
    }
    let Some((current, expected)) = checked(world) else { return };
    if &expected != stored { return; }
    if let Some(mut uses) = world.get_resource_mut::<PlayerUse>() {
        if uses.last_frame.is_none() && uses.using.is_none() { uses.last_frame = Some(current); }
    }
}
