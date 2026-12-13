//! Non-mountable WornNative -> Exit visual capture/bridge prototype.
//! This module does not register a Bevy system and cannot change a live face.
use super::f4paport_head_phase_source_qa::{blend, inverse_affine, local_target, rigid};
use super::f4paport_head_source_qa::{AffineRows, InhibitedProxyTrack, Owner, Row};

pub const SCHEMA: &str = "f4paport.fit-worn-head-handoff-qa/v1";
const SETTLE_DONE: f32 = 0.23;
const EXIT_READY: f32 = SETTLE_DONE + 0.05; // Clock::exit_settled
const RELEASE_FRAME: f64 = 462.; // finish before the sampled collar encounter
const SETTLED_NEAR: f32 = 0.010;
const MAX_INITIAL_CORRECTION: f32 = 0.20; // QA eligibility only, not a collision certificate
const MAX_FRAME_DELTA: f32 = 0.18;
const MAX_SAMPLE_INTERVAL: f64 = 0.045;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub cohort: [u8; 32],
    /// Stable final appearance, including face layout, morph/look revision,
    /// six role identities and authorized tint/texture identity, NOT ECS IDs.
    pub appearance: [u8; 32],
    pub pawn: u32,
    pub furniture: u32,
}
impl Identity {
    fn valid(self) -> bool {
        self.pawn == 0x14
            && self.furniture != 0
            && self.cohort != [0; 32]
            && self.appearance != [0; 32]
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub identity: Identity,
    pub serial: u32,     // PlayerUse.serial
    pub generation: u64, // propagation / rendered snapshot generation
    pub actor_root: u64, // ECS entity including its generation
}
impl Stamp {
    fn valid(self) -> bool {
        self.identity.valid() && self.generation != 0 && self.actor_root != 0
    }
}

#[derive(Clone, Copy)]
pub struct Pose {
    pub face: AffineRows,
    pub source_joint_targets: [AffineRows; 5],
}
impl Pose {
    fn valid(self, world: bool) -> bool {
        (if world {
            self.face.valid_world()
        } else {
            self.face.valid(true)
        }) && self.source_joint_targets.into_iter().all(|v| {
            if world {
                v.valid_world()
            } else {
                v.valid(false)
            }
        })
    }
    fn in_basis(self, aff: AffineRows) -> Self {
        Self {
            face: aff.then_local(self.face),
            source_joint_targets: self.source_joint_targets.map(|x| aff.then_local(x)),
        }
    }
    fn max_delta(self, next: Self) -> f32 {
        let diff = |a: AffineRows, b: AffineRows| {
            [[0., 0., 0.], [8., 0., 0.], [0., 8., 0.], [0., 0., 8.]]
                .into_iter()
                .map(|v| {
                    a.point(v)
                        .into_iter()
                        .zip(b.point(v))
                        .map(|(x, y)| (x - y) * (x - y))
                        .sum::<f32>()
                        .sqrt()
                })
                .fold(0., f32::max)
        };
        self.source_joint_targets
            .into_iter()
            .zip(next.source_joint_targets)
            .map(|(a, b)| diff(a, b))
            .fold(diff(self.face, next.face), f32::max)
    }
    fn correction_from(self, base: Self) -> Option<Self> {
        let face = self.face.then_local(inverse_affine(base.face)?);
        let mut js = [face; 5];
        for (i, slot) in js.iter_mut().enumerate() {
            *slot = self.source_joint_targets[i]
                .then_local(inverse_affine(base.source_joint_targets[i])?);
        }
        let corr = Self {
            face,
            source_joint_targets: js,
        };
        corr.valid(false).then_some(corr)
    }
    fn on_moving_source(self, base: Self, fade: f64) -> Option<Self> {
        let face = rigid(blend(self.face, IDENTITY, fade))?.then_local(base.face);
        let joints = std::array::from_fn(|i| {
            blend(self.source_joint_targets[i], IDENTITY, fade)
                .then_local(base.source_joint_targets[i])
        });
        let n = Self {
            face,
            source_joint_targets: joints,
        };
        n.valid(false).then_some(n)
    }
}
impl From<Row> for Pose {
    fn from(row: Row) -> Self {
        Self {
            face: row.rigid,
            source_joint_targets: row.joints,
        }
    }
}

pub struct NativeFace {
    pub stamp: Stamp,
    pub monotonic_seconds: f64,
    pub settle_seconds_used_to_pose: f32,
    pub settle_seconds_after_pose: f32,
    pub world_from_frame: AffineRows,
    pub source_model_basis: AffineRows,
    /// Final propagated visible face matrix and skin-guide transforms. Stock
    /// inverse binds and *actual in-use* inverse binds must match the layout.
    pub rendered_rigid_face: AffineRows,
    pub rendered_guides_world: [AffineRows; 5],
    pub inverse_binds_original: [AffineRows; 5],
    pub inverse_binds_in_use: [AffineRows; 5],
    pub exact_worn_native_and_verified_face: bool,
    pub verified_single_frame: bool,
}
#[derive(Clone, Copy)]
struct Held {
    stamp: Stamp,
    monotonic_seconds: f64,
    source_model_basis: AffineRows,
    prefix: AffineRows,
    pose: Pose,
    completed_wait: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Identity,
    Temporal,
    Geometry,
    NotReady,
    Wire,
}

#[derive(Default)]
pub struct NativeCapture {
    latest: Option<Held>,
    stable: bool,
}
impl NativeCapture {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    /// Place after Propagate and fit, before presentation/visibility stage;
    /// supply only actual terminal WornNative exit-settle draws, not a cached KF.
    pub fn observe(&mut self, x: NativeFace) -> Result<(), Error> {
        let last = self.latest.take();
        self.stable = false;
        if !x.stamp.valid() || !x.exact_worn_native_and_verified_face || !x.verified_single_frame {
            return Err(Error::Identity);
        }
        let advance = x.settle_seconds_after_pose - x.settle_seconds_used_to_pose;
        if !x.monotonic_seconds.is_finite()
            || !x.settle_seconds_used_to_pose.is_finite()
            || !(0.0..=MAX_SAMPLE_INTERVAL as f32).contains(&advance)
            || advance <= 0.
            || !(SETTLE_DONE..=EXIT_READY + MAX_SAMPLE_INTERVAL as f32)
                .contains(&x.settle_seconds_used_to_pose)
        {
            return Err(Error::Temporal);
        }
        if !x.world_from_frame.valid_world()
            || !x.source_model_basis.valid(false)
            || !x.rendered_rigid_face.valid_world()
        {
            return Err(Error::Geometry);
        }
        let prefix = x.world_from_frame.then_local(x.source_model_basis);
        // Invert after stripping the unbounded world-frame translation. Do not
        // use the live actor/capsule root as a coordinate system.
        let inv = invert_frame(prefix)?;
        let face = inv.then_local(x.rendered_rigid_face);
        if !face.valid(true) {
            return Err(Error::Geometry);
        }
        let mut guides = [face; 5];
        for (i, guide) in guides.iter_mut().enumerate() {
            let ib0_inv = inverse_affine(x.inverse_binds_original[i]).ok_or(Error::Geometry)?;
            let actual = x.inverse_binds_in_use[i];
            if !actual.valid(false) || !x.rendered_guides_world[i].valid_world() {
                return Err(Error::Geometry);
            }
            // G_rendered * IB_live == G_source * IB_stock.
            *guide = inv
                .then_local(x.rendered_guides_world[i])
                .then_local(actual)
                .then_local(ib0_inv);
        }
        let pose = Pose {
            face,
            source_joint_targets: guides,
        };
        if !pose.valid(false) {
            return Err(Error::Geometry);
        }
        let too_far = last.is_some_and(|old| old.pose.max_delta(pose) > SETTLED_NEAR);
        let consecutive = last.is_some_and(|p| {
            let until = x.monotonic_seconds - p.monotonic_seconds;
            p.stamp.identity == x.stamp.identity
                && p.stamp.serial == x.stamp.serial
                && p.stamp.actor_root == x.stamp.actor_root
                && p.stamp.generation.checked_add(1) == Some(x.stamp.generation)
                && matrix_delta(x.source_model_basis, p.source_model_basis) <= 0.00001
                && (0.0..=MAX_SAMPLE_INTERVAL).contains(&until)
                && until > 0.
        });
        self.latest = Some(Held {
            stamp: x.stamp,
            monotonic_seconds: x.monotonic_seconds,
            source_model_basis: x.source_model_basis,
            prefix,
            pose,
            completed_wait: x.settle_seconds_after_pose >= EXIT_READY,
        });
        self.stable = consecutive && !too_far;
        Ok(())
    }
    /// One-use capture: abort/stale input is never carried into another use.
    pub fn begin<'a>(
        &mut self,
        edge: ExitEdge,
        track: &'a InhibitedProxyTrack,
    ) -> Result<ExitBridge<'a>, Error> {
        let held = self.latest.take();
        let stable = std::mem::take(&mut self.stable);
        let h = held
            .filter(|v| stable && v.completed_wait)
            .ok_or(Error::NotReady)?;
        if !edge.current.valid()
            || edge.current.identity != h.stamp.identity
            || edge.actual_departing_worn_root != h.stamp.actor_root
            || edge.current.actor_root == h.stamp.actor_root
            || h.stamp.serial.checked_add(1) != Some(edge.current.serial)
            || h.stamp.generation.checked_add(1) != Some(edge.current.generation)
            || !edge.confirmed_begin_leaving
            || matrix_delta(edge.source_model_basis, h.source_model_basis) > 0.00001
        {
            return Err(Error::Identity);
        }
        let age = edge.monotonic_seconds - h.monotonic_seconds;
        if edge.exit_seconds != 0. || !age.is_finite() || age <= 0. || age > MAX_SAMPLE_INTERVAL {
            return Err(Error::Temporal);
        }
        let target_prefix = edge.world_from_frame.then_local(edge.source_model_basis);
        let inv = invert_frame(target_prefix)?;
        let to_local = inv.then_local(h.prefix);
        if !to_local.valid(true)
            || matrix_delta(to_local, IDENTITY) > MAX_FRAME_DELTA
            || [to_local.0[0][3], to_local.0[1][3], to_local.0[2][3]]
                .iter()
                .map(|x| x * x)
                .sum::<f32>()
                .sqrt()
                > MAX_FRAME_DELTA
        {
            return Err(Error::Geometry);
        }
        // At f460 place the entire anatomical role group exactly where last
        // visible, accounting for the actual same-ref armor movement.
        let from = h.pose.in_basis(to_local);
        let start = local_target(track, 460., Owner::Exit)
            .map_err(|_| Error::Wire)?
            .ok_or(Error::Wire)?
            .into();
        if !from.valid(false) || from.max_delta(start) > MAX_INITIAL_CORRECTION {
            return Err(Error::Geometry);
        }
        let correction = from.correction_from(start).ok_or(Error::Geometry)?;
        Ok(ExitBridge {
            track,
            stamp: edge.current,
            source_model_basis: edge.source_model_basis,
            from,
            correction,
            last_generation: edge.current.generation,
            last_f: 460.,
            disabled: false,
        })
    }
}
pub struct ExitEdge {
    pub current: Stamp,
    pub actual_departing_worn_root: u64,
    pub monotonic_seconds: f64,
    pub exit_seconds: f32,
    pub world_from_frame: AffineRows,
    pub source_model_basis: AffineRows,
    pub confirmed_begin_leaving: bool,
}
pub struct ExitBridge<'a> {
    track: &'a InhibitedProxyTrack,
    stamp: Stamp,
    source_model_basis: AffineRows,
    from: Pose,
    correction: Pose,
    last_generation: u64,
    last_f: f64,
    disabled: bool,
}
impl ExitBridge<'_> {
    pub fn mount_allowed(&self) -> bool {
        false
    }
    pub fn sample(
        &mut self,
        stamp: Stamp,
        elapsed: f32,
        source_model_basis: AffineRows,
    ) -> Result<Option<Pose>, Error> {
        if self.disabled {
            return Ok(None);
        }
        let result = self.sample_valid(stamp, elapsed, source_model_basis);
        if !matches!(&result, Ok(Some(_))) {
            self.disabled = true;
        }
        result
    }
    fn sample_valid(
        &mut self,
        stamp: Stamp,
        elapsed: f32,
        source_model_basis: AffineRows,
    ) -> Result<Option<Pose>, Error> {
        if !stamp.valid()
            || stamp.actor_root != self.stamp.actor_root
            || stamp.serial != self.stamp.serial
            || stamp.identity != self.stamp.identity
            || matrix_delta(source_model_basis, self.source_model_basis) > 0.00001
        {
            return Err(Error::Identity);
        }
        if !(0. ..4.).contains(&elapsed) {
            return Err(Error::Temporal);
        }
        let f = 460. + 30. * f64::from(elapsed);
        if f < self.last_f
            || (stamp.generation == self.last_generation && f != self.last_f)
            || !(stamp.generation == self.last_generation
                || self.last_generation.checked_add(1) == Some(stamp.generation))
        {
            return Err(Error::Temporal);
        }
        self.last_generation = stamp.generation;
        self.last_f = f;
        if f >= RELEASE_FRAME {
            return Ok(None);
        }
        if f == 460. {
            return Ok(Some(self.from));
        }
        let to: Pose = local_target(self.track, f, Owner::Exit)
            .map_err(|_| Error::Wire)?
            .ok_or(Error::Wire)?
            .into();
        let t = (f - 460.) / (RELEASE_FRAME - 460.);
        // Fade only the measured correction, not the original movement.
        // Holding the captured pose and cross-blending slowed and then
        // accelerated the unmodified early exit; never do that here.
        self.correction
            .on_moving_source(to, t * t * (3. - 2. * t))
            .map(Some)
            .ok_or(Error::Geometry)
    }
}
fn matrix_delta(a: AffineRows, b: AffineRows) -> f32 {
    a.0.into_iter()
        .flatten()
        .zip(b.0.into_iter().flatten())
        .map(|(x, y)| {
            if !x.is_finite() || !y.is_finite() {
                f32::INFINITY
            } else {
                (x - y).abs()
            }
        })
        .fold(0., f32::max)
}
const IDENTITY: AffineRows = AffineRows([[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]]);
fn invert_frame(a: AffineRows) -> Result<AffineRows, Error> {
    if !a.valid_world() {
        return Err(Error::Geometry);
    }
    let mut axes = a;
    for v in &mut axes.0 {
        v[3] = 0.;
    }
    let mut z = inverse_affine(axes).ok_or(Error::Geometry)?;
    for r in &mut z.0 {
        r[3] = -(0..3).map(|i| r[i] * a.0[i][3]).sum::<f32>();
    }
    z.valid_world().then_some(z).ok_or(Error::Geometry)
}
