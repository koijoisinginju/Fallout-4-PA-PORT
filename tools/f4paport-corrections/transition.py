"""Reviewable v2 transition corrections over locally evaluated Courier meshes.

Numbers are authored timeline frames, not runtime sample indices. Supply
matching geometry from the locally regenerated pre-v2 transition. No meshes,
sampled transforms or vertex corrections are bundled with this module.
"""
import numpy as np

# Authored exit fit: (x,y rotation in degrees, xyz translation, pulse knots).
HEAD_PULSES = ((-12.96, -2.88, 0, -.72, -.18, 485, 490, 494, 499),
               (6.65, 3.8, 0, -.76, -.2375, 506, 510, 516, 521))
# Authored world-space paths; validated for the reference fit.
ENTRY_PALM_TRANSLATION = {"L": (.037, -.707, 0.), "R": (0., -1., -.22)}


def quintic(x):
    t = np.clip(x, 0, 1)
    return t*t*t*(10-15*t+6*t*t)


def _pulse(k, start, settled, release, end):
    return quintic((k-start)/(settled-start)) * quintic((end-k)/(end-release))


def _points(p):
    a = np.asarray(p)
    if a.ndim != 2 or a.shape[1] != 3 or not len(a) or not np.isfinite(a).all():
        raise ValueError("Expected finite evaluated mesh points")
    return a


def exit_head_delta(frame, head, triangles, facial_parts):
    """Return (head delta, facial part deltas) at one integer exit frame.

    All points must be in the established transition/world space. Eyes, tongue,
    teeth and mouth receive the same rigid transform as the face above its
    feathered neck transition. The open lower border is detected by topology.
    """
    if frame != int(frame):
        raise ValueError("Compute neighboring integer keys before interpolating")
    h = _points(head).astype(np.float64)
    features = tuple(_points(p).astype(np.float64) for p in facial_parts)
    if not features:
        raise ValueError("Provide the complete facial assembly")
    triangles = np.asarray(triangles)
    if triangles.ndim != 2 or triangles.shape[1] != 3 or len(triangles) == 0:
        raise ValueError("Head must supply its verified triangulation")
    if triangles.min() < 0 or triangles.max() >= len(h):
        raise ValueError("Head triangles do not match the supplied positions")
    active = [p for p in HEAD_PULSES if p[5] < frame < p[8]]
    fields = (h, *features)
    result = [np.zeros_like(p) for p in fields]
    if not active or frame >= 518:
        return result[0], tuple(result[1:])
    z = h[:, 2]
    q = np.quantile(z, .12)
    low = h[z < q]
    band = np.quantile(z, [.07, .31])
    if not len(low) or band[1] <= band[0]:
        raise ValueError("Degenerate head bounds or wrong transition basis")
    pivot = np.median(low, axis=0)
    edges = np.sort(np.concatenate((triangles[:, [0, 1]], triangles[:, [1, 2]],
                                    triangles[:, [2, 0]])), axis=1)
    edges, counts = np.unique(edges, axis=0, return_counts=True)
    opening = np.unique(edges[counts == 1])
    opening = opening[z[opening] < np.quantile(z, .29)]
    mask = quintic((z - band[0]) / (band[1] - band[0]))
    mask[opening] = 0
    for x, y, tx, ty, tz, a, b, c, d in active:
        strength = _pulse(frame, a, b, c, d)
        if strength < 1e-7:
            continue
        x, y = np.radians([x*strength, y*strength])
        cx, sx, cy, sy = np.cos(x), np.sin(x), np.cos(y), np.sin(y)
        m = np.array([[cy, 0, sy], [0, 1, 0], [-sy, 0, cy]]) @ np.array(
                     [[1, 0, 0], [0, cx, -sx], [0, sx, cx]])
        t = np.array([tx, ty, tz]) * strength
        for i, p in enumerate(fields):
            r = (p-pivot) @ m.T + pivot - p + t
            if i == 0:
                r *= mask[:, None]
            result[i] += r
    cutoff = 1. - quintic((frame - 516) / 2) if frame >= 516 else 1.
    result = tuple(value.astype(np.float32)*cutoff for value in result)
    return result[0], result[1:]


def entry_forearm_mask(arm_bind, mirrored_palm_bind, forearm_weights):
    """Generate the native-side seam mask from regenerated FNV skinning.

    Palm points must use the original opposing-axis bind convention (the FNV
    reference flipped Y/Z). Pass the sum of weights assigned to the relevant
    side's Forearm, ForeTwist and Hand bones in original local units.
    """
    arms = _points(arm_bind)
    aligned_palm = _points(mirrored_palm_bind) * [1, -1, -1] + [-.075, 0, 0]
    w = np.asarray(forearm_weights).copy()
    if w.shape != (len(arms),) or not np.isfinite(w).all() or np.any(w < 0):
        raise ValueError("Missing matching per-side bind weights")
    d = np.linalg.norm(arms[:, None] - aligned_palm[None], axis=2)
    seam = d.min(1) < .15
    if not seam.any():
        raise ValueError("Regenerated FNV forearm/palm seam has no match")
    t = np.clip((abs(arms[:, 0])-35.) / 7.8, 0, 1)
    w *= t*t*t*(10.+t*(-15+6*t))
    w[seam] = 1.
    return w


def entry_palm_delta(frame, side, arm_mask):
    """Return (forearm per-vertex delta, rigid palm translation). Do both sides.

    Add both arm arrays before writing vertices. Do not retime or alter finger
    poses. This well-scoped component does not include earlier v2 calf/arm
    patches or the right-forearm handoff fix.
    """
    if frame != int(frame):
        raise ValueError("Compute neighboring integer keys before interpolating")
    if side not in ENTRY_PALM_TRANSLATION:
        raise ValueError("Expected L or R")
    w = np.asarray(arm_mask, dtype=np.float64)
    if w.ndim != 1 or not np.isfinite(w).all() or np.any(w < 0):
        raise ValueError("Missing forearm mask")
    # Preserve the operation order of the accepted entry quintic.
    def entry_curve(x):
        q = np.clip(x, 0., 1.)
        return q*q*q*(10.+q*(-15+6*q))
    ph = entry_curve((frame-232)/(237-232)) * entry_curve((252-frame)/(252-247.5))
    t = np.asarray(ENTRY_PALM_TRANSLATION[side]) * ph
    return (w[:, None] * t).astype(np.float32), t.astype(np.float32)
