"""Synthetic event streams. Never manufacture a successful live game log."""
from pathlib import Path
import runpy
import unittest

verify = runpy.run_path(str(Path(__file__).resolve().parents[2] / "scripts/check_free.py"))["verify"]


class FreeInput(unittest.TestCase):
    def test_purchase(self):
        log = """[HARNESS_FREE] start mode=barter actor=arrille count=0 gold=1000
[HARNESS_FREE] opened
[HARNESS_FREE] submitted
[HARNESS_BARTER] ticket=351 claimed=1
[HARNESS_BARTER] ticket=351 opened=1
[HARNESS_BARTER] ticket=351 price=6
[HARNESS_BARTER] ticket=351 purchased=1
[HARNESS_FREE] done mode=barter delta=1 paid=6"""
        self.assertIn('paid=6',verify(log,'barter'))
        for before, after in [('paid=6','paid=7'), ('351 price','352 price'), ('actor=arrille','actor=guard'),
                              ('purchased=1','denied=failed'), ('delta=1','delta=2'), ('price=6','price=0')]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                verify(log.replace(before,after),'barter')
        for i in range(len(log.splitlines())):
            with self.assertRaises(ValueError):
                verify('\n'.join(log.splitlines()[:i]+log.splitlines()[i+1:]),'barter')

    def test_pickup_needs_confirmation_and_world_evidence(self):
        log = """[HARNESS_FREE] start mode=pickup actor=misc_com_wood_cup_01 count=0 gold=0
[HARNESS_FREE] opened
[HARNESS_FREE] submitted
[HARNESS_FREE] confirmed
[HARNESS_FREE] done mode=pickup delta=1 paid=0"""
        self.assertIn('paid=0', verify(log,'pickup'))
        for invalid in [log.replace('confirmed','dismissed'),log.replace('delta=1','delta=0'),
                        log+'\n[HARNESS_BARTER] ticket=4 purchased=1',log+log]:
            with self.assertRaises(ValueError):
                verify(invalid,'pickup')


if __name__ == '__main__':
    unittest.main()
