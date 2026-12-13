# Original producer definitions, no legacy QA executable or old outputs.

ORAL = {'mesh-13': ('mouthhuman', 'MouthHuman', 27, 38, '8969768b53bfd9c7ac2bbc8c5c34edc8da091ad2be794ed1a833acad9ecc925e'), 'mesh-15': ('teethlowerhuman', 'TeethLowerHuman', 14, 12, 'cc6fc71bf7e1c87bd6008d96be1a14877fbb690275ec8fff757a38515ae35d18'), 'mesh-16': ('teethupperhuman', 'TeethUpperHuman', 14, 12, '10a37cfe2b940fee8c5c917570df8a420f92fcfb4d1fa7cc8a559bc1d1533d47'), 'mesh-17': ('tonguehuman', 'TongueHuman', 27, 36, '469e7baae276cae083fef50f3852022e2014f374d381ea32ac2694b865d5ebbb')}

def nif_asset(base, t):
    member = f'meshes/characters/head/{base}.nif'
    p = t / (base + '.nif')
    subprocess.run([tool, 'bsa', 'extract', fnv / 'Fallout - Meshes.bsa', member, p], capture_output=True, timeout=60, check=True)
    digest_ = sha256(p.read_bytes()).hexdigest()
    doc = json.loads(subprocess.check_output([tool, 'nif', 'decode', '--schema', tool.parent / 'schemas/nif', p], timeout=60))
    if doc.get('schema') != 'fnv.nif.decode/1' or doc.get('roots') != [0]:
        raise ValueError(f'Unexpected installed source schema {member}')
    return (member, p, digest_, doc)

def strip(data, count, expected):
    X = data['points']
    sizes = data['strip_lengths']
    if len(sizes) != len(X) or sum((len(x) - 2 for x in X)) != data['num_triangles'] or any((len(x) != k for x, k in zip(X, sizes, strict=True))):
        raise ValueError('Invalid stock triangle-strip metadata')
    F = []
    for shape in X:
        if any((type(i) != int or i < 0 or i >= count for i in shape)):
            raise ValueError('Stock strip index outside bounds')
        for n, (a, b, c) in enumerate(zip(shape, shape[1:], shape[2:])):
            if len({a, b, c}) == 3:
                F.append((a, c, b) if n & 1 else (a, b, c))
    if len(F) != expected or set((i for t in F for i in t)) != set(range(count)):
        raise ValueError('Unexpected exact stock strip topology')
    return np.asarray(F, dtype='<u4')

def oral(t, base, name, N, F, expected):
    member, p, h, D = nif_asset(base, t)
    if h != expected:
        raise ValueError(f'Unsupported stock archive entry {member}')
    B = D['blocks']
    root = B[0]['fields']
    if B[0]['type'] != 'NiNode' or root.get('name') != name:
        raise ValueError('Stock face root no longer matches')
    att = [q['fields'].get('string_data') for q in B if q['type'] == 'NiStringExtraData' and q['fields'].get('name') == 'Prn']
    if att != ['Bip01 Head']:
        raise ValueError('The stock mouth piece is not attached to Head')
    idx, = (i for i in root['children'] if i >= 0)
    shape = B[idx]['fields']
    if B[idx]['type'] != 'NiTriStrips' or shape.get('name') != name + ':0' or shape['skin_instance'] != -1:
        raise ValueError('Expected original rigid mouth shape')
    tag = B[shape['data']]
    if tag['type'] != 'NiTriStripsData':
        raise ValueError('Missing original strip data')
    g = tag['fields']
    tr = strip(g, N, F)
    uv, = g['uv_sets']
    Ms = np.asarray(_nif_matrix(dict(shape, scale=1.0)), float)
    Mr = np.asarray(_nif_matrix(root), float)
    M = Mr @ Ms
    v = np.asarray(g['vertices'], dtype=float)
    local = v @ (M[:3, :3] * float(shape['scale'])).T + M[:3, 3]
    uv = np.asarray(uv, dtype='<f4')
    if local.shape != (N, 3) or uv.shape != (N, 2) or (not np.isfinite(local).all()):
        raise ValueError('Oral geometry descriptor malformed')
    normals = np.asarray(g['normals'], dtype=float) @ M[:3, :3].T
    if normals.shape != local.shape or not np.isfinite(normals).all() or np.min(np.linalg.norm(normals, axis=-1)) < 0.25:
        raise ValueError('Invalid installed source normals')
    return (local, normals, uv, tr, {'member': member, 'source_sha256': h, 'driver': 'stock Prn: Bip01 Head'})

def head(t):
    basis, doc = read_owned_head_basis(fnv, tool, t, include_source_document=True)
    member, p, h, D = nif_asset('headhuman', t)
    if h != basis.nif_sha256:
        raise ValueError('The shared head donor changed')
    dec = load_decoder(addon)
    nif = import_module('_t45_local_decoder.pyn.pynifly')
    nif.NifFile.Load(str(addon / 'NiflyDLL.dll'))
    item, = _read_shapes(nif, p, ('HeadMale',), needs_bind=True)
    B = D['blocks']
    S = next((k['fields'] for k in B if k['type'] == 'NiTriShape' and k['fields'].get('name') == 'HeadMale'))
    G = B[S['data']]['fields']
    tr = np.asarray(G['triangles'], dtype='<u4').reshape(-1, 3)
    uv, = G['uv_sets']
    uv = np.asarray(uv, dtype='<f4')
    normal = np.asarray(G['normals'], float)
    restV = np.asarray(item['v'], float)
    if not np.array_equal(tr, np.asarray(item['f'], dtype='<u4')) or restV.shape != (1211, 3) or normal.shape != restV.shape:
        raise ValueError('Mismatch between stock head NIF decoders')
    skin = []
    wsum = np.zeros(len(restV), dtype=float)
    for n, lst in item['w'].items():
        ix, wt = map(np.asarray, zip(*lst))
        ix = ix.astype(int)
        if np.any(wt < 0.0) or len(set(ix)) != len(ix):
            raise ValueError('Bad head skin weights')
        wsum[ix] += wt
        skin.append((n, np.asarray(item['ib'][n], float), ix, wt))
    names = sorted((k[0] for k in skin))
    mandatory = sorted(['Bip01 Spine2', 'Bip01 L Clavicle', 'Bip01 Neck1', 'Bip01 Head', 'Bip01 R Clavicle'])
    if names != mandatory or not np.allclose(wsum, 1.0, atol=0.0007):
        raise ValueError('Unexpected original HeadMale skin bind')
    return (restV, normal, uv, tr, skin, {'member': member, 'source_sha256': h, 'driver': 'original five HeadMale neck/head skin joints', 'bones': names})
