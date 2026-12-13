//! Rigid-island fit for locally generated F4PAPORT panel references.
use bevy::prelude::*;

/// Horn absolute orientation, diagonalized with a fixed number of Jacobi sweeps.
/// Returns the proper rotation (no scaling or reflection) from source to target.
pub(super) fn fit(
    source: &[[f32; 3]],
    target: &[[f32; 3]],
    indices: &[usize],
) -> Option<(Vec3, Vec3, Quat)> {
    if indices.len() < 3
        || indices
            .iter()
            .any(|&i| i >= source.len() || i >= target.len())
    {
        return None;
    }
    let mean = |v: &[[f32; 3]]| {
        indices
            .iter()
            .map(|&i| Vec3::from_array(v[i]))
            .sum::<Vec3>()
            / indices.len() as f32
    };
    let a = mean(source);
    let b = mean(target);
    let mut h = [[0.0_f64; 3]; 3];
    for &i in indices {
        let x = (Vec3::from_array(source[i]) - a).to_array();
        let y = (Vec3::from_array(target[i]) - b).to_array();
        for j in 0..3 {
            for k in 0..3 {
                h[j][k] += f64::from(x[j]) * f64::from(y[k]);
            }
        }
    }
    let [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]] = h;
    let mut a4 = [
        [xx + yy + zz, yz - zy, zx - xz, xy - yx],
        [yz - zy, xx - yy - zz, xy + yx, zx + xz],
        [zx - xz, xy + yx, yy - xx - zz, yz + zy],
        [xy - yx, zx + xz, yz + zy, zz - xx - yy],
    ];
    let mut axes = [[0_f64; 4]; 4];
    for i in 0..4 {
        axes[i][i] = 1.0;
    }
    for _ in 0..14 {
        for j in 0..4 {
            for k in j + 1..4 {
                if a4[j][k].abs() < 1e-10 {
                    continue;
                }
                let theta = 0.5 * (2.0 * a4[j][k]).atan2(a4[j][j] - a4[k][k]);
                let (s, c) = theta.sin_cos();
                for row in 0..4 {
                    (a4[row][j], a4[row][k]) = (
                        c * a4[row][j] + s * a4[row][k],
                        -s * a4[row][j] + c * a4[row][k],
                    );
                    (axes[row][j], axes[row][k]) = (
                        c * axes[row][j] + s * axes[row][k],
                        -s * axes[row][j] + c * axes[row][k],
                    );
                }
                for col in 0..4 {
                    (a4[j][col], a4[k][col]) = (
                        c * a4[j][col] + s * a4[k][col],
                        -s * a4[j][col] + c * a4[k][col],
                    );
                }
            }
        }
    }
    let k = (0..4).max_by(|&i, &j| a4[i][i].total_cmp(&a4[j][j]))?;
    let q = Quat::from_xyzw(
        axes[1][k] as f32,
        axes[2][k] as f32,
        axes[3][k] as f32,
        axes[0][k] as f32,
    )
    .normalize();
    q.is_finite().then_some((a, b, q))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_rotated_translated_island() {
        let points = [Vec3::X, Vec3::Y, Vec3::Z, Vec3::ONE];
        let want = Quat::from_euler(EulerRot::XYZ, 1., -0.8, 0.3);
        let from = points.map(|p| p.to_array());
        let to = points.map(|p| (want * p + Vec3::new(4., -8., 2.)).to_array());
        let (a, b, q) = fit(&from, &to, &[0, 1, 2, 3]).unwrap();
        for i in 0..4 {
            assert!((q * (points[i] - a) + b).abs_diff_eq(Vec3::from_array(to[i]), 0.00001));
        }
    }
}
