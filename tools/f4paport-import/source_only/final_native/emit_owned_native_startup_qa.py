# SPDX-License-Identifier: GPL-3.0-or-later
"""Generate the source-native f253-267 / 315,330,363 wire, inhibited QA only."""
import argparse
import hashlib
import json
import struct
import sys
from math import isfinite
from pathlib import Path

sys.dont_write_bytecode = True
CLOCK_SHA = "109715ac8a42a93cd44f4d0e282eab08d163beea1a089b51e504f77b2aef32f8"
FRAMES = (*range(253, 268), 315, 330, 363)
MAGIC = b"F4PBSR1\0"
BLOB = "native-startup.f4bind.nvqa"
INDEX = "SOURCE-OWNED-NATIVE-STARTUP.QA.json"


def sha(b):
    return hashlib.sha256(b).hexdigest()


def canonical(obj):
    return (json.dumps(obj, sort_keys=True, indent=2) + "\n").encode("ascii")


def _capture(fo4, addon, source):
    if sha((source / "owned_worn_clock.py").read_bytes()) != CLOCK_SHA:
        raise ValueError("Use the frozen reviewed source clock, not the earlier first-step experiment")
    sys.path.insert(0, str(source))
    import raider_clock as raider_qual
    from prepare_inputs import FURN, PA, read_gnrl, worn_entries

    selected_sha=sha(Path(raider_qual.__file__).read_bytes())
    if selected_sha!="2dee8b1aca9552c5ca44a8db044b0807afd2049416bca83654719db651ff8dab":
        raise ValueError("Wrong pinned Raider offline startup clock")
    clock=raider_qual.RaiderClockQualification(fo4,addon)
    names, parents = clock.names, clock.parents
    if len(set(names)) != 110 or len(parents) != 110 or parents.count(-1) != 1 \
            or any(n != n.casefold() for n in names) \
            or any(not -1 <= pa < i for i, pa in enumerate(parents)):
        raise ValueError("Unexpected source-native hierarchy")
    keys = [f"{x}/characterassets/skeleton.hkx" for x in (PA, FURN)]
    keys += [f"{FURN}/animations/{x}.hkx" for x in ("enterfromstand", "exittostand")]
    keys += [worn_entries()[x] for x in clock.motion]
    keys.append(f"{PA}/animations/mt/idle.hkx")
    archive = fo4 / "Fallout4 - Animations.ba2"
    members = {k: sha(v) for k, v in read_gnrl(archive, keys)}
    if set(members) != set(keys) or len(keys) != 8:
        raise ValueError("Missing original source member")
    return clock, members


def _encode(clock):
    encoded = bytearray(MAGIC)
    for f in FRAMES:
        sampled = clock.sample(float(f))
        if set(sampled) != set(clock.names):
            raise ValueError(f"Wrong control-bone roster at f{f}")
        for bone in clock.names:   # native archived rig order; never JSON map order
            t, q, _ = sampled[bone].decompose()
            v = tuple(t)
            r = q.x, q.y, q.z, q.w
            if not all(map(isfinite, v + r)) or max(map(abs, v)) > 256. \
                    or not .999 < sum(x * x for x in r) < 1.001:
                raise ValueError(f"Ungrounded/malformed source transform: {bone} at f{f}")
            encoded.extend(struct.pack("<7f", *v, *r))
    if len(encoded) != 55448:
        raise ValueError("Unexpected bank size")
    return bytes(encoded)


def main(argv):
    p = argparse.ArgumentParser(description=__doc__)
    for k in ("fo4", "addon", "source", "scratch", "out"):
        p.add_argument("--" + k, required=True, type=Path)
    a = p.parse_args(argv)
    hosts = tuple(x.resolve(strict=True) for x in (a.fo4, a.addon, a.source, a.scratch))
    fo4, addon, source, scratch = hosts
    out = a.out.resolve(strict=False)
    if out.parent != scratch or out.exists() or not out.name.startswith("inhibited-") \
            or any(scratch.is_relative_to(x) for x in hosts[:3]):
        raise ValueError("Use a fresh inhibited child of an independent local QA folder")
    clock, members = _capture(fo4, addon, source)
    payload = _encode(clock)
    identity = {"names": list(clock.names), "parents": list(clock.parents)}
    report = {
        "schema": "f4paport.source-native-startup-qa/1",
        "installable": False, "mount_allowed": False, "production_approved": False,
        "clock": {"fps": 30, "tick_density": 2, "first_step_swing": False,
                  "entry_to_worn": 253, "worn_to_exit": 460},
        "frames": list(FRAMES), "bones": identity,
        "bone_roster_sha256": sha(canonical(identity)),
        "member_sha256": members,
        "producer_sha256": sha(Path(__file__).read_bytes()), "source_clock_sha256": CLOCK_SHA,
        "binary": {"file": BLOB, "sha256": sha(payload), "bytes": len(payload),
                   "byte_order": "little", "row": "rig-order native-world xyz then xyzw"},
        "source_inputs": "installed FO4 archive and original frozen Python pose recipe only",
    }
    out.mkdir()
    with (out / "DO-NOT-MOUNT.txt").open("x", encoding="ascii") as f:
        print("Incomplete diagnostic. The face/renderer and thigh gates are not satisfied.", file=f)
    with (out / BLOB).open("xb") as f:
        f.write(payload)
    with (out / INDEX).open("xb") as f:
        f.write(canonical(report))
    print("SOURCE_NATIVE_STARTUP_QA", len(payload), sha(payload), report["bone_roster_sha256"], flush=True)


if __name__ == "__main__":
    main(sys.argv[sys.argv.index("--") + 1:])
