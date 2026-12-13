# SPDX-License-Identifier: GPL-3.0-or-later
from argparse import ArgumentParser
from pathlib import Path
from tempfile import TemporaryDirectory
import json, struct, sys
sys.dont_write_bytecode = True
import numpy as np
from mathutils import Matrix
from head_corridor_probe import E, X
from owned_head_collar_clearance_qa import LAST_ENTRY, LAST_WORN

def check(b, s):
    if not b:
        raise ValueError(s)

def native(f):
    return 253.0 <= f < 460.0

def frames():
    return tuple(sorted(set([E[0] + q / 4 for q in range(49)] + [X[0] + q / 4 for q in range(49)] + [LAST_ENTRY, LAST_WORN, 253.0 - 1.0 / 64, 253.0 + 1.0 / 64, 460.0 - 1.0 / 64, 460.0 + 1.0 / 64])))

def row(bank, s):
    s = min(max(0.0, s), len(bank) - 1.0)
    k = int(s)
    h = min(k + 1, len(bank) - 1)
    r = s - k
    return (1.0 - r) * bank[k] + r * bank[h]

def weights_to_vel(P):
    check(P.shape == (4, 4) and np.isfinite(P).all() and (np.max(abs(P[3] - [0.0, 0.0, 0.0, 1.0])) < 1e-05), 'Nonfinite/nonaffine transform not admissible')
    singular = np.linalg.svd(P[:3, :3], compute_uv=False)
    check(np.linalg.det(P[:3, :3]) > 0.0 and singular.min() > 0.8 and (singular.max() < 1.2) and (np.linalg.norm(P[:3, 3]) < 256.0), 'Unsafe reflected/scaled or out-of-local-space visual palette')
    return (float(singular.min()), float(singular.max()))
HEADER = struct.Struct('<8sHH')
ROW_HDR = struct.Struct('<B3xf')
MAGIC = b'F4PHQA1\x00'
CODECS = (0, 1, 2)

def phase(f):
    return 0 if f < 253.0 else 1 if f < 460.0 else 2
