# SPDX-License-Identifier: GPL-3.0-or-later
"""Original FO4 cuff texture pair and owned wire alias; nonmountable offline QA."""
import argparse
from copy import deepcopy
from hashlib import sha256
from importlib import import_module
from io import BytesIO
import json
import math
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory
from PIL import Image
sys.dont_write_bytecode = True
ROLE = 'mesh-20:0'
CACHE, HANDOFF = ('F4PAPORT-v2/mesh-cache/', 'F4PAPORT-v2/handoffs/')
NIF = 'meshes/actors/powerarmor/characterassets/frame.nif'
SHAPE = 'basesuit_reduced:0'
BGSM = 'materials/clothes/vaultsuit/vaultsuit111.bgsm'
ARCHIVES = ('Fallout4 - Meshes.ba2', 'Fallout4 - Materials.ba2', 'Fallout4 - Textures1.ba2')
SAMPLES = ((8, 'Diffuse', 63, 71, 2048, 'RGBA', 'sRGB'), (9, 'Normal', 104, 83, 1024, 'RGB', 'Non-Color'))
ROLES = (CACHE + 'mesh-20.tri', CACHE + 'mesh-20.uv', CACHE + 'mesh-20.p6', HANDOFF + 'f459-mesh-20.p6')
LOCK = {'mount_allowed': False, 'installable': False, 'installation_allowed': False, 'production_approved': False, 'runtime_loader_executed': False}
NAMES = ('cuff-diffuse.png.nvqa', 'cuff-normal.png.nvqa')

def need(ok, reason):
    if not ok:
        raise ValueError(reason)

def identity(b):
    return {'bytes': len(b), 'sha256': sha256(b).hexdigest()}

def normpath(s):
    return s.replace(chr(92), '/').lower()

def stock_images(a):
    sys.path.insert(0, str(a.importer))
    from armor_materials import read_dx10_top
    from prepare_inputs import read_gnrl
    from verify_donors import load_decoder
    _, raw = next(read_gnrl(a.fo4 / ARCHIVES[0], [NIF]))
    load_decoder(a.addon)
    nif = import_module('_t45_local_decoder.pyn.pynifly')
    nif.NifFile.Load(str(a.addon / 'NiflyDLL.dll'))
    with TemporaryDirectory(dir=a.scratch, prefix='native-fo4-cuff-') as d:
        p = Path(d) / 'frame.nif'
        p.write_bytes(raw)
        with nif.NifFile(str(p)) as model:
            shape, = (s for s in model.shapes if s.name == SHAPE)
            need((len(shape.verts), len(shape.tris)) == (862, 1214) and normpath(shape.shader.name) == BGSM, 'Unexpected native frame cuff shape/material')
            direct = {label: normpath(shape.textures[label]) for _, label, *_ in SAMPLES}
    _, mat = next(read_gnrl(a.fo4 / ARCHIVES[1], [BGSM]))
    need(identity(mat) == {'bytes': 422, 'sha256': '8af879352b7c72e10ddcec7c6023a6aa847f39943bc4ca7fcce1215db2549e9b'} and mat[:8] == b'BGSM\x02\x00\x00\x00', 'Unsupported native FO4 BGSM material version/layout')
    declared = {}
    for _, label, off, *_ in SAMPLES:
        length, = struct.unpack_from('<I', mat, off)
        text = mat[off + 4:off + 4 + length]
        need(length == 37 and text.endswith(b'\x00'), 'Malformed native BGSM texture reference')
        declared[label] = 'textures/' + normpath(text[:-1].decode('ascii'))
    need(declared == direct and len(set(direct.values())) == 2, 'NIF/BGSM native texture semantics disagree')
    dds = dict(read_dx10_top(a.fo4 / ARCHIVES[2], direct.values()))
    pngs, aliases = ({}, {})
    for name, (idx, label, _, fmt, side, mode, space) in zip(NAMES, SAMPLES):
        b = dds[direct[label]]
        need(struct.unpack_from('<I', b, 128) == (fmt,), f'Wrong native {label} BC format')
        with Image.open(BytesIO(b)) as i:
            i.load()
            need(i.mode == mode and i.size == (side, side), f'Wrong native {label} channels/atlas extent')
            if label == 'Normal':
                need(i.getchannel('B').getextrema() == (0, 0), 'Native BC5 blue-channel semantics changed')
            decoded = identity(i.tobytes())
            out = BytesIO()
            i.save(out, 'PNG', compress_level=6)
        pngs[name] = out.getvalue()
        aliases[CACHE + f'image-{idx:03}.png'] = {'typed_role': ROLE, 'binding': label, 'space': space, 'atlas': [side, side], 'channels': mode, 'source': {'archive': ARCHIVES[2], 'member': direct[label], 'top_mip_dds': identity(b), 'dxgi': fmt}, 'decoded': decoded, 'wire': {'member': name, **identity(pngs[name])}}
    return (aliases, pngs, {'archive': ARCHIVES[0], 'member': NIF, 'shape': SHAPE, **identity(raw)}, {'archive': ARCHIVES[1], 'member': BGSM, **identity(mat)})

def coverage(loops, faces, side):
    hit = set()
    for f in faces:
        points = [(loops[k][0] * side - 0.5, (1 - loops[k][1]) * side - 0.5) for k in f]
        edges = list(zip(points, points[1:] + points[:1]))
        for py in range(math.ceil(min((v[1] for v in points))), math.floor(max((v[1] for v in points))) + 1):
            cross = [a + (b - a) * (py - y) / (z - y) for (a, y), (b, z) in edges if min(y, z) <= py < max(y, z)]
            if len(cross) == 2:
                l, r = sorted(cross)
                hit.update((py * side + x for x in range(math.ceil(l), math.floor(r) + 1)))
    return len(hit)
