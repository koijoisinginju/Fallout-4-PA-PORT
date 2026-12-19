//! The console's render toggles (docs/design/console.md): `tg`, `ts`, `tws`, `tt`,
//! `ToggleLODLand`, `ToggleNavmesh`, `tlik` (head tracking), `temo` (faces' emotions)
//! and xNVSE's Con_TFIK (foot IK) asked through
//! `nvf_play::console::RenderToggles`,
//! switched here and reported in the console.
//!
//! - Grass, distant land, the navmesh drawing and head tracking switch what the settings
//!   page switches (`GrassConfig::enabled`, the LOD as `--no-lod`, `NavState::show`,
//!   `HeadLookSettings::enabled`); emotions `LipState::emotions_off`.
//! - Sky, water and trees have no switch of their own: their meshes are kept hidden
//!   ([`keep_hidden`]) while the toggle is off, each frame after the systems that show and
//!   hide them, and given back their visibility when it is on again. Sky: the dome,
//!   clouds, stars and moons (the sun's light stays) [hypothesis: the original's `ts`
//!   leaves a plain horizon, catalogue summary]. Trees: whole SpeedTrees and their
//!   distant billboards [hypothesis: the catalogue says the original's `tt` stops their
//!   animated parts; hiding them is our choice].

use crate::grass::GrassConfig;
use crate::lod::LodState;
use crate::nav::NavState;
use crate::sky::{CloudLayer, MoonDisc, SkyDome, Stars};
use crate::tree::{BarkMaterial, BillboardMaterial, LeafMaterial};
use crate::water::WaterMaterial;
use crate::world::Streamer;
use crate::Args;
use bevy::camera::visibility::{RenderLayers, VisibilitySystems};
use bevy::ecs::query::QueryFilter;
use bevy::prelude::*;
use fnv_game::functions::toggles::Toggle;
use nvf_play::console::{Console, RenderToggles};
use std::collections::HashMap;

/// The drawings the console hides (true: hidden).
#[derive(Resource, Default)]
pub struct Hidden {
    pub sky: bool,
    pub water: bool,
    pub trees: bool,
    pub leaves: bool,
    f4pa_frame: bool,
}

/// Only the actual mechanical T45Frame leaves, never the actor or furniture root.
#[derive(Component)]
pub(crate) struct F4paMechanicalDraw;

pub fn register(app: &mut App) {
    app.init_resource::<Hidden>()
        .add_systems(Update, apply.after(nvf_play::PlaySet::Ui))
        .add_systems(PostUpdate, (hide_sky, hide_water, (hide_leaves, hide_trees, hide_f4pa_frame).chain()).before(VisibilitySystems::VisibilityPropagate));
}

fn state(off: bool) -> &'static str {
    if off {
        "off"
    } else {
        "on"
    }
}

fn apply(world: &mut World) {
    let asked = std::mem::take(&mut world.resource_mut::<RenderToggles>().0);
    for t in asked {
        let line = match t {
            Toggle::Grass => {
                let mut g = world.resource_mut::<GrassConfig>();
                g.enabled = !g.enabled;
                format!("Grass {}", state(!g.enabled))
            }
            Toggle::Sky => {
                let mut h = world.resource_mut::<Hidden>();
                h.sky = !h.sky;
                format!("Sky {}", state(h.sky))
            }
            Toggle::Water => {
                let mut h = world.resource_mut::<Hidden>();
                h.water = !h.water;
                format!("Water {}", state(h.water))
            }
            Toggle::Trees => {
                let mut h = world.resource_mut::<Hidden>();
                h.trees = !h.trees;
                format!("Trees {}", state(h.trees))
            }
            Toggle::Leaves => {
                let mut h = world.resource_mut::<Hidden>();
                h.leaves = !h.leaves;
                format!("Tree leaves {}", state(h.leaves))
            }
            Toggle::LodLand => {
                // As the settings page's distant-land switch (`--no-lod`).
                let on = world.resource::<Args>().no_lod;
                world.resource_mut::<Args>().no_lod = !on;
                let outdoors = world.resource::<Streamer>().interior.is_none();
                world.resource_scope(|world, mut lod: Mut<LodState>| lod.set_enabled(&mut world.commands(), on && outdoors));
                world.flush();
                format!("Distant land {}", state(!on))
            }
            Toggle::F4paFrame => {
                // Production /2 installs a typed renderer, not the legacy global.
                // A preflight-only Observer has no render package (or motion).
                if crate::fo4_port::active().is_none()
                    && !world.get_resource::<crate::player_body::f4paport_head_ecs::Observer>()
                        .is_some_and(|o| o.source_motion().is_some())
                {
                    "F4PAPORT is not active in this session.".to_string()
                } else {
                    let mut h = world.resource_mut::<Hidden>();
                    h.f4pa_frame = !h.f4pa_frame;
                    let status = if h.f4pa_frame { "hidden" } else { "visible" };
                    info!("F4PAPORT mechanical frame visual: {status}");
                    format!("F4PAPORT mechanical frame: {status} (render only)")
                }
            }
            Toggle::Navmesh => match world.get_resource_mut::<NavState>() {
                Some(mut n) => {
                    n.show = !n.show;
                    format!("Navmesh drawing {}", state(!n.show))
                }
                None => "No navmesh is loaded in this run".to_string(),
            },
            // Con_TFIK: as the settings page's switch (`--no-foot-ik`).
            Toggle::FootIk => match world.get_resource_mut::<crate::foot_ik::FootIkSettings>() {
                Some(mut f) => {
                    f.enabled = !f.enabled;
                    format!("Foot IK {}", state(!f.enabled))
                }
                None => "No foot IK in this run".to_string(),
            },
            Toggle::LookIk => match world.get_resource_mut::<crate::head_look::HeadLookSettings>() {
                Some(mut h) => {
                    h.enabled = !h.enabled;
                    format!("Head tracking {}", state(!h.enabled))
                }
                None => "No head tracking in this run".to_string(),
            },
            Toggle::Emotions => match world.get_resource_mut::<crate::lips::LipState>() {
                Some(mut l) => {
                    l.emotions_off = !l.emotions_off;
                    format!("Emotions {}", state(l.emotions_off))
                }
                None => "No faces move in this run".to_string(),
            },
            other => format!("{other:?}: not a render toggle"),
        };
        world.resource_mut::<Console>().say(line);
    }
}

/// While `hidden`, every entity of the filter is hidden, its visibility kept (the latest
/// another system gave it); when shown again, each gets that visibility back.
fn keep_hidden<F: QueryFilter>(hidden: bool, saved: &mut HashMap<Entity, Visibility>, mut q: Query<(Entity, &mut Visibility), F>) {
    if hidden {
        for (e, mut v) in &mut q {
            if *v != Visibility::Hidden {
                saved.insert(e, *v);
                *v = Visibility::Hidden;
            }
        }
    } else {
        for (e, v) in saved.drain() {
            if let Ok((_, mut cur)) = q.get_mut(e) {
                *cur = v;
            }
        }
    }
}

type SkyParts = Or<(With<SkyDome>, With<CloudLayer>, With<Stars>, With<MoonDisc>)>;
type TreeParts = Or<(With<MeshMaterial3d<LeafMaterial>>, With<MeshMaterial3d<BarkMaterial>>, With<MeshMaterial3d<BillboardMaterial>>)>;

fn hide_sky(h: Res<Hidden>, mut saved: Local<HashMap<Entity, Visibility>>, q: Query<(Entity, &mut Visibility), SkyParts>) {
    keep_hidden(h.sky, &mut saved, q);
}

fn hide_water(h: Res<Hidden>, mut saved: Local<HashMap<Entity, Visibility>>, q: Query<(Entity, &mut Visibility), With<MeshMaterial3d<WaterMaterial>>>) {
    keep_hidden(h.water, &mut saved, q);
}

/// The SpeedTrees' leaf cards; distant trees' billboards keep theirs [hypothesis: the
/// catalogue speaks of SpeedTrees' leaves only]. Run before [`hide_trees`], so leaves shown
/// again under hidden trees are hidden again in the same frame.
fn hide_leaves(h: Res<Hidden>, mut saved: Local<HashMap<Entity, Visibility>>, q: Query<(Entity, &mut Visibility), With<MeshMaterial3d<LeafMaterial>>>) {
    keep_hidden(h.leaves, &mut saved, q);
}

fn hide_trees(h: Res<Hidden>, mut saved: Local<HashMap<Entity, Visibility>>, q: Query<(Entity, &mut Visibility), TreeParts>) {
    keep_hidden(h.trees, &mut saved, q);
}

pub(crate) fn hide_f4pa_frame(
    mut commands: Commands,
    h: Res<Hidden>,
    mut saved: Local<HashMap<Entity, Option<RenderLayers>>>,
    q: Query<(Entity, Option<&RenderLayers>), With<F4paMechanicalDraw>>,
) {
    // Visibility also controls the animated handoff between original and CPU frame draws.
    // Isolate rendering without touching the animation system's visibility state.
    if h.f4pa_frame {
        saved.retain(|&entity, _| q.contains(entity));
        for (entity, layers) in &q {
            if let std::collections::hash_map::Entry::Vacant(slot) = saved.entry(entity) {
                slot.insert(layers.cloned());
                commands.entity(entity).insert(RenderLayers::none());
            }
        }
    } else {
        for (entity, layers) in saved.drain() {
            if q.contains(entity) {
                let mut draw = commands.entity(entity);
                if let Some(layers) = layers {
                    draw.insert(layers);
                } else {
                    draw.remove::<RenderLayers>();
                }
            }
        }
    }
}
