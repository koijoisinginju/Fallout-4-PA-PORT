"""Synthetic tests plus a separate installed-game byte-parity receipt."""
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
import hashlib
import struct
import unittest
import zlib

import worn_catalog as catalog


def u32(n):
    return struct.pack("<I", n)


def rg32(text):
    raw = text.encode("ascii")
    return u32(len(raw)) + raw


def kf_fixture(events, start=.25, stop=1.25):
    labels = ["Synthetic", *[name for _, name in events]]
    kinds = ("NiControllerSequence", "NiTextKeyExtraData")
    seq = struct.pack("<III", 0, 2, 0)
    for priority in (42, 7):
        seq += struct.pack("<IIB5I", catalog.NIL, catalog.NIL, priority, *([catalog.NIL] * 5))
    seq += struct.pack("<fIIfffII", 1.0, 1, 2, 1.0, start, stop, catalog.NIL, catalog.NIL)
    keys = struct.pack("<II", catalog.NIL, len(events))
    keys += b"".join(struct.pack("<fI", at, i + 1) for i, (at, _) in enumerate(events))
    return b"".join((
        b"Gamebryo File Format, Version 20.2.0.7\n",
        struct.pack("<IBIII", 0x14020007, 1, 11, 2, 34), b"\x00\x00\x00",
        struct.pack("<H", len(kinds)), b"".join(map(rg32, kinds)),
        struct.pack("<HHII", 0, 1, len(seq), len(keys)),
        u32(len(labels)), u32(max(map(len, labels))), b"".join(map(rg32, labels)),
        u32(0), seq, keys, struct.pack("<II", 1, 0),
    ))


def bsa_fixture(path, payload, packed=False):
    folder = b"meshes\\characters\\_male\x00"
    names = b"probe.kf\x00"
    stored = u32(len(payload)) + zlib.compress(payload) if packed else payload
    data_at = 36 + 16 + 1 + len(folder) + 16 + len(names)
    raw = (
        struct.pack("<4s8I", b"BSA\x00", 104, 36, 7 if packed else 3,
                    1, 1, len(folder), len(names), 0)
        + struct.pack("<QII", 0, 1, 52)
        + bytes([len(folder)]) + folder
        + struct.pack("<QII", 0, len(stored), data_at) + names + stored
    )
    path.write_bytes(raw)


def sha(data):
    return hashlib.sha256(data).hexdigest()


class TestWornNativeFields(unittest.TestCase):
    def test_relative_keys_parent_priority_allowlist_and_stable_order(self):
        raw = kf_fixture([
            (.875, " Fire "), (.125, "Detach"), (.5, "Other private cue"),
            (.375, "prn: Temporary Parent"), (.625, "Attach"), (.625, "a:L"),
            (.75, "prn: Exact Parent"), (.875, "Hit"), (.25, "Start"),
            (1.25, "End"), (.875, "Hit|not-an-event"),
        ])
        self.assertEqual(catalog.kf_fields(raw), (
            "1.0", "7;42", "Exact Parent",
            "0.0:Start|0.375:Attach|0.375:a:L|0.625:Fire|0.625:Hit|1.0:End",
        ))

    def test_truncated_kf_rejected(self):
        with self.assertRaisesRegex(ValueError, "truncated"):
            catalog.kf_fields(kf_fixture([(.5, "Hit")])[:-18])

    def test_invalid_timing_rejected(self):
        with self.assertRaisesRegex(ValueError, "invalid native KF timing"):
            catalog.kf_fields(kf_fixture([], 1.0, .25))

    def test_native_weapon_enum_rates_and_capacity_slot(self):
        data = bytearray(204)
        struct.pack_into("<f", data, 4, 1.125)
        data[15], data[41], data[173] = 14, 74, 13
        struct.pack_into("<f", data, 60, .75)
        struct.pack_into("<III", data, 140, 2, 2, 6)
        self.assertEqual(catalog.weapon_fields(data, 5), (
            "attackloop", "reloado", "1.125", "0.75", "reloadn", 1, 5,
        ))
        self.assertEqual(catalog.weapon_fields(data, 4)[-2:], (0, 4))

    def test_bad_weapon_rate_rejected(self):
        data = bytearray(204)
        data[41] = 255
        struct.pack_into("<f", data, 60, float("nan"))
        with self.assertRaisesRegex(ValueError, "animation rate"):
            catalog.weapon_fields(data, 0)

    def test_recipe_has_no_native_markers_or_weapon_values(self):
        p = Path(__file__).with_name("worn_catalog_recipe.tsv")
        rows, assets, forms, kfs = catalog.read_recipe(p)
        self.assertEqual((len(rows), len(assets), len(forms), len(kfs)), (6165, 1402, 256, 955))
        self.assertTrue(all(len(r) == 9 for r in rows if r[0] == "R"))
        self.assertTrue(all(r[6] == r[8] == r[9] == "" and r[7] in ("0", "1")
                            for r in rows if r[0] == "S"))

    def test_native_markers_must_not_be_in_recipe(self):
        p = Path(__file__).with_name("worn_catalog_recipe.tsv")
        rows = p.read_text("utf-8").splitlines()
        which = next(i for i,r in enumerate(rows) if r.startswith("R\t"))
        rows[which] += "\t1.1\t42\t\t0.5:Hit"
        with TemporaryDirectory() as temp:
            leaked = Path(temp, "recipe.tsv")
            leaked.write_text("\n".join(rows) + "\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "invalid recipe KF route"):
                catalog.read_recipe(leaked)

    def test_effective_bsa_and_loose_winners_have_no_fallback_on_bad_pin(self):
        name = "meshes/characters/_male/probe.kf"
        with TemporaryDirectory() as temp:
            root = Path(temp)
            bsa_fixture(root / "Fallout - Meshes.bsa", b"base")
            bsa_fixture(root / "Update.bsa", b"update")
            bsa_fixture(root / "Witness - Main.bsa", b"dlc effective winner", packed=True)
            with patch.object(catalog, "DEFAULT_BSAS", ("Fallout - Meshes.bsa",)), \
                    patch.object(catalog, "STOCK_ESMS", (("Witness.esm", 0, ""),)):
                vfs = catalog.StockVfs(root, {name})
                self.assertEqual(vfs.read(name, sha(b"dlc effective winner")), b"dlc effective winner")
                with self.assertRaisesRegex(ValueError, "winner differs"):
                    vfs.read(name, sha(b"update"))
                loose = root / name
                loose.parent.mkdir(parents=True)
                loose.write_bytes(b"local override")
                with self.assertRaisesRegex(ValueError, "winner differs"):
                    catalog.StockVfs(root, {name}).read(name, sha(b"dlc effective winner"))
                self.assertEqual(catalog.StockVfs(root, {name}).read(name, sha(b"local override")),
                                 b"local override")
                with self.assertRaisesRegex(ValueError, "native asset missing"):
                    vfs.read("meshes/characters/_male/absent.kf", "0" * 64)

    def test_wrong_master_rejected_without_parsing(self):
        with TemporaryDirectory() as temp:
            data = Path(temp)
            (data / "Master.esm").write_bytes(b"not an allowed ESM")
            with patch.object(catalog, "DEFAULT_BSAS", ()), \
                     patch.object(catalog, "STOCK_ESMS", (("Master.esm", 10, "a" * 64),)):
                vfs = catalog.StockVfs(data, set())
                with self.assertRaisesRegex(ValueError, "master differs"):
                    catalog.installed_weapons(vfs, set())


if __name__ == "__main__":
    unittest.main()

