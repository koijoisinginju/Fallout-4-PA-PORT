//! Parked-frame interaction; exact witness and typed owner govern every exchange.
use super::{Anchor, Furnishings, Managed, PlayerUse, cell, live, reachable};
use super::slot_ledger::FrameParts;
use crate::object_anims::GroupRig;
use crate::world::{Streamer, WorldData};
use bevy::prelude::*;
use fnv_sim::FormId;
use nvf_play::bindings::{Control, ControlInput};
use nvf_play::coop_progress::{CoopProgress, Role};
use nvf_play::frame_menu::{FrameMenu, Witness};
use nvf_play::furniture::PlayerSeat;
use nvf_play::phys::{PhysState, cells::{PhysCell, Space}};
use nvf_play::player::Player;
use nvf_play::script::ScriptState;
use nvf_play::sim::SimState;
use nvf_play::{Location, PlayState, PlayWorld, RefVisual, RenderCell};
use std::ptr;

type Rigs<'w, 's> = Query<'w, 's, (Entity, &'static Managed, &'static RefVisual, &'static GroupRig, &'static Transform)>;

/// After player physics, before activation. Validate again while the menu is open and
/// on the first playing update after Enter; no age-based acceptance or nearest scan.
#[allow(clippy::too_many_arguments)]
pub(crate) fn publish(
    mut menu: ResMut<FrameMenu>,
    (view, play, mut sim, location, armor): (Res<WorldData>, Res<PlayWorld>, ResMut<SimState>, Res<Location>, Option<Res<super::InstalledCatalog>>),
    phys: Res<PhysState>,
    player: Res<Player>,
    seat: Res<PlayerSeat>,
    uses: Res<PlayerUse>,
    furniture: Option<Res<Furnishings>>,
    stream: Res<Streamer>,
    state: Res<State<PlayState>>,
    coop: Option<Res<CoopProgress>>,
    script: Option<Res<ScriptState>>,
    cells: Query<(Entity, &RenderCell)>,
    rigs: Rigs,
    input: ControlInput,
    (active, paused, console, wait, loading, locks, target): (
        Option<Res<nvf_play::menu::ActiveMenu>>, Option<Res<nvf_play::pause::Paused>>,
        Option<Res<nvf_play::console::Console>>, Option<Res<nvf_play::wait::WaitMenu>>,
        Option<Res<nvf_play::loading::Loading>>, Option<Res<nvf_play::control::ControlLocks>>,
        Res<nvf_play::activate::Target>,
    ),
) {
    let solo = coop.as_deref().is_none_or(|p| p.role == Role::Solo);
    let stock=view.checked_stock_owner.as_ref().filter(|_|super::admitted() && solo);
    // The checked T45 shell template authorizes its authored placement and
    // separately enrolled created forms, not unrelated furniture.
    let expanded=armor.as_deref().filter(|_|super::admitted() && solo)
        .and_then(|a|a.registry.frame(0x800));
    let owned=stock.map(|o|o.frame).or(expanded.map(|f|f.reference));
    let spawned: Vec<_> = expanded.map(|f| {
        sim.world.non_actor_created().filter_map(|(id, s)| {
            (id.is_dynamic() && s.f4pa_spawned && !s.deleted() && s.base.0 == f.base
                && sim.forms.sig(s.base) == Some(*b"FURN")).then_some(id.0)
        }).collect()
    }).unwrap_or_default();
    let candidate=menu.focus_reference().or_else(|| interaction_target(
        target.0.as_ref().map(|t|t.form_id),seat.frame_input.nearby(),owned,&spawned));
    if !menu.needs_witness() && !input.just_pressed(Control::Activate) {
        // Do not repeatedly inspect a complete native collision roster at idle.
        menu.publish_owners(owned, spawned, None);
        return;
    }
    let blocked = active.as_deref().is_some_and(|m| m.0.is_some())
        || paused.as_deref().is_some_and(|m| m.0)
        || console.as_deref().is_some_and(|m| m.open)
        || wait.as_deref().is_some_and(|m| m.is_open())
        || loading.as_deref().is_some_and(|m| m.active())
        || locks.as_deref().is_some_and(|l| l.movement);
    let witness = (|| {
        let id = candidate?;
        let dynamic = FormId(id).is_dynamic();
        let base_id=if dynamic {
            let f=expanded?;
            if !spawned.contains(&id) || !super::armor_ownership::spawn_menu_enrolled(&armor.as_deref()?.registry,&sim.world,id) {return None;}
            f.base
        } else {
            if owned != Some(id) {return None;}
            stock.map(|p|p.base).or(expanded.map(|f|f.base))?
        };
        let f = furniture.as_deref()?;
        let epoch = sim.world.created_epoch();
        let runtime = script.as_deref()?.rt.as_ref()?;
        let r = FormId(id);

        if blocked || !matches!(*state.get(), PlayState::Playing | PlayState::Menu)
            || uses.using.is_some() || seat.frame_input.owner().is_some() || seat.on.is_some()
            || seat.hold.is_some() || seat.moved_away
            || !ptr::eq(play.0.lo, view.lo) || !ptr::eq(play.0.index, view.index)
            || !ptr::eq(sim.world.placed, sim.refs) || !ptr::eq(sim.world.forms, sim.forms)
            || !phys.player.as_ref().is_some_and(|p| p.grounded && !p.swimming)
            || runtime.game.menu.is_some()
            || runtime.game.anims.requests.iter().any(|request| request.on == r)
            || f.users.get(&id).is_some_and(|users| !users.is_empty())
            || runtime.game.furniture_used_by_other(FormId::PLAYER_REF, r)
        {
            return None;
        }

        let active_cell = cell(&sim, r)?;
        let (base, at) = live(f, &sim, id)?;
        let authored_proof = if dynamic {
            // The created world's exact tagged frame + loaded native registration
            // authorize its own saved anchor, never the template's placement.
            None
        } else {
            let authored=sim.refs.get(r)?;
            let anchor=Anchor { pos:authored.pos, rot:authored.rot, scale:authored.scale.unwrap_or(1.0) };
            if authored.sig != *b"REFR" || authored.base.0 != base_id
                || stock.is_some_and(|proof|
                    !view.lo.winner(id).is_some_and(|(plugin, _)| ptr::eq(plugin, proof.plugin)) ||
                    !view.lo.winner(base.0).is_some_and(|(plugin, _)| ptr::eq(plugin, proof.plugin)))
                || !parked_anchor(epoch, id, at, active_cell.0, anchor, authored.cell.map(|c| c.0), uses.last_frame)
            {return None;}
            Some((authored,anchor))
        };
        if base.0 != base_id || sim.forms.sig(base) != Some(*b"FURN")
            || !reachable(&sim, *location, id, at, player.feet, nvf_play::activate::pick::REACH)
            || !phys.ready_at(at.pos)
        { return None; }

        let (expected_phys, expected_render, streamed) = match location.interior {
            Some(c) if c == active_cell.0 && stream.interior == Some(c) && phys.space == Space::Interior(c) =>
                (PhysCell::Interior(c), RenderCell::Interior(c), None),
            None if stream.interior.is_none() && stream.settled && stream.arrival.is_none()
                && location.world == view.world && phys.worldspace == location.world && phys.space == Space::Exterior => {
                let grid = fnv_world::cell_of(at.pos[0], at.pos[1]);
                if stream.fades.contains_key(&grid) || stream.spawning.contains_key(&grid)
                    || sim.refs.world_cell_at(FormId(location.world), at.pos) != Some(active_cell)
                {
                    return None;
                }
                (PhysCell::Exterior(grid.0, grid.1),
                 RenderCell::Exterior { world: location.world, x: grid.0, y: grid.1 }, Some(*stream.loaded.get(&grid)?))
            }
            _ => return None,
        };
        let mut holders = cells.iter().filter(|(_, key)| **key == expected_render);
        let (drawn_cell, _) = holders.next()?;
        if holders.next().is_some() || stream.dying.contains(&drawn_cell)
            || streamed.is_some_and(|entity| entity != drawn_cell)
            || phys.ref_cell.get(&id) != Some(&expected_phys)
        {
            return None;
        }
        // The relocated collider has one authoritative cell, checked above. Its authored
        // cell may still hold a streaming reference so unloading either cell balances held.
        // Admit only the canonical authored exterior cell of this completed park; that
        // allowance does not cover duplicate holders, roots or native collider bodies.
        let authored_stream_holder = if matches!(expected_phys, PhysCell::Exterior(..))
            && uses.last_frame == Some((epoch, id, at, active_cell.0))
        {
            authored_proof.and_then(|(authored,anchor)| {
                authored.cell.filter(|&c| c != active_cell
                    && sim.refs.world_of(c) == Some(FormId(location.world))
                    && sim.refs.world_cell_at(FormId(location.world), anchor.pos) == Some(c))
                    .map(|_| {
                        let (x, y) = fnv_world::cell_of(anchor.pos[0], anchor.pos[1]);
                        PhysCell::Exterior(x, y)
                    })
            })
        } else {
            None
        };
        let holders = phys.cells.iter().flat_map(|(key, value)| value.refs.iter()
            .filter(move |&&ref_id| ref_id == id).map(move |_| *key));
        if !parked_stream_holders(expected_phys, authored_stream_holder, holders) {
            return None;
        }
        let mut owners = rigs.iter().filter(|(_, m, _, _, _)| m.id == id);
        let (root, managed, visual, rig, local) = owners.next()?;
        if owners.next().is_some() || managed.epoch != epoch || managed.last != at
            || managed.in_use || !managed.ready || visual.0 != id || rig.form_id != id
            || !crate::fo4_port::is_t45_frame(rig.source()) || !rig.parked_for_interaction()
            || *local != at.render()
        {
            return None;
        }

        let [x, y, z] = at.pos.map(f32::to_bits);
        let [rx, ry, rz] = at.rot.map(f32::to_bits);
        Some(Witness { reference: id, world_epoch: epoch, cell: drawn_cell, root,
            anchor_bits: [x, y, z, rx, ry, rz, at.scale.to_bits()],
            collision: phys.world.current_frame_registration(id)? })
    })();
    let mut shown = None;
    if let (Some(armor), Some(current)) = (armor.as_deref(),witness.as_ref()) {
        if let Some(raw)=sim.world.frame_inventory().map(str::as_bytes) {
            if let Ok(mut ledger)=FrameParts::stage_from_catalog(armor.registry.clone(), raw, &sim, current) {
                let request=menu.take_part_move(current);
                if let Some(req)=request {
                    // Keep the last published inventory for refusal. This
                    // staged owner may be mutated before serialization fails.
                    shown=ledger.view(&sim,current);
                    let publication=(|| {
                        ledger.apply(&sim,current,req)?;
                        let raw=ledger.snapshot_for_save(&sim,current).map_err(|_|"Could not validate the new inventory; nothing was moved.")?;
                        let raw=String::from_utf8(raw).map_err(|_|"Could not encode inventory; nothing was moved.")?;
                        let receipt=ledger.transfer_receipt(&sim,current,req).ok_or("Could not verify exact transferred instance; nothing was moved.")?;
                        Ok::<_,&'static str>((raw,receipt))
                    })();
                    match publication {
                        Ok((raw,receipt)) => {
                            sim.world.replace_frame_inventory(Some(raw));
                            if std::env::var_os("NVF_F4PAPORT_INVENTORY_TRACE").is_some_and(|s|s=="1") {
                                eprintln!("F4PAPORT_INVENTORY {receipt}");
                            }
                            shown=ledger.view(&sim,current);
                            menu.report_part_move(Ok(()));
                        }
                        Err(e)=>menu.report_part_move(Err(e)),
                    }
                } else { shown=ledger.view(&sim,current); }
            }
        }
    }
    menu.publish_owners(owned, spawned, witness);
    menu.publish_parts(shown);
}

// With a foreign pick the ordinary action wins. Only an empty reticle can
// borrow the exact nearby park from FrameInput; Claim still needs this ID's
// current owner, range, physical registration and render witness.
fn interaction_target(pick:Option<u32>,nearby:Option<u32>,authored:Option<u32>,spawned:&[u32]) -> Option<u32> {
    let owned=|id:&u32|Some(*id)==authored || spawned.contains(id);
    match pick {
        Some(_) => pick.filter(owned),
        None => nearby.filter(owned).or(authored),
    }
}

// Stream membership is reference-counting, not a second collider registration.
fn parked_stream_holders(
    expected: PhysCell, authored: Option<PhysCell>, holders: impl IntoIterator<Item = PhysCell>,
) -> bool {
    let (mut active_seen, mut authored_seen) = (false, false);
    for holder in holders {
        if holder == expected && !active_seen {
            active_seen = true;
        } else if holder != expected && authored == Some(holder) && !authored_seen {
            authored_seen = true;
        } else {
            return false;
        }
    }
    active_seen
}

fn parked_anchor(
    epoch: u64, reference: u32, live: Anchor, cell: u32,
    authored: Anchor, authored_cell: Option<u32>,
    last: Option<(u64, u32, Anchor, u32)>,
) -> bool {
    (live == authored && authored_cell == Some(cell))
        || last == Some((epoch, reference, live, cell))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_reticle_reentry_uses_exact_last_parked_spawn() {
        let authored=0x14000800;
        let a=0xff000002;
        let b=0xff000003;
        let foreign=0xff000004;
        let mut input=nvf_play::furniture::PlayerSeat::default().frame_input;
        input.parked(Some(a));
        let siblings=[a,b];
        assert_eq!(interaction_target(None,input.nearby(),Some(authored),&siblings),Some(a));
        assert_eq!(input.sample(true,true,true,0.),Some(a));
        assert_eq!(interaction_target(Some(b),input.nearby(),Some(authored),&siblings),Some(b));
        assert_eq!(interaction_target(Some(foreign),input.nearby(),Some(authored),&siblings),None);
        assert_eq!(interaction_target(None,input.nearby(),Some(authored),&[b]),Some(authored));
        input.occupy(a,false);
        assert_eq!(input.nearby(),None);
    }

    #[test]
    fn relocated_frame_can_reenter_with_its_authored_stream_holder() {
        let authored = PhysCell::Exterior(-4, 17);
        let parked = PhysCell::Exterior(-4, 18);
        assert!(parked_stream_holders(parked, Some(authored), [authored, parked]));
        assert!(parked_stream_holders(parked, Some(authored), [parked, authored]));
    }

    #[test]
    fn unloading_the_authored_stream_cell_keeps_the_parked_frame_valid() {
        let authored = PhysCell::Exterior(-4, 17);
        let parked = PhysCell::Exterior(-4, 18);
        assert!(parked_stream_holders(parked, Some(authored), [parked]));
        // The inverse unload leaves no authoritative active holder.
        assert!(!parked_stream_holders(parked, Some(authored), [authored]));
        assert!(!parked_stream_holders(parked, Some(authored), []));
    }

    #[test]
    fn unexplained_or_duplicate_stream_holders_remain_rejected() {
        let authored = PhysCell::Exterior(-4, 17);
        let parked = PhysCell::Exterior(-4, 18);
        let unrelated = PhysCell::Exterior(-3, 18);
        assert!(parked_stream_holders(parked, None, [parked]));
        assert!(!parked_stream_holders(parked, None, [authored, parked]));
        assert!(!parked_stream_holders(parked, Some(authored), [parked, parked]));
        assert!(!parked_stream_holders(parked, Some(authored), [parked, authored, authored]));
        assert!(!parked_stream_holders(parked, Some(authored), [parked, unrelated]));
        assert!(!parked_stream_holders(parked, Some(authored), [authored, parked, unrelated]));
    }

    #[test]
    fn relocation_requires_the_actual_completed_exit_in_this_world() {
        let a = Anchor { pos: [1., 2., 3.], rot: [0.; 3], scale: 1. };
        let b = Anchor { pos: [51., 2., 3.], ..a };
        assert!(parked_anchor(7, 10, a, 11, a, Some(11), None));
        assert!(!parked_anchor(7, 10, b, 11, a, Some(11), None));
        assert!(parked_anchor(7, 10, b, 12, a, Some(11), Some((7, 10, b, 12))));
        assert!(!parked_anchor(8, 10, b, 12, a, Some(11), Some((7, 10, b, 12))));
        assert!(!parked_anchor(7, 13, b, 12, a, Some(11), Some((7, 10, b, 12))));
        assert!(!parked_anchor(7, 10, b, 13, a, Some(11), Some((7, 10, b, 12))));
    }
}
