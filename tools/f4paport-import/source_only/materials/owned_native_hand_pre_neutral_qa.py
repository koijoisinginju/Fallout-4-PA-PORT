# SPDX-License-Identifier: GPL-3.0-or-later
"""Read the original pre-neutral FO4 hands diffuse, for nonmountable QA only."""
from argparse import ArgumentParser
from copy import deepcopy
from hashlib import sha256
from importlib import import_module
from io import BytesIO
import json, math, struct, sys
from pathlib import Path
from tempfile import TemporaryDirectory
from PIL import Image, ImageChops, ImageDraw, ImageFilter
sys.dont_write_bytecode = True
FRAME = 'meshes/actors/powerarmor/characterassets/frame.nif'
SHAPE = 'BaseMaleHands_reduced:0'
BGSM = 'materials/actors/character/basehumanmale/basehumanmaleskinhands.bgsm'
TEXTURES = 'Fallout4 - Textures2.ba2'
CACHE = 'F4PAPORT-v2/mesh-cache/'
ROLE = CACHE + 'image-003.png'
WIRE = 'fo4-native-hand-pre-neutral.png.nvqa'
LOCK = {x: False for x in ('installable', 'installation_allowed', 'mount_allowed', 'production_approved', 'runtime_loader_executed', 'replaces_neutral_or_tint', 'legacy_activation_emitted')}

def require(ok, msg):
    if not ok:
        raise ValueError(msg)

def ident(b):
    return {'bytes': len(b), 'sha256': sha256(b).hexdigest()}

def npath(s):
    return s.replace(chr(92), '/').lower()

def source(a):
    sys.path.insert(0, str(a.importer))
    from armor_materials import read_dx10_top
    from prepare_inputs import read_gnrl
    from verify_donors import load_decoder
    mf = 'Fallout4 - Meshes.ba2'
    bf = 'Fallout4 - Materials.ba2'
    _, raw = next(read_gnrl(a.fo4 / mf, [FRAME]))
    load_decoder(a.addon)
    nif = import_module('_t45_local_decoder.pyn.pynifly')
    nif.NifFile.Load(str(a.addon / 'NiflyDLL.dll'))
    with TemporaryDirectory(dir=a.scratch, prefix='original-fo4-hand-') as d:
        p = Path(d) / 'frame.nif'
        p.write_bytes(raw)
        with nif.NifFile(str(p)) as f:
            s, = (x for x in f.shapes if x.name == SHAPE)
            require(npath(s.shader.name) == BGSM and len(s.verts) == 2237 and (len(s.tris) == 1326), 'Found another FO4 shape/hand material')
            direct = {x: npath(s.textures[x]) for x in ('Diffuse', 'Normal')}
            uv = tuple((tuple(v) for v in s.uvs))
            faces = tuple((tuple(t) for t in s.tris))
    _, bgsm = next(read_gnrl(a.fo4 / bf, [BGSM]))
    require(ident(bgsm) == {'bytes': 416, 'sha256': '226fe900323ad95cb88040fa27a7b104e799a2ddeb84082144951586186ab6b6'} and bgsm[:8] == b'BGSM\x02\x00\x00\x00', 'Unsupported original hand BGSM')
    for kind, off in (('Diffuse', 63), ('Normal', 118)):
        n, = struct.unpack_from('<I', bgsm, off)
        b = bgsm[off + 4:off + 4 + n]
        require(n == 51 and b[-1:] == b'\x00' and (direct[kind] == 'textures/' + npath(b[:-1].decode('ascii'))), 'Frame NIF/Packed BGSM material disagree')
    dds = dict(read_dx10_top(a.fo4 / TEXTURES, direct.values()))
    rawd = dds[direct['Diffuse']]
    require(struct.unpack_from('<I', rawd, 128) == (71,), 'Unexpected diffuse BC format')
    with Image.open(BytesIO(rawd)) as i:
        i.load()
        im = i.copy()
    require(im.mode == 'RGBA' and im.size == (2048, 2048) and (im.getchannel('A').getextrema() == (255, 255)), 'Wrong original hand atlas dimensions, channels or alpha')
    out = BytesIO()
    im.save(out, 'PNG', compress_level=6)
    src = {'nif': {'archive': mf, 'member': FRAME, 'shape': SHAPE, **ident(raw)}, 'material': {'archive': bf, 'member': BGSM, **ident(bgsm)}, 'dds': {k: {'archive': TEXTURES, 'member': n, 'reconstructed_top_dds': ident(dds[n])} for k, n in direct.items()}}
    return (src, im, out.getvalue(), uv, faces)

def chart(uv, faces):
    require(len(uv) == 2237 and len(faces) == 1326 and all((math.isfinite(x) and abs(x) <= 4 for p in uv for x in p)) and all((len(t) == 3 and min(t) >= 0 and (max(t) < len(uv)) for t in faces)), 'Bad native hand chart')
    mask = Image.new('L', (2048, 2048))
    pen = ImageDraw.Draw(mask)
    for t in faces:
        pen.polygon([(uv[i][0] * 2048 - 0.5, uv[i][1] * 2048 - 0.5) for i in t], fill=255)
    require(mask.histogram()[255] == 612301, 'Unexpected native hand chart footprint')
    return mask
