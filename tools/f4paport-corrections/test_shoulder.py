"""Headless Blender tests using synthetic, redistributable geometry."""
import sys
import unittest
from pathlib import Path
import numpy as np
sys.path.insert(0, str(Path(__file__).parent))
from shoulder import _adjacency, _arm_support, shoulder_delta


class ShoulderTests(unittest.TestCase):
    def test_support_does_not_move_opposite_side_or_thigh(self):
        a=np.array([(-15.,0.,116.),(15.,0.,116.),(-15.,0.,75.)])
        np.testing.assert_array_equal(_arm_support(a), (1,0,0))

    def test_no_confirmed_collision_does_not_export(self):
        v=np.array([(-15.,0.,116.),(-16.,0.,116.),(-15.,0.,117.)])
        t=np.array([[0,1,2]])
        sample=lambda _:{i:(v+[0,200*i,0],t) for i in range(4)}
        with self.assertRaisesRegex(ValueError,"No reported shoulder contact"):
            shoulder_delta(sample,(0,1),(2,3))

    def test_neighborhood_follows_shared_edges_not_position(self):
        triangles=np.array([[0,1,2],[3,4,5]])
        ns,mask,_=_adjacency(triangles, 6)
        for i in range(3):
            self.assertTrue(set(ns[i][mask[i]]) <= {0,1,2})
        for i in range(3,6):
            self.assertTrue(set(ns[i][mask[i]]) <= {3,4,5})


if __name__ == "__main__":
    program = unittest.main(argv=[__file__], exit=False)
    if not program.result.wasSuccessful():
        raise RuntimeError("Shoulder tests failed")
