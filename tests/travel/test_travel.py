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


def cancellation(log, poor=False, fare=24):
    """Keep the original Lua setup, draft markers and destination coordinates."""
    marker = "[HARNESS_TRAVEL] "
    prefix, paid = log.split(marker + "destination=Balmora\n")
    if poor:
        prefix = prefix.replace("initial=17", "initial=0").replace("gold=1017", "gold=0")
    before = next(line for line in prefix.splitlines() if line.startswith(marker + "before "))
    returned = before.partition(" range=")[0].replace("before ", "returned ") + " same=1"
    extra = [
        marker + "opened same=1",
        marker + f"offer destination=Balmora price={fare} enabled={int(not poor)}",
        returned,
    ]
    if poor:
        extra.append(marker + "done")
    else:
        extra.extend((marker + "retry=sent", marker + "reopened same=1", marker + "destination=Balmora"))
        extra.extend(paid.replace("price=24", f"price={fare}").replace(
            "gold=993", f"gold={1017-fare}").splitlines())
    return prefix.splitlines() + extra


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

    def test_dynamic_price_and_cli(self):
        for case in ("cancel", "poor"):
            for fare in (1, 15, 24, 1017):
                with self.subTest(case=case, fare=fare):
                    lines = cancellation(self.log, case == "poor", fare)
                    result = verify(lines, case=case)
                    self.assertIn(f"1017 - {fare} = {1017-fare}" if case == "cancel"
                                  else f"fare {fare} | gold unchanged at 0", result)
            output = subprocess.check_output(
                [sys.executable, "-B", str(HERE.parents[1] / "scripts/check_travel.py"),
                 "--case", case, "/dev/stdin"],
                input="\n".join(lines), encoding="utf-8")
            self.assertEqual(output.strip(), result)

    def test_strict_stage_order_and_case_isolation(self):
        trials = {"travel": self.log.splitlines(), "cancel": cancellation(self.log),
                  "poor": cancellation(self.log, poor=True)}
        for case, lines in trials.items():
            for other in trials.keys() - {case}:
                with self.subTest(case=case, other=other), self.assertRaises(ValueError):
                    verify(lines, case=other)
            for i, line in enumerate(lines):
                variants = [lines[:i] + lines[i+1:], lines[:i+1] + lines[i:]]
                if i:
                    variants.append(lines[:i-1] + [line, lines[i-1]] + lines[i+1:])
                for bad in variants:
                    with self.subTest(case=case, i=i), self.assertRaises(ValueError):
                        verify(bad, case)
        with self.assertRaises(ValueError):
            verify(trials["travel"], "invalid")

    def test_cancelled_trip_cannot_change_actor_position_or_gold(self):
        for case in ("cancel", "poor"):
            lines = cancellation(self.log, case == "poor")
            i = next(i for i, line in enumerate(lines) if " returned " in line)
            original = lines[i]
            for old, new in [
                ("same=1", "same=0"), ("same=1", "same=1 same=1"),
                ("Seyda_Neen", "Balmora"), ("grid=-2,-9", "grid=-3,-3"),
                ("x=-10000.000", "x=nan"), ("y=-70096.000", "y=-70094.999"),
                ("z=908.000", "z=910.000"), ("gold=", "gold=2"),
            ]:
                with self.subTest(case=case, change=new):
                    self.assertIn(old, original)
                    lines[i] = original.replace(old, new)
                    with self.assertRaises(ValueError):
                        verify(lines, case)
            lines[i] = original.replace("z=908.000", "z=909.000")
            verify(lines, case)
            lines[i] = lines[i].replace("x=-10000.000", "x=-10000.500")
            with self.assertRaises(ValueError):
                verify(lines, case)

    def test_reject_false_offers_and_payments(self):
        for case in ("cancel", "poor"):
            log = "\n".join(cancellation(self.log, case == "poor"))
            changes = [
                ("opened same=1", "opened same=0"),
                ("offer destination=Balmora", "offer destination=Vivec"),
                ("price=24 enabled", "price=0 enabled"),
                ("price=24 enabled", "price=-1 enabled"),
                ("price=24 enabled", "price=24 price=24 enabled"),
                ("[DRAFT_INPUT] preview_inserted", "[HARNESS_TRAVEL] price=24 [DRAFT_INPUT] preview_inserted"),
            ]
            if case == "cancel":
                changes.extend([
                    ("enabled=1", "enabled=0"), ("reopened same=1", "reopened same=0"),
                    ("retry=sent", "retry=skipped"), ("price=24 enabled", "price=25 enabled"),
                    ("gold=993", "gold=1017"), ("gold=993", "gold=969"),
                    ("price=24\n", "price=25\n"), ("cell=Balmora", "cell=Seyda_Neen"),
                ])
            else:
                changes.extend([("enabled=0", "enabled=1"), ("initial=0", "initial=1"),
                                ("gold=0", "gold=1")])
                for marker in ("retry=sent", "reopened same=1", "destination=Balmora",
                               "price=24", "after cell=Balmora", "error=failed"):
                    changes.append(("done", marker + "\n[HARNESS_TRAVEL] done"))
            for old, new in changes:
                with self.subTest(case=case, change=new):
                    self.assertIn(old, log)
                    with self.assertRaises(ValueError):
                        verify(log.replace(old, new).splitlines(), case)


if __name__ == "__main__":
    unittest.main()
