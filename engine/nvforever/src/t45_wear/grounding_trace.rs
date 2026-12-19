//! Opt-in, local-only frame support measurements. This never changes poses or physics.
use bevy::{mesh::VertexAttributeValues, prelude::*};
use nvf_play::{furniture::PlayerSeat, phys::PhysState, space};
use std::sync::OnceLock;

use crate::{
    furniture::PlayerUse, object_anims::GroupRig, player_body::PlayerBody,
    t45_wear::inner_skin::Visual,
};

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("F4PAPORT_TRACE_GROUNDING").as_deref() == Ok("1"))
}

#[derive(Default)]
pub(crate) struct Samples {
    phase: &'static str,
    last: f64,
    count: usize,
}

pub(crate) fn trace(
    time: Res<Time>,
    seat: Res<PlayerSeat>,
    uses: Res<PlayerUse>,
    player: Res<PlayerBody>,
    globals: Query<&GlobalTransform>,
    frame_roots: Query<(&GroupRig, &GlobalTransform)>,
    frame_skins: Query<(&Visual, &Mesh3d, &GlobalTransform, &Visibility)>,
    meshes: Res<Assets<Mesh>>,
    mut phys: ResMut<PhysState>,
    mut trace: Local<Samples>,
) {
    let carried = uses.wear_draw();
    let (phase, id, clip_time) = if let Some((id, t)) = uses.f4paport_v2_entry_clock() {
        ("entry", id, Some(t))
    } else if let Some((id, t)) = uses.power_armor_exit_clock() {
        ("exit", id, Some(t))
    } else if let Some((id, _, _, _, _, Some(_))) = carried {
        ("worn", id, None)
    } else if let Some((id, _, _, _, _, None)) = carried {
        ("parked", id, None)
    } else {
        trace.phase = "";
        return;
    };

    // 20 Hz ordinarily; also capture the transition change and terminal entry
    // samples, bounded to at most 1200 logged observations per process.
    let t = time.elapsed_secs_f64();
    let near_close = phase == "entry" && clip_time.is_some_and(|s| s > 8.25);
    if phase == "parked" && trace.phase == phase && t - trace.last < 1.0 {return;}
    if trace.count >= 1200 || (trace.phase == phase && !near_close && t - trace.last < 0.05) {
        return;
    }
    trace.phase = phase;
    trace.last = t;
    trace.count += 1;

    let mut roots = frame_roots
        .iter()
        .filter(|(rig, _)| rig.form_id == id && crate::fo4_port::is_t45_frame(rig.source()));
    let frame_root = roots.next().map(|(_, g)| space::to_game(g.translation()));
    let frame_root = if roots.next().is_none() { frame_root } else { None };
    let (body_root, pilot_pelvis) = player.third_rig().map_or((None, None), |(root, rig)| {
        let pos = |e| globals.get(e).ok().map(|g| space::to_game(g.translation()));
        let pelvis = rig
            .skel
            .by_name
            .get("Bip01 Pelvis")
            .and_then(|&i| rig.nodes.get(i).copied())
            .and_then(pos);
        (pos(root), pelvis)
    });

    // Deliberately measure the existing evaluated visible mechanical CPU mesh,
    // not a joint origin, actor capsule, or the GPU-skinned parked/open object.
    let mut soles: [Option<[f32; 3]>; 2] = [None, None];
    let mut candidates = frame_skins.iter().filter(|(draw, _, _, vis)| {
        draw.f4paport_frame_reference() == Some(id) && **vis != Visibility::Hidden
    });
    if phase == "worn" {
        if let Some((_, mesh, xf, _)) = candidates.next() {
            if candidates.next().is_none() {
                if let Some(VertexAttributeValues::Float32x3(pts)) = meshes
                    .get(&mesh.0)
                    .and_then(|m| m.try_attribute(Mesh::ATTRIBUTE_POSITION).ok())
                {
                    for &v in pts {
                        let p = space::to_game(xf.transform_point(Vec3::from_array(v)));
                        let side = if v[0] < 0.0 { 0 } else { 1 };
                        if p.iter().all(|v| v.is_finite())
                            && soles[side].is_none_or(|old| p[2] < old[2])
                        {
                            soles[side] = Some(p);
                        }
                    }
                }
            }
        }
    }
    let support = soles.map(|sole| {
        let p = sole?;
        let [x, y, z] = p;
        let (bare, drawn) = phys.fixed_ground_drawn([x, y, z + 12.0], 40.0)?;
        Some((p, bare, drawn, z - drawn))
    });
    // A root measurement is not a sole measurement on a GPU-skinned draw.
    let root_floor = frame_root.and_then(|[x,y,z]| {
        let (bare,drawn)=phys.fixed_ground_drawn([x,y,z+12.0],40.0)?;
        Some((bare,drawn,z-drawn))
    });
    let pid = fnv_sim::FormId::PLAYER_REF.0;
    let capsule = phys
        .player
        .as_ref()
        .map(|c| (c.feet, c.grounded, c.vertical_speed));
    let origin_pair = carried.map(|(_, _, _, physical, attach, _)| (physical, attach));
    let fitted = carried.and_then(|(_, _, _, _, _, p)| p).map(|p|
        (p.motion_clip, p.approved_fit, p.authored_sample.is_some(), p.walk_sample.is_some()));
    info!(target: "f4paport::grounding",
        "t={t:.6} phase={phase} ref={id:08X} clip={clip_time:?} \
         frame_root={frame_root:?} root_floor={root_floor:?} pilot_root={body_root:?} pilot_pelvis={pilot_pelvis:?} \
         capsule={capsule:?} hold={:?} carried={origin_pair:?} gait_fit_samples={fitted:?} sink={:.5} lift={:.5} \
         sole_minus_x={:?} sole_plus_x={:?} support(sole,bare,drawn,gap)={support:?}",
        seat.hold, phys.drawn_sink_of(pid), phys.drawn_lift_of(pid), soles[0], soles[1],
    );
}
