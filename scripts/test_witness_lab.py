"""Synthetic evidence and isolated staging checks. No external processes except syntax checks."""
import json
from pathlib import Path
import tempfile
import unittest

import witness_lab as lab


def segment(cell, number, guard, key):
    instance = lab.INSTANCE if guard else '0x1050ed1'
    actor = lab.NPC if guard else 'arrille'
    change = {'type': 'CellChange', 'data': {'cellName': cell}}
    receipt = {'type': 'HarnessReceipt', 'responseTo': number,
               'data': {'npcId': actor, 'instanceId': instance, 'audio': False}}
    return (f'[ZDORPG_MSG]{json.dumps(change)}\n[WITNESS] {key} {number} {instance}\n'
            f'[ZDORPG_MSG]{json.dumps(receipt)}\n')


class WitnessLab(unittest.TestCase):
    def test_isolated_staging(self):
        for english in [True, False]:
            with tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                script = lab.stage(root, english)
                self.assertEqual(' --en;' in script.read_text(), english)
                self.assertIn('voice = "disabled"', (root / 'profiles/offline.toml').read_text())
                self.assertFalse((root / '.local').exists())

    def test_distinct_senses(self):
        row = dict(uid=lab.UID, recordId=lab.NPC, seen=False, heard=True, impactSeen=False)
        report = dict(witnesses=[row], status='hit')
        self.assertEqual(lab.evidence(report), 'world.heard')
        row['seen'] = True
        self.assertEqual(lab.evidence(report), 'world.saw_handling')
        row['impactSeen'] = True
        self.assertEqual(lab.evidence(report), 'world.saw_impact')
        row['uid'] = 'another'
        with self.assertRaises(RuntimeError):
            lab.evidence(report)

    def test_correlated_receipts(self):
        shop = 'Balmora, Meldor: Armorer'
        log = (segment(shop, 9, True, 'world.heard') + '[AWAY] leave\n[AWAY] arrived\n'
               + segment("Seyda Neen, Arrille's Tradehouse", 18, False, 'world.unknown')
               + '[AWAY] back\n' + segment(shop, 27, True, 'world.heard')
               + '[HARNESS_WORLD] done\nQuitting peacefully')
        lab.verify(log, 'world.heard')
        for old, new in [('world.unknown', 'world.heard'), ('world.heard', 'world.saw_impact'),
                         ('"responseTo": 27', '"responseTo": 9'), ('[AWAY] back', 'StartSessionAck'),
                         ('0x1050ed1', lab.INSTANCE), ('"audio": false', '"audio": true'),
                         ('[AWAY] arrived', 'GameSaveLoad\n[AWAY] arrived'), (shop, 'other')]:
            with self.subTest(old=old), self.assertRaises(RuntimeError):
                lab.verify(log.replace(old, new, 1), 'world.heard')


if __name__ == '__main__':
    unittest.main()
