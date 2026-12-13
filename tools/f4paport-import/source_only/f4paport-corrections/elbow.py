"""Locally regenerate the worn-Courier elbow correction (no sampled assets).

Distances are in the normalized FO4 Blender bind units. Public inputs are the
bind, arm group mask, skinning matrices and collider geometry evaluated locally.
The returned bind delta is for a relative shape key, not a skeletal clip.
"""
from dataclasses import dataclass
import numpy as np


@dataclass(frozen=True)
class ElbowRig:
    bind: np.ndarray           # Bind positions [n, 3], mesh in rig space.
    edges: np.ndarray          # Mesh edges [e, 2].
    triangles: np.ndarray      # Mesh loop triangles [t, 3].
    weights: np.ndarray        # Linear skin weights [n, b].
    arm_masks: np.ndarray      # Per-side sum of upper/forearm weights [n, 2].
    elbow_pivots: np.ndarray   # Rest pose pivots [2, 3].


class ElbowFillet:
    """Build a weighted, seam-aware local shape correction in bind space."""

    def __init__(self, rig):
        v = np.array(rig.bind, dtype=np.float32)
        if v.ndim != 2 or v.shape[1] != 3 or len(v) == 0 or not np.isfinite(v).all():
            raise ValueError("Invalid elbow bind")
        distance = np.linalg.norm(v[:, None] - rig.elbow_pivots[None], axis=2)
        taper = np.clip((9.8 - distance) / 5.7, 0, 1)
        mask = np.sum(taper**2 * (3 - 2 * taper) * (rig.arm_masks > .98), axis=1)
        self.indices = np.flatnonzero(mask > 1e-4)
        self.region_triangles = np.flatnonzero(np.any(mask[rig.triangles] > .001, axis=1))
        if not len(self.indices) or not len(self.region_triangles):
            raise ValueError("No valid elbow region on the supplied bind")
        self.bind = v
        self.triangles = np.asarray(rig.triangles)
        _, self.group = np.unique(v.round(5), axis=0, return_inverse=True)
        self.count = np.bincount(self.group)
        self.weld_mask = np.zeros(len(self.count))
        np.maximum.at(self.weld_mask, self.group, mask)
        weld_bind = self.weld(v)
        edges = np.unique(np.sort(self.group[rig.edges], axis=1), axis=0)
        edges = edges[edges[:, 0] != edges[:, 1]]
        self.origin, self.neighbor = np.concatenate((edges, edges[:, ::-1])).T
        length = np.linalg.norm(weld_bind[self.origin] - weld_bind[self.neighbor], axis=1)
        self.coeff = 1 / np.maximum(.13, length)**.68
        self.row = np.maximum(1e-8, np.bincount(self.origin, weights=self.coeff, minlength=len(self.count)))
        # Use the same weight normalization for inverse and forward skinning.
        w = np.asarray(rig.weights, dtype=np.float64)[self.indices]
        if np.any(w < 0) or not np.isfinite(w).all() or np.any(w.sum(1) < 1e-9):
            raise ValueError("Missing or invalid linear skin weights in elbow region")
        self.skin_weights = w / w.sum(1, keepdims=True)

    def weld(self, values):
        out = np.zeros((len(self.count), 3), dtype=np.float64)
        np.add.at(out, self.group, values)
        return out / self.count[:, None]

    def diff(self, values):
        neighbors = np.zeros_like(values)
        np.add.at(neighbors, self.origin, values[self.neighbor] * self.coeff[:, None])
        return neighbors / self.row[:, None] - values

    def skin_matrix(self, bone_deforms):
        """Each [3, 3] transform maps a bind delta to the chosen pose space."""
        deforms = np.asarray(bone_deforms, dtype=np.float64)
        if deforms.shape != (self.skin_weights.shape[1], 3, 3) or not np.isfinite(deforms).all():
            raise ValueError("Invalid pose matrices")
        return (self.skin_weights @ deforms.reshape(-1, 9)).reshape(-1, 3, 3)

    def sample_bind_delta(self, posed, bone_deforms):
        posed = np.asarray(posed)
        if posed.shape != self.bind.shape or not np.isfinite(posed).all():
            raise ValueError("Pose does not match bind geometry")
        current = initial = self.weld(posed)
        strength = self.weld_mask[:, None] ** 1.9
        for _ in range(12):
            current = current + .43 * self.diff(current) * strength
            current = current + (initial - current) * .15 * strength
        world = (current - initial)[self.group[self.indices]]
        return np.linalg.solve(self.skin_matrix(bone_deforms), world[:, :, None])[:, :, 0]

    def build(self, sample_poses, guard_poses, collisions):
        """Return the static guarded bind delta plus compact numeric evidence.

        sample_poses and guard_poses contain (frame, evaluated points, bone
        transforms, collider context) entries; callbacks get all pose points and
        the region triangles, in that order. Collision tuples are local triangle
        indices into the passed region and any collider triangle identifier. The
        recipe prevents new pairs rather than rejecting pre-existing contacts.
        """
        sample_poses, guard_poses = list(sample_poses), list(guard_poses)
        if len(sample_poses) < 3 or not guard_poses:
            raise ValueError("Pass representative skinned poses and clearance samples")
        raw = np.median([self.sample_bind_delta(points, m)
                         for _, points, m, _ in sample_poses], axis=0)
        if not np.isfinite(raw).all() or np.linalg.norm(raw, axis=1).max() >= 2:
            raise ValueError("Unexpected bind deformation, verify normalized scale")
        tris = self.triangles[self.region_triangles]
        frames = [(f, points, self.skin_matrix(m), ctx, collisions(points, tris, ctx))
                  for f, points, m, ctx in guard_poses]

        def contacts(delta):
            hits = []
            for frame, points, skin, ctx, prior in frames:
                trial = points.copy()
                trial[self.indices] += np.einsum("nij,nj->ni", skin, delta)
                tested = collisions(trial, tris, ctx)
                if len(tested) != len(prior):
                    raise ValueError("Collider set changed during check")
                added = [pair for a, b in zip(tested, prior) for pair in a - b]
                if added:
                    hits.append((frame, added))
            return hits

        added = contacts(raw)
        strength = 0.
        if added:
            affected = np.unique(tris[[a for _, pairs in added for a, _ in pairs]])
            blocked_groups = self.group[affected]
            blocked = np.isin(self.group[self.indices], blocked_groups)
            if not blocked.any():
                raise ValueError("Contact has no matching elbow vertices")
            xyz = self.bind[self.indices]
            distance = np.min(np.linalg.norm(xyz[:, None] - xyz[blocked][None], axis=2), axis=1)
            t = np.clip(distance / 1.23, 0, 1)
            feather = 1 - t*t*(3 - 2*t)
            for strength in (.16, .27, .36, .50, .65, .80, 1.):
                candidate = raw * (1 - strength * feather[:, None])
                if not contacts(candidate):
                    raw = candidate
                    break
            else:
                raise ValueError("Elbow correction introduces new armor contacts")
        delta = np.zeros(self.bind.shape, dtype=np.float64)
        delta[self.indices] = raw
        return delta, {"vertices": len(self.indices), "new_pairs_before_guard": sum(len(p) for _, p in added),
                       "guard_strength": strength, "max_bind_delta": float(np.linalg.norm(raw, axis=1).max())}
