"""Sparse project-authored controls for one left-entry passage (no sampled data).

Copyright (C) 2026 F4PAPORT contributors
SPDX-License-Identifier: GPL-3.0-or-later
"""
from bisect import bisect_right
from dataclasses import dataclass
from math import hypot, isfinite, pi
import json

SCHEMA = "F4PAPORT.left-entry-controls/v1"
FIRST_FRAME = 201
LAST_FRAME = 247
MAX_ANCHORS = 16
WRIST_LIMIT = 8.0
POLE_LIMIT = pi / 3
FORETWIST_LIMIT = pi / 4
MAX_JSON_BYTES = 8192


def _real(value, what):
    if type(value) not in (int, float):
        raise ValueError(f"{what} must be a finite JSON number")
    try:
        number = float(value)
    except OverflowError as exc:
        raise ValueError(f"{what} is too large") from exc
    if not isfinite(number):
        raise ValueError(f"{what} must be finite")
    return number if number else 0.0


@dataclass(frozen=True, slots=True)
class LeftEntryOffset:
    """XYZ displacement in native fixture units; signed pole and twist radians."""

    wrist_offset_xyz: tuple[float, float, float]
    elbow_pole_rad: float
    foretwist_rad: float

    def __post_init__(self):
        xyz = self.wrist_offset_xyz
        if not isinstance(xyz, (tuple, list)) or len(xyz) != 3:
            raise ValueError("wrist_offset_xyz must have exactly three coordinates")
        xyz = tuple(_real(v, "wrist offset") for v in xyz)
        pole = _real(self.elbow_pole_rad, "elbow pole")
        twist = _real(self.foretwist_rad, "ForeTwist")
        if hypot(*xyz) > WRIST_LIMIT:
            raise ValueError("wrist offset exceeds 8.0 fixture units")
        if abs(pole) > POLE_LIMIT or abs(twist) > FORETWIST_LIMIT:
            raise ValueError("left entry pole or ForeTwist angle exceeds its radian limit")
        object.__setattr__(self, "wrist_offset_xyz", xyz)
        object.__setattr__(self, "elbow_pole_rad", pole)
        object.__setattr__(self, "foretwist_rad", twist)


ZERO = LeftEntryOffset((0, 0, 0), 0, 0)


@dataclass(frozen=True, slots=True)
class LeftEntryAnchor:
    frame: int
    offset: LeftEntryOffset

    def __post_init__(self):
        if type(self.frame) is not int or not FIRST_FRAME <= self.frame <= LAST_FRAME:
            raise ValueError("left entry anchors require integer timeline frames from 201 to 247")
        if not isinstance(self.offset, LeftEntryOffset):
            raise ValueError("invalid left entry anchor offset")


@dataclass(frozen=True, slots=True)
class LeftEntryControls:
    anchors: tuple[LeftEntryAnchor, ...]

    def __post_init__(self):
        rows = self.anchors
        if not isinstance(rows, (tuple, list)) or not 2 <= len(rows) <= MAX_ANCHORS:
            raise ValueError("left entry requires 2–16 sparse anchors")
        rows = tuple(rows)
        if any(not isinstance(row, LeftEntryAnchor) for row in rows):
            raise ValueError("invalid left entry anchor")
        frames = tuple(row.frame for row in rows)
        if frames[0] != FIRST_FRAME or frames[-1] != LAST_FRAME:
            raise ValueError("left entry must start at frame 201 and end at frame 247")
        if any(a >= b for a, b in zip(frames, frames[1:])):
            raise ValueError("left entry anchor frames must be unique and increasing")
        if rows[0].offset != ZERO or rows[-1].offset != ZERO:
            raise ValueError("both left entry endpoint offsets must be zero")
        object.__setattr__(self, "anchors", rows)

    def sample(self, frame):
        """Quintic ease per anchor segment, with zero endpoint speed/acceleration."""
        f = _real(frame, "frame")
        if f <= FIRST_FRAME or f >= LAST_FRAME:
            return ZERO
        i = bisect_right(tuple(a.frame for a in self.anchors), f) - 1
        a, b = self.anchors[i:i + 2]
        if f == a.frame or a.offset == b.offset:
            return a.offset
        t = (f - a.frame) / (b.frame - a.frame)
        u = max(0.0, min(1.0, t**3 * (10.0 + t * (-15.0 + 6.0 * t))))

        def lerp(x, y):
            return (1.0 - u) * x + u * y

        return LeftEntryOffset(
            tuple(lerp(x, y) for x, y in zip(a.offset.wrist_offset_xyz, b.offset.wrist_offset_xyz)),
            lerp(a.offset.elbow_pole_rad, b.offset.elbow_pole_rad),
            lerp(a.offset.foretwist_rad, b.offset.foretwist_rad),
        )


_ROW = {"frame", "wrist_offset_xyz", "elbow_pole_rad", "foretwist_rad"}


def _pairs(items):
    result = {}
    for key, value in items:
        if key in result:
            raise ValueError(f"duplicate JSON key: {key}")
        result[key] = value
    return result


def loads_controls(text):
    """Accept only the exact schema; no sampled transforms or arbitrary fields."""
    if type(text) is not str or len(text.encode("utf-8")) > MAX_JSON_BYTES:
        raise ValueError("left entry controls must be bounded UTF-8 JSON text")
    try:
        doc = json.loads(text, object_pairs_hook=_pairs)
    except (ValueError, RecursionError) as exc:
        raise ValueError("invalid left entry control JSON") from exc
    if type(doc) is not dict or set(doc) != {"schema", "anchors"} or doc["schema"] != SCHEMA:
        raise ValueError("invalid left entry control schema")
    rows = doc["anchors"]
    if type(rows) is not list or not 2 <= len(rows) <= MAX_ANCHORS:
        raise ValueError("left entry requires 2–16 sparse anchors")
    anchors = []
    for row in rows:
        if type(row) is not dict or set(row) != _ROW:
            raise ValueError("left entry anchor keys are not exact")
        anchors.append(LeftEntryAnchor(row["frame"], LeftEntryOffset(
            row["wrist_offset_xyz"], row["elbow_pole_rad"], row["foretwist_rad"]
        )))
    return LeftEntryControls(tuple(anchors))


def dumps_controls(controls):
    """Return a stable UTF-8 JSON representation with no extraneous metadata."""
    if not isinstance(controls, LeftEntryControls):
        raise ValueError("expected validated left entry controls")
    return json.dumps({"schema": SCHEMA, "anchors": [
        {"frame": a.frame, "wrist_offset_xyz": a.offset.wrist_offset_xyz,
         "elbow_pole_rad": a.offset.elbow_pole_rad, "foretwist_rad": a.offset.foretwist_rad}
        for a in controls.anchors
    ]}, allow_nan=False, sort_keys=True, indent=2) + "\n"

