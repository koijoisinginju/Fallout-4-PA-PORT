//! Evaluator for the locally imported native worn inner skin.
use bevy::prelude::*;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Skin {
    schema: u32,
    pub(super) bones: Vec<String>,
    skin_inverse: Vec<[[f32; 4]; 4]>,
    vertex_count: usize,
    bind: Vec<[f32; 3]>,
    weights: Vec<Vec<(usize, f32)>>,
    closing: Vec<[f32; 3]>,
    thigh: Vec<f32>,
    model_basis: [[f32; 4]; 4],
    closed_rear: [[f32; 4]; 4],
}
pub(super) fn matrix(row: &[[f32; 4];4]) -> Mat4 { Mat4::from_cols_array_2d(row).transpose() }
impl Skin {
    pub(super) fn valid(&self) -> bool {
        self.schema == 1 && (1..=65535).contains(&self.vertex_count)
            && (1..=256).contains(&self.bones.len())
            && self.skin_inverse.len() == self.bones.len()
            && self.skin_inverse.iter().all(|m| matrix(m).is_finite())
            && self.bind.len() == self.vertex_count
            && self.bind.iter().all(|p| Vec3::from_array(*p).is_finite())
            && self.closing.len() == self.vertex_count
            && self.closing.iter().all(|p| Vec3::from_array(*p).is_finite())
            && self.thigh.len() == self.vertex_count
            && self.thigh.iter().all(|p| (0.0..=1.0).contains(p))
            && self.weights.len() == self.vertex_count
            && self.weights.iter().all(|row| {
                (1..=4).contains(&row.len())
                    && row.iter().all(|&(b,w)| b < self.bones.len() && w > 0.0 && w <= 1.0)
                    && (row.iter().map(|(_, w)| *w).sum::<f32>() - 1.0).abs() < 0.0001
            })
            && matrix(&self.closed_rear).inverse().is_finite()
    }

    pub(super) fn evaluate(&self, world: &[Mat4], rear: Mat4, thigh_lock: f32, out: &mut Vec<[f32; 3]>) -> bool {
        if world.len() != self.bones.len() || !thigh_lock.is_finite() || !rear.is_finite() {
            return false;
        }
        let matrices: Vec<_> = world.iter().zip(&self.skin_inverse)
            .map(|(m, bind)| *m * matrix(bind)).collect();
        if matrices.iter().any(|m| !m.is_finite()) {
            return false;
        }
        let insert = rear * matrix(&self.closed_rear).inverse();
        out.clear();
        for i in 0..self.vertex_count {
            let vertex = Vec3::from_array(self.bind[i]);
            let mut v: Vec3 = self.weights[i].iter().map(|&(j,w)| {
                matrices[j].transform_point3(vertex) * w
            }).sum();
            let amount = self.thigh[i] * thigh_lock.clamp(0., 1.);
            if amount > 0. {
                v = v.lerp(insert.transform_point3(Vec3::from_array(self.closing[i])), amount);
            }
            out.push(v.to_array());
        }
        true
    }
}


use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::VertexAttributeValues;
use std::sync::OnceLock;

fn load() -> Option<&'static Skin> {
    static SKIN: OnceLock<Option<Skin>> = OnceLock::new();
    SKIN.get_or_init(|| {
        let (_, package) = crate::fo4_port::active()?;
        // ABI3 authenticates the native frame skin via Prepare and the approved scene
        // cache. The historic marker is still required for legacy packages.
        if !package.join("meshes/t45worn/f4paport-transition-bindings.ready").is_file()
            && !crate::player_body::f4paport_v2_cache::ready()
        {
            return None;
        }
        let path = package.join("inner-worn-skin.json");
        if std::fs::metadata(&path).ok()?.len() > 16 * 1024 * 1024 {
            return None;
        }
        let data: Skin = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        if !data.valid() || !matrix(&data.model_basis).is_finite() {
            warn!("F4PAPORT: invalid native inner skin, leaving furniture mesh active");
            return None;
        }
        Some(data)
    }).as_ref()
}


#[derive(serde::Deserialize)]
struct ApprovedClosedFrame {
    closed_frame_rig: std::collections::BTreeMap<String, std::collections::BTreeMap<String, super::Pose>>,
}

struct ApprovedFit {
    anchor: Vec<super::Pose>,
    idle: Vec<super::Pose>,
    axis: Vec<Quat>,
    startup: Vec<Vec<super::Pose>>,
}

fn approved_fit() -> Option<&'static ApprovedFit> {
    static CALIBRATED: OnceLock<Option<ApprovedFit>> = OnceLock::new();
    let (_, package) = crate::fo4_port::active()?;
    CALIBRATED.get_or_init(|| {
        if !crate::player_body::f4paport_v2_cache::ready()
            || package.join("outer-worn-skins.json").exists()
        {
            return None;
        }
        let path = package.join("F4PAPORT-v2/armored-bind/approved-worn-bind.json");
        if std::fs::metadata(&path).ok()?.len() > 512 * 1024 {
            return None;
        }
        let raw: ApprovedClosedFrame = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let all=super::data()?;
        calibrate(&raw.closed_frame_rig,all,true)
    }).as_ref()
}

fn calibrate(frames:&std::collections::BTreeMap<String,std::collections::BTreeMap<String,super::Pose>>,
             all:&super::Pairs,legacy:bool)->Option<ApprovedFit> {
        let b = frames.get("315")?;
        let c = frames.get("330")?;
        let d = frames.get("363")?;
        if frames.len() != 18 || frames.values().any(|r| r.len() != 110) {
            return None;
        }
        let walk = all.clips.get("armor_walk")?;
        let idle = all.clips.get("armor_idle")?.native_frame.first()?.clone();
        if super::RefSample::native_walk("armor_walk", walk, 0, 1, 0.).is_none()
            || all.native_bones.len() != 64 || idle.len() != all.native_bones.len()
        {
            return None;
        }
        let pos = |p: &super::Pose| Vec3::from_array(p.0);
        let rot = |p: &super::Pose| Quat::from_array(p.1).normalize();
        let mut axis = Vec::with_capacity(all.native_bones.len());
        for (i, name) in all.native_bones.iter().enumerate() {
            let anchor = b.get(name)?;
            let w = walk.native_frame[0].get(i)?;
            let correction = rot(anchor).inverse() * rot(w);
            for (sample, donor) in [(anchor, w), (c.get(name)?, walk.native_frame[15].get(i)?),
                                    (d.get(name)?, walk.native_frame[48].get(i)?)] {
                if !sample.valid() || pos(sample).distance(pos(donor)) > 0.04
                    || (rot(sample)*correction).dot(rot(donor)).abs() < 0.9999976
                {
                    return None;
                }
            }
            axis.push(correction.normalize());
        }
        let mut startup=Vec::with_capacity(15);
        for f in 253..=267 {
            let row=frames.get(&f.to_string())?;
            let mut native=Vec::with_capacity(all.native_bones.len());
            for (name, correction) in all.native_bones.iter().zip(&axis) {
                let p=row.get(name)?;
                if !p.valid() || pos(p).abs().max_element()>256. { return None; }
                native.push(super::Pose(p.0,(rot(p)*correction).normalize().to_array()));
            }
            startup.push(native);
        }
        if legacy {
            let author=frames.get("253")?;
            let bind:std::collections::BTreeMap<_,_>=all.native_bones.iter().map(|n|
                author.get(n).map(|p|(n.clone(),pose_matrix(*p)))).collect::<Option<_>>()?;
            crate::player_body::f4paport_v2_worn_skin::ready(&bind)?;
        }
        info!("F4PAPORT approved fitted anchor: {} joints and frames 253–267 verified", axis.len());
        Some(ApprovedFit { anchor: startup.first()?.clone(), idle, axis, startup })
}

// Per admitted source cohort. No calls to legacy active(), cache or filesystem.
pub(super) struct SourceFrame {
    skin:Skin,
    fit:ApprovedFit,
    slots:Vec<usize>,
    rear:usize,
    // Optional /3-only exact wearable auxiliaries authored on frames 253–260.
    // The ordinary Worn controller and 64-channel shell are not modified.
    fitted_startup:Option<Vec<[super::Pose;13]>>,
}
impl SourceFrame {
    pub(super) fn verify(input:&fnv_install::fo4_port::source_contract::fitted::FittedInputs,
                         pairs:&super::Pairs)->Option<Self> {
        use fnv_install::fo4_port::source_contract::fitted::STARTUP_FRAMES;
        #[derive(Deserialize)] struct Order { worn_parent_names:Vec<String> }
        let skin:Skin=serde_json::from_slice(&input.frame_basis_document).ok()?;
        let order:Order=serde_json::from_slice(&input.frame_basis_document).ok()?;
        if !skin.valid() || !matrix(&skin.model_basis).is_finite() || order.worn_parent_names.len()!=110 ||
           skin.bones.iter().collect::<std::collections::BTreeSet<_>>().len()!=skin.bones.len() ||
           pairs.clips.values().any(|c|c.native_frame.len()!=c.frames.len()) {return None;}
        let mut frames=std::collections::BTreeMap::new();
        for f in STARTUP_FRAMES {
            let row=order.worn_parent_names.iter().cloned().zip(input.startup_pose(f)?.map(|v|
                super::Pose([v[0],v[1],v[2]],[v[3],v[4],v[5],v[6]]))).collect();
            frames.insert(f.to_string(),row);
        }
        let fit=calibrate(&frames,pairs,false)?;
        let slots=skin.bones.iter().map(|n|pairs.native_bones.iter().position(|x|x==n))
            .collect::<Option<Vec<_>>>()?;
        let rear=pairs.native_bones.iter().position(|n|n=="pelvis_armor")?;
        let fitted_startup=verified_fitted_startup(&frames,pairs);
        Some(Self{skin,fit,slots,rear,fitted_startup})
    }
}

// A hidden template is never a render capability. Only the selected, current
// PosePair can supply positions, committed together with the Raider and face.
pub(crate) struct SourceDraw {
    pub original:Entity,
    pub surface:Entity,
    pub asset:Handle<Mesh>,
    pub positions:Vec<[f32;3]>,
}
pub(crate) fn stage_surface(world:&World,root:Entity,id:u32,pair:&super::PosePair)->Option<SourceDraw>{
    let src=pair.source.as_ref()?.1.as_ref()?;
    let mut hits=world.get::<Children>(root)?.iter().filter_map(|e|{
        let v=world.get::<Visual>(e)?;
        (v.f4paport_frame_reference()==Some(id)).then_some((e,v.original))
    });
    let (surface,original)=hits.next()?;
    if hits.next().is_some() || original==surface ||
       world.get::<Visibility>(original).is_none() ||
       world.get::<Visibility>(surface)!=Some(&Visibility::Hidden) ||
       world.get::<crate::console_toggles::F4paMechanicalDraw>(original).is_none() ||
       world.get::<crate::console_toggles::F4paMechanicalDraw>(surface).is_none() ||
       world.get::<ChildOf>(surface)?.parent()!=root || pair.native_frame.len()!=64 {return None;}
    let asset=world.get::<Mesh3d>(surface)?.0.clone();
    if world.get_resource::<Assets<Mesh>>()?.get(&asset)?.count_vertices()!=src.skin.vertex_count{return None;}
    let joint:Vec<_>=src.slots.iter().map(|&i|pose_matrix(pair.native_frame[i])).collect();
    let mut positions=Vec::with_capacity(src.skin.vertex_count);
    if !src.skin.evaluate(&joint,pose_matrix(pair.native_frame[src.rear]),pair.native_thigh_lock,&mut positions) {return None;}
    let basis=matrix(&src.skin.model_basis);
    for x in &mut positions {
        let p=basis.transform_point3(Vec3::from_array(*x));
        if !p.is_finite(){return None;}
        *x=p.to_array();
    }
    Some(SourceDraw{original,surface,asset,positions})
}

fn pose_matrix(p: super::Pose) -> Mat4 {
    Mat4::from_rotation_translation(Quat::from_array(p.1).normalize(), Vec3::from_array(p.0))
}

pub(super) fn fit_key(pair: &mut super::PosePair, key: &str, i: usize) -> bool {
    let cohort=pair.source.clone();
    let fit=match cohort.as_ref(){
        Some(p)=>p.1.as_ref().map(|s|&s.fit),
        None=>approved_fit(),
    };
    let Some(fit)=fit else{return false};
    if pair.native_frame.len() != fit.anchor.len() { return false; }
    if key == "armor_idle" {
        if i == 0 {
            pair.native_frame.clone_from(&fit.anchor);
        } else {
            for ((p, base), anchor) in pair.native_frame.iter_mut().zip(&fit.idle).zip(&fit.anchor) {
                *p = rebase_idle(*p, *base, *anchor);
            }
        }
    } else if key == "armor_start" && i < 7 {
        pair.native_frame.clone_from(&fit.startup[8+i]);
    }
    pair.native_thigh_lock = 0.;
    true
}

fn rebase_idle(native: super::Pose, original: super::Pose, anchor: super::Pose) -> super::Pose {
    let m=pose_matrix(native)*pose_matrix(original).inverse()*pose_matrix(anchor);
    let (_,r,t)=m.to_scale_rotation_translation();
    super::Pose(t.to_array(),r.normalize().to_array())
}

pub(super) fn intro_frame(pair: &mut super::PosePair, at: f32) -> Option<()> {
    if !(0.0..=7.0).contains(&at) { return None; }
    let cohort=pair.source.clone();
    let fit=match cohort.as_ref(){Some(p)=>&p.1.as_ref()?.fit,None=>approved_fit()?};
    let lo=at.floor() as usize; let hi=(lo+1).min(7);
    pair.armor_local=None; // this separately authored startup clock isn't the action lane
    pair.native_frame=fit.startup[lo].iter().zip(&fit.startup[hi])
        .map(|(&a,&b)|a.mix(b,at.fract())).collect();
    pair.native_thigh_lock=0.;
    pair.approved_fit=true;
    pair.authored_sample=Some(super::RefSample {
        lower_frame:253+lo as u16, upper_frame:253+hi as u16, fraction:at.fract()
    });
    Some(())
}

fn authored_axes(values: &[super::Pose]) -> Option<std::collections::BTreeMap<String,Mat4>> {
    let fit=approved_fit()?;
    let all=super::data()?;
    if values.len()!=fit.axis.len() || values.len()!=all.native_bones.len() { return None; }
    values.iter().zip(&fit.axis).zip(&all.native_bones).map(|((p,axis),name)| {
        if !p.valid() { return None; }
        let r=(Quat::from_array(p.1).normalize()*axis.inverse()).normalize();
        let m=Mat4::from_rotation_translation(r,Vec3::from_array(p.0));
        m.is_finite().then_some((name.clone(),m))
    }).collect()
}

pub(crate) fn approved_anchor() -> Option<std::collections::BTreeMap<String,Mat4>> {
    authored_axes(&approved_fit()?.anchor)
}

pub(crate) fn approved_body(pose: &super::PosePair) -> Option<std::collections::BTreeMap<String,Mat4>> {
    pose.approved_fit.then_some(())?;
    authored_axes(&pose.native_frame)
}

#[cfg(test)]
mod fitted_tests {
    use super::*;
    #[test]
    fn idle_delta_preserves_the_approved_anchor_and_remains_animated() {
        let p = |v| super::super::Pose([v, 0., 0.], [0., 0., 0., 1.]);
        assert!((rebase_idle(p(10.),p(10.),p(4.)).0[0] - 4.).abs() < 1e-5);
        assert!((rebase_idle(p(11.),p(10.),p(4.)).0[0] - 5.).abs() < 1e-5);
    }
}

fn shell() -> Option<&'static super::outer_skin::Outer> {
    static OUTER: OnceLock<Option<super::outer_skin::Outer>> = OnceLock::new();
    OUTER.get_or_init(|| {
        let (_, package) = crate::fo4_port::active()?;
        let path = package.join("outer-worn-skins.json");
        if std::fs::metadata(&path).ok()?.len() > 16 * 1024 * 1024 {
            return None;
        }
        let d: super::outer_skin::Outer = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        d.valid().then_some(d)
    }).as_ref()
}

#[derive(Component)]
pub(crate) struct Visual {
    reference: u32,
    original: Entity,
    name: String,
    scratch: Vec<[f32; 3]>,
}

impl Visual {
    pub(crate) fn f4paport_frame_reference(&self)->Option<u32> {
        self.name.eq_ignore_ascii_case("T45Frame").then_some(self.reference)
    }
}

/// Own a new mesh only for the named carried frame; keep the working furniture skin intact.
pub(crate) fn spawn(
    commands: &mut Commands,
    models: &mut nvf_assets::model::ModelCtx,
    path: &str,
    reference: u32,
    root: Entity,
    original: Entity,
    name: &str,
) {
    // Allocate a dormant frame only for a candidate carrier, never a
    // visible second rig. The source observer owns activation and the shape count.
    let source=load().is_none() && name.eq_ignore_ascii_case("T45Frame")
        && models.data.vfs.exists(r"meshes\t45worn\f4paport-transition.nif");
    let vertices = if source { 0 } else if let Some(skin)=load().filter(|_|name.eq_ignore_ascii_case("T45Frame")) {
        skin.vertex_count
    } else {
        let Some(size) = shell().and_then(|s| s.shapes.iter()
            .find(|(n,_)| n.eq_ignore_ascii_case(name)).map(|(_,s)| s.bind.len())) else { return };
        size
    };
    let Some(model) = models.model_with_cpu(path) else { return };
    let Some(shape) = model.shapes.iter().find(|s| s.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name))) else { return };
    let Some(source) = shape.cpu.as_ref() else { return };
    if vertices!=0 && source.count_vertices() != vertices {
        warn!("F4PAPORT: native skin vertex count differs from the open frame");
        return;
    }
    let mut mesh = (**source).clone();
    mesh.asset_usage = RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;
    mesh.remove_attribute(Mesh::ATTRIBUTE_JOINT_INDEX);
    mesh.remove_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT);
    let mesh = models.meshes.add(mesh);
    let mut draw = commands.spawn((Mesh3d(mesh), MeshMaterial3d(shape.material.clone()), Transform::IDENTITY,
        Visibility::Hidden, ChildOf(root), NoFrustumCulling,
        Visual { reference, original, name: name.to_string(), scratch: Vec::with_capacity(vertices) }));
    if name.eq_ignore_ascii_case("T45Frame") {
        draw.insert(crate::console_toggles::F4paMechanicalDraw);
    }
}

/// Report the lowest current vertex per side; keep its index so an extremum
/// moving to another vertex is not mistaken for a material-point velocity.
pub(crate) fn landing_support(
    points: impl Iterator<Item = Vec3>, to_world: impl Fn(Vec3) -> Vec3,
) -> [Option<(usize, [f32; 3])>; 2] {
    let mut out: [Option<(usize, [f32; 3])>; 2] = [None, None];
    for (i, p) in points.enumerate() {
        let side = usize::from(p.x >= 0.);
        let world = nvf_play::space::to_game(to_world(p));
        if world.into_iter().all(f32::is_finite)
            && out[side].is_none_or(|(_, z)| world[2] < z[2])
        {
            out[side] = Some((i, world));
        }
    }
    out
}

pub(crate) fn pose(
    state: Res<crate::furniture::PlayerUse>,
    mut parts: Query<(&mut Visibility, &Mesh3d, &mut Visual, &ChildOf)>,
    roots: Query<&Transform, Without<Visual>>,
    mut furniture: Query<&mut Visibility, Without<Visual>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    if parts.is_empty() { return; }
    let Some(skin) = load() else { return; };
    let Some(data) = super::data() else { return; };
    let carried = state.wear_draw();
    let worn = carried.and_then(|(r,_,_,_,_,p)| p.map(|p| (r,p)));
    let local: Vec<_> = skin.bones.iter().map(|n| data.native_bones.iter().position(|k| n==k)).collect();
    let rear = data.native_bones.iter().position(|n| n=="pelvis_armor");
    if local.iter().any(Option::is_none) || rear.is_none() { return; }
    let to_matrix = |p: super::Pose| Mat4::from_rotation_translation(
        Quat::from_array(p.1).normalize(),Vec3::from_array(p.0));
    let outer_positions = worn.and_then(|(_,p)| {
        if p.native_frame.len() != data.native_bones.len() { return None; }
        let by_name = data.native_bones.iter().map(String::as_str)
            .zip(p.native_frame.iter().copied().map(to_matrix)).collect();
        shell()?.evaluate(&by_name,p.native_thigh_lock)
    });
    for (mut visibility, handle, mut part, parent) in &mut parts {
        let Some(mut original) = furniture.get_mut(part.original).ok() else { continue; };
        let Some((_, pose)) = worn.filter(|(r,p)| *r == part.reference && p.native_frame.len()==data.native_bones.len()) else {
            if *visibility != Visibility::Hidden {
                *visibility=Visibility::Hidden;
                *original=Visibility::Inherited;
            }
            continue;
        };
        if part.name.eq_ignore_ascii_case("T45Frame") {
            let frame=&pose.native_frame;
            let joints:Vec<_> = local.iter().map(|i| to_matrix(frame[i.unwrap()])).collect();
            let rear=to_matrix(frame[rear.unwrap()]);
            if !skin.evaluate(&joints,rear,pose.native_thigh_lock,&mut part.scratch) { continue; }
        } else {
            let Some(v) = outer_positions.as_ref().and_then(|rows| rows.iter()
                .find(|(n,_)| n.eq_ignore_ascii_case(&part.name)).map(|(_,v)| v)) else { continue; };
            part.scratch.clear();
            part.scratch.extend_from_slice(v);
        }
        let Some(mut mesh)=meshes.get_mut(&handle.0) else { continue; };
        let basis=matrix(&skin.model_basis);
        for p in &mut part.scratch {
            *p=basis.transform_point3(Vec3::from_array(*p)).to_array();
        }
        if let Some(tick) = pose.landing_trace_tick.filter(|_| part.name.eq_ignore_ascii_case("T45Frame")) {
            // draw() assigned this root's current world-space Transform already
            // this Update. GlobalTransform has not propagated until PostUpdate.
            if let Ok(world) = roots.get(parent.parent()) {
                let support = landing_support(part.scratch.iter().copied().map(Vec3::from_array), |p| world.transform_point(p));
                let root = nvf_play::space::to_game(world.translation);
                let axis = |needle| data.native_bones.iter().position(|n| n == needle).map(|i| {
                    nvf_play::space::to_game(world.transform_point(basis.transform_point3(pose.native_frame[i].0.into())))
                });
                let foot_axes = [axis("lleg_foot"), axis("rleg_foot")];
                let pelvis = axis("pelvis");
                let capsule = carried.map(|(_,_,_,feet,_,_)| feet);
                info!("F4PAPORT LANDTRACE tick={tick} mechanical root={root:?} capsule={capsule:?} foot_axes={foot_axes:?} pelvis={pelvis:?} sole={support:?}");
            }
        }
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, VertexAttributeValues::Float32x3(part.scratch.clone()));
        *original=Visibility::Hidden;
        *visibility=Visibility::Inherited;
    }
}

type WearableMatrices=std::collections::BTreeMap<String,Mat4>;

fn wearable_native(names:&[String],poses:&[super::Pose])->Option<WearableMatrices> {
    if names.len()!=64||poses.len()!=names.len(){return None;}
    let mut raw=WearableMatrices::new();
    for (n,p) in names.iter().zip(poses) {
        if !p.valid()||raw.insert(n.clone(),pose_matrix(*p)).is_some(){return None;}
    }
    Some(raw)
}
fn complete_wearable_locals(raw:&mut WearableMatrices,
    locals:[super::armor_local13::Local;super::armor_local13::WIDTH])->Option<()> {
    use super::armor_local13::{DRIVER,NAMES};
    for ((name,parent),local) in NAMES.into_iter().zip(DRIVER).zip(locals) {
        let x=*raw.get(parent)?*local.matrix()?;
        if !x.is_finite()||x.determinant()<=1e-8||raw.insert(name.into(),x).is_some(){return None;}
    }
    Some(())
}
fn verified_fitted_startup(
    authored:&std::collections::BTreeMap<String,std::collections::BTreeMap<String,super::Pose>>,
    pairs:&super::Pairs,
)->Option<Vec<[super::Pose;13]>> {
    use super::armor_local13::NAMES;
    let walk=pairs.clips.get("armor_walk")?;
    // Same independently measured walk landmarks as original calibration.
    // No extrapolation from a static Worn or neutral transform.
    for (frame,index) in [(315,0),(330,15),(363,48)] {
        let row=authored.get(&frame.to_string())?;
        let mut raw=wearable_native(&pairs.native_bones,walk.native_frame.get(index)?)?;
        complete_wearable_locals(&mut raw,*walk.armor_local.get(index)?)?;
        for name in NAMES {
            let want=*row.get(name)?;
            let (scale,rotation,pos)=raw.get(name)?.to_scale_rotation_translation();
            let q=Quat::from_array(want.1).normalize();
            if !want.valid() || !scale.abs_diff_eq(Vec3::ONE,0.00002)
                || pos.distance(Vec3::from_array(want.0))>0.002
                || rotation.dot(q).abs()<0.999999 {return None;}
        }
    }
    (253..=260).map(|frame| {
        let row=authored.get(&frame.to_string())?;
        let joints=NAMES.into_iter().map(|name| {
            let p=*row.get(name)?;
            p.valid().then_some(p)
        }).collect::<Option<Vec<_>>>()?;
        joints.try_into().ok()
    }).collect()
}
pub(crate) fn fitted_armor_startup_sample(pair:&super::PosePair)->Option<super::RefSample> {
    let s=pair.authored_sample?;
    (pair.armor_local.is_none() && s.lower_frame>=253 && s.lower_frame<=s.upper_frame
        && s.upper_frame<=260 && s.upper_frame-s.lower_frame<=1
        && (0. ..=1.).contains(&s.fraction)).then_some(s)
}

/// Current committed Worn raw wearable palette. Child locals follow the exact
/// corrected parent selection, including a solved upper-body override; the
/// original mechanical body still uses its independent unchanged 64 lanes.
pub(crate) fn fitted_armor_worn_palette(pair:&super::PosePair)->Option<std::collections::BTreeMap<String,Mat4>> {
    let source=pair.source.as_ref()?;
    let src=source.1.as_ref()?;
    let mut raw=wearable_native(&source.0.native_bones,&pair.native_frame)?;
    if let Some(sample)=fitted_armor_startup_sample(pair) {
        let stored=src.fitted_startup.as_ref()?;
        let start=stored.get(usize::from(sample.lower_frame-253))?;
        let end=stored.get(usize::from(sample.upper_frame-253))?;
        for ((name,left),right) in super::armor_local13::NAMES.into_iter().zip(start).zip(end) {
            let exact=left.mix(*right,sample.fraction);
            if !exact.valid()||raw.insert(name.into(),pose_matrix(exact)).is_some(){return None;}
        }
    } else {
        // Existing Worn/locomotion lane: same parent composition and clock.
        complete_wearable_locals(&mut raw,pair.armor_local?)?;
    }
    let basis=matrix(&src.skin.model_basis);
    raw.into_iter().map(|(k,v)| {
        let w=basis*v;
        (w.is_finite()&&w.determinant()>1e-8).then_some((k,w))
    }).collect()
}
