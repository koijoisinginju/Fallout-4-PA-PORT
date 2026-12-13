# SPDX-License-Identifier: GPL-3.0-or-later
"""Original-source 18:0 / 19:0 / 19:1 material connection. Diagnostic only."""
from argparse import ArgumentParser
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
sys.dont_write_bytecode = True
import numpy as np
SCHEMA = 'f4paport.owned-three-slot-tint-link-qa/1'
HAND, BODY, NECK = ('mesh-18:0', 'mesh-19:0', 'mesh-19:1')
KEYS = {HAND, BODY, NECK}
HEAD_EGT = 'meshes/characters/head/headhuman.egt'
PROTECTED = {'mount_allowed': False, 'installable': False, 'production_approved': False}

def need(ok, why):
    if not ok:
        raise ValueError(why)

def digest(x):
    return sha256(x).hexdigest()

def ident(x):
    return {'bytes': len(x), 'sha256': digest(x)}

def body_tri(body):
    loops, tris = ([], [])
    for f, coords in zip(body['faces'], body['uv'], strict=True):
        begin = len(loops)
        loops.extend(coords)
        tris.extend(((f[0], f[i], f[i + 1], begin, begin + i, begin + i + 1, 0) for i in range(1, len(f) - 1)))
    return (np.asarray(tris, dtype='<u4'), np.asarray(loops, dtype='<f4'))

def sampled_uv_footprint(uv, radius, side):
    """Exact box/triangle separating-axis check for possible bilinear taps."""
    mask = np.zeros((side, side), dtype=bool)
    for p in uv * side - 0.5:
        p0, p1 = (p.min(axis=0), p.max(axis=0))
        lo = np.maximum(np.ceil(p0 - radius - 1e-07).astype(int), 0)
        hi = np.minimum(np.floor(p1 + radius + 1e-07).astype(int), side - 1)
        x0, y0 = lo
        x1, y1 = hi
        if (hi < lo).any():
            continue
        y, x = np.mgrid[y0:y1 + 1, x0:x1 + 1]
        selected = np.ones(x.shape, dtype=bool)
        for a, b in zip(p, np.roll(p, -1, axis=0), strict=True):
            n = np.array((b[1] - a[1], a[0] - b[0]))
            span = radius * np.abs(n).sum() + 1e-08
            t = p @ n
            v = x * n[0] + y * n[1]
            selected &= (t.min() - span <= v) & (v <= t.max() + span)
        mask[y0:y1 + 1, x0:x1 + 1] |= selected
    return mask

def mask_raw(raw, side):
    need(len(raw) == side * side * 4, 'Wrong role UV lookup dimensions')
    values = np.frombuffer(raw, dtype='<u2').reshape(side, side, 2)[::-1]
    valid = (values < 65535).all(axis=2)
    need(np.all(values[~valid] == 65535), 'Mixed missing-coordinate sentinel')
    return (values, valid)

def replace_role(tris, ix):
    need(tris.shape == (2688, 7) and (not tris[:, 6].any()) and (ix.shape == (2688,)), 'Invalid mesh-19 source topology or prior role')
    out = tris.copy()
    out[:, 6] = ix
    need(ix.sum() == 311 and len(set(map(int, out[ix, :3].ravel()))) == 189, 'Unexpected collar topology ownership')
    return out

def source_egt_modes(raw, shape):
    h, w = shape
    head = struct.unpack_from('<8sIIIII', raw)
    n = h * w * 3
    need(head == (b'FREGT003', h, w, 50, 0, 81) and len(raw) == 64 + 50 * (4 + n), 'Wrong native f32 EGT modes')
    modes = [(struct.unpack_from('<f', raw, 64 + k * (4 + n))[0], np.frombuffer(raw, dtype=np.int8, count=n, offset=68 + k * (4 + n)).reshape(3, h, w).transpose((1, 2, 0))) for k in range(50)]
    need(np.all(np.isfinite([x[0] for x in modes])), 'Invalid original EGT scale')
    return modes

def bilinear(image, uv):
    h, w = image.shape[:2]
    xy = np.clip(uv * np.array([w, h], np.float32) - np.float32(0.5), 0, np.array([w - 1, h - 1], np.float32))
    x, y = xy.astype(int).T
    x2, y2 = (np.minimum(x + 1, w - 1), np.minimum(y + 1, h - 1))
    fx, fy = (xy - np.stack((x, y), axis=1).astype(np.float32)).T
    lo = image[y, x] * (1 - fx[:, None]) + image[y, x2] * fx[:, None]
    hi = image[y2, x] * (1 - fx[:, None]) + image[y2, x2] * fx[:, None]
    return lo * (1 - fy[:, None]) + hi * fy[:, None]

def project(raw, side, image):
    v, good = mask_raw(raw, side)
    dest = np.zeros((*good.shape, 3), dtype=np.float32)
    dest[good] = bilinear(image, v[good].astype(np.float32) / np.float32(65534)).astype('<f2').astype(np.float32)
    return dest

def egt_replay(blobs, maps, tone, neck_covered, taps, fabric):
    modes = {k: source_egt_modes(b, (256, 256) if k == 'native_head' else (32, 32)) for k, b in blobs.items()}
    hp = np.argwhere(tone['head_sample'])[:, ::-1]
    uv = (hp.astype(np.float32) + np.float32(0.5)) / np.asarray(tone['head'].shape[1::-1], np.float32)
    uv[:, 1] = 1.0 - uv[:, 1]
    effects = [float(np.median(bilinear(m.astype(np.float32) * s, uv)[:, 0])) for s, m in modes['native_head']]
    idx = int(np.argmax(np.abs(effects)))
    need(abs(effects[idx]) > 0.1, 'No signed stock HeadHuman mode')
    rim = tone['body_sample'] & neck_covered
    need(rim.any(), 'No role-owned sampled skin at the rim')
    results = {}
    for name, sign in (('neutral', 0), ('darker', -1), ('lighter', 1)):
        coef = np.float32(sign * np.sign(effects[idx]) * min(3.0, 18.0 / abs(effects[idx])))
        fields = {k: (m[idx][1].astype(np.float32) * (coef * np.float32(m[idx][0]))).astype('<f2').astype(np.float32) for k, m in modes.items()}
        body = project(maps[BODY], 640, fields[BODY])
        neck = project(maps[NECK], 640, fields[BODY])
        hand = project(maps[HAND], 512, fields[HAND])
        need(np.array_equal(body[taps], neck[taps]) and (not np.any(neck[~taps])) and (not np.any(neck[fabric])), 'Collar offset leakage or discontinuity')
        base = tone['atlas'][rim, :3] * 255.0
        face = tone['head'][tone['head_sample'], :3] * 255.0
        tint = base + neck[rim]
        heads = face + bilinear(fields['native_head'], uv)
        need(np.all((tint >= 0) & (tint <= 255)) and np.all((heads >= 0) & (heads <= 255)), 'Controlled source color variants clipped')
        results[name] = {'body_rim_median': np.median(tint, axis=0).tolist(), 'stock_head_rim_median': np.median(heads, axis=0).tolist(), 'shared_material_tap_max_difference': 0.0, 'hand_offset_nonzero': int(np.any(hand, axis=-1).sum())}
    return results
