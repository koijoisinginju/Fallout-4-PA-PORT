//! The simulation reads this ephemeral projection only while actually worn.
use super::{armor_ownership, InstalledCatalog};
use bevy::prelude::*;
use fnv_sim::{FormId, world::{FrameProtection, FrameProtectionPart}};
use nvf_play::{PlayState, sim::SimState};

pub(super) fn publish(
    catalog: Res<InstalledCatalog>,
    uses: Res<crate::furniture::PlayerUse>,
    frame_tick: Res<bevy::diagnostic::FrameCount>,
    state: Res<State<PlayState>>,
    mut sim: ResMut<SimState>,
) {
    let world = &mut sim.world;
    let epoch = world.created_epoch();
    let old = world.frame_protection();
    let proposal = (|| {
        if !catalog.registry.rated || *state.get() == PlayState::Loading { return None; }
        let (reference, base, serial) = uses.fitted_wear_identity(frame_tick.0, epoch)?;
        catalog.registry.selection_check().ok()?;
        let local=armor_ownership::key_for_reference(&catalog.registry,reference)?;
        let (resolved,checked_base,_)=armor_ownership::resolve_key(&catalog.registry,local)?;
        if resolved!=reference || checked_base!=base || !armor_ownership::world_has_frame(world,reference,base) {
            return None;
        }
        if let Some(mut p) = old.filter(|p| p.frame.0 == reference && p.base.0 == base && p.serial == serial) {
            // Owner replacement invalidates this cache in SimWorld, even within a tick.
            p.tick = frame_tick.0;
            return Some(p);
        }
        let raw = world.frame_inventory()?;
        let owner=armor_ownership::stage(raw.as_bytes(),&catalog.registry,world).ok()?.into_owned();
        let actual = owner.frames.into_iter().find(|x| x.local_ref == local)?;
        let mut slots = [None; 6];
        for (i, part) in actual.slots.into_iter().enumerate() {
            if let Some(part) = part {
                let d = catalog.registry.definition(&part.definition)?;
                slots[i] = Some(FrameProtectionPart {instance: part.id, dt: d.protection_dt?,
                    condition_milli: part.condition_milli});
            }
        }
        Some(FrameProtection {
            frame: FormId(reference), base: FormId(base), epoch, tick: frame_tick.0, serial,
            revision: actual.revision, slots,
        })
    })();
    world.publish_frame_protection(proposal);
    if let Some(p) = world.frame_protection().filter(|p| old.is_none_or(|o|
        (o.frame,o.epoch,o.serial,o.revision) != (p.frame,p.epoch,p.serial,p.revision)))
    {
        if nvf_play::combat::fitted_dt_trace() {
            info!("F4PAPORT_DT projection epoch={} tick={} frame={:08X} serial={} revision={} slots={:?}",
                p.epoch, p.tick, p.frame.0, p.serial, p.revision, p.slots);
        }
    } else if old.is_some() && world.frame_protection().is_none() && nvf_play::combat::fitted_dt_trace() {
        let p = old.unwrap();
        info!("F4PAPORT_DT projection_clear epoch={} tick={} frame={:08X} serial={} revision={}",
            p.epoch, frame_tick.0, p.frame.0, p.serial, p.revision);
    }
}
