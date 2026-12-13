# SPDX-License-Identifier: GPL-3.0-or-later
from argparse import ArgumentParser
from functools import lru_cache
from math import radians
from pathlib import Path
from tempfile import TemporaryDirectory
import json, sys
sys.dont_write_bytecode = True
import numpy as np
from mathutils import Matrix, Vector
from owned_head_collar_clearance_qa import StockSurfaces, role, LAST_ENTRY, LAST_WORN, canonical, digest, body_ring, loop_edges, distance_edges
from owned_worn_head import read_owned_head_basis
from owned_worn_eye_line import read_owned_eye_centers
from owned_monotonic_neck_fit import loops
from owned_frozen_transition_face_wire import head as source_head
E = (247.0, 253.0, 259.0)
X = (454.0, 460.0, 466.0)
SLOTS = {0: 9, 1: 10, 2: 11, 3: 13, 4: 15, 5: 16, 6: 17}
RIGID = (0, 1, 3, 4, 5, 6)
AUG = tuple(sorted(set([1.0, 60.0, 115.0, 125.0, 150.0, 195.0, 219.0, 243.0, 249.0, 256.5, 259.0, 261.0, 265.0, 280.0, 315.0, 363.0, 399.0, 429.0, 452.0, 456.5, 470.0, 478.0, 485.0, 494.0, 506.0, 513.0, 531.0, 543.0, 560.0, 579.0, 580.0] + [249.0 + x / 4.0 for x in range(29)] + [457.0 + x / 4.0 for x in range(33)] + [LAST_ENTRY, LAST_WORN] + [E[0], E[-1], X[0], X[-1]])))
VISIBLE = tuple(sorted(set([E[0] + x / 4.0 for x in range(49)] + [X[0] + x / 4.0 for x in range(49)] + [LAST_ENTRY, LAST_WORN])))

def need(c, s):
    if not c:
        raise ValueError(s)

def transform(P, v):
    return np.asarray(v, float) @ P[:3, :3].T + P[:3, 3]

def fit(v, w):
    # Accumulate original f32 surface centroids in f64, not in a sequential f32 sum.
    v, w = np.asarray(v, dtype=np.float64), np.asarray(w, dtype=np.float64)
    a = v.mean(0)
    b = w.mean(0)
    U, _, V = np.linalg.svd((v - a).T @ (w - b))
    R = V.T @ U.T
    if np.linalg.det(R) < 0:
        V[-1] *= -1
        R = V.T @ U.T
    output = np.eye(4)
    output[:3, :3] = R
    output[:3, 3] = b - R @ a
    return output

def ease(t):
    t = max(0.0, min(1.0, float(t)))
    return t * t * t * (10.0 + t * (-15.0 + 6.0 * t))

def span(f):
    for i, (a, b, c) in enumerate((E, X)):
        if a < f < c:
            return (i, ease((f - a) / (b - a)) if f <= b else ease((c - f) / (c - b)))
    return (None, 0.0)

def sl(a, b, w):
    x, y = (Matrix(a), Matrix(b))
    Q = x.to_quaternion().normalized().slerp(y.to_quaternion().normalized(), w).normalized()
    return np.asarray(Matrix.LocRotScale(x.translation.lerp(y.translation, w), Q, None), float)

def agreement(a, b):
    return float(np.max(np.linalg.norm(np.asarray(a) - np.asarray(b), axis=-1)))

def angle(a, b):
    return float(np.degrees(np.arccos(np.clip((np.trace(a[:3, :3].T @ b[:3, :3]) - 1.0) * 0.5, -1.0, 1.0))))

def per(v, ids):
    p = v[ids]
    return float(np.linalg.norm(np.roll(p, -1, axis=0) - p, axis=-1).sum())

def aim(P, eyes, crown, raw):
    eye = eyes.mean(0)
    ax = Vector((P[:3, :3] @ (eyes[1] - eyes[0])).tolist()).normalized()

    def at(t):
        Q = np.asarray(Matrix.Rotation(radians(t), 3, ax), float) @ P[:3, :3]
        R = np.eye(4)
        R[:3, :3] = Q
        return R
    return at

class Common:

    def __init__(self, src, raw, eyes, actual_neck, nose, share):
        self.src = src
        self.raw = raw
        self.eyes = eyes
        self.neck = actual_neck
        self.true_rim = nose
        self.share = share
        self.reference = fit(raw, self.points(253.0, 2)[0])
        self.rigid_ref = self.parts(253.0)
        self.edge = ((LAST_ENTRY, 253.0), (460.0, LAST_WORN))
        self.target = []
        self.info = []
        for tf, wf in self.edge:
            T, W = (self.source_pose(tf), self.source_pose(wf))
            p0 = transform(T, eyes).mean(0)
            p1 = transform(W, eyes).mean(0)
            best_eye = (p0 + p1) * 0.5
            best_eye[2] = p0[2]
            top = float(transform(W, raw)[:, 2].max())
            t = self.points(tf, 2)[0]
            u = self.points(wf, 2)[0]
            wl, tl = (transform(np.linalg.inv(W), u), transform(np.linalg.inv(T), t))
            edges = np.asarray(self.points(wf, 2)[1])
            edges = np.unique(np.sort(np.concatenate([edges[:, [j, (j + 1) % 3]] for j in range(3)]), axis=1), axis=0)
            leng = lambda x: np.linalg.norm(x[edges[:, 0]] - x[edges[:, 1]], axis=1)
            aa, bb = (leng(wl), leng(tl))
            g = np.minimum(aa, bb) > 0.35

            def curvature(s):
                x = wl.copy()
                x[self.neck] += s * (tl[self.neck] - wl[self.neck])
                c = leng(x)[g]
                return (float(max(np.max(abs(c - aa[g]) / aa[g]), np.max(abs(c - bb[g]) / bb[g]))), x)
            low, high = (0.05, 0.95)
            for _ in range(30):
                s0 = (2.0 * low + high) / 3.0
                s1 = (low + 2.0 * high) / 3.0
                if curvature(s0)[0] < curvature(s1)[0]:
                    high = s1
                else:
                    low = s0
            share = (low + high) / 2.0
            strain, local = curvature(share)
            src_ring = self.true_rim
            body, bf = self.src.sample(wf, 19)
            b_r = body_ring(body, bf, u[src_ring])
            need(len(b_r) == 24, 'True paired torso rim is missing')
            torso = body[b_r].astype(float)
            he = np.c_[np.arange(24), np.roll(np.arange(24), -1)]
            base_gap = distance_edges(torso, u[src_ring], he)[0]
            target_range = (float(transform(T, raw)[:, 2].max() + 0.52 * (top - transform(T, raw)[:, 2].max())), top + 0.085)
            best = None
            for theta in np.linspace(0.0, 1.0, 33):
                R = sl(W, T, theta)
                R[:3, 3] = best_eye - R[:3, :3] @ eyes.mean(0)
                posed = transform(R, local)
                crown = float(np.max(transform(R, raw)[:, 2]))
                if not target_range[0] <= crown <= target_range[1]:
                    continue
                nearest0 = posed[src_ring]
                for dx in (-0.6, -0.4, -0.2, 0.0, 0.2, 0.4, 0.6):
                    for dy in (-0.6, -0.4, -0.2, 0.0, 0.2, 0.4, 0.6):
                        v = nearest0 + np.array((dx, dy, 0.0))
                        gaps = distance_edges(torso, v, he)[0]
                        score = max(float(gaps.max() - base_gap.max()), 0.0) * 1.2 + max(float(np.median(gaps) - np.median(base_gap)), 0.0) * 0.7 + 0.15 * (dx * dx + dy * dy) + 0.08 * abs(crown - (top - 0.42))
                        if best is None or score < best[0]:
                            M = R.copy()
                            M[:2, 3] += (dx, dy)
                            best = (score, M, theta, gaps, crown)
            need(best is not None, 'No shared anatomical height in source pose corridor')
            _, M, sagittal, gaps, crown = best
            residual = agreement(tl[~self.neck], wl[~self.neck])
            print('HEAD_STOCK_OUTSIDE_SUPPORT', tf, wf, 'max', residual, 'vertices', int(self.neck.sum()), 'top_weighted_local_axis_x', float(np.max(self.raw[self.neck, 0])), flush=True)
            need(residual < 0.025, 'Unexplained face mismatch outside the authentic neck weights')
            self.target.append((M, local))
            self.info.append({'transition': tf, 'native': wf, 'common_crown_z': crown, 'common_eye_z': best_eye[2], 'corridor_pitch_fraction': float(sagittal), 'optimized_near_lower_edge_strain': strain, 'corridor_range': list(target_range), 'source_aligned_collar_max': [float(base_gap.max()), float(gaps.max())], 'source_aligned_collar_median': [float(np.median(base_gap)), float(np.median(gaps))], 'common_pose_pitch_delta_vs_native': angle(W, M), 'common_pose_rot_delta_vs_transition': angle(T, M), 'source_protected_face_shape_mismatch_u': residual, 'same_stock_skin_mix': share})

    def points(self, f, i):
        return self.src.sample(f, i if role(f) == 'worn-fo4' else SLOTS[i])

    def parts(self, f):
        return np.concatenate([self.points(f, k)[0] for k in RIGID])

    @lru_cache(maxsize=300)
    def source_pose(self, f):
        return fit(self.rigid_ref, self.parts(f)) @ self.reference

    @lru_cache(maxsize=300)
    def result_pose(self, f):
        i, w = span(f)
        a = self.source_pose(f)
        if i == 1 and f > 460.0:
            w = ease((462.2 - f) / (462.2 - 460.0))
        return a if i is None or w == 0.0 else sl(a, self.target[i][0], w)

    @lru_cache(maxsize=600)
    def sample(self, f, slot):
        i, w = span(f)
        orig, tri = self.src.sample(f, slot)
        logical = slot if role(f) == 'worn-fo4' else next((x for x, y in SLOTS.items() if y == slot), None)
        if i is None or logical not in SLOTS:
            return (orig, tri)
        H = self.source_pose(f)
        K = self.result_pose(f)
        if logical != 2:
            return (transform(K @ np.linalg.inv(H), orig), tri)
        L = transform(np.linalg.inv(H), orig)
        ref = self.target[i][1]
        L[self.neck] += w * (ref[self.neck] - L[self.neck])
        return (transform(K, L), tri)
