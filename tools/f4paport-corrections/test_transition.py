"""Synthetic, redistributable regression tests for the transition adapter."""
import unittest
import numpy as np
from transition import entry_forearm_mask, entry_palm_delta, exit_head_delta


class TransitionTests(unittest.TestCase):
    def test_entry_preserves_seam_and_rigid_palm(self):
        arm = np.array([(0., 0., 1.), (42., 0., 0.), (42.7, .2, 0.)])
        palm = np.array([(42.775, -.2, 0.)])
        mask = entry_forearm_mask(arm, palm, np.array([1., .5, .1]))
        self.assertEqual(mask[0], 0.)
        self.assertEqual(mask[2], 1.)
        forearm, hand = entry_palm_delta(243, "L", mask)
        np.testing.assert_array_equal(forearm[2], hand)
        self.assertGreater(hand[0], 0)
        np.testing.assert_array_equal(entry_palm_delta(252, "L", mask)[1], 0)
        with self.assertRaisesRegex(ValueError, "no match"):
            entry_forearm_mask(arm, palm+100, np.ones(len(arm)))

    def test_head_anchors_neck_and_keeps_features_rigid(self):
        head = np.array([(0., 0., 0.), (.9, 0., 1.), (0., 1., .1), (1., 1., 5.), (0., 1., 6.)])
        tri = np.array([(0, 1, 2), (1, 2, 3), (2, 3, 4)])
        a = np.array([(1., 2., 4.), (1., 3., 5.)])
        b = np.array([(2., 2., 4.), (2., 3., 6.)])
        d, parts = exit_head_delta(490, head, tri, (a,b))
        np.testing.assert_array_equal(d[[0,2]], 0.)
        self.assertGreater(np.linalg.norm(d[4]), .01)
        src = np.vstack((a,b))
        after = src + np.vstack(parts)
        np.testing.assert_allclose(np.linalg.norm(after[:,None]-after[None,:],axis=2),
                                   np.linalg.norm(src[:,None]-src[None,:],axis=2), atol=1e-6)
        np.testing.assert_array_equal(exit_head_delta(518, head, tri, (a,b))[0], 0)
        with self.assertRaisesRegex(ValueError, "neighboring"):
            exit_head_delta(490.5, head, tri, (a,b))


if __name__ == "__main__":
    unittest.main()
