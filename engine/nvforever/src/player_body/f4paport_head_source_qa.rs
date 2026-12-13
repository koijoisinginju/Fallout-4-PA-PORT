//! Inhibited source-head QA consumer. Not registered as a runtime system.
use std::fmt;

const MAGIC: &[u8; 8] = b"F4PHQA1\0";
const N: usize = 104;
const WIDTH: usize = 6;
const STRIDE: usize = 8 + WIDTH * 12 * 4;
pub const WIRE_BYTES: usize = 12 + N * STRIDE;
pub const STOCK_HEAD_NIF_SHA: &str =
    "b48c4ad89a78ec4819983e80d833c13f4ffe9ded3a2b13887ee371b385a05d97";
const ROSTER: [(&str, usize); 7] = [
    ("HeadMale", 1211),
    ("EyeLeftHuman:0", 49),
    ("EyeRightHuman:0", 49),
    ("MouthHuman:0", 27),
    ("TeethLowerHuman:0", 14),
    ("TeethUpperHuman:0", 14),
    ("TongueHuman:0", 27),
];
pub const JOINTS: [&str; 5] = [
    "Bip01 Spine2",
    "Bip01 L Clavicle",
    "Bip01 Neck1",
    "Bip01 Head",
    "Bip01 R Clavicle",
];

#[derive(Debug, PartialEq, Eq)]
pub enum Rejected {
    Header,
    Evidence,
    Clock,
    Owner,
    Affine,
    StockRoster,
    StockBinding,
    UnsupportedTime,
}
impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Rejected {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Entry = 0,
    Worn = 1,
    Exit = 2,
}
impl Owner {
    fn for_frame(frame: f32) -> Self {
        if frame < 253. {
            Self::Entry
        } else if frame < 460. {
            Self::Worn
        } else {
            Self::Exit
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AffineRows(pub [[f32; 4]; 3]);

impl AffineRows {
    pub(super) fn valid(self, rigid: bool) -> bool {
        if self.0.iter().flatten().any(|v| !v.is_finite()) {
            return false;
        }
        let a = self.0.map(|r| r.map(f64::from));
        let q = |i: usize, j: usize| a[i][j];
        let det = q(0, 0) * (q(1, 1) * q(2, 2) - q(2, 1) * q(1, 2))
            - q(0, 1) * (q(1, 0) * q(2, 2) - q(2, 0) * q(1, 2))
            + q(0, 2) * (q(1, 0) * q(2, 1) - q(2, 0) * q(1, 1));
        if det <= 0. || a.iter().map(|r| r[3] * r[3]).sum::<f64>() >= 256.0f64.powi(2) {
            return false;
        }
        let gram: [[f64; 3]; 3] =
            std::array::from_fn(|i| std::array::from_fn(|j| a.iter().map(|r| r[i] * r[j]).sum()));
        let eye = |i, j| if i == j { 1. } else { 0. };
        if rigid {
            return (0..3).all(|i| (0..3).all(|j| (gram[i][j] - eye(i, j)).abs() < 0.000015));
        }
        // Sylvester's criterion on symmetric A^T A: eigenvalues strictly in
        // (.8^2,1.2^2). Equivalent to the writer's singular-value interval.
        let pd = |m: [[f64; 3]; 3]| {
            let [a, b, c] = m[0];
            let d = m[1][1];
            let e = m[1][2];
            let f = m[2][2];
            a > 0.
                && a * d - b * b > 0.
                && a * (d * f - e * e) - b * (b * f - c * e) + c * (b * e - c * d) > 0.
        };
        pd(std::array::from_fn(|i| {
            std::array::from_fn(|j| gram[i][j] - 0.64 * eye(i, j))
        })) && pd(std::array::from_fn(|i| {
            std::array::from_fn(|j| 1.44 * eye(i, j) - gram[i][j])
        }))
    }

    pub fn then_local(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                self.0[i][0] * rhs.0[0][j]
                    + self.0[i][1] * rhs.0[1][j]
                    + self.0[i][2] * rhs.0[2][j]
                    + if j == 3 { self.0[i][3] } else { 0. }
            })
        }))
    }

    pub fn point(self, p: [f32; 3]) -> [f32; 3] {
        self.0
            .map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
    }

    pub(super) fn valid_world(self) -> bool {
        let mut locals = self;
        for v in &mut locals.0 {
            v[3] = 0.;
        }
        self.0.iter().flatten().all(|v| v.is_finite()) && locals.valid(false)
    }
}

fn digest_shaped(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}

/// QA inputs from an independently verified authority. This decoder is not a
/// signature verifier or an installer. Neither private proof nor wire is bundled.
pub struct WireEvidence<'a> {
    pub actual_wire_digest: &'a str,
    pub expected_wire_digest: &'a str,
    pub actual_verified_proof_digest: &'a str,
    pub expected_proof_digest: &'a str,
    pub verified_stock_nif_digest: &'a str,
    pub verified_slot_order: &'a [&'a str],
}

#[derive(Debug)]
pub struct Row {
    pub f: f32,
    pub owner: Owner,
    pub rigid: AffineRows,
    pub joints: [AffineRows; 5],
}

pub struct InhibitedProxyTrack(Vec<Row>);
fn times() -> Vec<f32> {
    let mut t = (0..49)
        .map(|i| 247. + i as f32 / 4.)
        .chain((0..49).map(|i| 454. + i as f32 / 4.))
        .collect::<Vec<_>>();
    for b in [253.0f32, 460.0] {
        t.extend([b - 1. / 64., f32::from_bits(b.to_bits() - 1), b + 1. / 64.]);
    }
    t.sort_by(f32::total_cmp);
    t
}

impl InhibitedProxyTrack {
    pub fn decode(bytes: &[u8], proof: &WireEvidence<'_>) -> Result<Self, Rejected> {

        Self::decode_version(bytes,proof,MAGIC)
    }
    /// Source-only input has a distinct wire version and provenance namespace.
    /// Never promote the historical F4PHQA1 envelope through this entry.
    pub fn decode_source(bytes: &[u8], proof: &WireEvidence<'_>) -> Result<Self, Rejected> {
        if bytes.len()==WIRE_BYTES+52 && bytes.starts_with(b"F4PHSR2\0"){
            // The shared inspector validated the exact tail and all bytes.
            return Self::decode_version(&bytes[..WIRE_BYTES],proof,b"F4PHSR2\0");
        }
        Self::decode_version(bytes,proof,b"F4PHSR1\0")
    }
    fn decode_version(bytes: &[u8], proof: &WireEvidence<'_>, magic:&[u8;8]) -> Result<Self, Rejected> {
        if !digest_shaped(proof.actual_wire_digest)
            || proof.actual_wire_digest != proof.expected_wire_digest
            || !digest_shaped(proof.actual_verified_proof_digest)
            || proof.actual_verified_proof_digest != proof.expected_proof_digest
            || proof.verified_stock_nif_digest != STOCK_HEAD_NIF_SHA
            || proof.verified_slot_order.len() != WIDTH
            || proof.verified_slot_order[0] != "rigid_face"
            || proof.verified_slot_order[1..] != JOINTS
        {
            return Err(Rejected::Evidence);
        }
        if bytes.len() != WIRE_BYTES
            || &bytes[..8] != magic
            || bytes[8..10] != 1u16.to_le_bytes()
            || bytes[10..12] != (N as u16).to_le_bytes()
        {
            return Err(Rejected::Header);
        }
        let read = |r: &[u8], at: usize| f32::from_le_bytes(r[at..at + 4].try_into().unwrap());
        let mut rows = Vec::with_capacity(N);
        for (r, want) in bytes[12..].chunks_exact(STRIDE).zip(times()) {
            let f = read(r, 4);
            if f.to_bits() != want.to_bits() {
                return Err(Rejected::Clock);
            }
            let owner = Owner::for_frame(f);
            if r[0] != owner as u8 || r[1..4] != [0; 3] {
                return Err(Rejected::Owner);
            }
            let tf = |k| {
                AffineRows(std::array::from_fn(|i| {
                    std::array::from_fn(|j| read(r, 8 + k * 48 + i * 16 + j * 4))
                }))
            };
            let rigid = tf(0);
            let joints = std::array::from_fn(|i| tf(i + 1));
            if !rigid.valid(true) || joints.iter().any(|j| !j.valid(false)) {
                return Err(Rejected::Affine);
            }
            rows.push(Row {
                f,
                owner,
                rigid,
                joints,
            });
        }
        Ok(Self(rows))
    }

    pub fn rows(&self) -> &[Row] {
        &self.0
    }

    /// Only verified sample keys are available in this inhibited track.
    /// No phase guesses, interpolation, long hold, or wrapping.
    pub fn row(&self, frame: f32, owner: Owner) -> Result<&Row, Rejected> {
        let i = self
            .0
            .binary_search_by(|x| x.f.total_cmp(&frame))
            .map_err(|_| Rejected::UnsupportedTime)?;
        let r = &self.0[i];
        if r.owner != owner {
            return Err(Rejected::Owner);
        }
        Ok(r)
    }

    pub fn mount_allowed(&self) -> bool {
        false
    }
}

/// Actual live proof must independently establish exact supported head vertex
/// identity, order, weights and inverse binds (not merely original NIF filename).
/// This fixture adapter remains separate from the mutable actor path.
pub struct HeadBinding<'a> {
    pub expected_layout_digest: &'a str,
    pub verified_current_layout_digest: &'a str,
    pub exact_supported_face_geometry: bool,
}
pub struct FaceDraw<'a> {
    pub name: &'a str,
    pub vertices: usize,
    pub joint_names: &'a [&'a str],
}

pub struct StockBinding {
    pub skin_wire_slots: [usize; 5], // Order of actual existing inverse-bind slots.
    pub weighted_draw: usize,
    pub rigid_draws: [usize; 6],
}

pub fn stock_bind_plan(
    draws: &[FaceDraw<'_>],
    proof: &HeadBinding<'_>,
) -> Result<StockBinding, Rejected> {
    if !proof.exact_supported_face_geometry
        || !digest_shaped(proof.expected_layout_digest)
        || proof.expected_layout_digest != proof.verified_current_layout_digest
    {
        return Err(Rejected::StockBinding);
    }
    if draws.len() != ROSTER.len() {
        return Err(Rejected::StockRoster);
    }
    let mut order = [usize::MAX; ROSTER.len()];
    for (i, d) in draws.iter().enumerate() {
        let k = ROSTER
            .iter()
            .position(|&(name, n)| name.eq_ignore_ascii_case(d.name) && n == d.vertices)
            .ok_or(Rejected::StockRoster)?;
        if order[k] != usize::MAX || (k != 0 && !d.joint_names.is_empty()) {
            return Err(Rejected::StockRoster);
        }
        order[k] = i;
    }
    let j = draws[order[0]].joint_names;
    if j.len() != JOINTS.len() {
        return Err(Rejected::StockBinding);
    }
    let mut map = [usize::MAX; 5];
    for (k, n) in j.iter().enumerate() {
        map[k] = JOINTS
            .iter()
            .position(|c| *c == *n)
            .ok_or(Rejected::StockBinding)?;
        if map[..k].contains(&map[k]) {
            return Err(Rejected::StockBinding);
        }
    }
    Ok(StockBinding {
        skin_wire_slots: map,
        weighted_draw: order[0],
        rigid_draws: order[1..].try_into().unwrap(),
    })
}

pub struct WorldTargets {
    pub rigid_head_target: AffineRows,
    pub original_skin_joint_targets: [AffineRows; 5],
}

impl Row {
    /// Same order as the existing ABI3 mount: frame-world times model basis,
    /// exactly once. Keep the live mesh, materials, vertex weights and inverse
    /// binds. These are joint targets, not final per-vertex skin matrices.
    /// Rigid draws still require a delta from the current live head transform.
    pub fn targets(
        &self,
        frame_world: AffineRows,
        model_basis: AffineRows,
        map: &StockBinding,
    ) -> Result<WorldTargets, Rejected> {
        if !frame_world.valid_world() || !model_basis.valid(false) {
            return Err(Rejected::Affine);
        }
        let in_frame = frame_world.then_local(model_basis);
        let rigid_head_target = in_frame.then_local(self.rigid);
        let mut original_skin_joint_targets = [rigid_head_target; 5];
        for (i, k) in map.skin_wire_slots.into_iter().enumerate() {
            original_skin_joint_targets[i] =
                in_frame.then_local(*self.joints.get(k).ok_or(Rejected::StockBinding)?);
        }
        if !rigid_head_target.valid_world()
            || original_skin_joint_targets.iter().any(|t| !t.valid_world())
        {
            return Err(Rejected::Affine);
        }
        Ok(WorldTargets {
            rigid_head_target,
            original_skin_joint_targets,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const AFF: AffineRows = AffineRows([[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]]);
    fn wire() -> Vec<u8> {
        let mut b = vec![];
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&(N as u16).to_le_bytes());
        for f in times() {
            b.extend([Owner::for_frame(f) as u8, 0, 0, 0]);
            b.extend_from_slice(&f.to_le_bytes());
            for _ in 0..WIDTH {
                for p in AFF.0.into_iter().flatten() {
                    b.extend_from_slice(&p.to_le_bytes());
                }
            }
        }
        b
    }
    fn sig() -> [&'static str; 6] {
        [
            "rigid_face",
            JOINTS[0],
            JOINTS[1],
            JOINTS[2],
            JOINTS[3],
            JOINTS[4],
        ]
    }
    const SHA: &str = "9c56bf84824460f03ddc46c7e1744ad911d545d74c5a6ce2720a3d0ce48516ca";
    fn evidence<'a>(slots: &'a [&'static str]) -> WireEvidence<'a> {
        WireEvidence {
            actual_wire_digest: SHA,
            expected_wire_digest: SHA,
            actual_verified_proof_digest: SHA,
            expected_proof_digest: SHA,
            verified_stock_nif_digest: STOCK_HEAD_NIF_SHA,
            verified_slot_order: slots,
        }
    }

    #[test]
    fn production_source_header_never_accepts_old_qa_envelope() {
        let b = wire(); let slots = sig(); let p = evidence(&slots);
        assert!(matches!(InhibitedProxyTrack::decode_source(&b,&p),Err(Rejected::Header)));
    }
    #[test]
    fn all_cut_keys_are_exact_and_never_mount() {
        let b = wire();
        let slots = sig();
        let p = evidence(&slots);
        let track = InhibitedProxyTrack::decode(&b, &p).unwrap();
        assert_eq!(track.rows().len(), 104);
        assert!(!track.mount_allowed());
        for (b, o, next) in [
            (253.0f32, Owner::Entry, Owner::Worn),
            (460.0, Owner::Worn, Owner::Exit),
        ] {
            let before = f32::from_bits(b.to_bits() - 1);
            assert!(track.row(before, o).is_ok() && track.row(b, next).is_ok());
            assert_eq!(track.row(before, next).unwrap_err(), Rejected::Owner);
        }
        assert_eq!(
            track.row(251.123, Owner::Entry).unwrap_err(),
            Rejected::UnsupportedTime
        );
        assert_eq!(
            track.row(315., Owner::Worn).unwrap_err(),
            Rejected::UnsupportedTime
        );
    }
    #[test]
    fn rejects_rehashed_foreign_clock_phase_and_transform() {
        let b = wire();
        let slots = sig();
        let p = evidence(&slots);
        for (at, bytes) in [
            (12, vec![2]),
            (13, vec![1]),
            (16, 299f32.to_le_bytes().to_vec()),
            (20, f32::NAN.to_le_bytes().to_vec()),
            (20, (-1f32).to_le_bytes().to_vec()),
            (20, 1.001f32.to_le_bytes().to_vec()),
            (68, 1.3f32.to_le_bytes().to_vec()),
        ] {
            let mut bad = b.clone();
            bad[at..at + bytes.len()].copy_from_slice(&bytes);
            assert!(
                InhibitedProxyTrack::decode(&bad, &p).is_err(),
                "{at}: {bytes:?}"
            );
        }
        assert!(InhibitedProxyTrack::decode(&b[..b.len() - 1], &p).is_err());
        let mut bad = sig();
        bad.swap(2, 4);
        let p = evidence(&bad);
        assert!(InhibitedProxyTrack::decode(&b, &p).is_err());
    }
    #[test]
    fn complete_confirmed_stock_draw_group_or_no_edit() {
        let swap = [JOINTS[3], JOINTS[4], JOINTS[0], JOINTS[2], JOINTS[1]];
        let verified = HeadBinding {
            expected_layout_digest: SHA,
            verified_current_layout_digest: SHA,
            exact_supported_face_geometry: true,
        };
        let mut parts = ROSTER.map(|(n, k)| FaceDraw {
            name: n,
            vertices: k,
            joint_names: &[],
        });
        parts[0].joint_names = &swap;
        parts.swap(0, 3);
        let p = stock_bind_plan(&parts, &verified).unwrap();
        assert_eq!(p.skin_wire_slots, [3, 4, 0, 2, 1]);
        assert_eq!(p.weighted_draw, 3);
        assert_eq!(p.rigid_draws, [1, 2, 0, 4, 5, 6]);
        let mut unsupported = verified;
        unsupported.exact_supported_face_geometry = false;
        assert!(stock_bind_plan(&parts, &unsupported).is_err());
        unsupported.exact_supported_face_geometry = true;
        parts[4].name = "HairSomething";
        assert!(stock_bind_plan(&parts, &unsupported).is_err());
    }
}
