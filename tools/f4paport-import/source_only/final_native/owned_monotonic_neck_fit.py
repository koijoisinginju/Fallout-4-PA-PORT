# SPDX-License-Identifier: GPL-3.0-or-later
import numpy as np
from collections import defaultdict

def loops(v, faces, focus=None):
    _, first, inv = np.unique(np.round(v, 5), axis=0, return_index=True, return_inverse=True)
    xyz = v[first]
    tris = inv[np.asarray(faces, dtype=np.intp)]
    edge = defaultdict(list)
    for t in tris:
        if len(set(t)) != 3:
            raise ValueError('Collar weld collapsed a real triangle')
        for a, b, c in (t, t[[1, 2, 0]], t[[2, 0, 1]]):
            edge[tuple(sorted((a, b)))].append(int(c))
    n = defaultdict(set)
    for (a, b), other in edge.items():
        if len(other) == 1:
            n[a].add(b)
            n[b].add(a)
    todo = set(n) if focus is None else {int(inv[i]) for i in focus}
    found = []
    while todo:
        s = min(todo)
        done = [s]
        prev = -1
        at = s
        while True:
            if len(n[at]) != 2:
                raise ValueError('A physical imported border is not a single oriented loop')
            to = min(n[at] - {prev})
            if to == s:
                break
            if to in done or to not in todo:
                raise ValueError('Collar loop can not be traced cleanly')
            done.append(to)
            prev, at = (at, to)
        todo.difference_update(done)
        found.append(np.asarray(done, dtype=np.intp))
    return (xyz, first, inv, edge, found)
