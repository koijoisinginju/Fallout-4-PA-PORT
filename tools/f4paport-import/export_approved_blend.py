"""Export evaluated geometry from the explicitly selected, locally owned Blender reference.

This program contains no proprietary game data. The output contains locally
licensed geometry and textures. The output must remain outside the source tree.
This cache is not an engine-ready receipt. Never enable a mod from this manifest alone.
"""
from __future__ import annotations
import argparse
from contextlib import ExitStack
import hashlib
import json
from pathlib import Path
import sys
import bpy
import numpy as np

SCENE = 'Courier | Native FO4 armor cycle'
COURIER = '03 | New Vegas - Courier'
PHASES = {'entry': [1, 252], 'worn': [253, 459], 'exit': [460, 580]}
MARKERS = {'COURIER ENTRY': 1, 'CLOSED': 253, 'FO4 WALK START': 261,
           'FO4 WALK': 315, 'FO4 WALK STOP': 387, 'COURIER EXIT': 460}
# Local QA key is stable even if armature or generated mesh data names change.


EXPECTED_MESHES = {('Courier v2 | EyeLeftHuman:0', 'courier-worn'): 49,
 ('Courier v2 | EyeRightHuman:0', 'courier-worn'): 49,
 ('Courier v2 | HeadMale', 'courier-worn'): 1211,
 ('Courier v2 | MouthHuman:0', 'courier-worn'): 27,
 ('Courier v2 | TeethLowerHuman:0', 'courier-worn'): 14,
 ('Courier v2 | TeethUpperHuman:0', 'courier-worn'): 14,
 ('Courier v2 | TongueHuman:0', 'courier-worn'): 27,
 ('Courier | Arms:0', 'courier-transition'): 602,
 ('Courier | Arms:1', 'courier-transition'): 650,
 ('Courier | EyeLeftHuman:0', 'courier-transition'): 49,
 ('Courier | EyeRightHuman:0', 'courier-transition'): 49,
 ('Courier | HeadMale', 'courier-transition'): 1211,
 ('Courier | LeftHand:0', 'courier-transition'): 780,
 ('Courier | MouthHuman:0', 'courier-transition'): 27,
 ('Courier | RightHand:0', 'courier-transition'): 780,
 ('Courier | TeethLowerHuman:0', 'courier-transition'): 14,
 ('Courier | TeethUpperHuman:0', 'courier-transition'): 14,
 ('Courier | TongueHuman:0', 'courier-transition'): 27,
 ('FO4 frame | BaseMaleHands_reduced:0', 'courier-worn'): 2237,
 ('FO4 | BaseMaleBody | Courier underwear', 'courier-worn'): 1529,
 ('FO4 | native cuff strips from frame.nif', 'courier-worn'): 106}


def sha256_file(path):
    with path.open('rb') as src:
        return hashlib.file_digest(src, 'sha256').hexdigest()


def data_array(collection, prop, width, dtype):
    out = np.empty(len(collection) * width, dtype=dtype)
    collection.foreach_get(prop, out)
    return out.reshape(-1, width)


def world_geometry(obj, mesh):
    matrix = np.asarray(obj.matrix_world, dtype=np.float32)
    cov = matrix[:3, :3]
    points = data_array(mesh.vertices, 'co', 3, np.float32) @ cov.T + matrix[:3, 3]
    normal = data_array(mesh.vertices, 'normal', 3, np.float32) @ np.linalg.inv(cov)
    normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1.e-20)
    return np.ascontiguousarray(np.concatenate((points, normal), axis=1), dtype='<f4')


def topology(mesh):
    mesh.calc_loop_triangles()
    tris = mesh.loop_triangles
    verts = data_array(tris, 'vertices', 3, np.int32)
    loops = data_array(tris, 'loops', 3, np.int32)
    mat = data_array(tris, 'material_index', 1, np.int32)
    active_uv = mesh.uv_layers.active
    if active_uv is None:
        uv = np.zeros((len(mesh.loops), 2), dtype='<f4')
    else:
        uv = data_array(active_uv.uv, 'vector', 2, np.float32).astype('<f4', copy=False)
    # topology.bin = u32[v0,v1,v2,uv0,uv1,uv2,material] per triangle.
    return np.concatenate((verts, loops, mat), axis=1).astype('<u4', copy=False), uv


def material_dict(slots, images, out):
    result = []
    for slot in slots:
        material = slot.material
        image_refs = []
        if material and material.node_tree:
            for node in material.node_tree.nodes:
                image = getattr(node, 'image', None)
                if image is None or node.type != 'TEX_IMAGE':
                    continue
                if image not in images:
                    packed = image.packed_file
                    if not packed or not packed.size:
                        raise RuntimeError(f'external or empty image in selected scene: {image.name}')
                    raw = bytes(packed.data)
                    suffix = ('.png' if raw.startswith(bytes.fromhex('89504e470d0a1a0a')) else
                              '.dds' if raw.startswith(b'DDS ') else
                              '.jpg' if raw.startswith(bytes.fromhex('ffd8ff')) else '.bin')
                    rel = f'image-{len(images):03d}{suffix}'
                    if out is not None:
                        (out / rel).write_bytes(raw)
                    images[image] = rel
                image_refs.append({'file': images[image], 'node': node.name,
                                   'space': image.colorspace_settings.name})
        result.append({'name': material.name if material else '', 'images': image_refs,
                       'diffuse': tuple(material.diffuse_color) if material else [1, 1, 1, 1]})
    return result


def checked_courier(scene):
    matches = [c for c in scene.collection.children if c.name == COURIER]
    if len(matches) != 1:
        raise RuntimeError('approved Courier collection missing')
    c = matches[0]
    transition = set(c.objects)
    all_meshes = sorted((o for o in c.all_objects if o.type == 'MESH'), key=lambda x: x.name)
    roles = [(o, 'courier-transition' if o in transition else 'courier-worn') for o in all_meshes]
    got = {(o.name, role): len(o.data.vertices) for o, role in roles}
    if len(roles) != len(EXPECTED_MESHES) or got != EXPECTED_MESHES:
        raise RuntimeError('approved Courier mesh identity, role or bind topology changed')
    if (scene.frame_start, scene.frame_end, scene.render.fps, scene.render.fps_base) != (1,580,30,1):
        raise RuntimeError('unexpected reference timeline')
    if {m.name: m.frame for m in scene.timeline_markers} != MARKERS:
        raise RuntimeError('selected file does not contain the expected phase boundaries')
    return roles


def capture(scene, reference_sha256, output=None, ticks=None):
    """Capture ticks 0..1158, in half-frames from Blender frame 1.

    Call with output=None for a topology and visibility probe without writes.
    Stores Blender world coordinates; no implicit conversion to the game's actor basis.
    Outer plates and the mechanical frame stay in their native runtime path.
    """
    if bpy.context.scene != scene:
        raise RuntimeError('capture requires the selected active scene')
    items = checked_courier(scene)
    if ticks is None:
        ticks = range(1159)
    ticks = list(ticks)
    if output is not None and ticks != list(range(1159)):
        raise RuntimeError('partial outputs must not be installed')
    images, catalog, topo_by_key, captured = {}, {}, {}, {}
    original = (scene.frame_current, scene.frame_subframe)
    try:
        with ExitStack() as streams:
            raw_out = {}
            for tick in ticks:
                scene.frame_set(1 + tick // 2, subframe=(tick % 2) / 2)
                deps = bpy.context.evaluated_depsgraph_get()
                visible = set()
                for index, (o, role) in enumerate(items):
                    # Use authored object keys, not the user's temporary collection toggles.
                    if o.hide_viewport != o.hide_render:
                        raise RuntimeError(f'divergent visibility at tick {tick}: {o.name}')
                    if o.hide_viewport:
                        continue
                    evaluated = o.evaluated_get(deps)
                    mesh = evaluated.to_mesh()
                    name = o.name.split(' | ')[-1]
                    key = f'mesh-{index:02d}'
                    try:
                        coords = world_geometry(evaluated, mesh)
                        tris, uv = topology(mesh)
                        # Topology and UV are frame-invariant; positions/normals are not.
                        signature = hashlib.sha256(tris.tobytes() + uv.tobytes()).hexdigest()
                        if key not in catalog:
                            expected = EXPECTED_MESHES[o.name, role]
                            if expected is not None and len(coords) != expected:
                                raise RuntimeError(f'wrong evaluated carrier vertex count: {o.name}')
                            catalog[key] = dict(role=role, name=o.name, asset_id=name,
                                  vertex_count=len(coords), triangle_count=len(tris), uv_count=len(uv),
                                  topology=key+'.tri', uv=key+'.uv', samples=key+'.p6',
                                  ticks=[], materials=material_dict(o.material_slots, images, output))
                            topo_by_key[key] = signature
                            if output is not None:
                                (output / (key+'.tri')).write_bytes(tris.tobytes())
                                (output / (key+'.uv')).write_bytes(uv.tobytes())
                                raw_out[key] = streams.enter_context((output / (key+'.p6')).open('xb'))
                        elif signature != topo_by_key[key] or len(coords) != catalog[key]['vertex_count']:
                            raise RuntimeError(f'varying topology at tick {tick}: {o.name}')
                        if not np.isfinite(coords).all():
                            raise RuntimeError(f'non-finite evaluated geometry at tick {tick}: {o.name}')
                        catalog[key]['ticks'].append(tick)
                        visible.add((o.name, role))
                        if output is not None:
                            raw_out[key].write(coords.tobytes())
                        else:
                            captured[(key,tick)] = coords
                    finally:
                        evaluated.to_mesh_clear()
                # Tuned handoff: the native closed-frame hands first appear at 252.5.
                # The other nine worn meshes (including face) switch at 253 exactly.
                expected_role = 'courier-worn' if 504 <= tick < 918 else 'courier-transition'
                expected = {k for k in EXPECTED_MESHES if k[1] == expected_role}
                if tick == 503:
                    expected.add(('FO4 frame | BaseMaleHands_reduced:0', 'courier-worn'))
                if visible != expected:
                    raise RuntimeError(f'pilot visibility mismatch at tick {tick}: {sorted(visible ^ expected)}')
    finally:
        scene.frame_set(original[0], subframe=original[1])
    files = ({p.name:{'bytes':p.stat().st_size,'sha256':sha256_file(p)}
              for p in sorted(output.iterdir()) if p.is_file()} if output is not None else {})
    result = dict(schema=1, source_sha256=reference_sha256, fps=30, frame_start=1, frame_end=580,
                  phases=PHASES, ticks_per_frame=2, markers=MARKERS, basis='blender-world',
                  provenance='local-approved-reference', meshes=catalog, files=files,
                  closed_hands_begin_tick=503)
    if output is not None:
        (output / 'approved-v2-cache.json').write_text(json.dumps(result,separators=(',',':'))+chr(10), encoding='utf8')
    return result, captured


def main(args):
    parser = argparse.ArgumentParser()
    parser.add_argument('--expected-sha256', required=True)
    parser.add_argument('--output', required=True, type=Path)
    opts = parser.parse_args(args)
    if bpy.context.preferences.filepaths.use_scripts_auto_execute:
        raise RuntimeError('open with --disable-autoexec before loading the reference')
    source = Path(bpy.data.filepath)
    if not source.is_file() or sha256_file(source) != opts.expected_sha256.lower():
        raise RuntimeError('loaded file is not the hash-pinned approved reference')
    if bpy.data.libraries or bpy.context.scene.name != SCENE:
        raise RuntimeError('approved reference must be self-contained and active')
    output = opts.output.resolve()
    if not output.is_dir() or any(output.iterdir()):
        raise RuntimeError('export needs a dedicated existing empty staging folder')
    capture(bpy.context.scene, opts.expected_sha256.lower(), output=output)


if __name__ == '__main__':
    main(sys.argv[sys.argv.index('--')+1:])
