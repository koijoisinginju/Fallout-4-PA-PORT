//! Explicitly owned F4PAPORT placements. A live reference is the source of
//! truth for both activation and rendering; there is no global "last pose".
mod policy;
pub(crate) mod menu;
mod slot_ledger;
mod armor_ownership;
pub(crate) mod legacy_save;
mod fitted_armor;
mod armor_protection;
mod park_restore;
pub(crate) use fitted_armor::{draw as draw_articulated_fitted,draw_worn as draw_worn_fitted,FittedDraw};

#[derive(Resource)]
pub(crate) struct InstalledCatalog {
    registry: std::sync::Arc<crate::world::checked_armor_catalog::Catalog>,
    fresh: bool,
    legacy: Option<legacy_save::Admission>,
}
#[cfg(windows)]
impl InstalledCatalog {
    pub(crate) fn armor_handoff_offer(&self)
        -> Result<fnv_install::fo4_port::source_contract::activation::ArmorHandoffOffer<'_>,String>
    {
        self.registry.armor_handoff_offer()
    }
}
pub(crate) fn inventory_validator(registry:&std::sync::Arc<crate::world::checked_armor_catalog::Catalog>)
    -> nvf_play::save::FrameInventoryValidator
{
    let registry=registry.clone();
    nvf_play::save::FrameInventoryValidator(std::sync::Arc::new(move |world,raw|
        armor_ownership::validate_world(&registry,raw,world)))
}
pub(crate) fn install_inventory(
    app: &mut App,
    registry: std::sync::Arc<crate::world::checked_armor_catalog::Catalog>,
    fresh: bool,
    legacy: Option<legacy_save::Admission>,
    validator: nvf_play::save::FrameInventoryValidator,
) {
    app.insert_resource(validator);
    app.insert_resource(InstalledCatalog { registry, fresh, legacy });
    nvf_play::save::add_save_hook(app, park_restore::HOOK);
    app.add_systems(Update, armor_ownership::initialize.run_if(resource_exists::<nvf_play::sim::SimState>));
    app.add_systems(Update, armor_protection::publish
        .in_set(nvf_play::player::BodySet).after(super::drive_player)
        .run_if(resource_exists::<nvf_play::sim::SimState>));
}
use super::{Furnishings, PlayerUse};
use bevy::prelude::*;
use fnv_collide::{Iso, Shape};
use fnv_phys::{layers, Filter};
use fnv_sim::FormId;
use nvf_assets::model::ModelCtx;
use nvf_play::console::{ArmorPartCommand, Console, PowerFrameCommand};
use nvf_play::furniture::PlayerSeat;
use nvf_play::phys::{LoadCtx, PhysState};
use nvf_play::player::Player;
use nvf_play::script::ScriptState;
use nvf_play::sim::SimState;
use nvf_play::{Location, PlayWorld, RefChanged, RefVisual, RenderCell};
pub(crate) use policy::Anchor;

// Cell streaming and the live-reference renderer must agree on ownership.
// One immutable decision per game process. No setting, filename or ESP alone enables it.
static MANAGED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub(crate) fn admit(play: bool, verified_source_renderer: bool, legacy_active: bool) {
    MANAGED.set(policy::package_admitted(play, verified_source_renderer, legacy_active))
        .expect("frame ownership set twice at startup");
}

pub(crate) fn admitted() -> bool {
    MANAGED.get().copied().unwrap_or(false)
}

impl Anchor {
    pub(crate) fn render(self) -> Transform {
        let local = nvf_play::moved::ref_affine(self.pos, self.rot, self.scale);
        crate::world::game_to_bevy().mul_transform(Transform::from_matrix(Mat4::from(local)))
    }
}

pub(super) fn catalog(f: &Furnishings, sim: &SimState) -> Option<(FormId, FormId)> {
    if !admitted() {
        return None;
    }
    let stock = sim.refs.by_edid("T45StockFrameRef")?;
    let base = sim.forms.by_edid("T45StockFrameProbe")?;
    let path = f.bases.get(&base.0)?.model.as_deref()?;
    (sim.refs.get(stock)?.base == base && crate::fo4_port::is_t45_frame(path)).then_some((stock, base))
}

fn cell(sim: &SimState, id: FormId) -> Option<FormId> {
    match sim.world.peek(id) {
        Some(s) => s.cell,
        None => sim.refs.get(id)?.cell,
    }
}

pub(super) fn live(f: &Furnishings, sim: &SimState, id: u32) -> Option<(FormId, Anchor)> {
    let (stock, base) = catalog(f, sim)?;
    let r = FormId(id);
    if (r != stock && !(r.is_dynamic() && sim.world.peek(r)?.f4pa_spawned))
        || sim.base_of(id) != Some(base)
        || !sim.present(id)
    {
        return None;
    }
    let (pos, rot) = if let Some(s) = sim.world.peek(r) {
        (s.pos, s.rot)
    } else {
        let p = sim.refs.get(r)?;
        (p.pos, p.rot)
    };
    let at = Anchor {
        pos,
        rot,
        scale: sim.ref_scale(id),
    };
    at.valid().then_some((base, at))
}

pub(super) fn same_space(sim: &SimState, location: Location, cell: FormId) -> bool {
    match location.interior {
        Some(id) => id == cell.0,
        None => sim.refs.world_of(cell) == Some(FormId(location.world)),
    }
}

pub(super) fn reachable(sim: &SimState, location: Location, id: u32, at: Anchor, feet: [f32; 3], limit: f32) -> bool {
    cell(sim, FormId(id)).is_some_and(|c| same_space(sim, location, c))
        && Vec3::from_array(feet).distance(Vec3::from_array(at.pos)) <= limit
}

fn cell_at(sim: &SimState, location: Location, pos: [f32; 3]) -> Option<FormId> {
    if let Some(id) = location.interior {
        Some(FormId(id))
    } else {
        sim.refs.world_cell_at(FormId(location.world), pos)
    }
}

pub(super) fn park(sim: &mut SimState, location: Location, id: u32, at: Anchor) -> bool {
    let r = FormId(id);
    if !at.valid() || !sim.present(id) || !cell(sim, r).is_some_and(|c| same_space(sim, location, c)) {
        return false;
    }
    let Some(target) = cell_at(sim, location, at.pos) else {
        return false;
    };
    if sim
        .world
        .peek(r)
        .is_some_and(|s| s.pos == at.pos && s.rot == at.rot && s.cell == Some(target))
    {
        return true;
    }
    let Ok(s) = sim.world.get(r) else { return false };
    s.pos = at.pos;
    s.rot = at.rot;
    s.cell = Some(target);
    true
}

pub(super) fn play_instance(script: &mut Option<ResMut<ScriptState>>, sim: &mut SimState, id: u32, name: &str) {
    // The legacy SCRO is suppressed only for these managed references.
    // Schedule exactly one direct request per transition, including stock.
    use fnv_game::anims::{AnimRequest, Start, SEQUENCE};
    let on = FormId(id);
    if let Some(rt) = script.as_deref_mut().and_then(|s| s.rt.as_mut()) {
        nvf_play::script::with_world(rt, sim, |rt| {
            let group = rt.game.anim_group_code(name).unwrap_or(SEQUENCE);
            rt.game.ask_anim(AnimRequest {
                on,
                name: Some(name.into()),
                group,
                start: Start::Immediate,
            });
        });
        info!("F4PAPORT: {} on {:08X}", name, id);
    }
}

fn spot(
    f: &Furnishings,
    sim: &SimState,
    location: Location,
    player: &Player,
    phys: &mut PhysState,
) -> Option<(FormId, Anchor)> {
    if !phys.player.as_ref().is_some_and(|p| p.grounded && !p.swimming) || !player.heading.is_finite() {
        return None;
    }
    let (stock, _) = catalog(f, sim)?;
    let feet = player.feet;
    if !feet.iter().all(|z| z.is_finite()) {
        return None;
    }
    let blockers: Vec<_> = std::iter::once(stock)
        .chain(
            sim.world
                .non_actor_created()
                .filter_map(|(id, s)| s.f4pa_spawned.then_some(id)),
        )
        .filter(|&id| cell(sim, id).is_some_and(|c| same_space(sim, location, c)))
        .filter_map(|id| live(f, sim, id.0).map(|(_, at)| Vec3::from_array(at.pos)))
        .collect();
    policy::candidates(feet, player.heading).find_map(|mut pos| {
        let mut levels = [0.; 5];
        for (height, (x, y)) in levels
            .iter_mut()
            .zip([(0., 0.), (-23., -22.), (23., -22.), (-23., 22.), (23., 22.)])
        {
            let test = [pos[0] + x, pos[1] + y, feet[2] + 28.];
            if !phys.cells.contains_key(&phys.cell_at(test)) {
                return None;
            }
            *height = phys.fixed_ground_drawn(test, 64.)?.1;
            if phys
                .world
                .water_surface_for([test[0], test[1], *height])
                .is_some_and(|z| z > *height)
            {
                return None;
            }
        }
        if !policy::safe_ground(feet[2], levels) {
            return None;
        }
        pos[2] = levels[0];
        let dest = cell_at(sim, location, pos)?;
        let p = Vec3::from_array(pos);
        if blockers.iter().any(|q| q.distance(p) < 95.) {
            return None;
        }
        let eye = Vec3::from_array(feet) + Vec3::Z * 58.;
        let line = p + Vec3::Z * 58. - eye;
        let mut filter = Filter {
            exclude_layers: layers::character_ignores(),
            ..Default::default()
        };
        if phys
            .ray(eye.to_array(), line.normalize().to_array(), line.length(), filter.clone())
            .is_some()
        {
            return None;
        }
        if let Some(ch) = phys.player.as_ref() {
            filter.exclude.push(ch.key());
        }
        let shell = Shape::Box {
            half_extents: [42., 42., 71.],
        };
        let center = Iso {
            translation: [p.x, p.y, p.z + 80.],
            ..Iso::IDENTITY
        };
        if !phys.world.queries().overlap(&shell, &center, &filter).ok()?.is_empty() {
            return None;
        }
        Some((
            dest,
            Anchor {
                pos,
                rot: [0., 0., player.heading],
                scale: 1.,
            },
        ))
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn command(
    mut console: ResMut<Console>,
    mut sim: ResMut<SimState>,
    location: Res<Location>,
    player: Res<Player>,
    mut phys: ResMut<PhysState>,
    f: Option<Res<Furnishings>>,
    seat: Res<PlayerSeat>,
    state: Res<PlayerUse>,
    mut script: Option<ResMut<ScriptState>>,
    mut changed: MessageWriter<RefChanged>,
    (armor,scene,coop): (Option<Res<InstalledCatalog>>, Res<State<nvf_play::PlayState>>,
        Option<Res<nvf_play::coop_progress::CoopProgress>>),
) {
    if let Some((epoch,op))=console.armor_part_command.take() {
        let result=(||->Result<Vec<String>,String>{
            if !console.open || epoch!=sim.world.created_epoch() || *scene.get()!=nvf_play::PlayState::Menu
                || seat.moved_away || !phys.ready_at(player.feet) {
                return Err("The console world changed or is still loading.".into());
            }
            if coop.as_deref().is_some_and(|p|p.role!=nvf_play::coop_progress::Role::Solo) {
                return Err("F4PAPORT console parts are available in solo worlds only.".into());
            }
            let armor=armor.as_deref().ok_or("No authenticated F4PAPORT /3 installed. Enable and Prepare it in the launcher.")?;
            let registry=&armor.registry;
            match op {
                ArmorPartCommand::List=>{
                    registry.live_check()?;
                    let mut lines=vec![format!("F4PAPORT /3: {} installed parts. Use f4paadd <key>.",
                        registry.definition_keys().count())];
                    for key in registry.definition_keys() {
                        let d=registry.definition(key).ok_or("Installed armor catalog changed.")?;
                        lines.push(format!("{} | {} | {:?}",key.console_name(),d.label,d.slot));
                    }
                    Ok(lines)
                }
                ArmorPartCommand::Add(text)=>{
                    if state.in_use() || seat.frame_input.owner().is_some()
                        || seat.power_frame_worn || seat.power_frame_transition || seat.hold.is_some() || seat.on.is_some()
                        || script.as_deref().and_then(|s|s.rt.as_ref())
                           .is_none_or(|rt|rt.game.furniture_use(FormId::PLAYER_REF).is_some())
                    {
                        return Err("Finish using furniture or exiting power armor before adding a part.".into());
                    }
                    let key=crate::world::checked_armor_catalog::Key::from_console(&text)
                        .ok_or("Expected an exact key printed by f4palist; no runtime FormID or count.")?;
                    let name=registry.definition(&key).ok_or("That exact key is not installed. Run f4palist.")?.label.clone();
                    let id=armor_ownership::console_add(registry,&mut sim.world,&key)?;
                    Ok(vec![format!("Added {name} to F4PAPORT inventory (#{id:X}, condition 100%).")])
                }
            }
        })();
        match result { Ok(lines)=>for line in lines {console.say(line);}, Err(reason)=>console.say(reason) }
        return;
    }
    let Some((epoch, pending)) = console.power_frame_command.take() else {
        return;
    };
    let mut execute = || -> Result<String, &'static str> {
        let f = f.as_deref().ok_or("Furniture is unavailable.")?;
        let (_, base) = catalog(f, &sim).ok_or("F4PAPORT is not active. Prepare and enable it in the launcher.")?;
        let rt = script
            .as_deref_mut()
            .and_then(|s| s.rt.as_mut())
            .ok_or("Wait for the game to finish loading.")?;
        if !console.open || epoch != sim.world.created_epoch() || seat.moved_away || !phys.ready_at(player.feet) {
            return Err("The world changed or is loading. Try again when ready.");
        }
        if state.in_use()
            || seat.frame_input.owner().is_some()
            || seat.power_frame_worn
            || seat.power_frame_transition
            || seat.hold.is_some()
            || seat.on.is_some()
            || rt.game.furniture_use(FormId::PLAYER_REF).is_some()
        {
            return Err("Finish using furniture or exiting power armor first.");
        }
        match pending {
            PowerFrameCommand::Spawn => {
                if armor.is_some() && (coop.as_deref().is_some_and(|p|p.role!=nvf_play::coop_progress::Role::Solo)
                    || sim.world.frame_inventory().is_none())
                {
                    return Err("A /3 frame needs a compatible solo save with typed armor inventory.");
                }
                let (where_, at) = spot(f, &sim, *location, &player, &mut phys)
                    .ok_or("No clear, level ground ahead. Stand on dry ground and face an open area.")?;
                let r=sim.world.preview_power_frame_spawn(base).ok_or("No free checked power frame reference.")?;
                let owner=armor.as_deref().map(|a|armor_ownership::stage_spawn_change(&a.registry,&sim.world,r,true))
                    .transpose().map_err(|e|{
                        warn!("F4PAPORT: refused spawn {r:?} before publication: {e}");
                        "Could not enroll the frame in typed inventory. No frame or parts were changed."
                    })?;
                // The promised ID and every ledger byte have been checked. Only
                // the single exclusive World borrow below can publish either.
                if sim.world.preview_power_frame_spawn(base)!=Some(r) {
                    return Err("The checked power frame reference changed before creation.");
                }
                sim.world.place_as(r,base,Some(where_),at.pos,at.rot).map_err(|_|"Could not create the frame.")?;
                sim.world.number_created_from(r.0+1);
                let spawned=sim.world.get(r).expect("place_as just inserted this reference");
                spawned.f4pa_spawned=true;
                spawned.f4pa_typed_owner=owner.is_some();
                if let Some(raw)=owner {sim.world.replace_frame_inventory(Some(raw));}
                changed.write(RefChanged::new(r.0));
                info!(
                    "F4PAPORT: spawned {:08X} in {:08X} at {:?}, yaw {}",
                    r.0, where_.0, at.pos, at.rot[2]
                );
                Ok(format!("Created frame {:08X}. Click it in the console to select it.", r.0))
            }
            PowerFrameCommand::Despawn(id) => {
                let r = FormId(id);
                let (_, at) = live(f, &sim, id).ok_or("Select a nearby F4PAPORT frame.")?;
                let tagged = sim.world.peek(r);
                let owned = r.is_dynamic() && tagged.is_some_and(|s| s.f4pa_spawned);
                let empty = tagged.is_some_and(|s| {
                    s.count == 1
                        && s.extra.is_plain()
                        && s.equip_locks.is_empty()
                        && s.inventory.as_ref().is_none_or(|i| i.is_empty())
                        && !s.shot
                        && !s.player_drop
                        && s.dropped_by.is_none()
                        && !s.open
                        && s.lock.is_none()
                        && s.actor_values.is_empty()
                });
                let busy = f.users.get(&id).is_some_and(|v| !v.is_empty())
                    || rt.game.furniture_used_by_other(FormId::PLAYER_REF, r);
                let nearby = reachable(&sim, *location, id, at, player.feet, 256.) && phys.ready_at(at.pos);
                policy::removable(console.selected, id, owned, nearby, busy, empty)?;
                let typed=tagged.is_some_and(|s|s.f4pa_typed_owner);
                let owner=if typed {
                    let a=armor.as_deref().ok_or("Could not remove the frame without its checked /3 owner.")?;
                    Some(armor_ownership::stage_spawn_change(&a.registry,&sim.world,r,false)
                        .map_err(|_|"Could not remove the typed owner. Empty the armor slots first.")?)
                } else {
                    // policy::removable already proved an exact tagged, empty,
                    // unused legacy spawn. Never republish a ledger for it.
                    if let Some(raw)=sim.world.frame_inventory() {
                        let a=armor.as_deref().ok_or("Could not verify the existing /3 owner.")?;
                        armor_ownership::validate_world(&a.registry,raw,&sim.world)
                            .map_err(|_|"The checked frame inventory changed; no frame was removed.")?;
                    }
                    None
                };
                sim.world.set_deleted(r,true).map_err(|_|"Could not remove this frame.")?;
                sim.world.get(r).expect("the deleted reference remains a world tombstone").f4pa_typed_owner=false;
                if let Some(raw)=owner {sim.world.replace_frame_inventory(Some(raw));}
                rt.game.anims.reset(r);
                console.selected = None;
                changed.write(RefChanged::new(id));
                info!("F4PAPORT: removed selected empty frame {id:08X}");
                Ok(format!("Removed frame {id:08X}."))
            }
        }
    };
    let result = execute().unwrap_or_else(|m| m.to_owned());
    console.say(result);
}

/// Managed roots have no cell parent, so the worn shell survives cell
/// streaming. A parked rig is visible only in its own loaded render cell.
#[derive(Component)]
pub(crate) struct Managed {
    id: u32,
    epoch: u64,
    last: Anchor,
    in_use: bool,
    ready: bool,
}


fn visible(sim: &SimState, id: FormId, at: Anchor, cells: &Query<&RenderCell>) -> bool {
    let Some(c) = cell(sim, id) else { return false };
    let key = if let Some(world) = sim.refs.world_of(c) {
        let (x, y) = fnv_world::cell_of(at.pos[0], at.pos[1]);
        RenderCell::Exterior { world: world.0, x, y }
    } else {
        RenderCell::Interior(c.0)
    };
    cells.iter().any(|k| *k == key)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync(
    mut commands: Commands,
    sim: Res<SimState>,
    play: Res<PlayWorld>,
    state: Res<PlayerUse>,
    f: Option<Res<Furnishings>>,
    cells: Query<&RenderCell>,
    root: Query<Entity, With<crate::world::WorldRoot>>,
    mut rigs: Query<(Entity, &mut Managed, &mut Transform)>,
    mut phys: ResMut<PhysState>,
    mut models: ModelCtx,
    mut script: Option<ResMut<ScriptState>>,
    mut cache: Local<Option<(u64, u64, Vec<FormId>)>>,
) {
    let Some(f) = f.as_deref() else { return };
    let Some((stock, base)) = catalog(f, &sim) else { return };
    let epoch = sim.world.created_epoch();
    let generation = sim.world.non_actor_created_gen();
    if cache.as_ref().is_none_or(|(e, g, _)| (*e, *g) != (epoch, generation)) {
        let ids = std::iter::once(stock)
            .chain(
                sim.world
                    .non_actor_created()
                    .filter_map(|(id, s)| s.f4pa_spawned.then_some(id)),
            )
            .collect();
        *cache = Some((epoch, generation, ids));
    }
    let owner = state.using.as_ref().and_then(|u| u.plan.anchor.map(|_| u.plan.furniture));
    let mut wanted = std::collections::BTreeMap::new();
    for &id in &cache.as_ref().unwrap().2 {
        let Some((_, at)) = live(f, &sim, id.0) else { continue };
        let in_use = owner == Some(id.0);
        if in_use || visible(&sim, id, at, &cells) {
            wanted.insert(id.0, (at, in_use));
        }
    }
    for (e, mut m, mut local) in &mut rigs {
        let id = m.id;
        if m.epoch != epoch {
            commands.entity(e).try_despawn();
            continue;
        }
        let Some((at, in_use)) = wanted.remove(&id) else {
            commands.entity(e).try_despawn();
            continue;
        };
        let ready = phys.ready_at(at.pos);
        if in_use {
            // Stream-in must not give the player a collider inside their own shell.
            if phys.has_collision(id) {
                phys.world.remove_ref(id);
            }
        } else {
            if ready && (m.in_use || !m.ready || m.last != at) {
                phys.refresh_parked_frame(
                    &LoadCtx {
                        d: &play.0,
                        sim: &sim,
                        data: Some(&models.data),
                    },
                    id,
                );
            }
            if m.in_use || m.last != at {
                *local = at.render();
            }
        }
        m.in_use = in_use;
        m.ready = ready;
        m.last = at;
    }
    if wanted.is_empty() {
        return;
    }
    let Ok(parent) = root.single() else { return };
    let Some(path) = f.bases.get(&base.0).and_then(|b| b.model.as_deref()) else {
        return;
    };
    let Some(model) = models.model(path) else { return };
    let Some(rig) = model.rig.as_ref() else { return };
    for (id, (at, in_use)) in wanted {
        let ready = phys.ready_at(at.pos);
        if in_use {
            phys.world.remove_ref(id);
        } else if ready {
            phys.refresh_parked_frame(
                &LoadCtx {
                    d: &play.0,
                    sim: &sim,
                    data: Some(&models.data),
                },
                id,
            );
        }
        // A restored game stands the player up. Never reapply a saved
        // closed Forward pose to an empty shell.
        if !in_use {
            if let Some(rt) = script.as_deref_mut().and_then(|s| s.rt.as_mut()) {
                if rt
                    .game
                    .anims
                    .asked(FormId(id))
                    .is_some_and(|(_, n)| n.eq_ignore_ascii_case("Forward"))
                {
                    rt.game.anims.reset(FormId(id));
                }
            }
        }
        let (root, drawn, nodes) = rig.spawn_nodes(&mut commands, parent, at.render(), path, 0.);
        commands.entity(root).remove::<ChildOf>().insert((
            Managed {
                id,
                epoch,
                last: at,
                in_use,
                ready,
            },
            RefVisual(id),
            crate::object_anims::GroupRig::new(id, model.clone(), path, nodes.clone()),
            nvf_play::RefNodes { reference: id, nodes },
        ));
        for (shape, &entity) in rig.shapes.iter().zip(&drawn) {
            // Match the authored rig in world::spawn_model. Bevy skips the
            // initial Aabb on NoFrustumCulling meshes, making the armor
            // invisible to both the E crosshair and console bounds picker.
            commands.entity(entity).insert(RefVisual(id));
            if shape.look.0.eq_ignore_ascii_case("T45Frame") {
                commands.entity(entity).insert(crate::console_toggles::F4paMechanicalDraw);
            }
            crate::t45_wear::inner_skin::spawn(&mut commands, &mut models, path, id, root, entity, &shape.look.0);
        }
    }
}
