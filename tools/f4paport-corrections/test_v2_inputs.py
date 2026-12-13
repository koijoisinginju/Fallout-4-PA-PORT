"""Exercise phase clocks and output guards without reading or writing game files."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from v2_inputs import require_local_output, source_sample


class InputAdapterTests(unittest.TestCase):
    def test_entry_matches_252_human_samples(self):
        self.assertEqual(source_sample("human_entry", 1), 0)
        self.assertEqual(source_sample("human_entry", 150.5), 149.5)
        self.assertEqual(source_sample("human_entry", 252), 251)
        self.assertIsNone(source_sample("human_entry", 253))

    def test_furniture_and_human_exit_are_not_synonymous(self):
        self.assertIsNone(source_sample("human_exit", 459.5))
        self.assertEqual(source_sample("human_exit", 460), 0)
        self.assertEqual(source_sample("human_exit", 564.5), 104.5)
        self.assertEqual(source_sample("human_exit", 565), 105)
        self.assertEqual(source_sample("human_exit", 565.5), 105)
        self.assertEqual(source_sample("human_exit", 580), 105)
        self.assertEqual(source_sample("furniture_exit", 580), 120)
        self.assertIsNone(source_sample("furniture_exit", 581))

    def test_nonfinite_clock_rejected(self):
        for value in (float("inf"), float("-inf"), float("nan")):
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "finite"):
                source_sample("human_entry", value)

    def test_outputs_are_new_and_outside_games_and_worktrees(self):
        with TemporaryDirectory() as scratch:
            root = Path(scratch).resolve()
            fo4, fnv = root/"FO4/Data", root/"FNV/Data"
            fo4.mkdir(parents=True)
            fnv.mkdir(parents=True)
            checkout = root/"src"
            checkout.mkdir()
            (checkout/".git").mkdir()
            require_local_output(root/"new-output",fo4,fnv)
            with self.assertRaisesRegex(ValueError, "new non-redirected"):
                require_local_output(checkout,fo4,fnv)
            with self.assertRaisesRegex(ValueError, "outside Git worktrees"):
                require_local_output(checkout/"no-inputs-here",fo4,fnv)
            with self.assertRaisesRegex(ValueError, "outside both game"):
                require_local_output(fo4/"no-inputs-here",fo4,fnv)


if __name__=="__main__":
    unittest.main()
