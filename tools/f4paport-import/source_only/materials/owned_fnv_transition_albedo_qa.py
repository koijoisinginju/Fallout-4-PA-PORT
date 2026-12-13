# SPDX-License-Identifier: GPL-3.0-or-later
"""Source-only FNV transition descriptor fallback atlases; never mounted or live."""
import argparse
from copy import deepcopy
from hashlib import sha256
from io import BytesIO
import json
import math
from pathlib import Path
import re
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
from PIL import Image
LOCK = {k: False for k in ('installable', 'installation_allowed', 'mount_allowed', 'production_approved', 'runtime_loader_executed', 'live_facegen_proven')}
CACHE = 'F4PAPORT-v2/mesh-cache/'
MESH_BSA = 'Fallout - Meshes.bsa'
TEX_BSA = 'Fallout - Textures.bsa'
BODY, HEAD, HAND = ('textures/characters/male/' + x + '.dds' for x in ('upperbodymale', 'headhuman', 'handmale'))
UNDERWEAR = 'textures/armor/underwear/underwearm.dds'
SHAPES = {'mesh-07': ('_male/upperbody', 'Arms:0', UNDERWEAR, 0, 602, 956), 'mesh-08': ('_male/upperbody', 'Arms:1', BODY, 0, 650, 1026), 'mesh-11': ('head/headhuman', 'HeadMale', HEAD, 1, 1211, 2294), 'mesh-12': ('_male/lefthand', 'LeftHand:0', HAND, 2, 780, 1312), 'mesh-14': ('_male/righthand', 'RightHand:0', HAND, 2, 780, 1312), 'mesh-02': ('head/headhuman', 'HeadMale', HEAD, 5, 1211, 2294)}
ATLAS = {0: (BODY, 1024, 'body'), 1: (HEAD, 1024, 'head'), 2: (HAND, 256, 'hand'), 5: (HEAD, 1024, 'head')}
NAMES = {f'fnv-{x}-fallback.png.nvqa' for _, _, x in ATLAS.values()}
DOC, STOP = ('OWNED-FNV-TRANSITION-ALBEDO.QA.json', 'F4PAPORT-incomplete.json')
ALIAS = lambda i: CACHE + f'image-{i:03}.png'

def need(ok, msg):
    if not ok:
        raise ValueError(msg)

def read(p, cap):
    need(p.is_file() and p.resolve() == p.absolute() and (p.stat().st_size <= cap), f'Cannot read redirected, missing or oversized member {p.name}')
    return p.read_bytes()

def tool(a, *args):
    p = subprocess.run([a.tool, *args], capture_output=True, timeout=75, creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
    need(p.returncode == 0, 'FNV original archive/shape decoder failed: ' + p.stderr.decode(errors='replace')[-400:])
    return p.stdout

def extract(a, archive, member, path, cap):
    tool(a, 'bsa', 'extract', a.fnv / archive, member, path)
    return read(path, cap)

def native_graph(nif, shape):
    need(nif.get('schema') == 'fnv.nif.decode/1', 'Wrong native NIF schema')
    b = nif['blocks']
    need(all((x['index'] == i for i, x in enumerate(b))), 'Original NIF index mismatch')

    def ref(i, t):
        need(type(i) is int and 0 <= i < len(b) and (b[i]['type'] in t), 'Bad native NIF reference')
        return b[i]['fields']
    s, = (x['fields'] for x in b if x['type'] in {'NiTriShape', 'NiTriStrips'} and x['fields'].get('name') == shape)
    l, = (ref(i, {'BSShaderPPLightingProperty'}) for i in s['properties'] if type(i) is int and 0 <= i < len(b) and (b[i]['type'] == 'BSShaderPPLightingProperty'))
    tex = ref(l['texture_set'], {'BSShaderTextureSet'})['textures']
    need(len(tex) == 6 and tex[0], 'Missing native FNV diffuse material pointer')
    path = tex[0].replace(chr(92), '/').lower()
    need(re.fullmatch('textures/(?:[a-z0-9_]+/)*[a-z0-9_]+\\.dds', path), 'Non-native texture pointer')
    return (path, ref(s['data'], {'NiTriShapeData', 'NiTriStripsData'})['uv_sets'][0])
