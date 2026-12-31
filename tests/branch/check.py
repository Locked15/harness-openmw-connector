"""Drive one disposable offline run. Do not print any dialogue or IPC payloads."""
from contextlib import closing
import json
from pathlib import Path
import re
import signal
import sqlite3
import subprocess
import sys
import time

QUESTIONS = ("Аррилл, как тебя зовут?", "Мою лодку зовут Три луны.")
STEPS = ("StartSessionAck", "HarnessReceipt", "save-before", "HarnessSave", "saved-1",
         "opened", "dialogue-ack", "closed", "save-after", "HarnessSave", "saved-2",
         "load-before", "GameSaveLoad", "StartSessionAck",
         "load-after", "GameSaveLoad", "StartSessionAck", "done")


class Failure(Exception):
    pass


def require(ok, reason):
    if not ok:
        raise Failure(reason)


def parse(text):
    """Only accept complete lines and exact acknowledgements in causal order."""
    seen, sessions, slots = [], [], []
    player = ready = False
    actor = None
    for line in text.split('\n')[:-1]:
        if '[HARNESS_BRANCH] ' in line:
            event = line.partition('[HARNESS_BRANCH] ')[2].strip()
            if event == 'ready':
                require(not ready, 'duplicate placement')
                ready = True
                continue
        elif '[HARNESS_DIALOGUE_ACK]' in line:
            token = line.partition('[HARNESS_DIALOGUE_ACK]')[2].strip()
            require(re.fullmatch(r'[0-9]+-[0-9]+', token), 'invalid dialogue acknowledgement')
            event = 'dialogue-ack'
        elif '[ZDORPG_MSG]' in line:
            msg = json.loads(line.partition('[ZDORPG_MSG]')[2])
            event = msg['type']
            data = msg.get('data', {})
            if event == 'PlayerAdded':
                player = True
            if event not in ('StartSessionAck', 'HarnessReceipt', 'HarnessSave', 'GameSaveLoad'):
                continue
            if event == 'StartSessionAck':
                session = data['sessionId']
                require(session.startswith('h1-') and session not in sessions, 'session replay')
                expected = slots[len(sessions)-1] if sessions and len(sessions) <= len(slots) else None
                require(data.get('checkpoint') == expected, 'wrong restored checkpoint')
                sessions.append(session)
            elif event == 'HarnessReceipt':
                instance = data.get('instanceId')
                require(player and ready and data.get('npcId') == 'arrille' and 'error' not in data
                        and isinstance(instance, str) and instance and msg.get('responseTo', 0) > 0,
                        'invalid world receipt')
                actor = '\x1f7:arrille' + instance
            elif event == 'HarnessSave':
                slot = data.get('checkpoint')
                require(sessions and slot == f"{sessions[0]}-{msg['id']}" and slot not in slots,
                        'wrong save checkpoint')
                slots.append(slot)
        else:
            continue
        seen.append(event)
        require(tuple(seen) == STEPS[:len(seen)], 'unexpected event order')
    return len(seen), ready and player, actor, slots


def snapshot(path, actor, count, slots, prior):
    """Read live and saved visibility in the same SQLite transaction."""
    with closing(sqlite3.connect(path.as_uri()+'?mode=ro', uri=True, timeout=1)) as db:
        db.execute('BEGIN')
        rows = db.execute("SELECT id,actor,body,reply,source FROM current_memory "
                          "WHERE kind='turn' ORDER BY id").fetchall()
        if len(rows) != count:
            return None
        require(rows[:len(prior)] == prior[:count], 'changed event history')
        for row, body in zip(rows, QUESTIONS):
            require(row[1] == actor and actor and row[2] == body and row[4] == 'player'
                    and isinstance(row[3], str) and row[3].strip(), 'incorrect turn or actor')
        for size, name in enumerate(slots, 1):
            saved = db.execute("SELECT actor,event FROM visibility JOIN events ON event=id "
                               "WHERE slot=? AND kind='turn' ORDER BY event", (name,)).fetchall()
            if not saved:
                return None
            history = prior if len(prior) > count else rows
            expected = [(actor, row[0]) for row in history[:size]]
            require(saved == expected, 'checkpoint contents changed')
        require(db.execute('PRAGMA integrity_check').fetchall() == [('ok',)]
                and not db.execute('PRAGMA foreign_key_check').fetchall(), 'database integrity')
        return rows


def command(scene, action):
    tmp = scene / 'branch-step.tmp'
    tmp.write_text(action, encoding='ascii')
    tmp.replace(scene / 'branch-step.txt')


def exercise(scene, client, db):
    log = scene / 'openmw.log'

    def wait(label, predicate, timeout=12):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            require(client.poll() is None, 'client stopped')
            value = predicate()
            if value:
                return value
            time.sleep(.07)
        raise Failure('timeout at ' + label)

    def stage(n):
        def sample():
            state = parse(log.read_text(encoding='utf-8', errors='replace'))
            require(state[0] <= n, 'unexpected extra events')
            if state[0] == n and state[1]:
                return state
        return wait(STEPS[n-1], sample, 45 if n == 1 else 15)

    def verify(n, slots, prior):
        return wait('memory', lambda: snapshot(db, actor, n, slots, prior))

    ipc = scene / 'Zdo/zdorpgai_to_mod.txt'
    wait('startup', lambda: db.is_file() and ipc.read_bytes().startswith(b'session:h1-'), 9)
    print('Branch client ready', flush=True)
    stage(1)
    client.stdin.write(QUESTIONS[0] + '\n')
    client.stdin.flush()
    _, _, actor, _ = stage(2)
    first = verify(1, [], [])
    command(scene, 'save-before')
    slots = stage(5)[3]
    verify(1, slots, first)
    command(scene, 'talk')
    stage(8)
    both = verify(2, slots, first)
    command(scene, 'save-after')
    slots = stage(11)[3]
    verify(2, slots, both)
    for n, action, step in [(1, 'load-before', 14), (2, 'load-after', 17)]:
        command(scene, action)
        stage(step)
        restored = verify(n, slots, both)
        require(restored == both[:n], 'restored rows differ')
        print(f'{action} verified turns={n}', flush=True)
    command(scene, 'done')
    stage(len(STEPS))


def run(scene, directory):
    repo = Path.cwd()
    name = scene.name
    require(re.fullmatch(r'Bench-branch-\d{8}-\d{6}', name)
            and directory == scene.parent / ('Branch-' + name[-15:]) / 'Harness'
            and (scene / 'branch-step.txt').read_bytes() == b'wait'
            and (directory / 'branch-test.txt').read_bytes() == (QUESTIONS[1]+'\n').encode(),
            'invalid disposable scene')
    db = repo / '.local/worlds' / (name+'.sqlite')
    require(not db.exists() and not db.is_symlink(), 'world already exists')
    args = [repo/'target/debug/harness', 'run', scene/'Zdo', scene/'openmw.log',
            repo/'profiles/offline.toml', '--world='+name, '--dialogue-dir='+str(directory)]
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL, text=True, encoding='utf-8') as client:
        try:
            exercise(scene, client, db)
        except BaseException:
            command(scene, 'abort')
            raise
        finally:
            if client.poll() is None:
                try:
                    client.communicate('/quit\n', timeout=4)
                except subprocess.TimeoutExpired:
                    client.kill()
                    client.wait()
    require(client.returncode == 0, 'client exit status')


if __name__ == '__main__':
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    try:
        run(Path(sys.argv[1]), Path(sys.argv[2]))
    except Failure as err:
        sys.exit('Branch test failed: ' + str(err))
    except Exception as err:
        sys.exit('Branch test failed: ' + type(err).__name__)
    print('Branch test passed')
