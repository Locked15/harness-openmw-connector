"""Regression tests for the two distinct stock-engine probes."""
import unittest
from omwse_lab import evidence, inspect_dialogue


class Stock(unittest.TestCase):
    def test_roundtrip_requires_actor_and_reply(self):
        log = ('[EXT_TEST] activated\n[EXT_TEST] inside\n'
               '[OMWSE1] abc 1 harness.chat 617272696c6c65 307831 41 42\n'
               '[EXT_TEST] received\n[EXT_TEST] displayed\nQuitting peacefully.')
        reply = 'OMWSE1 abc 1 ok 41\n'
        evidence(log, reply)
        for wrong in [log.replace('6172','6173'),log.replace('received','timeout'),log+log]:
            with self.assertRaises(RuntimeError):
                evidence(wrong, reply)
        with self.assertRaises(RuntimeError):
            evidence(log, reply.replace('1 ok','2 ok'))

    def test_darvame_observation_does_not_count_as_travel(self):
        markers = ['response_type=greeting', 'mode=Dialogue', 'mode_target=darvame hleran',
                   'same_instance=true','visible=true','actor=darvame hleran','travel_record=true',
                   'before_gold=1000','before_cell=Seyda Neen','control_enumerated=true',
                   'chat_returned=true','after_mode=Dialogue','after_gold=1000',
                   'after_cell=Seyda Neen','done=true']
        log=''.join('[STOCK_DIALOGUE] '+m+'\n' for m in markers)+'Quitting peacefully.\n'
        self.assertEqual(inspect_dialogue(log),markers)
        for bad in [log.replace('greeting','topic'), log.replace('after_gold=1000','after_gold=985'),
                    log.replace('control_enumerated=true','control_enumerated=false'),
                    log+'[STOCK_DIALOGUE] mode=Travel\n']:
            with self.assertRaises(RuntimeError):
                inspect_dialogue(bad)


if __name__ == '__main__':
    unittest.main()
