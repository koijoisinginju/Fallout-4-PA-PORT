"""Isolated armor supplement producer. Input: locally generated, checked core roles.

No profile, selection or install privileges. No scene/audit snapshot/old package input.
Role bytes go back to the caller for canonical /3 staging and authentication.
"""
import hashlib
import math
import json
import mmap
import re
import struct

WORN = "source-v1/armor-worn-local13.f4wo"
PARK = "source-v1/armor-park-bind-v1.json"
PAIR = "6ea84a4daf0a5a69b0533ffd7de3af64de7f7ea949add4af783ce4dc7768fc29"
RIG = "4928f3317e970e3d5baf478fa1b7f1aa276b4e760d52381d83080ed63ac29b9b"
PROOF = "6734b4521e4b19bd114597112e0dde1415254bb4c7c90d032c2bf45c2770e9c8"
DONORS = "ecedf1dc143a07efdcc7fb5eb658eb8d6b362e962a2e95da6145a90861a5f839"
INDICES = (92,93,94,97,98,99,100,101,102,104,105,106,107)
PARENTS = (11,92,11,15,21,22,16,4,101,7,104,6,13)
NAMES = ("back_armor","tank_armor","pauldron_armor","larm_upperarm_armor",
         "rarm_upperarm_armor","rarm_forearm_armor","larm_forearm_armor",
         "lleg_calf_armor1","lleg_calf_armor2","rleg_calf_armor1",
         "rleg_calf_armor2","rleg_thigh_armor","helmet_armor")
DRIVERS = ("chest","back_armor","chest","larm_upperarm","rarm_upperarm",
           "rarm_forearm1","larm_forearm1","lleg_calf","lleg_calf_armor1",
           "rleg_calf","rleg_calf_armor1","rleg_thigh","head")
CLIP_TAG = re.compile(rb'"(\w+)":\{"duration":([0-9.]+),')
ROW = struct.Struct("<10f")


def need(ok, message):
    if not ok:
        raise ValueError(message)


def sha(value):
    return hashlib.sha256(value).hexdigest()


def wear_payload(archive, paired, import_api, decoder):
    paths = import_api.worn_entries(True, True)
    need(len(paths) == len(set(paths.values())) == 89, "Expected 89 exact source aliases")
    with paired.open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
        need(len(data) < 128 << 20 and sha(data) == PAIR, "New core did not reproduce the approved paired clock")
        order = [(v[1].decode("ascii"), float(v[2])) for v in CLIP_TAG.finditer(data)]
    need(len(order) == 89 and {alias for alias, _ in order} == paths.keys(), "Paired alias roster drift")
    rig_key = f"{import_api.PA}/characterassets/skeleton.hkx"
    source = dict(import_api.read_gnrl(archive, [rig_key, *paths.values()]))
    need(sha(source[rig_key]) == RIG, "Unexpected installed FO4 wearable rig")
    rig = decoder._parse_skeleton_hkx(source[rig_key])
    need(len(rig.bones) == len(rig.parents) == 110, "Unexpected native rig")
    by_name = [n.casefold() for n in rig.bones]
    need(len(set(by_name)) == 110, "Duplicate native bones")
    need(all(by_name[i] == name and rig.parents[i] == parent and by_name[parent] == driver
             for i, parent, name, driver in zip(INDICES, PARENTS, NAMES, DRIVERS, strict=True)),
         "Unexpected supplemental parents")

    witness = hashlib.sha256()
    identity = {}
    for alias, _ in order:
        h = sha(source[paths[alias]])
        witness.update(alias.encode("ascii") + b"\0" + bytes.fromhex(h))
        identity[alias] = h
    need(witness.hexdigest() == DONORS, "Unaudited set of installed native donor bytes")
    payload = bytearray()
    toc = []
    samples = 0
    for alias, duration in order:
        clip = decoder._parse_animation_hkx(source[paths[alias]])
        need(0 < clip.num_frames <= 4750 - samples and math.isfinite(clip.duration)
             and abs(clip.duration - duration) <= 1e-5, "Different source clock")
        track = dict(zip(clip.track_to_bone_indices, clip.tracks, strict=True))
        need(len(track) == len(clip.tracks) and all(i in track for i in INDICES), "Missing native track")
        for i in INDICES:
            t = track[i]
            need(len(t.rotations) == len(t.translations) == len(t.scales) == clip.num_frames, "Source track length")
        toc.append(dict(name=alias, byte_offset=len(payload), duration=clip.duration,
                        samples=clip.num_frames, source_sha256=identity[alias]))
        for frame in range(clip.num_frames):
            for i in INDICES:
                t = track[i]
                xyz, q, s = t.translations[frame], t.rotations[frame], t.scales[frame]
                values = (*xyz, *q, *s)
                need(len(values) == 10 and all(math.isfinite(v) for v in values) and abs(math.hypot(*q) - 1) < .01
                     and all(.99 < v < 1.01 for v in s), "Invalid source bind transform")
                payload.extend(ROW.pack(*values))
        samples += clip.num_frames
    need(samples == 4750 and len(payload) == 4750 * len(INDICES) * ROW.size, "Unexpected sample total")
    header = dict(schema="f4paport.worn-local-supplement/1", basis="wearable HKX local",
                  pose="txyz,qxyzw,sxyz", indices=INDICES, parents=PARENTS, paired_sha256=PAIR,
                  rig_sha256=RIG, proof_sha256=PROOF, sample_total=samples, rows=toc,
                  payload_sha256=sha(payload), authority="none")
    wire = json.dumps(header, sort_keys=True, separators=(",", ":"), allow_nan=False).encode("ascii")
    need(len(wire) < 128 << 10, "Worn header bound")
    return b"F4PAWO13" + struct.pack("<I", len(wire)) + wire + payload


def generate(data_dir, addon, paired, carrier, import_api, decoder, park_api):
    need(park_api.ROLE == PARK, "Parked role name mismatch")
    with carrier.open("rb") as f:
        need(hashlib.file_digest(f, "sha256").hexdigest() == park_api.CARRIER,
             "New core did not reproduce the approved frame carrier")
    wore = wear_payload(data_dir / "Fallout4 - Animations.ba2", paired, import_api, decoder)
    parked = park_api.make_payload(data_dir, addon)
    need(0 < len(parked) <= 16 << 10, "Parked role bound")
    return {WORN: wore, PARK: parked}
