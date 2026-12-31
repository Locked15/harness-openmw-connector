"""Offline regression tests for the disposable travel fixture."""

from pathlib import Path
import subprocess
import sys
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "scripts"))
from check_travel import verify


def simulate(case):
    return subprocess.check_output(["lua", str(HERE / "simulate.lua"), case], encoding="utf-8")


class TravelTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.log = simulate("success")

    def test_receipt(self):
        lines = ["other output", *(f"[12:00:00] I Lua: {line}" for line in self.log.splitlines())]
        self.assertIn("1017 - 24 = 993", verify(lines))

    def test_incomplete_or_duplicate(self):
        lines = self.log.splitlines()
        for index in range(len(lines)):
            for bad in (lines[:index] + lines[index + 1:], lines[:index + 1] + lines[index:]):
                with self.subTest(index=index), self.assertRaises(ValueError):
                    verify(bad)
        with self.assertRaises(ValueError):
            verify(reversed(lines))

    def test_false_success(self):
        for old, new in [
            ("[DRAFT_INPUT]", "[HARNESS_TRAVEL]"), ("edit_preserved", "edit_overwritten"),
            ("darvame_hleran", "stranger"), ("question=sent", "question=skipped"),
            ("destination=Balmora", "destination=Vivec"), ("price=24", "price=25"),
            ("done", "done=false"), ("price=24", "price=0"), ("price=24", "price=24 price=25"),
            ("gold=993", "gold=1017"), ("gold=993", "gold=994"),
            ("initial=17", "initial=0"), ("cell=Balmora", "cell=Seyda_Neen"),
            ("grid=-3,-3", "grid=-2,-9"), ("x=-18999", "x=-18500"),
            ("x=-18999.000", "x=nan"), ("z=475", "z=800"), ("range=96", "range=300"),
        ]:
            with self.subTest(old=old, new=new):
                self.assertIn(old, self.log)
                with self.assertRaises(ValueError):
                    verify(self.log.replace(old, new).splitlines())

    def test_timeout_and_wrong_start(self):
        for scenario, reason in (("timeout", "timeout_travel"), ("wrong", "wrong_start")):
            with self.assertRaisesRegex(ValueError, reason):
                verify(simulate(scenario).splitlines())


if __name__ == "__main__":
    unittest.main()
