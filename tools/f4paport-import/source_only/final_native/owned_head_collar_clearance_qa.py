# SPDX-License-Identifier: GPL-3.0-or-later
from argparse import ArgumentParser
from collections import Counter
from functools import lru_cache
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import math
import sys
sys.dont_write_bytecode = True
import numpy as np
from mathutils import Matrix, Vector
from owned_neck_preview import _boundary_components
PAIR = ((9, 0), (10, 1), (11, 2), (13, 3), (15, 4), (16, 5), (17, 6))
LAST_ENTRY = float(np.nextafter(np.float32(253.0), np.float32(-np.inf)))
LAST_WORN = float(np.nextafter(np.float32(460.0), np.float32(-np.inf)))
SAMPLES = tuple(sorted(set([250.0 + i / 4.0 for i in range(21)] + [457.0 + i / 4.0 for i in range(25)] + [LAST_ENTRY, LAST_WORN])))
FOOTING = 'ABI3 cache-space; original installed metal in raw FO4 donor space, shared across candidates'

def digest(raw):
    return sha256(raw).hexdigest()

def fail(msg):
    raise ValueError(msg)

def role(f):
    return 'entry-fnv' if f < 253.0 else 'worn-fo4' if f < 460.0 else 'exit-fnv'

def canonical(data):
    return (json.dumps(data, sort_keys=True, separators=(',', ':'), allow_nan=False) + '\n').encode()

def genuine(path):
    path = Path(path)
    if path.is_symlink() or path.resolve(strict=True) != path or (not path.is_file()):
        fail('Non-canonical original QA wire')
    return path

def inhibited(root, descriptor):
    f = genuine(root / descriptor)
    d = json.loads(f.read_bytes())
    marker = genuine(root / 'F4PAPORT-incomplete.json')
    m = json.loads(marker.read_bytes())
    if d.get('installable') is not False or d.get('mount_allowed') is not False or ((m.get('installation_allowed') if m.get('schema') == 'F4PAPORT.incomplete-scratch/v1' else m.get('installable')) is not False or m.get('mount_allowed') is not False):
        fail('Only explicitly inhibited local fixtures are inputs')
    return (d, digest(f.read_bytes()))

def verified(root, rec, key):
    name = rec.get('file', key + '.nvqa')
    if name != key + '.nvqa':
        fail('Wrong logical QA path')
    v = genuine(root / name).read_bytes()
    n = rec.get('bytes', rec.get('size'))
    if n != len(v) or digest(v) != rec['sha256']:
        fail('Source fixture changed: ' + key)
    return v

def faces_from(raw, uv_count=None):
    t = np.frombuffer(raw, '<u4').reshape(-1, 7)
    corner_ok = np.array_equal(t[:, 3:6], np.arange(len(t) * 3).reshape(-1, 3)) if uv_count is None else np.max(t[:, 3:6]) < uv_count
    if np.any(t[:, :3] == np.roll(t[:, :3], 1, axis=1)) or not corner_ok:
        fail('Invalid original triangle indices/order')
    return tuple((tuple(map(int, x)) for x in t[:, :3]))

def vertex_frames(raw, n, count):
    a = np.frombuffer(raw, '<f4').reshape(count, n, 6)
    if not np.isfinite(a).all() or np.abs(a[:, :, :3]).max() > 256.0 or np.abs(np.linalg.norm(a[:, :, 3:], axis=-1) - 1.0).max() > 2e-05:
        fail('Malformed actual owned face/torso frame')
    return a[:, :, :3]

def lerp(A, q):
    i = math.floor(q)
    j = min(i + 1, len(A) - 1)
    u = q - i
    if not 0 <= i < len(A):
        fail('Invalid owner clock lookup')
    return (1 - u) * A[i] + u * A[j]

def join(items):
    v = []
    f = []
    n = 0
    for vv, ff in items:
        v.append(vv)
        f.extend((tuple((n + j for j in t)) for t in ff))
        n += len(vv)
    return (np.concatenate(v), tuple(f))

class StockSurfaces:

    def __init__(self, trans, wear, faces):
        self.trans = Path(trans)
        self.wear = Path(wear)
        self.face = Path(faces)
        T, Ht = inhibited(self.trans, 'frozen-transition-wire.qa.json')
        S, Hs = inhibited(self.wear, 'reviewed-clock-fitted-skin.qa.json')
        F, Hf = inhibited(self.face, 'reviewed-owned-worn-face-qa.json')
        if T['model_basis'] != S['model_basis'] or F['first_step_swing'] is not False:
            fail('Nonmatching stock native/transition/worn cohorts')
        if tuple((F[k] for k in ('native_main_first_tick', 'native_main_rows', 'f459_native_rows', 'f459_last_native'))) != (504, 414, 65, LAST_WORN):
            fail('Wrong worn face clock')
        self.basis = T['model_basis']
        self.meta = {'transition': Ht, 'worn_skin': Hs, 'worn_face': Hf}
        self.tri = {}
        self.shape = {}
        self.dense = {}
        self.uv = {}
        for k in (7, 8, 9, 10, 11, 13, 15, 16, 17):
            s = f'mesh-{k:02d}'
            faceset = verified(self.trans / 'qa-wire', T['payload'][s + '.tri'], s + '.tri')
            faceuv = verified(self.trans / 'qa-wire', T['payload'][s + '.uv'], s + '.uv')
            r = T['payload'][s + '.p6']
            n = r['bytes'] // (745 * 24)
            self.tri[k] = faces_from(faceset)
            self.uv[k] = digest(faceuv)
            self.shape[k] = vertex_frames(verified(self.trans / 'qa-wire', r, s + '.p6'), n, 745)
            q = 'f252-' + s + '.p6'
            self.dense[k] = vertex_frames(verified(self.trans / 'qa-edges', T['edges'][q], q), n, 65)
            if not np.array_equal(self.dense[k][[0, 32]], self.shape[k][[502, 503]]):
                fail('Unlinked f252 transport, refusing to bridge')
        for k in range(7):
            s = f'mesh-{k:02d}'
            r = F['files'][s + '.p6']
            n = r['bytes'] // (414 * 24)
            self.tri[k] = faces_from(verified(self.face, F['files'][s + '.tri'], s + '.tri'))
            self.uv[k] = digest(verified(self.face, F['files'][s + '.uv'], s + '.uv'))
            self.shape[k] = vertex_frames(verified(self.face, r, s + '.p6'), n, 414)
            q = 'f459-' + s + '.p6'
            self.dense[k] = vertex_frames(verified(self.face, F['files'][q], q), n, 65)
            if not np.array_equal(self.dense[k][[0, 32]], self.shape[k][-2:]):
                fail('Unlinked f459 transport')
        v = 'mesh-19'
        records = S['payload']
        uv = verified(self.wear / 'qa-wire', records[v + '.uv'], v + '.uv')
        self.tri[19] = faces_from(verified(self.wear / 'qa-wire', records[v + '.tri'], v + '.tri'), len(uv) // 8)
        n = records[v + '.p6']['size'] // (414 * 24)
        self.shape[19] = vertex_frames(verified(self.wear / 'qa-wire', records[v + '.p6'], v + '.p6'), n, 414)
        q = 'f459-' + v + '.p6'
        self.dense[19] = vertex_frames(verified(self.wear / 'qa-wire', records[q], q), n, 65)
        for t, w in PAIR:
            if self.tri[t] != self.tri[w] or self.uv[t] != self.uv[w]:
                fail('No shared Head topology/UV, cannot compare true indexed seam')

    def candidate(self, d):
        import copy
        C, N = inhibited(Path(d), 'common-head-source-attachment-candidate.qa.json')
        if C.get('schema') != 'f4paport.common-head-source-attachment-candidate-qa/1' or (C['source_bank']['transition_sha256'] != self.meta['transition'] or C['source_bank']['worn_sha256'] != self.meta['worn_face'] or C['actual_cache_basis_applied_once'] != self.basis):
            fail('Candidate belongs to different exact source/basis')
        cand = copy.copy(self)
        cand.shape = self.shape.copy()
        cand.dense = self.dense.copy()
        cand.meta = {**self.meta, 'candidate': N}
        keys = {f'mesh-{k:02d}.p6' for k in range(7)}
        if set(C['payload']) != keys | {'f459-' + k for k in keys}:
            fail('Expected exactly fourteen common face pose blobs')
        for k in range(7):
            name = f'mesh-{k:02d}.p6'
            n = self.shape[k].shape[1]
            cand.shape[k] = vertex_frames(verified(Path(d), C['payload'][name], name), n, 414)
            name = 'f459-' + name
            cand.dense[k] = vertex_frames(verified(Path(d), C['payload'][name], name), n, 65)
            if not np.array_equal(cand.dense[k][[0, 32]], cand.shape[k][-2:]):
                fail('Candidate missing exact f459 and 459.5 shared rows')
        return cand

    def sample(self, f, k):
        own = role(f)
        if own == 'entry-fnv':
            if not 7 <= k <= 17:
                fail('Wrong entry surface owner')
            xyz = lerp(self.dense[k], min(64.0, (f - 252.0) * 64.0)) if f >= 252.0 else lerp(self.shape[k], (f - 1.0) * 2.0)
        elif own == 'worn-fo4':
            if not (k <= 6 or k == 19):
                fail('Wrong closed surface owner')
            xyz = lerp(self.dense[k], min(64.0, (f - 459.0) * 64.0)) if f >= 459.0 else lerp(self.shape[k], (f - 253.0) * 2.0)
        else:
            if not 7 <= k <= 17:
                fail('Wrong exit surface owner')
            xyz = lerp(self.shape[k], 504.0 + (f - 460.0) * 2.0)
        if self.tri[k] and max((max(t) for t in self.tri[k])) >= len(xyz):
            fail('Invalid source topology')
        return (xyz, self.tri[k])

def body_ring(v, f, head):
    all = _boundary_components(f)
    mid = head.mean(0)
    want = [p for p in all if 9 <= len(p) <= 140 and np.linalg.norm((v[list(p)].mean(0) - mid)[:2]) <= 9.0]
    return np.asarray(max(want, key=lambda a: float(v[list(a), 2].mean())), int) if want else None

def loop_edges(faces, rr):
    rr = set(map(int, rr))
    c = Counter((tuple(sorted((a, b))) for t in faces for a, b in zip(t, t[1:] + t[:1])))
    edges = tuple((k for k, v in c.items() if v == 1 and set(k) <= rr))
    if not edges:
        fail('Missing actual neck-rim segments')
    return np.asarray(edges, int)

def distance_edges(P, V, E):
    a, b = (V[E[:, 0]], V[E[:, 1]])
    d = b - a
    l = (d * d).sum(1)
    safe = l > 1e-07
    a = a[safe]
    d = d[safe]
    l = l[safe]
    A = P[:, None, :] - a[None, :, :]
    D = np.clip(np.sum(A * d[None, :, :], axis=2) / l[None, :], 0.0, 1.0)
    yy = a[None, :, :] + D[:, :, None] * d[None, :, :]
    z = np.linalg.norm(yy - P[:, None, :], axis=2)
    best = z.argmin(1)
    return (z[np.arange(len(P)), best], yy[np.arange(len(P)), best])
