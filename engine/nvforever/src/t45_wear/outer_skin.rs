//! Native worn outer panels. The two leg islands follow the verified calf and pelvis references.
use super::panel_fit::fit;
use bevy::prelude::*;
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
pub(super) struct Outer {
    schema: u32,
    pub(super) shapes: HashMap<String, Shape>,
}
#[derive(Deserialize)]
pub(super) struct Shape {
    pub(super) bind: Vec<[f32; 3]>,
    bones: Vec<String>,
    inverse: Vec<[[f32; 4]; 4]>,
    weights: Vec<Vec<(usize, f32)>>,
    #[serde(default)]
    hip_indices: Vec<usize>,
    #[serde(default)]
    plate: Vec<usize>,
    #[serde(default)]
    thigh: Vec<f32>,
    #[serde(default)]
    calf: Vec<usize>,
    #[serde(default)]
    knee: Vec<f32>,
    #[serde(default)]
    closed: Vec<[f32; 3]>,
    #[serde(default)]
    cap_reference: Vec<[f32; 3]>,
}

const BODY: &str = "PA_T45_Body:0";
const LEFT: &str = "PA_T45_LLeg:2";
const RIGHT: &str = "PA_T45_RLeg:2";

fn finite(positions: &[[f32; 3]]) -> bool {
    positions.iter().all(|p| Vec3::from_array(*p).is_finite())
}
fn ids(i: &[usize], capacity: usize) -> bool {
    i.len() >= 3 && i.iter().all(|&j| j < capacity)
}
fn masks(m: &[f32], capacity: usize) -> bool {
    m.len() == capacity && m.iter().all(|v| (0.0..=1.0).contains(v))
}

impl Outer {
    pub(super) fn valid(&self) -> bool {
        self.schema == 1
            && self.shapes.len() == 8
            && [BODY, LEFT, RIGHT]
                .iter()
                .all(|n| self.shapes.contains_key(*n))
            && self.shapes.iter().all(|(n, s)| {
                let len = s.bind.len();
                let count = s.bones.len();
                (3..=65535).contains(&len)
                    && (1..=256).contains(&count)
                    && finite(&s.bind)
                    && s.inverse.len() == count
                    && s.inverse
                        .iter()
                        .all(|m| super::inner_skin::matrix(m).is_finite())
                    && s.weights.len() == len
                    && s.weights.iter().all(|w| {
                        !w.is_empty()
                            && w.len() <= 4
                            && w.iter().all(|(i, v)| *i < count && (0.0..=1.0).contains(v))
                            && (w.iter().map(|(_, x)| *x).sum::<f32>() - 1.0).abs() < 0.0001
                    })
                    && match n.as_str() {
                        BODY => {
                            s.closed.len() == len && finite(&s.closed) && ids(&s.hip_indices, len)
                        }
                        LEFT | RIGHT => {
                            s.closed.len() == len
                                && finite(&s.closed)
                                && s.cap_reference.len() == len
                                && finite(&s.cap_reference)
                                && masks(&s.knee, len)
                                && masks(&s.thigh, len)
                                && ids(&s.plate, len)
                                && ids(&s.calf, len)
                                && s.knee.iter().filter(|&&w| w > 0.98).count() >= 3
                        }
                        _ => true,
                    }
            })
    }

    pub(super) fn evaluate(
        &self,
        world: &HashMap<&str, Mat4>,
        parked: f32,
    ) -> Option<HashMap<String, Vec<[f32; 3]>>> {
        if !(0.0..=1.0).contains(&parked) {
            return None;
        }
        let mut results: HashMap<String, Vec<[f32; 3]>> = HashMap::new();
        for (name, s) in &self.shapes {
            let transforms = s
                .bones
                .iter()
                .zip(&s.inverse)
                .map(|(n, j)| Some(*world.get(n.as_str())? * super::inner_skin::matrix(j)))
                .collect::<Option<Vec<_>>>()?;
            let positions = s
                .bind
                .iter()
                .zip(&s.weights)
                .map(|(v, w)| {
                    let p = Vec3::from_array(*v);
                    let out: Vec3 = w
                        .iter()
                        .map(|&(i, w)| transforms[i].transform_point3(p) * w)
                        .sum();
                    out.to_array()
                })
                .collect();
            results.insert(name.clone(), positions);
        }
        let s = &self.shapes[BODY];
        let (a, b, hip) = fit(&s.closed, &results[BODY], &s.hip_indices)?;
        for name in [LEFT, RIGHT] {
            let s = &self.shapes[name];
            let v = results.get_mut(name)?;
            if name == RIGHT && parked > 0. {
                let (c, e, r) = fit(&s.closed, v, &s.plate)?;
                let q = Quat::IDENTITY.slerp(hip * r.inverse(), parked);
                let shift = (hip * (c - a) + b - e) * parked;
                for (p, &w) in v.iter_mut().zip(&s.thigh) {
                    let from = Vec3::from_array(*p);
                    *p = from.lerp(q * (from - e) + e + shift, w).to_array();
                }
            }
            let (c, e, r) = fit(&s.cap_reference, v, &s.calf)?;
            let guide: Vec<_> = s
                .cap_reference
                .iter()
                .map(|p| (r * (Vec3::from_array(*p) - c) + e).to_array())
                .collect();
            let cap: Vec<usize> = s
                .knee
                .iter()
                .enumerate()
                .filter_map(|(i, &w)| (w > 0.98).then_some(i))
                .collect();
            let (c, e, r) = fit(v, &guide, &cap)?;
            for (p, &w) in v.iter_mut().zip(&s.knee) {
                let from = Vec3::from_array(*p);
                *p = from.lerp(r * (from - c) + e, w).to_array();
            }
            if parked > 0. {
                let dest: Vec<_> = s
                    .closed
                    .iter()
                    .map(|p| (hip * (Vec3::from_array(*p) - a) + b).to_array())
                    .collect();
                let (c, e, r) = fit(v, &dest, &s.plate)?;
                let q = Quat::IDENTITY.slerp(r, parked);
                for &i in &s.plate {
                    v[i] = if parked == 1. {
                        dest[i]
                    } else {
                        (q * (Vec3::from_array(v[i]) - c) + c + (e - c) * parked).to_array()
                    };
                }
            }
        }
        Some(results)
    }
}
