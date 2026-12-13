//! F4PAPORT source-owned phase binding QA (v2). Not a renderer system or VFS admission.
use super::f4paport_head_source_qa::{
    AffineRows, FaceDraw, HeadBinding, InhibitedProxyTrack, Owner, Rejected, Row, StockBinding,
    WorldTargets, stock_bind_plan,
};
use std::collections::BTreeSet;

pub const SCHEMA: &str = "f4paport.same-player-face-phase-qa/v2";
type Digest = [u8; 32];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub cohort: Digest, // independently verified source+recipe+clock cohort
    pub player_ref: u32,
    pub frame_ref: u32,
    pub actor_root: u64, // full entity bits, including generation
    pub pose_epoch: u64, // renderer propagation generation, not game time
}
impl Key {
    fn valid(self) -> bool {
        self.cohort != [0; 32]
            && self.player_ref == 0x14
            && self.frame_ref != 0
            && self.actor_root != 0
            && self.pose_epoch != 0
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Clock {
    EntrySeconds(f32), // PlayerUse::f4paport_v2_entry_clock
    WornRecorded {
        lower: u32,
        upper: u32,
        fraction: f32,
    }, // current RefSample
    WornNative,        // original fitted pose this epoch; cannot borrow a recorded row
    ExitSeconds(f32),  // PlayerUse::power_armor_exit_clock
}
impl Clock {
    pub fn recorded(self) -> Result<Option<(f64, Owner)>, Guard> {
        let ok = |t: f32| t.is_finite() && t >= 0.;
        match self {
            Self::EntrySeconds(t) if ok(t) && t < 252.0 / 30.0 => Ok(Some((
                (f64::from(t) * 30. + 1.).clamp(1., 252.999_95),
                Owner::Entry,
            ))),
            Self::ExitSeconds(t) if ok(t) && t < 4.0 => Ok(Some((
                (460. + f64::from(t) * 30.).clamp(460., 580.),
                Owner::Exit,
            ))),
            Self::WornRecorded {
                lower,
                upper,
                fraction,
            } if [(253, 260), (261, 314), (315, 363), (387, 452)]
                .into_iter()
                .any(|(i, j)| i <= lower && upper <= j)
                && lower <= upper
                && upper - lower <= 1
                && (0. ..=1.).contains(&fraction) =>
            {
                let f = f64::from(lower) + f64::from(upper - lower) * f64::from(fraction);
                if f >= 460. {
                    return Err(Guard::Clock);
                }
                Ok(Some((f, Owner::Worn)))
            }
            Self::WornNative => Ok(None),
            _ => Err(Guard::Clock),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Guard {
    Stamp,
    Clock,
    Incomplete,
    FaceLayout,
    Geometry,
    Wire,
}
impl From<Rejected> for Guard {
    fn from(_: Rejected) -> Self {
        Self::Wire
    }
}

// Live mesh input must compare to an independent source NIF decode. The layout
// digest covers topology, UVs and per-vertex joint/weight order, NOT position:
// the engine's FaceGen::morph clones mesh and writes POSITION exclusively.
pub struct Shape<'a> {
    pub draw: FaceDraw<'a>,
    pub entity: u64,
    pub actual_ordered_layout: Digest,
    pub source_ordered_layout: Digest,
    pub position_origin: PositionOrigin,
    pub visible: bool,
    pub rigid_global: Option<AffineRows>, // on this exact draw entity
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PositionOrigin {
    VerifiedStock,
    VerifiedEngineMorph,
    Unknown,
}

pub struct Face<'a> {
    pub key: Key,
    pub head_transform: AffineRows,
    pub shapes: &'a [Shape<'a>],
    pub skin: SkinBindingEvidence,
    pub weighted_binding: HeadBinding<'a>,
    pub guide_entities: [u64; 5],
}

// Mount/renderer calls construct this only after a current one-owner body/frame
// check. A fitted-native anchor outside the local window is a different producer.
pub struct BodyFrame {
    pub key: Key,
    pub clock: Clock,
    pub one_frame_anchor: bool,
    pub compatible_body_live: bool,
    pub world: AffineRows,
    pub basis: AffineRows,
}
/// Snapshot derived from the actual five current Mesh/SkinnedMesh slots, all
/// in observed joint order. Stock positions, topology and EGM identity have
/// already been checked against the admitted source evidence.
pub struct SkinBindingEvidence {
    pub basis: SkinBasis,
    pub original_inverse_bind: [AffineRows; 5],
    pub actual_inverse_bind: [AffineRows; 5],
    pub stock_bind_world: [AffineRows; 5],
    pub adapted_bind_world: [AffineRows; 5],
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SkinBasis {
    Stock,
    Transition,
    Worn,
}

pub struct Plan {
    pub key: Key,
    pub weighted_draw: u64,
    pub guide_globals: [(u64, AffineRows); 5],
    pub rigid_globals: [(u64, AffineRows); 6],
}
pub enum Action {
    KeepExisting,
    Stage(Plan),
}
pub struct Candidate<'a> {
    pub track: &'a InhibitedProxyTrack,
    pub verified_cohort: Digest,
}

pub(super) fn blend(a: AffineRows, b: AffineRows, t: f64) -> AffineRows {
    AffineRows(std::array::from_fn(|i| {
        std::array::from_fn(|j| ((1. - t) * f64::from(a.0[i][j]) + t * f64::from(b.0[i][j])) as f32)
    }))
}
// Orthogonalize the rigid guide only. Neighboring source rotations are small;
// reject long/wrong-phase segments instead of accepting unstable interpolation.
pub(super) fn rigid(m: AffineRows) -> Option<AffineRows> {
    let norm = |v: [f64; 3]| {
        let q = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        (q.is_finite() && q > 0.8).then(|| v.map(|x| x / q))
    };
    let m64 = m.0.map(|r| r.map(f64::from));
    let x = norm(m64.map(|r| r[0]))?;
    let mut y = m64.map(|r| r[1]);
    let dot = x.into_iter().zip(y).map(|(a, b)| a * b).sum::<f64>();
    for i in 0..3 {
        y[i] -= dot * x[i];
    }
    let y = norm(y)?;
    let z = [
        x[1] * y[2] - x[2] * y[1],
        x[2] * y[0] - x[0] * y[2],
        x[0] * y[1] - x[1] * y[0],
    ];
    let out = AffineRows(std::array::from_fn(|i| {
        [x[i] as f32, y[i] as f32, z[i] as f32, m.0[i][3]]
    }));
    out.valid(true).then_some(out)
}

pub(super) fn inverse_affine(m: AffineRows) -> Option<AffineRows> {
    if !m.valid(false) {
        return None;
    }
    let z = m.0.map(|r| r.map(f64::from));
    let [a, b, c, _] = z[0];
    let [d, e, f, _] = z[1];
    let [g, h, i, _] = z[2];
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if !det.is_finite() || det < 0.05 {
        return None;
    }
    let adj = [
        [e * i - f * h, c * h - b * i, b * f - c * e],
        [f * g - d * i, a * i - c * g, c * d - a * f],
        [d * h - e * g, b * g - a * h, a * e - b * d],
    ];
    let inv = AffineRows(std::array::from_fn(|p| {
        std::array::from_fn(|q| {
            (if q < 3 {
                adj[p][q] / det
            } else {
                -(0..3).map(|j| adj[p][j] * z[j][3]).sum::<f64>() / det
            }) as f32
        })
    }));
    inv.valid_world().then_some(inv)
}
fn same_affine(a: AffineRows, b: AffineRows) -> bool {
    a.0.into_iter()
        .flatten()
        .zip(b.0.into_iter().flatten())
        .all(|(x, y)| x.is_finite() && y.is_finite() && (x - y).abs() <= 0.00004)
}
impl SkinBindingEvidence {
    /// 065136 re-expresses HeadMale skin binds for BOTH carriers:
    /// IB_live = adapt^-1 * stock * IB_stock; Worn removes basis translation.
    /// Preserve the actual IB handle by countering that exact, verified rebase
    /// in each proxy. Unknown mesh or adapted palette mismatch: no face edits.
    pub fn adapt_guides(
        &self,
        owner: Owner,
        targets: [AffineRows; 5],
    ) -> Result<[AffineRows; 5], Guard> {
        if !matches!(
            (owner, self.basis),
            (
                Owner::Entry | Owner::Exit,
                SkinBasis::Stock | SkinBasis::Transition
            ) | (Owner::Worn, SkinBasis::Worn)
        ) {
            return Err(Guard::FaceLayout);
        }
        let mut proxies = targets;
        for (i, proxy) in proxies.iter_mut().enumerate() {
            let ib0 = self.original_inverse_bind[i];
            let ib = self.actual_inverse_bind[i];
            if !ib0.valid(false) || !ib.valid(false) {
                return Err(Guard::Geometry);
            }
            let want = match self.basis {
                SkinBasis::Stock => ib0,
                SkinBasis::Transition | SkinBasis::Worn => {
                    if !self.stock_bind_world[i].valid(false) {
                        return Err(Guard::Geometry);
                    }
                    let inv = inverse_affine(self.adapted_bind_world[i]).ok_or(Guard::Geometry)?;
                    let mut basis = inv.then_local(self.stock_bind_world[i]);
                    if self.basis == SkinBasis::Worn {
                        for r in &mut basis.0 {
                            r[3] = 0.;
                        }
                    }
                    basis.then_local(ib0)
                }
            };
            if !same_affine(want, ib) {
                return Err(Guard::FaceLayout);
            }
            let next = proxy
                .then_local(ib0)
                .then_local(inverse_affine(ib).ok_or(Guard::Geometry)?);
            if !same_affine(next.then_local(ib), proxy.then_local(ib0)) || !next.valid_world() {
                return Err(Guard::Geometry);
            }
            *proxy = next;
        }
        Ok(proxies)
    }
}

// The current plan preserves positive uniform actor scale. A non-uniform
// or sheared facial hierarchy needs a separately verified renderer adapter.
fn uniform_axes(m: AffineRows) -> bool {
    if !m.valid_world() {
        return false;
    }
    let a = m.0.map(|r| r.map(f64::from));
    let gram = |i: usize, j: usize| a.iter().map(|r| r[i] * r[j]).sum::<f64>();
    let n = gram(0, 0);
    (0..3).all(|i| (0..3).all(|j| (gram(i, j) - if i == j { n } else { 0. }).abs() <= 0.00004))
}

fn transpose_inverse_rigid(m: AffineRows) -> AffineRows {
    AffineRows(std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            if j < 3 {
                m.0[j][i]
            } else {
                -(0..3).map(|k| m.0[k][i] * m.0[k][3]).sum::<f32>()
            }
        })
    }))
}

pub fn local_target(
    track: &InhibitedProxyTrack,
    f: f64,
    owner: Owner,
) -> Result<Option<Row>, Guard> {
    if !f.is_finite()
        || !match owner {
            Owner::Entry => (1. ..253.).contains(&f),
            Owner::Worn => (253. ..460.).contains(&f),
            Owner::Exit => (460. ..=580.).contains(&f),
        }
    {
        return Err(Guard::Clock);
    }
    if !(247. ..=259.).contains(&f) && !(454. ..=466.).contains(&f) {
        return Ok(None);
    }
    let rows = track.rows();
    let copy = |r: &Row| Row {
        f: r.f,
        owner: r.owner,
        rigid: r.rigid,
        joints: r.joints,
    };
    let next = rows.partition_point(|x| f64::from(x.f) < f);
    let up = rows.get(next).ok_or(Guard::Clock)?;
    if f64::from(up.f) == f {
        return (up.owner == owner)
            .then(|| Some(copy(up)))
            .ok_or(Guard::Clock);
    }
    let low = rows
        .get(next.checked_sub(1).ok_or(Guard::Clock)?)
        .ok_or(Guard::Clock)?;
    let dt = f64::from(up.f) - f64::from(low.f);
    // Only the last representable predecessor may be held for a fraction of
    // one f32 ULP, using the existing authoritative f64 owner. No crossfade
    // from the next skeleton and no generic extrapolation.
    if low.owner == owner && up.owner != owner && dt <= 0.000031 && matches!(up.f, 253. | 460.) {
        return Ok(Some(copy(low)));
    }
    if low.owner != owner || up.owner != owner || !(0. ..=0.25).contains(&dt) || dt == 0. {
        return Err(Guard::Clock);
    }
    let t = (f - f64::from(low.f)) / dt;
    let face = rigid(blend(low.rigid, up.rigid, t)).ok_or(Guard::Geometry)?;
    let joints = std::array::from_fn(|i| blend(low.joints[i], up.joints[i], t));
    if joints.iter().any(|m| !m.valid(false)) {
        return Err(Guard::Geometry);
    }
    Ok(Some(Row {
        f: f as f32,
        owner,
        rigid: face,
        joints,
    }))
}

impl Candidate<'_> {
    pub fn mount_allowed(&self) -> bool {
        false
    }

    pub fn stage(&self, body: &BodyFrame, face: &Face<'_>) -> Result<Action, Guard> {
        if self.verified_cohort != body.key.cohort || !body.key.valid() || face.key != body.key {
            return Err(Guard::Stamp);
        }
        if !body.one_frame_anchor || !body.compatible_body_live {
            return Err(Guard::Incomplete);
        }
        let row = match body.clock.recorded()? {
            Some((f, owner)) => match local_target(self.track, f, owner)? {
                Some(r) => r,
                None if owner == Owner::Worn => return Err(Guard::Incomplete),
                None => return Ok(Action::KeepExisting),
            },
            // No approved moving native source-head producer yet. A cut row
            // (especially f253) is not an acceptable substitute.
            None => return Err(Guard::Incomplete),
        };
        let mut occupied = BTreeSet::new();
        for &guid in &face.guide_entities {
            if guid == 0 || guid == face.key.actor_root || !occupied.insert(guid) {
                return Err(Guard::FaceLayout);
            }
        }
        let mut ds = Vec::with_capacity(face.shapes.len());
        for d in face.shapes {
            if d.entity == 0
                || d.entity == face.key.actor_root
                || !occupied.insert(d.entity)
                || d.position_origin == PositionOrigin::Unknown
                || !d.visible
                || d.actual_ordered_layout == [0; 32]
                || d.actual_ordered_layout != d.source_ordered_layout
            {
                return Err(Guard::FaceLayout);
            }
            ds.push(FaceDraw {
                name: d.draw.name,
                vertices: d.draw.vertices,
                joint_names: d.draw.joint_names,
            });
        }
        let map: StockBinding = stock_bind_plan(&ds, &face.weighted_binding)?;
        let WorldTargets {
            rigid_head_target,
            original_skin_joint_targets,
        } = row.targets(body.world, body.basis, &map)?;
        if face.shapes[map.weighted_draw].rigid_global.is_some() {
            return Err(Guard::FaceLayout);
        }
        let rebased_guides = face
            .skin
            .adapt_guides(row.owner, original_skin_joint_targets)?;
        // Rigid correction must preserve any existing actor scale. Unlike the
        // weighted targets the oral/eye draws retain their live local animation.
        if !uniform_axes(face.head_transform) || !uniform_axes(rigid_head_target) {
            return Err(Guard::Geometry);
        }
        let from = rigid(face.head_transform).ok_or(Guard::Geometry)?;
        let to = rigid(rigid_head_target).ok_or(Guard::Geometry)?;
        let distance = (0..3)
            .map(|i| (from.0[i][3] - to.0[i][3]).powi(2))
            .sum::<f32>();
        if distance > 24. * 24. {
            return Err(Guard::Geometry);
        }
        let delta = to.then_local(transpose_inverse_rigid(from));
        let mut rigid_globals = [(0, delta); 6];
        for (i, rigid_global) in rigid_globals.iter_mut().enumerate() {
            let original = face.shapes[map.rigid_draws[i]]
                .rigid_global
                .ok_or(Guard::FaceLayout)?;
            if !original.valid_world() {
                return Err(Guard::Geometry);
            }
            let moved = delta.then_local(original);
            if !moved.valid_world() {
                return Err(Guard::Geometry);
            }
            *rigid_global = (face.shapes[map.rigid_draws[i]].entity, moved);
        }
        Ok(Action::Stage(Plan {
            key: body.key,
            weighted_draw: face.shapes[map.weighted_draw].entity,
            guide_globals: std::array::from_fn(|i| (face.guide_entities[i], rebased_guides[i])),
            rigid_globals,
        }))
    }
}
