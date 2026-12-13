# SPDX-License-Identifier: GPL-3.0-or-later
"""Produce the original FO4 Raider liner in the native PowerArmorRace space.

F4PRL01 is a local display resource, never a source-distributed asset. Source
data are read from the installed FO4 archives. No Blender scene, bake or older
package is accepted. The shader consumers must interpret NIF UVs exactly once.
"""
import argparse
import hashlib
from importlib import import_module
import json
from math import isfinite, sqrt
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory

PA = "meshes/actors/powerarmor/characterassets/"
NIF = PA + "paframe_raider.nif"
HKX = PA + "skeleton.hkx"
BGSM = "materials/armor/raiderunderarmor/raiderunderarmorm.bgsm"
DDS = {x: f"textures/armor/raiderunderarmor/raiderunderarmorm_{x}.dds" for x in "dns"}
SOURCE = {
    NIF: ("Fallout4 - Meshes.ba2", 792161, "25f55e341b0d2395a86b1c3b572f9ed1626dc856ef1819a65e2651bf57e73e65"),
    HKX: ("Fallout4 - Animations.ba2", 39264, "4928f3317e970e3d5baf478fa1b7f1aa276b4e760d52381d83080ed63ac29b9b"),
    BGSM: ("Fallout4 - Materials.ba2", 405, "d05a6e3f0a93a5f2f8d84e8fa4372a7fbee7303240bf6bbea9d4e5a83ffa4321"),
    DDS["d"]: ("Fallout4 - Textures1.ba2", 2097300, "07ff365538cd6f27df75f47ef89ca61deddfc47e30fed3e401b8408dad41e5c0"),
    DDS["n"]: ("Fallout4 - Textures1.ba2", 1048724, "d2e929fafdfc4a8507137036427c16e5b105fb625bbfd69695216eaeb4e20961"),
    DDS["s"]: ("Fallout4 - Textures1.ba2", 1048724, "b2f16dec66091b8016971d11b64d780d20c3a0cd4e70527e76b14f4d16df62fe"),
}
HEADER = (110, 2768, 4414, 15, 4104, 253, 460)
WIRE_SHA = "f3064173d875fe023a3ce83ceafb4c7d8d16b4c8f82d99db0e5fe7934b10d69e"
SLOTS = (2, 3, 4, 6, 7, 9, 10, 11, 12, 14, 15, 16, 20, 21, 22)
DIMS = {"d": (2048, 71), "n": (1024, 83), "s": (1024, 83)}
SHAPE = "Raider_Body:0"
ORDER = ("liner.f4rl", "material.bgsm", "d.dds", "n.dds", "s.dds")
BIND_ROWS = struct.Struct("<I12f")
VERTEX_ROW = struct.Struct("<8f")
TRI_ROW = struct.Struct("<3I")
WEIGHT_ROW = struct.Struct("<IIf")
HEADER_ROW = struct.Struct("<8s7I")
ORIGINAL_CHART = {
    "position": "d058a89def1e711125542c4257507a50abc2802ac8d1f0f82f640922b58b4cc0",
    "normal": "e00a995a93031ae60564f3c901dddd81126d343007977366bce613ec5106c7a4",
    "uv": "116321ead423743603bfad04b1ba27e0af0d636439044616d3d90445142d5373",
    "triangle": "3d98530fe5e35f19b97a9ceae9b004e52c41f8cbca3e3a403a123af26b32e7ac",
}


def sha(b):
    return hashlib.sha256(b).hexdigest()


def need(ok, message):
    if not ok:
        raise ValueError(message)


def canonical_name(x):
    x = x.strip("\\/\0 ").replace("\\", "/").lower()
    return x


def check_wire(raw):
    """Strict decode for independent byte-format and malformed-input tests."""
    width, nv, nf, ns, nw, start, stop = HEADER
    sub = HEADER_ROW.size + ns*BIND_ROWS.size
    mid = sub + nv*VERTEX_ROW.size
    end = mid + nf*TRI_ROW.size
    need(len(raw) == end + nw*WEIGHT_ROW.size and HEADER_ROW.unpack_from(raw) == (b"F4PRL01\0", *HEADER),
         "wrong native Raider phase, role or record size")
    binds = tuple(BIND_ROWS.iter_unpack(raw[HEADER_ROW.size:sub]))
    verts = tuple(VERTEX_ROW.iter_unpack(raw[sub:mid]))
    faces = tuple(TRI_ROW.iter_unpack(raw[mid:end]))
    wts = tuple(WEIGHT_ROW.iter_unpack(raw[end:]))
    need(tuple(x[0] for x in binds) == SLOTS and all(isfinite(f) and abs(f)<10000 for x in binds for f in x[1:]),
         "wrong Raider native palette or inverse bind")
    for r in binds:
        _, a,b,c,_,d,e,f,_,g,h,i,_=r
        det=a*(e*i-f*h)-b*(d*i-f*g)+c*(d*h-e*g)
        need(abs(det-1.) < .002, "mirrored or non-native Raider inverse bind")
    need(all(all(isfinite(x) for x in row) and max(abs(x) for x in row[:3])<10000
             and .965<sqrt(sum(x*x for x in row[3:6]))<1.035
             and all(0 <= x <= 1 for x in row[6:]) for row in verts), "invalid Raider vertex data")
    need(all(len(set(f))==3 and max(f)<nv for f in faces), "invalid Raider triangle index")
    sums = [0.0] * nv
    last = (-1,-1)
    for ix, joint, w in wts:
        need(ix<nv and joint in SLOTS and (ix,joint)>last and isfinite(w) and 0.<w<=1.,
             "missing, duplicate or invalid native Raider influence")
        sums[ix]+=w; last=(ix,joint)
    need(max(abs(x-1) for x in sums) < .002, "wrong original Raider weight sum")
    chart = {
        "position": sha(b"".join(struct.pack("<3f", *r[:3]) for r in verts)),
        "normal": sha(b"".join(struct.pack("<3f", *r[3:6]) for r in verts)),
        "uv": sha(b"".join(struct.pack("<2f", *r[6:]) for r in verts)),
        "triangle": sha(raw[mid:end]),
    }
    need(chart == ORIGINAL_CHART, "native Raider chart, normals or topology differ from official bytes")
    return binds,verts,faces,wts


def verify_files(parts):
    need(tuple(parts)==ORDER, "incomplete or foreign closed Raider role")
    check_wire(parts["liner.f4rl"])
    need(sha(parts["liner.f4rl"])==WIRE_SHA,"wrong original Raider inverse bind or skin payload")
    need(parts["material.bgsm"][:4]==b"BGSM" and (len(parts["material.bgsm"]),sha(parts["material.bgsm"]))==SOURCE[BGSM][1:],
         "wrong or modified Raider BGSM")
    for role,(size,dxgi) in DIMS.items():
        b=parts[role+".dds"]
        need((len(b),sha(b))==SOURCE[DDS[role]][1:] and b[:4]==b"DDS " and b[84:88]==b"DX10"
             and struct.unpack_from("<II",b,12)==(size,size) and struct.unpack_from("<I",b,128)==(dxgi,),
             "wrong or modified original Raider DDS: "+role)


def stock_input(fo4, read_gnrl, read_dx10_top):
    items={}
    for archive in sorted({x[0] for x in SOURCE.values()}):
        names=[n for n,(arc,_,_) in SOURCE.items() if arc==archive]
        read=read_dx10_top if archive.startswith("Fallout4 - Textures") else read_gnrl
        payloads=dict(read(fo4/archive,names))
        need(set(payloads)==set(names),"incomplete original Raider archive members")
        for n,b in payloads.items():
            need((len(b),sha(b))==SOURCE[n][1:],"unrecognized original Raider input: "+n)
        items.update(payloads)
    return items


def extract(fo4, addon, source, scratch):
    sys.path.insert(0,str(source/"donor"))
    from prepare_inputs import read_gnrl
    from armor_materials import read_dx10_top
    from verify_donors import load_decoder

    raw=stock_input(fo4,read_gnrl,read_dx10_top)
    codec=load_decoder(addon)
    sk=codec._parse_skeleton_hkx(raw[HKX])
    need(sk and len(sk.bones)==len(sk.parents)==110 and len(set(n.casefold() for n in sk.bones))==110,
         "unknown native PowerArmorRace HQ skeleton")
    names={n.casefold():i for i,n in enumerate(sk.bones)}
    nif=import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon/"NiflyDLL.dll"))
    with TemporaryDirectory(prefix="native-raider-",dir=scratch) as path:
        p=Path(path)/"native.nif";p.write_bytes(raw[NIF])
        mat=Path(path)/"native.bgsm";mat.write_bytes(raw[BGSM])
        mlib=import_module("_t45_local_decoder.pyn.bgsmaterial")
        m=mlib.MaterialFile.Open(str(mat))
        for role,key in (("d","Diffuse"),("n","Normal"),("s","Specular")):
            v=m.textures[key]
            if isinstance(v,bytes):v=v.decode("ascii")
            v=canonical_name(v)
            need(v in {DDS[role],DDS[role].removeprefix("textures/")},"official BGSM texture role changed: "+role)
        with nif.NifFile(str(p)) as model:
            part,=tuple(x for x in model.shapes if x.name==SHAPE)
            need(canonical_name(part.shader.name)==BGSM,"Raider_Body NIF does not reference the accepted original BGSM")
            for role,tex in (("d","Diffuse"),("n","Normal"),("s","Specular")):
                need(canonical_name(part.shader.textures[tex])==DDS[role],"native NIF/BGSM maps disagree")
            b=HEADER_ROW.pack(b"F4PRL01\0",*HEADER)
            influence={}
            joints=[]
            for name,w in part.bone_weights.items():
                index=names[name.casefold()]
                j=part.get_shape_skin_to_bone(name)
                ib=tuple(val for i in range(3) for val in (*[j.rotation[i][k]*j.scale for k in range(3)],j.translation[i]))
                joints.append((index,ib))
                for vertex,weight in w:
                    need((vertex,index) not in influence,"duplicate native Raider skin weight")
                    influence[vertex,index]=weight
            b+=b"".join(BIND_ROWS.pack(j,*r) for j,r in sorted(joints))
            b+=b"".join(VERTEX_ROW.pack(*xyz,*nrm,*uv) for xyz,nrm,uv in zip(part.verts,part.normals,part.uvs,strict=True))
            b+=b"".join(TRI_ROW.pack(*tri) for tri in part.tris)
            b+=b"".join(WEIGHT_ROW.pack(v,j,w) for (v,j),w in sorted(influence.items()))
    files={"liner.f4rl":b,"material.bgsm":raw[BGSM],**{role+".dds":raw[path] for role,path in DDS.items()}}
    verify_files(files)
    return files,{"native_110_names":list(sk.bones),"native_joint_slots":list(SLOTS),
        "original_member_hashes":{n:SOURCE[n][2] for n in sorted(SOURCE)}}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for v in ("fo4","addon","source","out"):
        p.add_argument("--"+v,type=Path,required=True)
    a=p.parse_args(sys.argv[sys.argv.index("--")+1:])
    parent=a.out.parent.resolve(strict=True)
    need(not a.out.exists() and parent.name=="qa-source-cohort" and not parent.is_relative_to(a.fo4),
         "Use new private Prepare output for Raider roles")
    a.out.mkdir()
    files,proof=extract(a.fo4,a.addon,a.source,a.out)
    for role,b in files.items():
        with (a.out/(role+".nvqa")).open("xb") as f:f.write(b)
    reread={r:(a.out/(r+".nvqa")).read_bytes() for r in ORDER}
    verify_files(reread)
    receipt={"schema":"f4paport.native-raider-liner-verified/1","mount_allowed":False,"installable":False,
             "first_frame":253,"end_exclusive_frame":460,"vertices":2768,"triangles":4414,
             "native_fo4_uv_not_blender_v_flip":True, "source":proof,"chart":ORIGINAL_CHART,
             "roles":{key:{"sha256":sha(value),"bytes":len(value)} for key,value in reread.items()}}
    with (a.out/"proof.json").open("x",encoding="utf8") as f:
        json.dump(receipt,f,indent=2,sort_keys=True)
    print("NATIVE_RAIDER_RUNTIME_WIRE",len(reread),sha(reread["liner.f4rl"]),flush=True)


if __name__=="__main__":
    sys.dont_write_bytecode=True
    main()

