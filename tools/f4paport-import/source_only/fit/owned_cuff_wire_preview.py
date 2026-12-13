"""Encode only generated worn-cuff topology, never an approved cache.

Copyright (C) 2026 F4PAPORT contributors
SPDX-License-Identifier: GPL-3.0-or-later
"""
from math import isfinite
from struct import iter_unpack, pack

VERTICES = 106
TRIANGLES = 144
LOOPS = 400


def inspect_cuff_wire(topology, uv):
    """Mirror the relevant Shape::decode topology and UV guards, offline."""
    if len(topology) != TRIANGLES * 28 or len(uv) != LOOPS * 8:
        raise ValueError("wrong serialized cuff record length")
    triangles = tuple(iter_unpack("<7I", topology))
    loops = tuple(iter_unpack("<2f", uv))
    if any(max(t[:3]) >= VERTICES or max(t[3:6]) >= LOOPS or t[6] != 0 for t in triangles):
        raise ValueError("serialized cuff vertex, loop or slot is outside its roster")
    if not all(isfinite(x) for row in loops for x in row):
        raise ValueError("nonfinite serialized cuff UV")
    return triangles, loops


def encode_owned_cuff_wire(mesh):
    """Pack native generated clipped polygon loops; no cache/sample sidecars."""
    uv = mesh["uv"]
    polygons = mesh["polygons"]
    if (len(mesh["positions"]) != VERTICES or len(uv) != VERTICES
            or len(polygons) != 128 or sum(len(p) for p in polygons) != LOOPS
            or any(len(q) != 2 or not all(isfinite(x) for x in q) for q in uv)):
        raise ValueError("incomplete native cuff topology or UV")
    emitted, top, corners = [], bytearray(), bytearray()
    offset = 0
    for poly in polygons:
        if (len(poly) not in (3,4) or len(set(poly)) != len(poly)
                or any(type(k) is not int or not 0<=k<VERTICES for k in poly)):
            raise ValueError("invalid native cuff polygon")
        for i in poly:
            corners.extend(pack("<2f", *uv[i]))
        for j in range(1,len(poly)-1):
            t=(poly[0],poly[j],poly[j+1])
            top.extend(pack("<7I",*t,offset,offset+j,offset+j+1,0))
            emitted.append(t)
        offset+=len(poly)
    if tuple(emitted)!=tuple(mesh["triangles"]):
        raise ValueError("source cuff triangulation does not match its ordered polygon loops")
    top,corners=bytes(top),bytes(corners)
    inspect_cuff_wire(top,corners)
    return top,corners

