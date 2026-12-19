//! Read-only presentation of D's current phase. The gameplay controller, live
//! Courier, native clock and model hierarchy never consume this scratch animator.
use super::*;
use nvf_play::combat::worn_action::Record;
use std::collections::HashMap;

#[derive(Component)]
pub(super) struct Model {
    pub path: String,
    pub nodes: Vec<ExtraNode>,
}
type Pose = HashMap<String, Mat4>;
fn rigid(m: Mat4) -> Option<Mat4> {
    if !m.is_finite() || m.determinant() <= 1e-7 {
        return None;
    }
    let (_, q, p) = m.to_scale_rotation_translation();
    (q.is_finite() && q.length_squared() > 0.01)
        .then(|| Mat4::from_rotation_translation(q.normalize(), p))
}
fn rotation(m: Mat4) -> Option<Mat4> {
    let mut m = rigid(m)?;
    m.w_axis = Vec4::W;
    Some(m)
}
fn palm(rest: &Pose, names: &[String; 4]) -> Option<Mat4> {
    let p = |i: usize| Some(rest.get(&names[i])?.w_axis.truncate());
    let x = (p(1)? - p(0)?).try_normalize()?;
    let z = x.cross(p(2)? - p(3)?).try_normalize()?;
    Some(Mat4::from_cols(
        x.extend(0.),
        z.cross(x).extend(0.),
        z.extend(0.),
        Vec4::W,
    ))
}
fn source_pose(a: &Animator) -> Option<(Pose, Pose)> {
    let mut bind = Pose::new();
    let mut pose = Pose::new();
    for (name, &i) in &a.skel.by_name {
        if !name.starts_with("Bip01 L ") && !name.starts_with("Bip01 R ") {
            continue;
        }
        bind.insert(name.clone(), Mat4::from(*a.skel.bind_world.get(i)?));
        pose.insert(name.clone(), Mat4::from(a.model_space(i)));
    }
    Some((bind, pose))
}
impl Sample {
    // Same anatomical map for all catalog routes. Derive each registration
    // from its own rest skeleton instead of a class- or model-specific offset.
    pub fn retarget(&self, rest: &Pose) -> Option<Pose> {
        let mut out = Pose::new();
        for side in ["L", "R"] {
            let src = |suffix: &str| format!("Bip01 {side} {suffix}");
            let dst = |suffix: &str| format!("{}arm_{suffix}", side.to_ascii_lowercase());
            let a = palm(
                &self.bind,
                &["Hand", "Finger2", "Finger1", "Finger4"].map(src),
            )?;
            let b = palm(rest, &["hand", "finger31", "finger21", "finger51"].map(dst))?;
            let align = b * a.inverse();
            for (s, t) in [
                ("Hand", "hand"),
                ("Forearm", "forearm1"),
                ("UpperArm", "upperarm"),
            ] {
                let name = src(s);
                let target = dst(t);
                let c = rotation(*rest.get(&target)?)?.inverse()
                    * align
                    * rotation(*self.bind.get(&name)?)?;
                let current = *self.pose.get(&name)?;
                out.insert(target, rigid(current * c.inverse())?);
                if s == "Forearm" {
                    out.insert(dst("elbow"), current);
                }
                if s == "UpperArm" {
                    out.insert(dst("shoulder"), current);
                }
            }
            for (i, finger) in ["Thumb1", "Finger1", "Finger2", "Finger3", "Finger4"]
                .iter()
                .enumerate()
            {
                let mut parent = dst("hand");
                let mut origin = src("Hand");
                for (j, end) in ["", "1", "2"].iter().enumerate() {
                    let source = src(&format!("{finger}{end}"));
                    let bone = dst(&format!("finger{}{}", i + 1, j + 1));
                    let target = *rest.get(&bone)?;
                    let c =
                        rotation(target)?.inverse() * align * rotation(*self.bind.get(&source)?)?;
                    // Model-space differences collapse any extra first-person knuckles.
                    let base = self.bind.get(&origin)?.inverse() * *self.bind.get(&source)?;
                    let action = self.pose.get(&origin)?.inverse() * *self.pose.get(&source)?;
                    let delta = rotation(base.inverse() * action)?;
                    let local = rest.get(&parent)?.inverse() * target;
                    let joint = rigid(*out.get(&parent)? * local * c * delta * c.inverse())?;
                    out.insert(bone.clone(), joint);
                    parent = bone;
                    origin = source;
                }
            }
        }
        Some(out)
    }
}

fn side(name: &str) -> Option<usize> {
    if name.starts_with("Bip01 L ") {
        Some(0)
    } else if name.starts_with("Bip01 R ") {
        Some(1)
    } else {
        None
    }
}
pub(super) struct Extra {
    // Trace-only: human shape, retained shape, is a baseline-only human surface.
    pub wear_probe: Option<(&'static str, &'static str, bool)>,
    pub side: Option<usize>,
    pub owners: Vec<Option<usize>>,
    pub group: usize,
    pub cpu: Arc<Mesh>,
    pub material: Handle<NifMaterial>,
    pub place: Mat4,
    pub palette: Vec<Mat4>,
}
impl Extra {
    // CPU here is limited to the equipped extra glove(s); never mutate the
    // cached source or bind the originals to the pilot/transition skeleton.
    pub fn deform(&self, dst: &mut Mesh, shifts: Option<&[Vec3; 3]>) -> Option<()> {
        if self.palette.is_empty() {
            return Some(());
        }
        let VertexAttributeValues::Uint16x4(indices) =
            self.cpu.try_attribute(Mesh::ATTRIBUTE_JOINT_INDEX).ok()?
        else {
            return None;
        };
        let VertexAttributeValues::Float32x4(weights) =
            self.cpu.try_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).ok()?
        else {
            return None;
        };
        let VertexAttributeValues::Float32x3(pos) =
            self.cpu.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()?
        else {
            return None;
        };
        let VertexAttributeValues::Float32x3(norm) =
            self.cpu.try_attribute(Mesh::ATTRIBUTE_NORMAL).ok()?
        else {
            return None;
        };
        if pos.is_empty() || pos.len() != norm.len() || pos.len() != indices.len()
            || weights.len() != pos.len()
        {
            return None;
        }
        let VertexAttributeValues::Float32x3(old_position) =
            dst.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()?
        else {
            return None;
        };
        let VertexAttributeValues::Float32x3(old_normal) =
            dst.try_attribute(Mesh::ATTRIBUTE_NORMAL).ok()?
        else {
            return None;
        };
        if old_position.len() != pos.len() || old_normal.len() != norm.len() {
            return None;
        }

        let mut p = Vec::with_capacity(pos.len());
        let mut n = Vec::with_capacity(norm.len());
        for (i, &point) in pos.iter().enumerate() {
            let point = Vec3::from_array(point);
            let source_normal = Vec3::from_array(norm[i]);
            if !point.is_finite() || !source_normal.is_finite() {
                return None;
            }
            let mut v = Vec3::ZERO;
            let mut normal = Vec3::ZERO;
            let mut sum = 0.;
            for (&ix, &w) in indices[i].iter().zip(&weights[i]) {
                if !w.is_finite() || w < 0. {
                    return None;
                }
                if w == 0. {
                    continue;
                }
                let m = self.palette.get(ix as usize)?;
                let offset = if let Some(d) = shifts {
                    *d.get(self.owners.get(ix as usize)?.unwrap_or(2))?
                } else {
                    Vec3::ZERO
                };
                v += w * (m.transform_point3(point) + offset);
                normal += w * m.transform_vector3(source_normal);
                sum += w;
            }
            if !sum.is_finite() || sum <= 0.0001 {
                return None;
            }
            let vertex = v / sum;
            let normal = normal.try_normalize()?;
            if !vertex.is_finite() || !normal.is_finite() {
                return None;
            }
            p.push(vertex.to_array());
            n.push(normal.to_array());
        }
        // Attribute formats are fixed Float32x3. Access can still fail if the
        // destination is not CPU-resident; do not let a failed pair half-publish.
        let old_position = old_position.clone();
        dst.try_insert_attribute(Mesh::ATTRIBUTE_POSITION, p).ok()?;
        if dst.try_insert_attribute(Mesh::ATTRIBUTE_NORMAL, n).is_err() {
            let _ = dst.try_insert_attribute(Mesh::ATTRIBUTE_POSITION, old_position);
            return None;
        }
        Some(())
    }
}
// Some wearable meshes contain both the separate accessory and an ordinary
// human hand. The worn 3P overlay and exact 1P knuckle pairs already
// render their own articulated hands.
// Reader::run has already verified the exact mounted component digest. Match
// both live, bound shapes and shader types too; preserve unknowns and gloves.
fn pa_wear_parts<'a>(
    r: &Record,
    digest: &str,
    mut shapes: impl Iterator<Item = (Option<&'a str>, bool, bool)>,
) -> Option<(&'static str, &'static str)> {
    if !r.has_glove || !r.bipl_only || r.mask != 0 || matches!(r.form, 0 | 0x1f4) {
        return None;
    }
    if r.third_person {
        if r.profile != "P004" {
            return None;
        }
    } else if r.profile != "P003" || !matches!((r.form, digest),
            (0x00004324, "5171e5df79b9c249b1623ca1664310285c14f5e0e34f317c0e8807b4e11ed429")
          | (0x00004324, "6bd08eff0ac6f2934a310ee95b7090492166f8445928e707ca0df182b5aece0e")
          | (0x00004354, "11b5ae9e5745f85c8e70568659eb743bd459868cb1a6ece3eaf8259fd06a1447")
          | (0x00004354, "aa0643700e8dce09b5fc58254cb605a5050899bcc39ff274ebeccad8009c7ba1")
          | (0x001568e6, "042bbaeb353c5c42082c0c26c5e0db47a20324cf01ee270cc9ef8b9e1ba639d5")
          | (0x001568e6, "4eb8040f2469a25c70f333266e7cb71d5c7d46d733d728b95b80fa63d8b4b8d1")
    ) {
        return None;
    }
    let (hand, kept) = match digest {
        "12efb9999f76c3eb3ad7373ac54a6e043ed914cd530b9d70e8001f21f2f6c1db" => ("LeftHand:0", "Left_boxingtape:0"),
        "6fff383bf874ff6bc4204afd3e1332c8c809ba937ebbc197016189a28e5d6c4b" => ("RightHand:0", "Right_boxingtape:0"),
        "dd106463be2bd2c261466cce019ab3ebc1d9a2c563e4274a7f57414045669e10" => ("LeftHand:0", "Left_boxingtape:0"),
        "81e25901aba5987ee586ce3a0f9181772c841ce4eb0b94f06049389e8b7e6bfb" => ("RightHand:0", "Right_boxingtape:0"),
        "6bd08eff0ac6f2934a310ee95b7090492166f8445928e707ca0df182b5aece0e" => ("RightHand:0", "BrassKnuckles:0"),
        "5171e5df79b9c249b1623ca1664310285c14f5e0e34f317c0e8807b4e11ed429" => ("RightHand:0", "BrassKnucklesstatic:0"),
        "042bbaeb353c5c42082c0c26c5e0db47a20324cf01ee270cc9ef8b9e1ba639d5" => ("RightHand", "objSpikedKnuckles"),
        "4eb8040f2469a25c70f333266e7cb71d5c7d46d733d728b95b80fa63d8b4b8d1" => ("FemaleRightHand1st", "objSpikedKnuckles"),
        "9773e22b816490c773b112beee2a42525a45bb37c27adb1f39f361ddf0083670" => ("RightHand:0", "Tag01:0"),
        "13ac421ba4ae104bd5cca4ddb9b7401c127c8b784b889adbf8b1f7eca4457939" => ("FemaleRightHand1st:0", "Tag01:0"),
        "11b5ae9e5745f85c8e70568659eb743bd459868cb1a6ece3eaf8259fd06a1447" => ("RightHand", "SpikedKnuckles"),
        "aa0643700e8dce09b5fc58254cb605a5050899bcc39ff274ebeccad8009c7ba1" => ("RightHand:0", "SpikedKnucklesStatic:0"),
        _ => return None,
    };
    let a = shapes.next()?;
    let b = shapes.next()?;
    let x = (Some(hand), true, true);
    let y = (Some(kept), true, false);
    (shapes.next().is_none() && ((a == x && b == y) || (a == y && b == x)))
        .then_some((hand, kept))
}

fn extra_parts(
    ctx: &mut ActorCtx, a: &Animator, path: &str, group: usize, r: &Record, digest: &str,
) -> Option<Vec<Extra>> {
    let part = ctx.part(path)?;
    let mut out = Vec::new();
    let drawable = || part.shapes.iter().filter(|s| !s.cap && s.cpu.count_vertices() > 0);
    let pair = pa_wear_parts(r, digest, drawable().map(|s| {
        (s.name.as_deref(), s.skin.is_some(), s.is_skin())
    }));
    let probe = pair.is_some() && super::f4paport_view::trace();
    // Opt-in old composition for an isolated A/B capture with the same executable.
    static BASELINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let baseline = probe && *BASELINE.get_or_init(|| {
        std::env::var("F4PAPORT_TRACE_KEEP_NATIVE_HAND").is_ok_and(|v| v == "1")
    });
    for shape in drawable() {
        let human = pair.is_some_and(|(hand, _)| shape.name.as_deref() == Some(hand));
        if human && !baseline {
            continue;
        }
        let (place, palette) = if let Some((bind, names)) = &shape.skin {
            let inverse = ctx.models.bindposes.get(bind)?;
            if inverse.len() != names.len() || names.is_empty() {
                return None;
            }
            let mats = names
                .iter()
                .zip(inverse.iter())
                .map(|(name, inv)| {
                    let id = *a.skel.by_name.get(name)?;
                    Some(Mat4::from(a.model_space(id)) * *inv)
                })
                .collect::<Option<Vec<_>>>()?;
            (Mat4::IDENTITY, mats)
        } else {
            // Rigid extras have to name the socket. A missing parent is not
            // permission to display an arbitrary shape in the dominant hand.
            let parent = part.prn.as_deref()?.split(" -at ").next()?.trim();
            let id = *a.skel.by_name.get(parent)?;
            (
                Mat4::from(a.model_space(id)) * Mat4::from(part.root * shape.transform),
                Vec::new(),
            )
        };
        if !place.is_finite() || palette.iter().any(|m| !m.is_finite()) {
            return None;
        }
        let owners = shape.skin.as_ref().map_or_else(Vec::new, |(_, names)| {
            names.iter().map(|n| side(n)).collect()
        });
        out.push(Extra {
            wear_probe: pair.filter(|_| probe).map(|(hand, kept)| (hand, kept, human)),
            side: part.prn.as_deref().and_then(side),
            owners,
            group,
            cpu: shape.cpu.clone(),
            material: shape.material.clone(),
            place,
            palette,
        });
    }
    (!out.is_empty()).then_some(out)
}
fn fingers(c: &Arc<Clip>, first: bool) -> Option<Arc<Clip>> {
    // Some first-person grips drive 49 channels, including the root and
    // opposite arm. Preserve narrower authored L/R grip channels independently.
    let mut subset = c.as_ref().clone();
    let mut priorities = Vec::new();
    let mut tracks = Vec::new();
    for (i, (name, track)) in c.tracks.iter().enumerate() {
        if super::f4paport_view_rules::grip_digit(name, first && c.tracks.len() > 32) {
            priorities.push(*c.priorities.get(i)?);
            tracks.push((name.clone(), track.clone()));
        }
    }
    if tracks.is_empty() {
        return None;
    }
    subset.tracks = tracks;
    subset.priorities = priorities;
    subset.text_keys.clear();
    subset.visibility.clear();
    subset.emitters.clear();
    subset.materials.clear();
    subset.free.clear();
    Some(Arc::new(subset))
}
pub(super) struct AxisSample {
    pub stance: Stance,
    pub pitch: f32,
    pub bones: [Option<Mat4>; 3],
    pub anchors: Option<(Mat4, Mat4)>,
}

pub(super) struct Sample {
    pub axis: Option<Box<AxisSample>>,
    pub record: Record,
    pub actual_model: String,
    pub actual_clip: String,
    /// The exact active KF that passed digest and clock validation. Consumers
    /// may inspect its source keys, but must not advance a second clock.
    pub clip: Arc<Clip>,
    /// Owned hand parts are explicitly suppressed until a near authored equip key.
    pub authored_draw_gap: bool,
    pub extras: Vec<Extra>,
    bind: Pose,
    pose: Pose,
    pub eye: Option<Mat4>,
    pub socket: Mat4,
    pub socket_side: Option<usize>,
    pub locals: HashMap<Entity, Mat4>,
    pub holder: Entity,
    pub parts: Vec<Entity>,
    pub mounts: Vec<Entity>,
    pub muzzle: Option<Entity>,
    pub casing: Option<Entity>,
}
impl Sample {
    /// Rebuild from the holder down only. The original model container is not a bone.
    pub fn relative(&self, world: &World, mut e: Entity) -> Option<Mat4> {
        let mut m = Mat4::IDENTITY;
        for _ in 0..64 {
            if e == self.holder {
                return m.is_finite().then_some(m);
            }
            m = self
                .locals
                .get(&e)
                .copied()
                .or_else(|| world.get::<Transform>(e).map(Transform::to_matrix))?
                * m;
            e = world.get::<ChildOf>(e)?.parent();
        }
        None
    }
}
#[derive(Default)]
pub(super) struct Reader {
    // Each holder is re-created by ensure_body on a model/appearance change.
    digests: HashMap<(Entity, String), String>,
}
fn allows_released_pose(
    same_selection: bool,
    empty_selection: bool,
    attached: bool,
    released: bool,
    role: &str,
) -> bool {
    released && !attached && role == "attack" && (same_selection || empty_selection)
}

// Only tolerate a short source-keyed delay after Attach. The flag withholds
// admission; it is not an alternative way to make a draw ready.
fn opens_authored_draw_gap(
    tracks: &[(String, i32, fnv_nif::anim::BoolTrack)],
    tag_lists: &[&[(String, bool)]],
    current: impl Fn(&str) -> Option<bool>,
    now: f32,
    stop: f32,
) -> bool {
    let track = |name: &str| {
        tracks.iter().filter(|(key, _, _)| key == name)
            .max_by_key(|(_, priority, _)| *priority)
            .map(|(_, _, track)| track)
    };
    let hidden_by_this_clip = |name: &str| {
        current(name) == Some(false) && track(name).and_then(|t| t.at(now)) == Some(false)
    };
    if tag_lists.is_empty()
        || !tag_lists.iter().all(|tags| tags.iter().any(|(name, _)| hidden_by_this_clip(name)))
    {
        return false;
    }
    // A single near, explicit future key time must open all the covered parts.
    // Permanent hides or missing tags remain ordinary read failures.
    let horizon = (now + 0.10).min(stop);
    tag_lists.iter().flat_map(|tags| tags.iter())
        .filter_map(|(name, _)| track(name))
        .flat_map(|t| t.keys.iter())
        .any(|&(time, visible)| visible && time > now && time <= horizon
            && tag_lists.iter().all(|tags| tags.iter().all(|(name, _)| {
                track(name).and_then(|t| t.at(time)).or_else(|| current(name)).unwrap_or(true)
            })))
}

impl Reader {
    fn digest(&mut self, ctx: &ActorCtx, id: Entity, path: &str) -> Option<String> {
        let key = (id, path.to_owned());
        if let Some(hash) = self.digests.get(&key) {
            return Some(hash.clone());
        }
        if self.digests.len() >= 64 {
            self.digests.clear();
        }
        let cap = 64 * 1024 * 1024;
        let bytes = ctx
            .models
            .data
            .vfs
            .read_at_most(&fnv_vfs::normalize(path), cap, cap)?
            .ok()?;
        let hash = fnv_util::sha256::hex(&bytes);
        self.digests.insert(key, hash.clone());
        Some(hash)
    }

    fn checked(
        &mut self,
        ctx: &mut ActorCtx,
        owner: Entity,
        r: &nvf_play::combat::worn_action::Clip,
    ) -> Result<Arc<Clip>, &'static str> {
        if self.digest(ctx, owner, &r.path).as_deref() != Some(r.sha256.as_str()) {
            return Err("layer-hash");
        }
        let clip = ctx.clip(&r.path).ok_or("layer-source")?;
        if !r.seconds.is_finite()
            || !r.duration.is_finite()
            || r.seconds < 0.
            || r.duration <= 0.
            || r.seconds > r.duration + 0.001
            || (clip.length() - r.duration).abs() > 0.001
        {
            return Err("layer-clock");
        }
        Ok(clip)
    }
    pub fn run(
        &mut self,
        r: Record,
        body: &mut Body,
        m: &Motion,
        ctx: &mut ActorCtx,
        models: &Query<&Model>,
        stance: Stance,
        pitch: f32,
    ) -> Result<Sample, &'static str> {
        if !r.supported {
            return Err(r.reason);
        }
        let i = usize::from(!r.third_person);
        let same_selection = r.form == m.weapon.map_or(0, |id| id.0)
            && r.mask == m.weapon_mods;
        let pose_only = r.presentation_only();
        if pose_only && !allows_released_pose(
            same_selection,
            m.weapon.is_none() && m.weapon_mods == 0
                && m.weapon_models.iter().all(Option::is_none),
            r.attached,
            r.released,
            &r.role,
        ) {
            return Err("tail-selection");
        }
        if (!pose_only && !same_selection)
            || !r.seconds.is_finite()
            || r.seconds < 0.
            || !r.duration.is_finite()
            || r.duration <= 0.
            || r.seconds > r.duration + 0.001
            || !r.rate.is_finite()
            || !pitch.is_finite()
            || !(0.0..=1.0).contains(&r.phase)
        {
            return Err("selection-clock");
        }
        let rig = if r.third_person {
            &mut body.third
        } else {
            body.first.as_mut().ok_or("no-native-first")?
        };
        let (holder, model) = if pose_only || r.bipl_only {
            // No model survives a final-item release. Scope VFS identity to
            // the existing protected rig, not a retired holder.
            (rig.root, None)
        } else {
            let holder = rig.weapon_model.ok_or("no-native-model")?;
            let model = models.get(holder).map_err(|_| "model-unready")?;
            let requested = fnv_actor::resolve::mesh_path(
                m.weapon_models[i].as_deref().ok_or("no-model-path")?,
            );
            if fnv_vfs::normalize(&requested)
                != fnv_vfs::normalize(&r.components.first().ok_or("empty-source")?.0)
                || fnv_vfs::normalize(&model.path) != fnv_vfs::normalize(&requested)
            {
                return Err("wrong-model");
            }
            (holder, Some(model))
        };
        if r.components.is_empty() || r.components.len() > 4 {
            return Err("component-count");
        }
        let mut hashes = Vec::new();
        for (path, expected) in &r.components {
            let sha = self.digest(ctx, holder, path).ok_or("component-source")?;
            if &sha != expected {
                return Err("component-hash");
            }
            hashes.push(sha);
        }
        let actual_model = hashes.join(";");
        let actual_clip = self
            .digest(ctx, holder, &r.clip_path)
            .ok_or("clip-unavailable")?;
        if actual_model != r.model_hash || actual_clip != r.clip_hash {
            return Err("source-hash");
        }
        let clip = ctx.clip(&r.clip_path).ok_or("invalid-clip")?;
        if (clip.length() - r.duration).abs() > 0.001 {
            return Err("wrong-duration");
        }
        let draw_clip = self.checked(ctx, holder, &r.draw)?;
        let draw = ClipInfo::new(
            r.draw.path.clone(),
            draw_clip.clone(),
            draw_clip.root_speed(),
        );
        let idle = rig
            .clip(ctx, ClipKey::Idle(stance, false, false))
            .ok_or("no-idle")?;
        // Match the ordinary exterior animator. Bip01 belongs to actor placement;
        // NonAccum and the entire authored hierarchy below it remain animated.
        // Do not rotate the item after the fact: both hands use this same sample.
        let mut a = Animator::new(
            rig.animator.skel.clone(),
            rig.animator.nodes.clone(),
            r.third_person.then_some("Bip01"),
        );
        if let Some(model) = model {
            a.set_extra(model.nodes.clone());
        }
        if let Some(weapon) = rig.weapon_node {
            a.set_rest(weapon, draw.weapon_end(a.skel.locals[weapon]));
            a.set_extra_rest(Some(&draw.clip));
        } else if model.is_some() {
            return Err("no-weapon-node");
        }
        a.begin();
        let mut layer = |c: &Arc<Clip>, tag: u32, t: f32, w: f32| {
            let j = a.want(c, tag, w, Mode::Once, 0.);
            (a.layers[j].time, a.layers[j].rate) = (t, 0.);
        };
        layer(
            &idle.clip,
            TAG_IDLE,
            r.seconds % idle.clip.length().max(0.00001),
            1.,
        );
        if let Some(g) = r.grip.as_ref().filter(|_| r.attached && !r.released) {
            let raw = self.checked(ctx, holder, g)?;
            let grip = fingers(&raw, !r.third_person).ok_or("no-grip-fingers")?;
            layer(&grip, TAG_GRIP, g.seconds, 1.);
        }
        // Only the exterior mixes vertical aim keys. The view's pitch is
        // already applied by Lens; applying it twice moves the reticle off axis.
        let weights = if r.third_person {
            aim_weights(pitch)
        } else {
            [(Aim::Level, 1.), (Aim::Up, 0.), (Aim::Down, 0.)]
        };
        let underlay = if let Some(b) = &r.underlay {
            Some((self.checked(ctx, holder, b)?, b.seconds))
        } else {
            None
        };
        let mut blend = |level: &Arc<Clip>,
                         t: f32,
                         tag: u32,
                         up: Option<&nvf_play::combat::worn_action::Clip>,
                         down: Option<&nvf_play::combat::worn_action::Clip>|
         -> Result<(), &'static str> {
            let mut level_weight = 1.;
            for (index, key) in [(1usize, up), (2, down)] {
                let Some(key) = key else {
                    continue;
                };
                let w = weights[index].1;
                if w <= 0. {
                    continue;
                }
                let c = self.checked(ctx, holder, key)?;
                layer(&c, tag + index as u32, key.seconds, w);
                level_weight -= w;
            }
            // A zero-weight level still owns channels absent from the pitch donor.
            layer(level, tag, t, level_weight.max(0.));
            Ok(())
        };
        // Fetch the separate underlay through the same VFS as the current record.
        if let Some((base, sec)) = underlay {
            blend(&base, sec, TAG_AIM, r.aim_up.as_ref(), r.aim_down.as_ref())?;
        }
        let tag = match r.role.as_str() {
            "aim" | "block" => TAG_AIM,
            "equip" => TAG_EQUIP,
            "unequip" => TAG_HOLSTER,
            "attack" | "reload" => TAG_ATTACK,
            _ => return Err("unregistered-role"),
        };
        blend(
            &clip,
            r.seconds,
            tag,
            r.pitch_up.as_ref(),
            r.pitch_down.as_ref(),
        )?;
        a.end();
        a.advance(0., 1.);
        a.pose_unsmoothed();
        let visible = !pose_only && r.attached && !r.released;
        let mut socket_side = None;
        let socket = if !visible || model.is_none() {
            Mat4::IDENTITY
        } else {
            let weapon = rig.weapon_node.ok_or("no-weapon-node")?;
            let name = r.attachment.split(" -at ").next().unwrap_or("").trim();
            let parent = if name.is_empty() {
                draw.keys
                    .prn
                    .as_ref()
                    .map(|v| v.1.as_str())
                    .ok_or("missing-parent")?
            } else {
                name
            };
            socket_side = side(parent);
            let p = *a.skel.by_name.get(parent).ok_or("parent-mismatch")?;
            rigid(Mat4::from(a.model_space(p)) * a.locals[weapon].to_matrix())
                .ok_or("invalid-socket")?
        };
        let eye = if r.third_person {
            None
        } else {
            Some(
                rigid(Mat4::from(
                    a.model_space(rig.camera.ok_or("missing-camera")?),
                ))
                .ok_or("invalid-eye")?,
            )
        };
        let (bind, pose) = source_pose(&a).ok_or("source-pose")?;
        let mut locals = HashMap::new();
        let mut parts = Vec::new();
        let mut authored_draw_gap = false;
        if let Some(model) = model.filter(|_| visible) {
            for (k, x) in model.nodes.iter().enumerate() {
                locals.insert(x.entity, a.extra_local(k).ok_or("model-child")?.to_matrix());
            }
            parts = rig
                .weapon_parts
                .iter()
                .filter(|p| {
                    !p.never
                        && !p.on_bone
                        && p.tags
                            .iter()
                            .all(|(name, _)| a.visible(name).unwrap_or(true))
                })
                .map(|p| p.entity)
                .collect();
            if parts.is_empty() {
                if r.role == "equip" && !r.has_glove && !r.bipl_only
                    && r.components.len() == 1
                {
                    let hand_tags: Vec<_> = rig.weapon_parts.iter()
                        .filter(|p| !p.never && !p.on_bone)
                        .map(|p| p.tags.as_slice())
                        .collect();
                    authored_draw_gap = opens_authored_draw_gap(
                        &clip.visibility, &hand_tags, |tag| a.visible(tag),
                        (clip.start + r.seconds).min(clip.stop), clip.stop,
                    );
                }
                if !authored_draw_gap {
                    return Err("no-visible-part");
                }
            }
        }
        // UPB nodes were already resolved and parented by ensure_body. Keep
        // their independent native attachment instead of using the hand socket.
        let mounts = if r.third_person && model.is_some() && visible {
            rig.weapon_parts
                .iter()
                .filter(|p| {
                    p.on_bone
                        && !p.never
                        && p.tags.iter().all(|(id, _)| a.visible(id).unwrap_or(true))
                })
                .map(|p| p.entity)
                .collect()
        } else {
            Vec::new()
        };
        let mut extras = Vec::new();
        if pose_only {
            // Old source clock and arm tracks only. No shell, muzzle, wearable
            // or child part may escape through this branch.
        } else if r.has_glove || r.bipl_only {
            let skip = usize::from(model.is_some());
            for (group, (path, digest)) in r.components.iter().enumerate().skip(skip) {
                let prepared = extra_parts(ctx, &a, path, group, &r, digest).ok_or("unbound-extra")?;
                if visible {
                    extras.extend(prepared);
                }
            }
        } else if r.components.len() != 1 {
            return Err("unclaimed-attachment");
        }
        if visible && parts.is_empty() && extras.is_empty() && !authored_draw_gap {
            return Err("empty-draw");
        }
        let axis = super::f4paport_view::trace().then(|| {
            // Observe native paths only. A missing path is not evidence that
            // the model's local X axis is aligned with the displayed segment.
            let chain = |path: &[(Option<usize>, Transform)]| {
                path.iter().try_fold(Mat4::IDENTITY, |m, (index, rest)| {
                    let t = match index {
                        Some(k) => a.extra_local(*k)?,
                        None => *rest,
                    };
                    Some(m * t.to_matrix())
                })
            };
            let anchors = rig
                .sighting
                .as_deref()
                .and_then(chain)
                .zip(rig.muzzle.as_deref().and_then(chain));
            let bones = ["Bip01", "Bip01 NonAccum", "Bip01 Spine"].map(|name| {
                a.skel
                    .by_name
                    .get(name)
                    .map(|&k| Mat4::from(a.model_space(k)))
            });
            Box::new(AxisSample {
                stance,
                pitch,
                bones,
                anchors,
            })
        });
        Ok(Sample {
            axis,
            record: r,
            actual_model,
            actual_clip,
            clip,
            authored_draw_gap,
            bind,
            pose,
            eye,
            socket,
            socket_side,
            holder,
            locals,
            parts,
            mounts,
            extras,
            muzzle: rig.muzzle_entity.filter(|_| visible && model.is_some() && !authored_draw_gap),
            casing: rig.casing_entity.filter(|_| visible && model.is_some() && !authored_draw_gap),
        })
    }
}
