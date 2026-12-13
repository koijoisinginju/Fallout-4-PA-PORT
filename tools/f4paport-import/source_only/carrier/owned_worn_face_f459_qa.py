# Original producer definitions, no legacy QA executable or old outputs.

TICKS = tuple(range(504, 918))
FRAMES = tuple((1.0 + 0.5 * t for t in TICKS))
B0 = 459.0
B1 = float(np.nextafter(np.float32(460.0), np.float32(-np.inf)))
PRIMARY = tuple((459.0 + i / 128.0 for i in range(128))) + (B1,)
ROWS = PRIMARY[::2]
EXTRA = tuple((B0 + (B1 - B0) * (i + 0.5) / 129.0 for i in range(129)))
_ALL = FRAMES + PRIMARY + EXTRA
PAIR = {'mesh-00': 'mesh-09', 'mesh-01': 'mesh-10', 'mesh-02': 'mesh-11', 'mesh-03': 'mesh-13', 'mesh-04': 'mesh-15', 'mesh-05': 'mesh-16', 'mesh-06': 'mesh-17'}
EXPECTED = {'mesh-00': (49, 81), 'mesh-01': (49, 81), 'mesh-02': (1211, 2294), 'mesh-03': (27, 38), 'mesh-04': (14, 12), 'mesh-05': (14, 12), 'mesh-06': (27, 36)}

def decoder_functions(source):
    doc = ast.parse(source.read_text(encoding='utf-8-sig'), filename=str(source))
    names = {'nif_asset', 'strip', 'oral', 'head'}
    funcs = [n for n in doc.body if isinstance(n, ast.FunctionDef) and n.name in names]
    roots = [n.value for n in doc.body if isinstance(n, ast.Assign) and len(n.targets) == 1 and isinstance(n.targets[0], ast.Name) and (n.targets[0].id == 'ORAL')]
    if len(roots) != 1 or len(funcs) != len(names) or any((n.decorator_list for n in funcs)):
        raise ValueError('Unrecognized original face reader')
    mod = {'Path': Path, 'TemporaryDirectory': TemporaryDirectory, 'import_module': import_module, 'sha256': sha256, 'json': json, 'subprocess': subprocess, 'np': np, 'Matrix': Matrix, 'fnv': fnv, 'tool': tool, 'addon': addon, '_nif_matrix': _nif_matrix, 'read_owned_head_basis': read_owned_head_basis, '_read_shapes': _read_shapes, 'load_decoder': load_decoder, 'ORAL': ast.literal_eval(roots[0])}
    exec(compile(ast.Module(body=funcs, type_ignores=[]), str(source), 'exec'), mod)
    return (mod['oral'], mod['head'], mod['ORAL'])

def checked_pose(M):
    m = np.asarray(M, dtype=np.float64)
    if m.shape != (4, 4) or not np.isfinite(m).all() or (not np.array_equal(m[3], (0.0, 0.0, 0.0, 1.0))):
        raise ValueError('Bad shared native Head matrix')
    R = m[:3, :3]
    if max(abs(m[:3, 3])) > 240.0 or abs(np.linalg.det(R) - 1.0) > 2e-05 or np.max(np.abs(R.T @ R - np.eye(3))) > 2e-05:
        raise ValueError('Shared native Head may not be scaled, reflected, sheared, or unbounded')
    return m

def encode(tr, uv, v, n):
    n = n / np.linalg.norm(n, axis=-1, keepdims=True)
    tr = np.asarray(tr, dtype='<u4')
    faces = np.column_stack((tr, np.arange(tr.size, dtype='<u4').reshape(-1, 3), np.zeros(len(tr), dtype='<u4'))).astype('<u4')
    return (faces.tobytes(), np.asarray(uv[tr].reshape(-1, 2), dtype='<f4').tobytes(), np.concatenate((v, n), axis=-1).astype('<f4').tobytes())

def axes(local, arr):
    R = arr[:, :3, :3]
    T = arr[:, :3, 3]
    xyz, no = local[:2]
    return (np.einsum('tij,nj->tni', R, xyz, optimize=True) + T[:, None, :], np.einsum('tij,nj->tni', R, no, optimize=True))

def validate(slot, data, ticks, local, common):
    expected_n, expected_f = EXPECTED[slot]
    if tuple(ticks) != TICKS or any((type(t) is not int for t in ticks)):
        raise ValueError('Native face clock must be exact 504..917')
    if len(data) != 3 or tuple(map(len, data)) != (28 * expected_f, 24 * expected_f, len(TICKS) * expected_n * 24):
        raise ValueError('Missing or truncated native face wire')
    F = np.frombuffer(data[0], dtype='<u4').reshape(expected_f, 7)
    UV = np.frombuffer(data[1], dtype='<f4').reshape(expected_f * 3, 2)
    P = np.frombuffer(data[2], dtype='<f4').reshape(len(TICKS), expected_n, 6)
    xyz, no, uv, tri = local[:4]
    if np.max(F[:, :3]) >= expected_n or not np.array_equal(F[:, :3], tri) or np.any(F[:, :3] == np.roll(F[:, :3], 1, axis=-1)) or (not np.array_equal(F[:, 3:6], np.arange(expected_f * 3).reshape(expected_f, 3))) or np.any(F[:, 6] != 0) or (not np.isfinite(UV).all()) or (not np.array_equal(UV, uv[tri].reshape(-1, 2))) or (not np.isfinite(P).all()) or (np.max(np.abs(P[..., :3])) > 256.0) or (np.max(np.abs(np.linalg.norm(P[..., 3:], axis=-1) - 1.0)) > 2e-05):
        raise ValueError('Wrong original topology/UV/normals/pose values')
    R = common[:, :3, :3]
    T = common[:, :3, 3]
    local_pos = np.einsum('tij,tni->tnj', R, P[..., :3] - T[:, None, :], optimize=True)
    local_no = np.einsum('tij,tni->tnj', R, P[..., 3:], optimize=True)
    local_no /= np.linalg.norm(local_no, axis=-1, keepdims=True)
    metrics = (float(np.linalg.norm(local_pos - xyz[None, :, :], axis=-1).max()), float(np.linalg.norm(local_no - no[None, :, :] / np.linalg.norm(no, axis=-1)[None, :, None], axis=-1).max()))
    if max(metrics) > 0.0001:
        raise ValueError('The seven parts must remain in the same rigid local head coordinates')
    return (P, metrics)

def build(source):
    oral, head, oral_rules = decoder_functions(source)
    with TemporaryDirectory(dir=A.scratch, prefix='owned-worn-face-') as t:
        w = Path(t)
        transition, _ = evaluate(fnv, fo4, tool, addon, w, (252.0,), guide_exit=True, include_head=True, include_torso=True)
        native = OwnedWornClock(fo4, addon, first_step_swing=True)
        at253 = native.sample(253.0)
        body = build_owned_body(fo4, fnv, tool, addon, w)
        weights = body['weights']
        mats = np.asarray([at253[b.casefold()] @ body['armor_rest'][b].inverted() for b in body['joints']])
        posed_body = np.einsum('vj,jkl,vl->vk', weights, mats[:, :3, :3], np.asarray(body['vertices']), optimize=True) + weights @ mats[:, :3, 3]
        stock, decl = read_owned_head_basis(fnv, tool, w, include_source_document=True)
        eyes = read_owned_eye_centers(fnv, tool, w)
        neck = prepare_neck_preview(stock, decl, eyes, posed_body, body['faces'], transition[252.0]['head_pose'], at253['head'])
        vertices, normals, uv, tri, skin, where = head(w)
        bone_local = np.asarray(Matrix(stock.bone).inverted() @ Matrix(stock.shape), dtype=np.float64)
        V = vertices @ bone_local[:3, :3].T + bone_local[:3, 3]
        N = normals @ bone_local[:3, :3].T
        parts = {'mesh-11': (V, N, uv, tri, {**where, 'driver': 'rigid stock HeadMale in stock Head local basis; no fitted neck weighting/morph'})}
        parts.update({k: read_owned(fnv, tool, w, *v) for k, v in SLOTS.items()})
        parts.update({k: oral(w, *v) for k, v in oral_rules.items()})
        raw_mats = [native.sample(f)['head'] for f in _ALL]
        raw = np.asarray(raw_mats, dtype=float)
        R = raw[:, :3, :3]
        raw_orth = float(np.max(np.abs(R.transpose(0, 2, 1) @ R - np.eye(3))))
        raw_det = float(np.max(np.abs(np.linalg.det(R) - 1.0)))
        if not np.isfinite(raw).all() or raw_orth > 0.0002 or raw_det > 0.0002:
            raise ValueError('Unexpected root-chain native Head stretch')
        nat_mats = [Matrix.LocRotScale(x.translation, x.to_quaternion().normalized(), None) for x in raw_mats]
        all_common = np.asarray([checked_pose(neck.evaluate(x)) for x in nat_mats])
        common = all_common[:len(FRAMES)]
        same_axes = max((float(np.max(np.abs(all_common[i, :3, :3] - np.asarray(x)[:3, :3]))) for i, x in enumerate(nat_mats)))
        if same_axes > 2e-05:
            raise ValueError('Native neck preview must retain the original FO4 Head rotation')
    local = {k: (*parts[s][:3], np.asarray(parts[s][3], dtype='<u4'), parts[s][4]) for k, s in PAIR.items()}
    if set(local) != set(EXPECTED) or len(common) != 414:
        raise ValueError('All seven native worn facial owners must be present')
    payload = {}
    proofs = {}
    sources = {}
    for k, l in local.items():
        payload[k] = encode(l[3], l[2], *axes(l, common))
        _, e = validate(k, payload[k], TICKS, l, common)
        proofs[k] = {'vertices': len(l[0]), 'triangles': len(l[3]), 'ticks': len(TICKS), 'max_recovered_local_position_residual': e[0], 'max_recovered_local_normal_residual': e[1]}
        sources[k] = l[4]
    return (payload, proofs, sources, local, all_common, (same_axes, raw_orth, raw_det))

def rejection_suite(payload, local, Q):
    tested = []
    for k, g in payload.items():
        p = struct.pack
        cases = {'truncation': (*g[:2], g[2][:-4]), 'outside_index': (p('<I', 999999) + g[0][4:], *g[1:]), 'repeated_index': (g[0][4:8] + g[0][4:], *g[1:]), 'wrong_material': (g[0][:24] + p('<I', 1) + g[0][28:], *g[1:]), 'not_stock_uv': (g[0], p('<f', 0.12345678) + g[1][4:], g[2]), 'invalid_uv': (g[0], p('<f', float('nan')) + g[1][4:], g[2]), 'zero_normal': (*g[:2], g[2][:12] + bytes(12) + g[2][24:]), 'plausible_wrong_attachment': (*g[:2], p('<f', struct.unpack('<f', g[2][:4])[0] + 0.01) + g[2][4:])}
        cases['duplicate_tick_no_exit_hold'] = g
        for reason, bad in cases.items():
            clock = (*TICKS[:-1], TICKS[-2]) if reason == 'duplicate_tick_no_exit_hold' else TICKS
            try:
                validate(k, bad, clock, local[k], Q)
            except ValueError:
                tested.append(k + '/' + reason)
            else:
                raise ValueError('Malformed QA wire passed ' + reason)
    for k, make in (('reflected', lambda m: m[:, 0].__imul__(-1.0)), ('scale', lambda m: m[:, 1].__imul__(1.01)), ('nan', lambda m: m.__setitem__((0, 3), float('nan')))):
        x = Q[0].copy()
        make(x)
        try:
            checked_pose(x)
        except ValueError:
            tested.append('shared-matrix/' + k)
        else:
            raise ValueError('Malformed shared pose passed ' + k)
    return tested

def synthesize(local, common):
    arr = encode(local[3], local[2], *axes(local, common))[2]
    return np.frombuffer(arr, dtype='<f4').reshape(len(common), len(local[0]), 6)

def guard_rows(key, buf, local, common, clock):
    tick = tuple(clock)
    if tick != ROWS or len(tick) != 65 or (not all((type(x) is float for x in tick))):
        raise ValueError('Wrong native half-open f459 boundary clock')
    n, _ = EXPECTED[key]
    if len(buf) != 65 * n * 24:
        raise ValueError('Missing or truncated f459 wire')
    g = np.frombuffer(buf, dtype='<f4').reshape(65, n, 6)
    xyz, no = local[:2]
    if not np.isfinite(g).all() or max(abs(g[..., :3]).ravel()) > 256.0 or np.max(abs(np.linalg.norm(g[..., 3:], axis=-1) - 1.0)) > 2e-05:
        raise ValueError('Invalid f459 sample or unit normal')
    R = common[:, :3, :3]
    T = common[:, :3, 3]
    local_pos = np.einsum('tij,tni->tnj', R, g[..., :3] - T[:, None, :], optimize=True)
    local_no = np.einsum('tij,tni->tnj', R, g[..., 3:], optimize=True)
    no = no / np.linalg.norm(no, axis=-1, keepdims=True)
    local_no /= np.linalg.norm(local_no, axis=-1, keepdims=True)
    pos, normal = map(float, (np.linalg.norm(local_pos - xyz[None, :, :], axis=-1).max(), np.linalg.norm(local_no - no[None, :, :], axis=-1).max()))
    if max(pos, normal) > 0.0001:
        raise ValueError('Wrong rigid attachment or row reorder')
    return (g, pos, normal)

def linear_check(rows, clock, actual):
    i = (np.asarray(clock, dtype=float) - B0) * 64.0
    a = np.floor(i).astype(int)
    if np.min(a) < 0 or np.max(a) >= 64:
        raise ValueError('Midpoint outside the native half-open window')
    t = (i - a).astype('<f4')[:, None, None]
    y = (1.0 - t) * rows[a] + t * rows[a + 1]
    yn = y[..., 3:]
    d = np.linalg.norm(yn, axis=-1, keepdims=True)
    if (d < 0.9).any():
        raise ValueError('Opposed or invalid interpolated normal')
    pos, normal = map(float, (np.linalg.norm(y[..., :3] - actual[..., :3], axis=-1).max(), np.linalg.norm(yn / d - actual[..., 3:], axis=-1).max()))
    if pos > EPS_POS or normal > EPS_NORMAL:
        raise ValueError(f'f459 wire interpolation failed: {pos:.9f}u {normal:.9f} normal')
    return {'position_max': pos, 'normal_max': normal, 'probes': len(i)}

def dense(payload, local, all_common):
    main_pose = all_common[:len(FRAMES)]
    Q = all_common[len(FRAMES):len(FRAMES) + len(PRIMARY)]
    E = all_common[len(FRAMES) + len(PRIMARY):]
    if len(Q) != 129 or len(E) != 129 or ROWS[0] != 459.0 or (ROWS[32] != 459.5) or (ROWS[-1] >= 460.0):
        raise ValueError('Unexpected native clock layout')
    if not np.array_equal(Q[0], main_pose[TICKS.index(916)]) or not np.array_equal(Q[64], main_pose[TICKS.index(917)]):
        raise ValueError('Authoritative source clocks disagree at f459/459.5')
    result = {}
    stats = {}
    rejected = []
    for k, l in local.items():
        primary = synthesize(l, Q)
        extra = synthesize(l, E)
        blob = primary[::2].tobytes()
        g, pe, ne = guard_rows(k, blob, l, Q[::2], ROWS)
        pos = np.vstack((g[0:1], g[32:33])).tobytes()
        n, _ = EXPECTED[k]
        size = n * 24
        expected = payload[k][2][412 * size:414 * size]
        if pos != expected:
            raise ValueError(f'The f459/f459.5 native sources disagree at {k}')
        s = {'primary': linear_check(g, PRIMARY[1::2], primary[1::2]), 'independent': linear_check(g, EXTRA, extra), 'position_local_residual': pe, 'normal_local_residual': ne, 'wire_rows': 65}
        bad = (('truncate', blob[:-4], ROWS), ('substitute_460', blob, (*ROWS[:-1], 460.0)), ('wrong_clock', blob, (*ROWS[:31], ROWS[30], *ROWS[32:])), ('zero_normal', blob[:12] + bytes(12) + blob[24:], ROWS), ('shifted_rigid_pose', struct.pack('<f', float(g[0, 0, 0] + 0.01)) + blob[4:], ROWS), ('reversed_rows', g[::-1].tobytes(), ROWS))
        for title, wrong, frames in bad:
            try:
                guard_rows(k, wrong, l, Q[::2], frames)
            except ValueError:
                rejected.append(k + '/' + title)
            else:
                raise ValueError('Malformed f459 wire passed ' + k + '/' + title)
        result[k] = blob
        stats[k] = s
    return (result, stats, rejected)
