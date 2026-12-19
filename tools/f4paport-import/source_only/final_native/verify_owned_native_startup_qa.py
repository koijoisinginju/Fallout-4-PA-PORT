# SPDX-License-Identifier: GPL-3.0-or-later
import argparse
import json
import sys
from pathlib import Path
sys.dont_write_bytecode = True
import numpy as np
from mathutils import Matrix, Quaternion, Vector
from emit_owned_native_startup_qa import BLOB, FRAMES, INDEX, MAGIC, canonical, sha, _capture
STARTUP = 'ad296a2e334b41162d78d703d63c30d7c9c99f9be4f9003b3f689e9f22f7b091'
BANK = 'c30ad303cb57b0424c0b9e97c8d2e674461140c9d42c16fbc6179dd770b92893'
NATIVE64 = 'b6ec973cc422dfed6b8c67f151417205c01c090d389dbf0d593e85d8ef4860a4'
LIMITS = {18: 0.0001, 19: 6e-05, 20: 6e-05}
COUNTS = {**dict(enumerate((49, 49, 1211, 27, 14, 14, 27, 602, 650, 49, 49, 1211, 780, 27, 780, 14, 14, 27))), 18: 2237, 19: 1529, 20: 106}

def need(b, msg):
    if not b:
        raise ValueError(msg)

def raw(p, rec=None):
    need(p.is_file() and p.resolve() == p and (p.stat().st_nlink == 1), 'not normal leaf: ' + p.name)
    a = p.read_bytes()
    if rec:
        need(len(a) == rec.get('size', rec.get('bytes')) and sha(a) == rec['sha256'], 'binary hash or size: ' + p.name)
    return a

def matrix(tq):
    x, y, z, w = map(float, tq[3:])
    return Matrix.LocRotScale(Vector(tq[:3]), Quaternion((w, x, y, z)).normalized(), None)

def typed(payload):
    need(len(payload) == 55448 and payload[:8] == MAGIC, 'wrong source bank namespace or size')
    a = np.frombuffer(payload[8:], '<f4').reshape(18, 110, 7)
    need(np.isfinite(a).all() and np.max(abs(a[:, :, :3])) <= 256.0 and (np.max(abs(np.sum(a[:, :, 3:] ** 2, axis=-1, dtype=np.float32) - 1)) < 0.001), 'invalid source transform')
    return a

def semantic(a, names, reference):
    pmax, qmin = (0.0, 1.0)
    for i, f in enumerate(FRAMES):
        for j, n in enumerate(names):
            tr, qu = reference[str(f)][n]
            pmax = max(pmax, float(np.linalg.norm(a[i, j, :3] - np.asarray(tr, dtype='<f4'))))
            qmin = min(qmin, abs(matrix(a[i, j]).to_quaternion().dot(matrix((*tr, *qu)).to_quaternion())))
    need(pmax <= 0.00025 and qmin >= 0.9999976, 'source frame or bone order differs')
    return (pmax, qmin)

def outline(raw_data, name):
    tag = ('"' + name + '":').encode('ascii')
    i = raw_data.index(tag) + len(tag)
    need(raw_data.find(tag, i) == -1, 'ambiguous native 64 comparison marker')
    limit = 2 << 20
    t = raw_data[i:i + limit].decode('ascii').lstrip()
    data, _ = json.JSONDecoder().raw_decode(t)
    return data

def axis_replay(a, names, other, *, same_job_sha=None):
    if same_job_sha is None:
        need(sha(other) == NATIVE64, 'wrong original-decoded native64 comparison')
        roster = outline(other, 'native_bones')
        walk = outline(other, 'armor_walk')['native_frame']
    else:
        need(sha(other) == same_job_sha, 'wrong same-job native64 comparison')
        document = json.loads(other)
        roster = document['native_bones']
        walk = document['clips']['armor_walk']['native_frame']
    need(len(roster) == len(set(roster)) == 64 and len(walk) > 48, 'incorrect main consumer channel count')
    pmax, qmin = (0.0, 1.0)
    for j, n in enumerate(roster):
        k = names.index(n)
        w0 = matrix((*walk[0][j][0], *walk[0][j][1])).to_quaternion()
        axis = matrix(a[15, k]).to_quaternion().inverted() @ w0
        for i, f in enumerate((0, 15, 48)):
            tr, qu = walk[f][j]
            donor = matrix((*tr, *qu)).to_quaternion()
            pmax = max(pmax, float(np.linalg.norm(a[15 + i, k, :3] - np.asarray(tr, dtype='<f4'))))
            qmin = min(qmin, abs((matrix(a[15 + i, k]).to_quaternion() @ axis).dot(donor)))
    need(pmax <= 0.04 and qmin >= 0.9999976, 'consumer native walk axes not matched')
    return (pmax, qmin)

def p6(b, rows, count):
    a = np.frombuffer(b, '<f4').reshape(rows, count, 6)
    ns = np.sum(a[..., 3:] ** 2, axis=-1, dtype=np.float32)
    need(np.isfinite(a).all() and np.max(abs(a[..., :3])) <= 10000.0 and np.all((0.95 <= ns) & (ns <= 1.05)), 'malformed evaluated position/normal stream')
    return a

def skin_input(witness, d, m):
    v, k = (COUNTS[m], f'mesh-{m:02}')
    t = d['tracks'][k]
    n = t['nbone']
    b, w, ib, p = (raw(witness / 'qa-wire' / (k + x + '.nvqa'), d['payload'][k + x]) for x in ('.bp32', '.w32', '.ib32', '.p6'))
    w = np.frombuffer(w, '<f4').reshape(v, n)
    ib = np.frombuffer(ib, '<f4').reshape(n, 4, 4)
    b = np.frombuffer(b, '<f4').reshape(t['stored_rows'], v, 3)
    p = p6(p, len(t['ticks']), v)
    need(np.isfinite(w).all() and np.isfinite(ib).all() and np.isfinite(b).all() and (np.min(w) >= 0) and (np.max(w) <= 1) and (np.max(abs(w.sum(1) - 1)) <= 1e-06) and np.all(np.linalg.det(ib[:, :3, :3]) > 1e-08), 'invalid weighted geometry')
    return ([s.casefold() for s in t['bones']], b, w, ib, p, t['ticks'])

def position(ms, slot, uv, f, limit):
    b, w, ib, target, ticks = uv
    t = round(2 * (f - 1))
    at = ticks.index(t)
    rows = len(b)
    hm = np.asarray(ms, dtype='<f4') @ ib
    A = np.zeros((len(w), 3, 3), dtype='<f4')
    t = np.zeros((len(w), 3), dtype='<f4')
    for i, m in enumerate(hm):
        A += w[:, i, None, None] * m[:3, :3]
        t += w[:, i, None] * m[:3, 3]
    native = A @ b[at if rows > 1 else 0][..., None]
    error = float(np.linalg.norm(native[..., 0] + t - target[at, :, :3], axis=1).max())
    need(error <= limit, f'mesh-{slot:02} f{f}: bad pairing {error:.9f}u')
    return error
