"""Offline branch harness checks. No process or game is started."""
from contextlib import closing, redirect_stdout
import io
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import Mock, patch

import check


class BranchTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir=Path(__file__).parent)
        self.addCleanup(temp.cleanup)
        self.scene = Path(temp.name).resolve()
        (self.scene / 'Zdo').mkdir()
        (self.scene / 'Zdo/zdorpgai_to_mod.txt').write_text('session:h1-world\n')
        self.db = self.scene / 'world.sqlite'
        self.log = self.scene / 'openmw.log'
        self.actor = '\x1f7:arrille0x10'
        self.slots = ['h1-world-4', 'h1-world-5']
        with closing(sqlite3.connect(self.db)) as db:
            db.executescript("""
                CREATE TABLE events(id INTEGER PRIMARY KEY, actor_source TEXT,
                                    body TEXT,reply TEXT,kind TEXT);
                CREATE TABLE visibility(slot TEXT,actor TEXT,event INTEGER REFERENCES events);
                CREATE VIEW current_memory AS
                    SELECT actor,id,body,reply,actor_source AS source,kind
                    FROM visibility JOIN events ON id=event WHERE slot='';
            """)
        self.msg('StartSessionAck', 1, sessionId='h1-world')
        self.msg('PlayerAdded', 2, playerId='player')
        self.mark('ready')

    def emit(self, line):
        with self.log.open('a') as log:
            log.write('[Info] ' + line + '\n')

    def msg(self, kind, mid, **data):
        msg = dict(id=mid, type=kind, data=data)
        if kind == 'HarnessReceipt':
            msg['responseTo'] = 7
        self.emit('[ZDORPG_MSG]' + json.dumps(msg))

    def mark(self, tag):
        self.emit('[HARNESS_BRANCH] ' + tag)

    def sql(self, query, args=()):
        with closing(sqlite3.connect(self.db)) as db:
            db.execute(query, args)
            db.commit()

    def turn(self, n):
        self.sql("INSERT INTO events VALUES (?, 'player', ?, ?, 'turn')",
                 (n, check.QUESTIONS[n-1], f'reply{n}'))
        self.sql("INSERT INTO visibility VALUES ('', ?, ?)", (self.actor, n))

    def send(self, line):
        self.assertTrue(line == check.QUESTIONS[0] + '\n')
        self.msg('HarnessReceipt', 3, npcId='arrille', instanceId='0x10', audio=False)
        self.turn(1)

    def step(self, scene, action):
        self.assertEqual(scene, self.scene)
        if action == 'talk':
            self.mark('opened')
            self.emit('[HARNESS_DIALOGUE_ACK] 178899-2')
            self.turn(2)
            self.mark('closed')
            return
        self.mark(action)
        if action == 'done':
            return
        n = 1 if action.endswith('before') else 2
        slot = self.slots[n-1]
        if action.startswith('save-'):
            self.msg('HarnessSave', n+3, checkpoint=slot)
            self.sql("INSERT INTO visibility SELECT ?,actor,event FROM visibility WHERE slot=''", (slot,))
            self.mark('saved-' + str(n))
        else:
            self.msg('GameSaveLoad', 8)
            self.sql("DELETE FROM visibility WHERE slot=''")
            self.sql("INSERT INTO visibility SELECT '',actor,event FROM visibility WHERE slot=?", (slot,))
            self.msg('StartSessionAck', 1, sessionId='h1-load'+str(n), checkpoint=slot)

    def drive(self):
        client = Mock()
        client.poll.return_value = None
        client.stdin.write.side_effect = self.send
        output = io.StringIO()
        with patch.object(check, 'command', self.step), redirect_stdout(output):
            check.exercise(self.scene, client, self.db)
        self.assertEqual(client.stdin.write.call_count, 1)
        self.assertIn('load-before verified turns=1', output.getvalue())
        self.assertIn('load-after verified turns=2', output.getvalue())
        for secret in (*check.QUESTIONS, 'reply1', 'reply2'):
            self.assertNotIn(secret, output.getvalue())

    def test_driver_roundtrip(self):
        self.drive()

    def test_no_replayed_session_or_mismatched_checkpoint(self):
        self.drive()
        log = self.log.read_text()
        for bad in [
            log.replace('h1-load2', 'h1-load1'),
            log.replace('h1-world-5', 'h1-world-4'),
            log.replace('HARNESS_DIALOGUE_ACK', 'UNRELATED'),
            log.replace('saved-1', 'saved-2'),
            log.replace('arrille', 'other'),
            log.replace('0x10', ''),
            log + '[HARNESS_BRANCH] done\n',
        ]:
            with self.assertRaises(check.Failure):
                check.parse(bad)

    def test_changed_actor_text_ids_or_saved_membership(self):
        self.drive()
        history = check.snapshot(self.db, self.actor, 2, self.slots, [])
        for query in [
            "UPDATE events SET reply='changed' WHERE id=2",
            "UPDATE events SET body='replacement' WHERE id=1",
            "UPDATE visibility SET actor='arrille' WHERE event=2",
            "INSERT INTO visibility VALUES ('h1-world-4','unexpected',2)",
            "INSERT INTO visibility VALUES ('orphan','bad',99)",
        ]:
            with self.subTest(query=query):
                original = self.db.read_bytes()
                self.sql(query)
                with self.assertRaises(check.Failure):
                    check.snapshot(self.db, self.actor, 2, self.slots, history)
                self.db.write_bytes(original)


if __name__ == '__main__':
    unittest.main()
