"""Generate an authenticated parked-only bind bridge from the player's installed FO4.

No game process or modified source assets. Stage into a new private output folder.
The original armor meshes, Worn data, and existing catalogs remain byte-identical.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path

from prepare_inputs import FURN, PA, read_gnrl
from verify_donors import load_decoder

ROLE = "source-v1/armor-park-bind-v1.json"
SCHEMA = "f4paport.armor-park-bind/1"
CARRIER = "8665076fb84779fbeadd8358c1ea81be2f0a8ada3c7c0feca120392627602bc7"
RIG_SHA = (
    "5d4bcd821eae64b8043bbfe76d81590c821c05ecb365a838057fa95eef03be1b",
    "4928f3317e970e3d5baf478fa1b7f1aa276b4e760d52381d83080ed63ac29b9b",
)
ALIASES = tuple(sorted("""
back_armor chest head helmet_armor
l_pauldron larm_forearm1 larm_forearm_armor larm_upperarm larm_upperarm_armor
lleg_calf lleg_calf_armor1 lleg_calf_armor2 lleg_foot lleg_thigh lleg_thigh_armor lleg_toe1
pauldron_armor pelvis pelvis_armor r_pauldron rarm_forearm1 rarm_forearm_armor
rarm_upperarm rarm_upperarm_armor rleg_calf rleg_calf_armor1 rleg_calf_armor2
rleg_foot rleg_thigh rleg_thigh_armor rleg_toe1 spine1 spine2 tank_armor
""".split()))

def sha(data):
    return hashlib.sha256(data).hexdigest()

def dot(a, b):
    return math.fsum(x*y for x, y in zip(a, b))

def transpose(a):
    return tuple(zip(*a))

def rotate(a, v):
    return tuple(dot(row, v) for row in a)

def multiply(a, b):
    return tuple(tuple(dot(row, col) for col in transpose(b)) for row in a)

def inverse(a):
    (a,b,c),(d,e,f),(g,h,i)=a
    adj=((e*i-f*h,c*h-b*i,b*f-c*e),
         (f*g-d*i,a*i-c*g,c*d-a*f),
         (d*h-e*g,b*g-a*h,a*e-b*d))
    det=dot((a,b,c),tuple(col[0] for col in adj))
    if not math.isfinite(det) or det < 0.99 or det > 1.01:
        raise ValueError("Unexpected source basis determinant")
    return tuple(tuple(x/det for x in row) for row in adj)

def rotation(q):
    n = math.sqrt(dot(q, q))
    x, y, z, w = (p/n for p in q)
    return ((1-2*(y*y+z*z), 2*(x*y-z*w), 2*(x*z+y*w)),
            (2*(x*y+z*w), 1-2*(x*x+z*z), 2*(y*z-x*w)),
            (2*(x*z-y*w), 2*(y*z+x*w), 1-2*(x*x+y*y)))

def world(skeleton):
    if skeleton is None or len(skeleton.bones) != 110:
        raise ValueError("Unexpected source skeleton")
    out, ordered = {}, []
    for index, (name, parent, p) in enumerate(zip(skeleton.bones, skeleton.parents, skeleton.reference_pose)):
        if name.casefold() in out or not -1 <= parent < index or any(not math.isfinite(v) or abs(v-1) > 0.001 for v in p.scale):
            raise ValueError(f"Unexpected source joint {name}")
        m = tuple(tuple(x*p.scale[j] for j,x in enumerate(row)) for row in rotation(p.rotation))
        t = tuple(p.translation)
        if parent >= 0:
            r, xyz = ordered[parent]
            m, t = multiply(r, m), tuple(x+y for x,y in zip(rotate(r,t),xyz))
        ordered.append((m, t))
        out[name.casefold()] = m, t
    if len(out) != 110:
        raise ValueError("Incomplete source skeleton")
    return out

def make_payload(data_dir, addon):
    keys = [f"{s}/characterassets/skeleton.hkx" for s in (FURN, PA)]
    data = dict(read_gnrl(data_dir/"Fallout4 - Animations.ba2", keys))
    if tuple(sha(data[k]) for k in keys) != RIG_SHA:
        raise ValueError("Unexpected authored FO4 skeleton pair")
    reader = load_decoder(addon)
    fw, ww = [world(reader._parse_skeleton_hkx(data[k])) for k in keys]
    rows = []
    for name in ALIASES:
        f, ft = fw[name]
        w, wt = ww[name]
        fi = inverse(f)
        r = multiply(fi, w)
        t = rotate(fi, tuple(y-x for x,y in zip(ft,wt)))
        if math.sqrt(dot(t,t)) > 1.0 or math.fsum(r[j][j] for j in range(3)) < 2.98:
            raise ValueError(f"Unbounded bind offset {name}")
        rows.append({"bone":name, "columns":tuple(v for col in transpose(r) for v in col), "translation":t})
    return (json.dumps({"schema":SCHEMA, "carrier":CARRIER, "source_sha256":RIG_SHA,
                        "mounts":rows}, sort_keys=True, separators=(",",":"), allow_nan=False)+"\n").encode()

def extend_manifest(raw, payload):
    lines = raw.splitlines(keepends=True)
    if (not lines or lines[0] != b"F4PAPORT-source-runtime/3-armor\n"
            or not raw.endswith(b"\n") or b"\r" in raw or len(payload) > 16<<10
            or any(line.startswith(("file\t"+ROLE+"\t").encode()) for line in lines)):
        raise ValueError("Require a pristine canonical /3-armor manifest")
    offsets = [i for i,row in enumerate(lines) if row.startswith(b"file\tF4PAPORT-armor-catalog-v1.json\t")]
    if len(offsets)!=1:
        raise ValueError("Require exactly one catalog row")
    i = offsets[0]+1
    if lines[i:i+1] and lines[i].startswith(b"file\tsource-v1/armor-worn-local13.f4wo\t"):
        i += 1
    if i>=len(lines) or not lines[i].startswith((b"file\tmaterials/f4paport/parts/", b"file\tmeshes/f4paport/parts/")):
        raise ValueError("No exact supplemental role insertion point")
    lines.insert(i, f"file\t{ROLE}\t{len(payload)}\t{sha(payload)}\n".encode())
    return b"".join(lines)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for k in ("fo4_data","addon","outer_manifest","private_output"):
        p.add_argument(k,type=Path)
    a=p.parse_args()
    payload=make_payload(a.fo4_data,a.addon)
    before=a.outer_manifest.read_bytes()
    after=extend_manifest(before,payload)
    # Do not write into any existing mount tree. Require an entirely new sibling.
    a.private_output.mkdir(parents=False)
    (a.private_output/"source-v1").mkdir()
    (a.private_output/ROLE).write_bytes(payload)
    (a.private_output/"OUTER-DRAFT-NOT-MOUNTABLE.txt").write_bytes(after)
    print(json.dumps({"payload_sha256":sha(payload),"payload_bytes":len(payload),
                      "previous_outer_sha256":sha(before),"new_outer_sha256":sha(after)}))
if __name__=="__main__":
    main()
