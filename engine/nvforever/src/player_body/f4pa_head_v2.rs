//! Exact-scene, optional visual-only closed pilot head for the ABI3 F253 renderer.
use bevy::{camera::visibility::NoFrustumCulling, math::Affine3A,
    mesh::skinning::SkinnedMesh, prelude::*};
use nvf_assets::actor::{PartUse, PreparedSkeleton, SpawnedActor};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, sync::OnceLock};

const SCENE: &str = "private approved-scene migration disabled in the source-only fork";
const STOCK_MODEL: &str = r"meshes\characters\head\headhuman.nif";
const STOCK_SHA: &str = "b48c4ad89a78ec4819983e80d833c13f4ffe9ded3a2b13887ee371b385a05d97";
const FIRST: usize = 504;
const ROWS: usize = 414;

#[derive(Deserialize)]
struct Data {
    schema: String,
    scene_sha256: String,
    head_nif_sha256: String,
    first_tick: usize,
    f253_attachment: [f32; 7],
    target_head: Vec<[f32; 7]>,
}

fn decode(raw: &[u8]) -> Option<Data> {
    if raw.len() > 96 << 10 { return None; }
    let data: Data = serde_json::from_slice(raw).ok()?;
    let valid = |p: &[f32; 7], max: f32| {
        p.iter().all(|n| n.is_finite()) && Vec3::new(p[0],p[1],p[2]).length() < max
            && (Quat::from_xyzw(p[3],p[4],p[5],p[6]).length_squared()-1.).abs() < 0.001
    };
    (data.schema=="F4PAPORT.worn-head-rigid/v1" && data.scene_sha256==SCENE
        && data.head_nif_sha256==STOCK_SHA && data.first_tick==FIRST
        && data.target_head.len()==ROWS && valid(&data.f253_attachment,12.)
        && data.target_head.iter().all(|p| valid(p,256.))
        && data.target_head.windows(2).all(|w| {
            let (a,b) = (pose(&w[0]),pose(&w[1]));
            a.translation.distance(b.translation) < 10. && a.rotation.dot(b.rotation).abs() > 0.96
        })).then_some(data)
}

fn data() -> Option<&'static Data> {
    static DATA: OnceLock<Option<Data>> = OnceLock::new();
    DATA.get_or_init(|| {
        // The ABI3 cache verifies the entire mount receipt before this optional
        // descriptor can be consumed. No legacy fallback JSON or external path.
        super::f4paport_v2_cache::get()?;
        let (_, root) = crate::fo4_port::active()?;
        let path = root.join("F4PAPORT-v2/armored-bind/approved-worn-head-v2.json");
        let work = (|| {
            let meta = fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || meta.len() > 96 << 10 { return None; }
            decode(&fs::read(path).ok()?)
        })();
        if work.is_none() { warn!("F4PAPORT v2 worn head: exact approved data absent or invalid; keeping live face at its native pose"); }
        work
    }).as_ref()
}

fn pose(p: &[f32; 7]) -> Transform {
    Transform::from_xyz(p[0],p[1],p[2])
        .with_rotation(Quat::from_xyzw(p[3],p[4],p[5],p[6]).normalize())
}

pub(super) fn wanted(recorded: Option<f64>, fitted: Option<&BTreeMap<String,Mat4>>) -> Option<Affine3A> {
    let d = data()?;
    if let Some(frame) = recorded {
        if !(253. ..460.).contains(&frame) { return None; }
        let index = (((frame-1.)*2.) - FIRST as f64).clamp(0., (ROWS-1) as f64);
        let a = index.floor() as usize;
        let b = (a+1).min(ROWS-1);
        return Some(super::f4pa_head::blend(pose(&d.target_head[a]),pose(&d.target_head[b]),
            index.fract() as f32).compute_affine());
    }
    let native = Affine3A::from_mat4(*fitted?.get("head")?);
    Some(native * pose(&d.f253_attachment).compute_affine())
}

#[derive(Component)]
pub(super) struct Group {
    live_head: Entity,
    refs: Vec<(Entity,Entity)>, // original joint, visual skinning proxy
    rigid: Vec<Entity>,
}

pub(super) fn attach(commands: &mut Commands, actor: &SpawnedActor, skel: &PreparedSkeleton,
        uses: &[PartUse], face_parts: &[bool], vfs: &fnv_vfs::Vfs) -> Option<()> {
    data()?;
    if !vfs.read_at_most(STOCK_MODEL, 384 << 10, 384 << 10)
        .and_then(Result::ok).is_some_and(|bytes| fnv_util::sha256::hex(&bytes)==STOCK_SHA) {
        warn!("F4PAPORT v2 worn head: original HeadMale NIF hash differs; native face unchanged");
        return None;
    }
    let live_head = *actor.nodes.get(*skel.by_name.get("Bip01 Head")?)?;
    let mut ready = Vec::new();
    let mut rigid = Vec::new();
    let (mut heads,mut left,mut right,mut mouth) = (0,false,false,false);
    for ((&e,&p),&s) in actor.drawn.iter().zip(&actor.part_of).zip(&actor.shape_of) {
        if !face_parts[p] { continue; }
        let shape = &uses[p].part.shapes[s];
        let name = shape.name.as_deref().unwrap_or("").to_ascii_lowercase();
        heads += (name=="headmale" && shape.cpu.count_vertices()==1211) as usize;
        left |= name.contains("eyeleft");
        right |= name.contains("eyeright");
        mouth |= name.contains("mouth");
        if let Some((bind, names)) = &shape.skin {
            if names.is_empty() { return None; }
            let joints = names.iter().map(|n| actor.nodes.get(*skel.by_name.get(n)?).copied())
                .collect::<Option<Vec<Entity>>>();
            let Some(joints) = joints else {
                warn!("F4PAPORT v2 worn head: unbound live shape {name}; preserving the entire native facial group");
                return None;
            };
            ready.push((e,bind.clone(),joints));
        } else {
            rigid.push(e);
        }
    }
    if heads!=1 || !left || !right || !mouth {
        warn!("F4PAPORT v2 worn head: unsupported live head roster ({heads}, {left}, {right}, {mouth}); native face unchanged");
        return None;
    }
    let mut by_joint = BTreeMap::new();
    for (e, inverse_bindposes, originals) in ready {
        let joints = originals.into_iter().map(|joint| *by_joint.entry(joint)
            .or_insert_with(|| commands.spawn((Name::new("F4PAPORT ABI3 visual head joint"),
                Transform::IDENTITY, ChildOf(actor.root))).id())).collect();
        // No new rendered face; keep the identical entity, mesh, material, binds
        // and dynamically generated FaceGen/mouth geometry.
        commands.entity(e).insert((SkinnedMesh {inverse_bindposes,joints},NoFrustumCulling));
    }
    for &e in &rigid { commands.entity(e).insert(NoFrustumCulling); }
    commands.entity(actor.root).insert(Group {live_head,refs:by_joint.into_iter().collect(),rigid});
    Some(())
}

#[derive(Resource,Default)]
pub(super) struct Override {
    rigid: Vec<(Entity,GlobalTransform)>,
    reported: bool,
    rejected: bool,
}

pub(super) fn restore(mut state: ResMut<Override>, mut x: Query<&mut GlobalTransform>) {
    for (e, transform) in state.rigid.drain(..) {
        if let Ok(mut world)=x.get_mut(e) { *world=transform; }
    }
}

fn correction(author: Affine3A, live: Affine3A) -> Option<Affine3A> {
    if !author.is_finite() || !live.is_finite()
        || author.matrix3.determinant()<0.05 || live.matrix3.determinant()<0.05 {return None;}
    let (_, to, end)=author.to_scale_rotation_translation();
    let (_, from, start)=live.to_scale_rotation_translation();
    if !to.is_finite() || !from.is_finite() || start.distance(end)>24. {return None;}
    // Preserve native face scale, even if the character/body root isn't unit.
    let q=(to.normalize()*from.normalize().inverse()).normalize();
    Some(Affine3A::from_rotation_translation(q,end-q*start))
}

pub(super) fn update(
    mut state:ResMut<Override>, drawn:Res<super::f4paport_v2_mount::LocalOverride>,
    groups:Query<(Entity,&Group)>, mut globals:ParamSet<(Query<&GlobalTransform>,Query<&mut GlobalTransform>)>,
) {
    let edits = {
        let original=globals.p0();
        groups.iter().filter_map(|(root, g)| {
            let target=drawn.head_target.filter(|(e,_)| *e==root).map(|(_,m)|m);
            let delta=target.and_then(|want| correction(want,original.get(g.live_head).ok()?.affine()));
            if target.is_some() && delta.is_none() && !state.rejected {
                warn!("F4PAPORT v2 worn head: unsafe live world basis; preserving original head");
                state.rejected=true;
            }
            let x=delta.unwrap_or(Affine3A::IDENTITY);
            let guides=g.refs.iter().map(|&(src,dst)| {
                original.get(src).ok().map(|t|(dst,GlobalTransform::from(Mat4::from(x*t.affine()))))
            }).collect::<Option<Vec<_>>>()?;
            let edits=if delta.is_some() {
                g.rigid.iter().map(|&e| original.get(e).ok().map(|t|(e,*t,
                    GlobalTransform::from(Mat4::from(x*t.affine()))))).collect::<Option<Vec<_>>>()?
            } else { Vec::new() };
            Some((guides,edits,delta.is_some()))
        }).collect::<Vec<_>>()
    };
    let mut world=globals.p1();
    for (guides,edits,applied) in edits {
        for (e,value) in guides {
            if let Ok(mut transform)=world.get_mut(e) {*transform=value;}
        }
        for (e,before,after) in edits {
            if let Ok(mut transform)=world.get_mut(e) {
                *transform=after;
                state.rigid.push((e,before));
            }
        }
        if applied && !state.reported {
            info!("F4PAPORT v2: applied exact-scene rigid placement to the live worn face");
            state.reported=true;
        }
    }
}
