'''Local FNV motion sampler for F4PAPORT worn exterior guides.

Only parsing, transforms and authored sampling rules. Native skeleton, KF
and carrier inputs must be provided by the player's own OA Prepare run.
No DCC scene, old comparison fixture or generated curve is an input.
'''
from collections import defaultdict
from hashlib import sha256
from bisect import bisect_right
from functools import lru_cache
from pathlib import Path
from types import SimpleNamespace
import json
import math
import struct

import numpy as np
from mathutils import Matrix as M, Quaternion as Q, Vector as V

from worn_catalog import StockVfs

Mat = M
CATALOG_SHA = "c231cc3448e1dd249d752e4f057679d19d61190cbb9feea265b2c49a8aca98d9"
CATALOG_BYTES = 1248468
SKELETON = "meshes/characters/_male/skeleton.nif"
SKELETON_SHA = "c6667dd94fd10392f851f748438b7c69c0d2cb407448becae6431d5ed1994c4c"


class Reader:

    def __init__(self, b):
        self.b, self.i = (b, 0)

    def take(self, n):
        i = self.i
        self.i += n
        if self.i > len(self.b):
            raise ValueError('truncated')
        return self.b[i:self.i]

    def get(self, fmt):
        return struct.unpack('<' + fmt, self.take(struct.calcsize('<' + fmt)))

    def num(self, fmt='I'):
        return self.get(fmt)[0]

    def string(self, fmt='I'):
        return text(self.take(self.num(fmt)))


def text(b):
    return b.rstrip(b'\x00').decode('cp1252', 'replace')


def u32(b, at=0):
    return struct.unpack_from('<I', b, at)[0]


def nif(b):
    r = Reader(b)
    r.take(b.index(b'\n') + 1)
    version, endian, user, n, bs = r.get('IBIII')
    if version not in (335675399, 335544324) or endian != 1 or user not in (10, 11, 12) or (bs > 100):
        raise ValueError(f'unsupported header {version:08x}/{user}/{bs}')
    for _ in range(3):
        r.string('B')
    types = [r.string() for _ in range(r.num('H'))]
    kinds = [types[i] for i in r.get(f'{n}H')]
    if version == 335544324:
        r.take(4 * r.num())
        return (kinds, legacy_blocks(r, kinds), None)
    sizes = r.get(f'{n}I')
    count, _ = r.get('II')
    strings = [r.string() for _ in range(count)]
    r.take(4 * r.num())
    blocks = [r.take(size) for size in sizes]

    def label(i):
        return '' if i == 4294967295 else strings[i]
    return (kinds, blocks, label)


def legacy_blocks(r, kinds):

    def keys(width):
        n = r.num()
        if n:
            mode = r.num()
            r.take(n * (4 + width * (3 if mode == 2 else 1) + (12 if mode == 3 else 0)))
    blocks = []
    for kind in kinds:
        start = r.i
        if kind == 'NiControllerSequence':
            r.string()
            r.take(4 + 33 * r.num())
            r.take(28)
            r.string()
            r.take(4)
        elif kind == 'NiTransformInterpolator':
            r.take(36)
        elif kind == 'NiBSplineCompTransformInterpolator':
            r.take(84)
        elif kind == 'NiBSplineData':
            r.take(4 * r.num())
            r.take(2 * r.num())
        elif kind == 'NiBSplineBasisData':
            r.take(4)
        elif kind == 'NiStringPalette':
            r.take(r.num() + 4)
        elif kind == 'NiTransformData':
            n = r.num()
            if n:
                mode = r.num()
                if mode == 4:
                    for _ in range(3):
                        keys(4)
                else:
                    r.take(n * (32 if mode == 3 else 20))
            keys(12)
            keys(4)
        elif kind == 'NiTextKeyExtraData':
            r.string()
            for _ in range(r.num()):
                r.take(4)
                r.string()
        else:
            raise ValueError('legacy ' + kind)
        blocks.append(r.b[start:r.i])
    if r.get('II') != (1, 0) or r.i != len(r.b):
        raise ValueError('legacy footer')
    return blocks


Reader.n = Reader.num


def flat(x):
    return [a for r in x for a in r]


def mat(x):
    return Mat([x[i:i + 4] for i in range(0, 16, 4)])


def tf(p, r, s):
    m = Mat([r[i:i + 3] for i in range(0, 9, 3)]) * s
    x = m.to_4x4()
    x.translation = V(p)
    return flat(x)


def need(ok, msg):
    if not ok:
        raise ValueError(msg)


v = SimpleNamespace(
    Cursor=Reader, quat=lambda m: list(mat(m).to_quaternion())[1:] + [mat(m).to_quaternion()[0]],
    pos=lambda m: m[3:12:4], rotation=lambda q: flat(Q([q[3],*q[:3]]).normalized().to_matrix()),
    mat=tf, dot=lambda a,b: sum(x*y for x, y in zip(a,b)))


def lerp(a, b, u):
    return [x + (y - x) * u for x, y in zip(a, b)]


def keys(r, width, rot=False, key_times=None):
    count = r.n()
    if not count:
        return None
    mode = r.n()
    if rot and mode == 4:
        axes = [keys(r, 1, key_times=key_times) for _ in range(3)]

        def xyz(t):
            x, y, z = [f(t)[0] / 2 if f else 0 for f in axes]
            sx, sy, sz = map(math.sin, (x, y, z))
            cx, cy, cz = map(math.cos, (x, y, z))
            return [cz * cy * cx + sz * sy * sx, cz * cy * sx - sz * sy * cx, cz * sy * cx + sz * cy * sx, sz * cy * cx - cz * sy * sx]
        return xyz
    need(mode in (1, 2, 5), 'unsupported key mode ' + str(mode))
    values = []
    for _ in range(count):
        t = r.n('f')
        value = r.get(f'{width}f')
        tangents = [r.get(f'{width}f') for _ in range(2)] if mode == 2 and (not rot) else []
        values.append((t, value, tangents))
    times = [row[0] for row in values]
    need(times == sorted(times), 'unordered keys')
    if key_times is not None:
        key_times.update(times)

    def sample(t):
        i = bisect_right(times, t) - 1
        if i < 0 or t <= times[0]:
            return values[0][1]
        if i == count - 1 or mode == 5:
            return values[i][1]
        lo, a, m = values[i]
        hi, b, n = values[i + 1]
        u = (t - lo) / (hi - lo)
        if rot:
            d = v.dot(a, b)
            if d < 0:
                b = [-x for x in b]
            if abs(d) <= 0.9995:
                theta = math.acos(abs(d))
                return [(x * math.sin((1 - u) * theta) + y * math.sin(u * theta)) / math.sin(theta) for x, y in zip(a, b)]
        elif mode == 2:
            return [(1 - 3 * u * u + 2 * u ** 3) * x + u * (1 - u) ** 2 * mo + (3 * u * u - 2 * u ** 3) * y + u * u * (u - 1) * mi for x, mo, y, mi in zip(a, m[1], b, n[0])]
        return lerp(a, b, u)
    return sample


def spline(points, start, end):
    n = len(points)
    need(n >= 4 and end > start, 'spline bounds')
    knots = [0] * 4 + list(range(1, n - 3)) + [n - 3] * 4

    def sample(t):
        x = min(1, max(0, (t - start) / (end - start))) * (n - 3)
        base = min(int(x), n - 4)
        p = points[base:base + 4]
        for k in (1, 2, 3):
            for j in range(3, k - 1, -1):
                lo = knots[base + j]
                hi = knots[base + j + 4 - k]
                p[j] = lerp(p[j - 1], p[j], (x - lo) / (hi - lo))
        return p[3]
    return sample


def track(n, j, rest, key_times=None):
    kind = n.kinds[j]
    r = v.Cursor(n.blocks[j])
    compressed = kind == 'NiBSplineCompTransformInterpolator'
    need(compressed or kind == 'NiTransformInterpolator', kind)
    if compressed:
        start, end, idx, basis = r.get('ffII')
    static = [r.get('3f'), r.get('4f'), r.get('f')]
    functions = [None] * 3
    if compressed:
        handles = r.get('3I')
        count = v.Cursor(n.blocks[basis]).n()
        data = v.Cursor(n.blocks[idx])
        data.take(4 * data.n())
        total = data.n()
        for i, (h, width) in enumerate(zip(handles, (3, 4, 1))):
            offset, half = r.get('ff')
            if h in (65535, 4294967295):
                continue
            size = count * width
            need(h + size <= total, 'control points')
            raw = struct.unpack_from(f'<{size}h', data.b, data.i + 2 * h)
            pts = [[offset + half * x / 32767 for x in raw[m:m + width]] for m in range(0, size, width)]
            functions[i] = spline(pts, start, end)
    else:
        idx = r.n()
        if idx != 4294967295:
            d = v.Cursor(n.blocks[idx])
            functions[1] = keys(d, 4, True, key_times)
            functions[0] = keys(d, 3, key_times=key_times)
            functions[2] = keys(d, 1, key_times=key_times)
            need(d.i == len(d.b), 'track tail')
    q = v.quat(rest)
    defaults = [v.pos(rest), [q[3], *q[:3]], [math.hypot(*rest[:3])]]
    for i, x in enumerate(static):
        if any((abs(m) > 1e+20 for m in x)):
            static[i] = defaults[i]

    def sample(t):
        p, q, s = [f(t) if f else x for f, x in zip(functions, static)]
        return v.mat(p, v.rotation([*q[1:], q[0]]), s[0])
    return sample


basekeys = keys


def engine_keys(reader, width, rot=False, key_times=None):
    if not u32(reader.b, reader.i) or u32(reader.b, reader.i + 4) != 3:
        return basekeys(reader, width, rot, key_times)
    count, mode = reader.get('II')
    ts = []
    ps = []
    for j in range(count):
        ts.append(reader.num('f'))
        v = reader.get('%df' % width)
        reader.get('3f')
        ps.append(Q(v).normalized() if rot else V(v))
    if key_times is not None:
        key_times.update(ts)

    def replay(t):
        if t <= ts[0]:
            return tuple(ps[0])
        if t >= ts[-1]:
            return tuple(ps[-1])
        i = bisect_right(ts, t) - 1
        f = (t - ts[i]) / (ts[i + 1] - ts[i])
        a, b = (ps[i], ps[i + 1])
        if rot:
            if a.dot(b) < 0:
                b = -b
            return tuple(a.slerp(b, f))
        return tuple(a.lerp(b, f))
    return replay


keys = engine_keys


def clip(path):
    kinds, blocks, label = nif(blobs[path])
    n = SimpleNamespace(kinds=kinds, blocks=blocks, label=label)
    r = Reader(blocks[kinds.index('NiControllerSequence')])
    _, count, _ = r.get('III')
    tr = {}
    for _ in range(count):
        j, _, pri, name, _, ctrl, _, _ = r.get('IIB5I')
        if label(ctrl) == 'NiTransformController':
            assert label(name) not in tr
            tr[label(name)] = j
    _, ref, _, freq, lo, hi, _ = r.get('fIIfffI')
    assert freq == 1 and lo == 0
    e = Reader(blocks[ref])
    e.take(4)
    events = [(e.num('f'), label(e.num())) for _ in range(e.num())]
    return (n, tr, hi, events)


@lru_cache(None)
def loadclip(path):
    k, t, end, events = clip(path)
    return SimpleNamespace(n=k, tracks=t, stop=end, events=events, path=path)


@lru_cache(None)
def fn(path, name, default):
    c = loadclip(path)
    j = c.tracks[name]
    block = c.n.blocks[j]
    if c.n.kinds[j] == 'NiBSplineCompTransformInterpolator' and u32(block, 12) == 4294967295:
        p = struct.unpack_from('<8f3I', block, 16)
        assert all((a == 65535 for a in p[8:]))
        a = V(p[:3]) if max(map(abs, p[:3])) < 1e+20 else mat(default).translation
        q = Q(p[3:7]).normalized() if max(map(abs, p[3:7])) < 1e+20 else mat(default).to_quaternion()
        z = p[7] if abs(p[7]) < 1e+20 else mat(default).to_scale().x
        result = flat(Mat.LocRotScale(a, q, V((z, z, z))))
        return lambda t: result
    return track(c.n, j, default)


def sample_track(c, name, t, rest):
    return mat(fn(c.path, name, tuple(rest))(t)) if name in c.tracks else mat(rest)


def xf(p, r, s=1.0):
    m = (M([r[i:i + 3] for i in range(0, 9, 3)]) * s).to_4x4()
    m.translation = V(p)
    return m


def nodes(file):
    k, bs, lab = file
    out = {}
    up = {}
    world = {}
    for i, (kind, b) in enumerate(zip(k, bs)):
        if kind not in ('NiNode', 'BSFadeNode', 'NiTriShape', 'NiTriStrips', 'BSOrderedNode'):
            continue
        name = lab(u32(b))
        p = 16 + 4 * u32(b, 4)
        l = struct.unpack_from('<13f', b, p)
        p += 52
        m = xf(l[:3], l[3:12], l[12])
        p += 8 + 4 * u32(b, p)
        if kind in ('NiTriShape', 'NiTriStrips'):
            g = struct.unpack_from('<II', b, p)
        else:
            for j in struct.unpack_from('<%di' % u32(b, p), b, p + 4):
                up[j] = i
            g = None
        out[i] = (name, m, g)

    def solve(i):
        if i not in world:
            world[i] = (solve(up[i]) if i in up else M.Identity(4)) @ out[i][1]
        return world[i]
    return {name: (out[up[i]][0] if i in up else None, m, solve(i), g) for i, (name, m, g) in out.items()}


def sha(b):
    return sha256(b).hexdigest()

class VerifiedMembers(dict):
    def __init__(self, vfs, pins):
        super().__init__()
        self.vfs = vfs
        self.pins = pins

    def __missing__(self, path):
        b = self[path] = self.vfs.read(path, self.pins[path])
        return b

def tr(p,q):
    return M.Translation(V(p)) @ Q((q[3],*q[:3])).normalized().to_matrix().to_4x4()

def lane(clip, i):
    return {k: tr(v[0],v[1]) for k,v in zip(names,pairs["clips"][clip]["native_frame"][i])}

def configure(fnv_data, catalog, skin, paired, startup_bind):
    global RT, RS, routesigs, slots, blobs, ST, rst, skin_data, pairs
    global startup, names, armor0, basis, invbasis, rest4, native_idle, idle_tail
    need("RT" not in globals(), "exterior sampler is single-use per Prepare worker")
    raw = catalog.read_bytes()
    need(len(raw)==CATALOG_BYTES and sha(raw)==CATALOG_SHA, "exterior requires the exact installed-game catalog")
    RT={}; RS={}; slots=defaultdict(list); routesigs=defaultdict(set); pins={}
    for line in raw.decode("ascii").splitlines():
        a=line.split("\t")
        if a[0]!="R" or a[3]!="3P":
            continue
        p,r,view,stance,role,var,path,dig,sec,prio,owner,events=a[1:]
        slots[p].append(a)
        need(pins.setdefault(path,dig)==dig, f"conflicting native KF pin: {path}")
        RS[r]={"path":path,"sha256":dig}
        if role not in ("equip","unequip","aim","block","idle","attack","reload") or r.startswith("ALT"):
            continue
        RT[r]=dict(profile=p,stance=stance,role=role,var=var,path=path,dig=dig,duration=float(sec),owner=owner,events=events)
        routesigs[p,stance,role].add(r)
    need(len({r for r in RT if RT[r]["role"] in ("equip","unequip")})==44, "wrong exterior catalog route census")
    pins[SKELETON]=SKELETON_SHA
    blobs=VerifiedMembers(StockVfs(fnv_data,set(pins)),pins)
    ST=nodes(nif(blobs[SKELETON]))
    rst={n:m for n,(p,_,m,_) in ST.items()}
    skin_data=json.loads(skin.read_bytes())
    pairs=json.loads(paired.read_bytes())
    names=pairs["native_bones"]
    order=skin_data["worn_parent_names"]
    need(len(names)==64 and len(set(names))==64 and len(order)==110 and len(set(order))==110
         and set(names).issubset(order), "exterior FO4 pose role roster mismatch")
    bt=startup_bind.read_bytes()
    need(bt[:8]==b"F4PBSR1\0" and len(bt)==55448, "exterior startup role format mismatch")
    startup={}
    for i,frame in enumerate([*range(253,268),315,330,363]):
        rows=np.frombuffer(bt,dtype="<f4",count=110*7,offset=8+i*110*28).reshape(110,7)
        need(np.isfinite(rows).all(),"nonfinite exterior startup samples")
        startup[frame]={k:tr(v[:3],v[3:]) for k,v in zip(order,rows)}
    axis={n:startup[315][n].to_quaternion().inverted()@lane("armor_walk",0)[n].to_quaternion() for n in names}
    for f,i in [(315,0),(330,15),(363,48)]:
        lw=lane("armor_walk",i)
        for n in names:
            need((startup[f][n].translation-lw[n].translation).length<.0401, f"FO4 carrier transfer mismatch: {n}")
            need(abs((startup[f][n].to_quaternion()@axis[n]).dot(lw[n].to_quaternion()))>=.9999975,
                 f"FO4 carrier orientation mismatch: {n}")
    armor0={n:startup[253][n]@axis[n].to_matrix().to_4x4() for n in names}
    basis=M(skin_data["model_basis"])
    invbasis=basis.inverted()
    packed=struct.pack("<16f",*[x for col in invbasis.col for x in col])
    need(sha(packed)=="644fb42c3e925cfc6d06e016d2eb6b259500d25713fdc98984862f21f28c099c",
         "FO4 exterior carrier model basis mismatch")
    rest4={n:M(v).inverted() for n,v in zip(skin_data["bones"],skin_data["skin_inverse"])}
    native_idle=pairs["clips"]["armor_idle"]["native_frame"]
    idle0=lane("armor_idle",0)
    idle_tail={n:idle0[n].inverted()@armor0[n] for n in names}

@lru_cache(None)
def load_clip(r):
    return loadclip(RS[r]["path"])

rclip=load_clip

def sample(c,n,t,fallback):
    return sample_track(c,n,t,flat(fallback))


def rotation(m):
    return m.to_quaternion().to_matrix().to_4x4()


def palm(d, n):
    a, b, c, e = (d[k].translation for k in n)
    x = (b - a).normalized()
    z = x.cross(c - e).normalized()
    return M((x, z.cross(x), z)).transposed().to_4x4()


def retarget(v):
    out = {}
    for side in 'LR':

        def src(s):
            return f'Bip01 {side} {s}'

        def dst(s):
            return f'{side.lower()}arm_{s}'
        align = palm(rest4, [dst(x) for x in ('hand', 'finger31', 'finger21', 'finger51')]) @ palm(rst, [src(x) for x in ('Hand', 'Finger2', 'Finger1', 'Finger4')]).inverted()
        for s, k in [('Hand', 'hand'), ('Forearm', 'forearm1'), ('UpperArm', 'upperarm')]:
            n = src(s)
            d = dst(k)
            c = rotation(rest4[d]).inverted() @ align @ rotation(rst[n])
            out[d] = v[n] @ c.inverted()
            if s in ('Forearm', 'UpperArm'):
                out[dst('elbow' if s == 'Forearm' else 'shoulder')] = v[n]
        for i, f in enumerate(('Thumb1', 'Finger1', 'Finger2', 'Finger3', 'Finger4'), 1):
            p = dst('hand')
            orig = src('Hand')
            for j, suf in enumerate(('', '1', '2'), 1):
                n = src(f + suf)
                d = dst('finger' + str(i) + str(j))
                target = rest4[d]
                c = rotation(target).inverted() @ align @ rotation(rst[n])
                base = rst[orig].inverted() @ rst[n]
                action = v[orig].inverted() @ v[n]
                local = rest4[p].inverted() @ target
                out[d] = out[p] @ local @ c @ rotation(base.inverted() @ action) @ c.inverted()
                p = d
                orig = n
    return out


def solve(d, carrier):
    armor0 = carrier
    current = armor0.copy()
    reg = sum((armor0[l + 'arm_upperarm'].translation - (invbasis @ d[l + 'arm_shoulder']).translation for l in 'lr'), V()) / 2
    info = {}
    for s in 'lr':
        prefix = s + 'arm_'
        old = lambda key: armor0[prefix + key].translation
        root, mid, tip = [old(n) for n in ('upperarm', 'forearm1', 'hand')]
        target = (invbasis @ d[prefix + 'hand']).translation + reg
        pole = (invbasis @ d[prefix + 'elbow']).translation + reg
        a, b = ((root - mid).length, (mid - tip).length)
        ray = target - root
        direction = ray.normalized()
        dist = max(abs(a - b) + 0.001, min(a + b - 0.001, ray.length))
        side = pole - root
        normal = side - direction * direction.dot(side)
        if normal.length_squared < 1e-06:
            side = mid - root
            normal = side - direction * direction.dot(side)
        normal.normalize()
        along = (a * a - b * b + dist * dist) / (2 * dist)
        elbow = root + direction * along + normal * math.sqrt(max(0, a * a - along * along))
        wrist = root + direction * dist

        def turn(v1, v2, p1, p2):
            x = v1.rotation_difference(v2).to_matrix().to_4x4()
            x.translation = p2 - x.to_3x3() @ p1
            return x
        upper = turn(mid - root, elbow - root, root, root)
        lower = turn(tip - mid, wrist - elbow, mid, elbow)
        for n in ('upperarm', 'uppertwist1', 'uppertwist2', 'forearm1', 'forearm2', 'forearm3'):
            k = prefix + n
            current[k] = (upper if n.startswith('upper') else lower) @ armor0[k]
        hand = rotation(invbasis @ d[prefix + 'hand'])
        hand.translation = wrist
        current[prefix + 'hand'] = hand
        snap = hand @ d[prefix + 'hand'].inverted()
        for i in range(1, 6):
            for j in range(1, 4):
                n = f'{prefix}finger{i}{j}'
                current[n] = snap @ d[n]
        err = wrist - target
        info[s] = {'shoulder': basis @ root, 'elbow': basis @ elbow, 'wrist': basis @ wrist, 'residual_u': err.length, 'actual_offset': basis.to_3x3() @ (reg + err), 'target': basis @ target}
    return (current, info)


@lru_cache(None)
def carrier(f):
    row = f % (len(native_idle) - 1)
    c = lane('armor_idle', row)
    return {n: c[n] @ idle_tail[n] for n in names}


def vanilla_ref(route, sec, draw=None, idle=None, under=None):
    rec = RT[route]
    draw = draw or next(iter(routesigs[rec['profile'], rec['stance'], 'equip']))
    idle = idle or ('R00995' if rec['stance'] == 'stand' else 'R01024')
    idleclip = rclip(idle)
    equip = rclip(draw)
    clip = rclip(route)
    out = {}
    flatroot = ST['Bip01'][0]
    for n, (p, m, _, _) in ST.items():
        if n in ('Bip01', flatroot):
            v = M.Identity(4)
        else:
            v = sample(equip, n, equip.stop, m) if n == 'Weapon' else sample(idleclip, n, sec % idleclip.stop, m)
            if under:
                v = sample(rclip(under), n, sec, v)
            v = sample(clip, n, sec, v)
        out[n] = out[p] @ v if p and p in out else v
    return out


def dependencies(route):
    z = RT[route]
    s = z['stance']
    p = z['profile']
    family = z['var'].partition(':')[0]

    def find(tag, var, other=None):
        return next((a[2] for a in slots[p] if a[4] == s and a[5] == tag and (a[6] == var)), other)
    aim = find('aim', family + ':level', find('aim', 'hip:level'))
    draw = find('equip', 'base')
    assert draw and aim, (route, p)
    grips = [a[2] for a in slots[p] if a[5] == 'grip']
    return (draw, aim, grips[0] if grips else None, find('attack_pitch', z['var'] + ':up'), find('attack_pitch', z['var'] + ':down'))


def release(r):
    return next((t for t, k in load_clip(r).events if k.strip().lower() == 'release'), None)


def native(r, sec, *args, **kwargs):
    if RT[r]['role'] not in ('attack', 'reload'):
        return oldref(r, sec, *args, **kwargs)
    draw, aim, grip, clip, idle, released = inputs(r)
    flatroot = ST['Bip01'][0]
    out = {}
    for n, (par, m, _, _) in ST.items():
        if n in ('Bip01', flatroot):
            a = M.Identity(4)
        else:
            a = sample(draw, n, draw.stop, m) if n == 'Weapon' else sample(idle, n, sec % idle.stop, m)
            if grip and (' Finger' in n or ' Thumb1' in n) and (released is None or sec < released):
                a = sample(grip, n, min(grip.stop, sec), a)
            if aim:
                a = sample(aim, n, sec % aim.stop, a)
            a = sample(clip, n, sec, a)
        out[n] = out[par] @ a if par and par in out else a
    return out


@lru_cache(None)
def inputs(r):
    draw, aim, grip, up, down = dependencies(r)
    z = RT[r]
    return (load_clip(draw), load_clip(aim) if z['role'] == 'attack' else None, load_clip(grip) if grip else None, load_clip(r), load_clip('R00995' if z['stance'] == 'stand' else 'R01024'), release(r))


oldref=vanilla_ref
ref=native
inputs=lru_cache(None)(inputs)


def project(x, n):
    return (x - n * x.dot(n)).normalized()


def ang(u, v, n):
    return math.degrees(math.atan2(u.cross(v).dot(n), u.dot(v)))


def magnitude(u, v):
    return math.degrees(math.acos(max(-1, min(1, u.dot(v)))))


def rotdeg(q):
    return math.degrees(2 * math.acos(max(0, min(1, abs(q.normalized().w)))))


def axisref(s, car, pose):
    k = s + 'arm_forearm1'
    h = s + 'arm_hand'
    base = (car[h].translation - car[k].translation).normalized()
    axis = (pose[h].translation - pose[k].translation).normalized()
    local = car[k].to_quaternion().inverted() @ base
    side = V((0.0, 0.0, 1.0)) if abs(local.z) < 0.82 else V((0.0, 1.0, 0.0))
    return (axis, project(pose[k].to_quaternion() @ side, axis), local)


def direction(m, a, b):
    return (m[b].translation - m[a].translation).normalized()


def frame(r, t, s, phase=0):
    v = ref(r, t)
    d = retarget(v)
    car = carrier(phase + int(t * 30 + 0.5))
    pose, arms = solve(d, car)
    a = arms[s]
    E = a['elbow']
    W = a['wrist']
    C = a['shoulder']
    k = s + 'arm_forearm1'
    h = s + 'arm_hand'
    u = s + 'arm_upperarm'
    fk = 'Bip01 ' + s.upper() + ' Forearm'
    hk = 'Bip01 ' + s.upper() + ' Hand'
    uk = 'Bip01 ' + s.upper() + ' UpperArm'
    axis, transverse, local = axisref(s, car, pose)
    bn = direction(car, k, h)
    c = car[k].translation
    src = (v[hk].translation - v[fk].translation).normalized()
    D = (W - C).normalized()
    pole = E - C
    pole = project(pole, D)
    out = (C - arms['r' if s == 'l' else 'l']['shoulder']).normalized()
    lateral = project(out, D)
    gap = v[fk].translation - v[uk].translation
    gap = (gap - gap.dot(D) * D).length
    pre = AQ = pose[k].to_quaternion()
    srcq = v[fk].to_quaternion()
    return dict(shaft=axis, transverse=transverse, pole=pole, sh=C, el=E, wr=W, car=car, pose=pose, source=v, motion=d, fore=AQ, srcfore=srcq, hand=pose[h].to_quaternion(), srchand=v[hk].to_quaternion(), rel=AQ.inverted() @ pose[h].to_quaternion(), srcrel=srcq.inverted() @ v[hk].to_quaternion(), axis_distance=magnitude(bn, axis), pole_angle=ang(lateral, pole, D), pole_len=gap, local=local)


def ease(x):
    x = max(0.0, min(1.0, x))
    return x * x * (3.0 - 2.0 * x)


def angle(a):
    return (a + 180.0) % 360.0 - 180.0


def sample_path(r, side, subdiv=1, shift=0):
    T = RT[r]['duration']
    n = round(T * 60) * subdiv
    return [frame(r, T * i / n, side, shift) for i in range(n + 1)]


def guideroll(f):
    q = f['source']['Bip01 R Forearm'].to_quaternion()
    src = direction(f['source'], 'Bip01 R Forearm', 'Bip01 R Hand')
    n = basis.to_3x3() @ f['shaft']
    return project(src.rotation_difference(n) @ (q @ V((0.0, 0.0, 1.0))), n)


def makecurve(r, F, style='native', extra=0.0):
    n = len(F) - 1
    if r in ROLL:
        native = [guideroll(f) for f in F]
        raw = [basis.to_3x3() @ f['transverse'] for f in F]
        shaft = [basis.to_3x3() @ f['shaft'] for f in F]
        if style == 'transport':
            native = [raw[0]]
            for p, c in zip(shaft, shaft[1:]):
                native.append(p.rotation_difference(c) @ native[-1])
        start = ang(native[0], raw[0], shaft[0])
        end = ang(native[-1], raw[-1], shaft[-1])
        keys = []
        for i, f in enumerate(F):
            u = i / n
            spin = start + angle(end - start) * ease(u) + extra * math.sin(math.pi * u) ** 2
            v = Q(shaft[i], math.radians(spin)) @ native[i]
            keys.append((v, 1.0))
        return keys
    _, a, b = POLE[r]
    keys = []
    for i, f in enumerate(F):
        u = (i - a) / (b - a)
        axis = (f['wr'] - f['sh']).normalized()
        if u < 0 or u > 1:
            keys.append((f['pole'], 0.0))
            continue
        if r in ('R01542', 'R01560'):
            v = F[a]['pole'].lerp(F[b]['pole'], ease(u))
            v += V((extra, 0, -0.12)) * math.sin(u * math.pi)
            weight = ease(min(i - a, b - i) / 5.0)
        else:
            out = V((-1.0, 0.0, 0.0))
            v = Q(axis, math.radians(-10 + extra + 68.0 * ease(u))) @ project(out, axis)
            weight = ease(min(i - a, b - i) / 6.0)
        keys.append((project(v, axis), weight))
    return keys


def curves(r, F):
    if r in ROLL:
        C = makecurve(r, F, 'transport', 0)
        return [(v, ease((f['wr'].z - 100.0) / 19.0) * ease(min(i, len(F) - 1 - i) / 3.0)) for i, ((v, w), f) in enumerate(zip(C, F))]
    if r == 'R01738':
        C = []
        for i, f in enumerate(F):
            n = (f['wr'] - f['sh']).normalized()
            v = Q(n, math.radians(-10.0 + 72.0 * ease((i - 49) / 11.0))) @ project(V((-1.0, 0.0, 0.0)), n)
            w = ease(min(i - 35, 60 - i) / 4.0)
            C.append((v, w))
        return C
    return makecurve(r, F, 'pole', 0.7)


def writecurve(r, F, s, a, b, kind, bias, fade):
    e0 = F[a]['el']
    e1 = F[b]['el']
    o = 1.0 if s == 'r' else -1.0
    C = []
    for i, f in enumerate(F):
        n = (f['wr'] - f['sh']).normalized()
        if i <= a or i >= b:
            C.append((basis.to_3x3() @ f['pole'], 0.0))
            continue
        u = (i - a) / (b - a)
        z = 4 * u * (1.0 - u)
        if kind == 'pole':
            v = F[a]['pole'].lerp(F[b]['pole'], ease(u)) + V((o * bias, 0.0, -0.3 * abs(bias))) * z
        elif kind == 'plane':
            v = Q(n, math.radians(bias * o)) @ project(V((o, 0.0, 0.0)), n)
        elif kind == 'bridge':
            v = e0.lerp(e1, u) + V((o * bias, 0.0, -abs(bias) * 0.4)) * z - f['sh']
        elif kind == 'outside':
            v = e0.lerp(e1, ease(u)) + V((o * bias, abs(bias) * 0.25, -abs(bias) * 0.8)) * z - f['sh']
        else:
            raise ValueError(kind)
        q = project(v, n)
        if q.length < 0.9:
            return None
        w = ease(min((i - a) / fade, (b - i) / fade))
        C.append((basis.to_3x3() @ q, w))
    return C


def twist(f, angle):
    axis = (f['wr'] - f['sh']).normalized()
    return basis.to_3x3() @ (Q(axis, math.radians(angle)) @ f['pole'])


def early_curve(r, s, F, start, delta, blend=1.0):
    chi = start + len(delta) - 1
    assert chi < len(F)
    C = []
    for j, f in enumerate(F):
        if start <= j <= chi:
            u = twist(f, delta[j - start])
            w = blend if start < j < chi else 0.0
        else:
            u = basis.to_3x3() @ f['pole']
            w = 0.0
        C.append((u, w))
    return C


def profile(r, s, lo, K):
    POLE[r] = (s, 0, 0)
    T = RT[r]['duration']
    n = round(60 * T)
    out = []
    for j in range(n + 1):
        f = frame(r, j * T / n, s)
        ang = K[j - lo] if lo <= j < lo + len(K) else None
        v = twist(f, float(ang or 0.0))
        w = 1.0 if ang else 0.0
        out.append([round(a, 7) for a in [*v, w]])
    return out


ROLL=('R01066','R01067','R01084','R01085','R02682','R02683','R02700','R02701')
POLE={'R01542':('r',48,78),'R01560':('r',48,78),'R01738':('l',37,60)}
