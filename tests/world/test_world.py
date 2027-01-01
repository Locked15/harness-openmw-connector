"""Run the fixture against fake engine bindings and tamper with its evidence."""

from pathlib import Path
import subprocess
import sys
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "scripts"))
from check_world import CELL, ITEMS, uid, verify


def simulate(mode, case="hit"):
    return subprocess.check_output(["lua", str(HERE / "simulate.lua"), mode, case], encoding="utf-8")


def receipt(mode, case="hit"):
    hit = mode != "take" and case == "hit"
    thrown = mode == "throw"
    return dict(version="v1", id="100-2", verb=mode, recordId=ITEMS[mode], uid="5--1",
                cell=CELL.lower(), status="taken" if mode == "take" else case, reason="",
                position=[227, 199, 8] if thrown else [227, 204, 16], theft=mode == "take",
                removed=not thrown, sameInstance=thrown, inventoryDelta=int(not thrown),
                hitUid="41720-0" if hit else "", hpBefore=40 if hit else 0,
                hpAfter=35 if hit else 0, dead=False, witnesses=[])


class WorldTests(unittest.TestCase):
    def test_outcomes(self):
        for mode, case in [("take", "taken"), ("strike", "hit"), ("strike", "miss"),
                           ("throw", "hit"), ("throw", "miss")]:
            with self.subTest(mode=mode, case=case):
                lines = ["other output"] + ["[12:00:00] I " + line for line in simulate(mode, case).splitlines()]
                result = verify(lines, mode, receipt(mode, case))
                self.assertIn(f"{mode} {case}", result)
                self.assertIn("HP 40 -> 35" if case == "hit" else "HP 40 -> 40", result)

    def test_missing_duplicate_reordered(self):
        lines = simulate("take").splitlines()
        for i in range(len(lines)):
            for bad in (lines[:i]+lines[i+1:], lines[:i+1]+lines[i:]):
                with self.assertRaises(ValueError):
                    verify(bad, "take", receipt("take"))
        with self.assertRaises(ValueError):
            verify(reversed(lines), "take", receipt("take"))

    def test_tampered_receipt(self):
        for mode, changes in [
            ("strike", dict(hpBefore=45, hpAfter=20, hitUid="other", status="miss", dead=True)),
            ("take", dict(theft=False, status="denied", inventoryDelta=0, removed=False, position=[0, 0, 0])),
            ("throw", dict(sameInstance=False, position=[227, 274, 16], inventoryDelta=1, removed=True)),
        ]:
            lines = simulate(mode).splitlines()
            changes.update(uid="7--1", version="obsolete", recordId="other", cell="Balmora", verb="move")
            for key, value in changes.items():
                with self.subTest(mode=mode, key=key), self.assertRaises(ValueError):
                    verify(lines, mode, receipt(mode) | {key: value})
            for key in ["id", "removed", "position", "witnesses", "sameInstance"]:
                incomplete = receipt(mode)
                del incomplete[key]
                with self.assertRaises(ValueError):
                    verify(lines, mode, incomplete)

    def test_false_observation(self):
        log = simulate("take")
        for old, new in [
            ("actor=meldor", "actor=absent"), ("confirmed=yes", "confirmed=no"),
            ("50,40", "50,50"), ("owner=meldor", "owner=-"), ("world=0", "world=1"),
            ("inv=1", "inv=0"), ("reach=40", "reach=300"), ("hp=40", "hp=nan"),
        ]:
            self.assertIn(old, log)
            with self.subTest(field=old), self.assertRaises(ValueError):
                verify(log.replace(old, new).splitlines(), "take", receipt("take"))

    def test_script_failures(self):
        for case, reason in [("wrong_cell", "wrong_start"), ("swapped", "wrong_instance"),
                             ("timeout", "timeout_action")]:
            with self.assertRaisesRegex(ValueError, reason):
                verify(simulate("throw", case).splitlines(), "throw", receipt("throw"))

    def test_native_reference_mapping(self):
        self.assertEqual(uid("0x01000005"), "5-1")
        self.assertEqual(uid("@0x100000005"), "5--2")
        self.assertEqual(uid("0x0000a2f8"), "41720-0")


if __name__ == "__main__":
    unittest.main()
