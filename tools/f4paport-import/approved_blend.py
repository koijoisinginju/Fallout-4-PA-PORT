"""Hash-pinned local reference and cache validation for the F4PAPORT Prepare bridge.

This source contains no game data. Cache output is not an engine-ready receipt.
"""
import hashlib
import json
import os
from pathlib import Path, PureWindowsPath
import re
from tempfile import TemporaryDirectory

APPROVED_SHA256 = 'private approved-scene migration disabled in the source-only fork'
APPROVED_BYTES = 0
CACHE_MANIFEST = 'approved-v2-cache.json'
PHASES = {'entry':[1,252], 'worn':[253,459], 'exit':[460,580]}
HASH = re.compile(r'[0-9a-f]{64}')
REQUEST = re.compile(r'[A-Za-z0-9_-]{1,96}')
FILE = re.compile(r'(?:mesh-[0-9]{2}\.(?:p6|tri|uv)|image-[0-9]{3}\.(?:png|dds|jpg|bin))')


def local_path(path):
    return (path.is_absolute() and not path.is_symlink()
            and not path.is_junction() and path.resolve() == path)


def snapshot_scene(source, target):
    if APPROVED_BYTES == 0:
        raise ValueError("Legacy approved scenes are unavailable in the source-only fork")
    if source.suffix.lower() != '.blend' or not local_path(source) or not source.is_file():
        raise ValueError('Select the approved .blend file, not a shortcut or redirected path')
    digest = hashlib.sha256()
    size = 0
    with source.open('rb') as src, target.open('xb') as dst:
        if os.fstat(src.fileno()).st_size != APPROVED_BYTES:
            raise ValueError('Selected file is not the approved v2 .blend (size differs)')
        while chunk := src.read(1024 * 1024):
            size += len(chunk)
            if size > APPROVED_BYTES:
                raise ValueError('Selected .blend grew while being read')
            digest.update(chunk)
            dst.write(chunk)
    if size != APPROVED_BYTES or digest.hexdigest() != APPROVED_SHA256:
        raise ValueError('Selected .blend does not match the approved v2 content')


def unique_object(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError('Duplicate key in approved v2 export manifest')
        obj[key] = value
    return obj


def validate_structure(doc, sizes):
    if (not isinstance(doc, dict) or type(doc.get('schema')) is not int
            or doc['schema'] != 1 or doc.get('source_sha256') != APPROVED_SHA256
            or doc.get('fps') != 30 or doc.get('frame_start') != 1 or doc.get('frame_end') != 580
            or doc.get('phases') != PHASES or doc.get('ticks_per_frame') != 2
            or doc.get('closed_hands_begin_tick') != 503 or doc.get('basis') != 'blender-world'
            or doc.get('provenance') != 'local-approved-reference'):
        raise ValueError('Approved v2 cache does not match the accepted scene, timeline or basis')
    meshes = doc.get('meshes')
    if not isinstance(meshes,dict) or set(meshes) != {f'mesh-{i:02d}' for i in range(21)}:
        raise ValueError('The complete 21-mesh Courier is required')
    used = set()
    native_carriers = set()
    roles = []
    for key, m in meshes.items():
        role = m['role']
        roles.append(role)
        if role == 'courier-transition':
            ticks = list(range(504))+list(range(918,1159))
            if m['asset_id'] in ('Arms:0','Arms:1','LeftHand:0','RightHand:0'):
                native_carriers.add((m['asset_id'],m['vertex_count']))
        elif role == 'courier-worn':
            ticks = list(range(503 if m['asset_id']=='BaseMaleHands_reduced:0' else 504,918))
        else:
            raise ValueError('Unrecognized mesh role')
        if m['ticks'] != ticks:
            raise ValueError(f'Wrong authored frame coverage: {key}')
        for field, ext, count, unit in (('topology','tri','triangle_count',28),
                                       ('uv','uv','uv_count',8),('samples','p6','vertex_count',len(ticks)*24)):
            name = m[field]
            n = m[count]
            if (name != f'{key}.{ext}' or type(n) is not int or not 0 < n <= 16384
                    or sizes.get(name) != n*unit):
                raise ValueError(f'Wrong approved cache shape data: {key}.{ext}')
            used.add(name)
        for material in m['materials']:
            for img in material['images']:
                name=img['file']
                if not name.startswith('image-') or name not in sizes:
                    raise ValueError(f'Missing approved cache texture for {key}')
                used.add(name)
    if (roles.count('courier-transition')!=11 or roles.count('courier-worn')!=10
        or native_carriers != {('Arms:0',602),('Arms:1',650),('LeftHand:0',780),('RightHand:0',780)}
        or used != set(sizes)):
        raise ValueError('Approved v2 cache is incomplete or contains unowned data')


def validate_cache(root):
    if not root.is_dir() or not local_path(root):
        raise ValueError('Approved v2 export has no ordinary cache folder')
    manifest = root / CACHE_MANIFEST
    if (not manifest.is_file() or not local_path(manifest)
            or not 0 < manifest.stat().st_size <= 256 * 1024):
        raise ValueError('Approved v2 export is missing its bounded manifest')
    doc = json.loads(manifest.read_text(encoding='utf8'), object_pairs_hook=unique_object)
    expected = doc.get('files') if isinstance(doc,dict) else None
    if not isinstance(expected, dict) or not 0 < len(expected) <= 128:
        raise ValueError('Approved v2 export manifest has no bounded file list')
    files = {}
    for p in root.iterdir():
        if p == manifest:
            continue
        if not p.is_file() or not local_path(p) or not FILE.fullmatch(p.name):
            raise ValueError('Unexpected file, directory or activation marker in approved v2 export')
        files[p.name] = p
    if set(expected) != set(files):
        raise ValueError('Approved v2 export files do not match its manifest')
    sizes = {}
    for name,p in files.items():
        info = expected[name]
        if (not isinstance(info,dict) or set(info) != {'sha256','bytes'}
            or not isinstance(info['sha256'],str) or not HASH.fullmatch(info['sha256'])
            or type(info['bytes']) is not int or not 0 < info['bytes'] <= 128*1024*1024
            or p.stat().st_size != info['bytes']):
            raise ValueError(f'Invalid cache entry: {name}')
        with p.open('rb') as src:
            if hashlib.file_digest(src,'sha256').hexdigest() != info['sha256']:
                raise ValueError(f'Approved v2 cache checksum mismatch: {name}')
        sizes[name]=info['bytes']
    if sum(sizes.values()) > 256*1024*1024:
        raise ValueError('Approved v2 cache is too large')
    validate_structure(doc,sizes)
    return doc


def prepare_cache(*, scene, profile, blender, exporter, request, cancel, run_stage):
    if not REQUEST.fullmatch(request or '') or PureWindowsPath(request).is_reserved():
        raise ValueError('Prepare needs a valid launcher request ID')
    if not profile.is_dir() or not local_path(profile):
        raise ValueError('Approved v2 preparation needs an ordinary existing isolated profile')
    if not exporter.is_file() or not local_path(exporter):
        raise ValueError('Package build does not contain the approved v2 Blender exporter')
    staging = profile / 'f4paport-approved-cache'
    if not local_path(staging):
        raise ValueError('Approved v2 cache folder must not redirect outside the profile')
    staging.mkdir(exist_ok=True)
    if not staging.is_dir() or not local_path(staging):
        raise ValueError('Expected ordinary approved v2 cache directory')
    destination = staging / request
    if destination.exists() or not local_path(destination):
        raise ValueError('This approved v2 Prepare request already has a cache or redirect')
    with TemporaryDirectory(prefix='.approved-v2-',dir=staging) as temp:
        directory=Path(temp)
        copy=directory/'approved-v2.blend'
        payload=directory/'payload'
        snapshot_scene(scene,copy)
        payload.mkdir()
        run_stage([blender,'--factory-startup','--disable-autoexec','--background',copy,
                   '--python-exit-code','91','--python',exporter,'--',
                   '--expected-sha256',APPROVED_SHA256,'--output',payload],cancel)
        from approved_scene_gate import validate_scene
        validate_scene(payload)
        if cancel is not None and cancel.exists():
            raise ValueError('Cancelled before retaining the approved v2 cache')
        if destination.exists() or not local_path(destination):
            raise ValueError('Approved v2 cache destination changed during Prepare')
        payload.rename(destination)
    return destination
