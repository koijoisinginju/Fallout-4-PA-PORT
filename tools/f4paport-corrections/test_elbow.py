"""Synthetic, redistributable tests; use Python bundled with Blender."""
import unittest
import numpy as np
from elbow import ElbowFillet, ElbowRig


def fixture():
    # Two disconnected strips with an angular bump and a duplicate seam position.
    bind = np.array([
        (-1, -1, 0), (1, -1, 0), (0, 0, 2), (-1, 1, 0), (1, 1, 0),
        (0, 0, 2), (40, 0, 0), (41, 0, 0), (40, 1, 0),
    ], dtype=np.float32)
    tris = np.array([(0, 1, 2), (1, 4, 2), (4, 3, 5), (3, 0, 5), (6, 7, 8)])
    edges = np.vstack((tris[:, :2], tris[:, 1:], tris[:, [2, 0]]))
    masks = np.repeat([[1., 0.]], len(bind), axis=0)
    return ElbowRig(bind, edges, tris, np.ones((len(bind), 1)), masks, np.zeros((2, 3)))


class ElbowTests(unittest.TestCase):
    def setUp(self):
        self.rig = fixture()
        self.fillet = ElbowFillet(self.rig)
        self.poses = [(f, self.rig.bind.copy(), np.eye(3)[None], None) for f in (1, 4, 9)]

    def test_local_deterministic_bind_correction(self):
        d, report = self.fillet.build(self.poses, self.poses[:1], lambda *_: [set()])
        self.assertEqual(report["vertices"], 6)
        self.assertEqual(report["guard_strength"], 0.)
        self.assertLess(d[2, 2], 0.)
        np.testing.assert_array_equal(d[2], d[5])
        np.testing.assert_array_equal(d[6:], 0.)
        d2, _ = self.fillet.build(self.poses[::-1], self.poses[:1], lambda *_: [set()])
        np.testing.assert_array_equal(d, d2)

    def test_collision_guard(self):
        src = self.rig.bind
        raw, _ = self.fillet.build(self.poses, self.poses[:1], lambda *_: [set()])
        # Fence which catches only the new correction, then checks damping.
        fence = src[2, 2] + raw[2, 2] * .55

        def collision(points, triangles, _context):
            self.assertEqual(len(triangles), 4)
            return [{(0, 0)} if points[2, 2] < fence else set()]

        d, report = self.fillet.build(self.poses, self.poses[:1], collision)
        self.assertGreater(report["guard_strength"], 0.)
        self.assertEqual(report["new_pairs_before_guard"], 1)
        self.assertGreaterEqual(src[2, 2] + d[2, 2], fence)
        self.assertLess(d[2, 2], 0.)
        np.testing.assert_array_equal(d[2], d[5])

    def test_rejects_missing_guard_or_wrong_topology(self):
        with self.assertRaisesRegex(ValueError, "clearance samples"):
            self.fillet.build(self.poses, [], lambda *_: [set()])
        with self.assertRaisesRegex(ValueError, "match bind"):
            self.fillet.sample_bind_delta(self.rig.bind[1:], np.eye(3)[None])


if __name__ == "__main__":
    unittest.main()
