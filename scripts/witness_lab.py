"""Run three witness queries in a disposable, offline CrossOver scene."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
NPC, UID, INSTANCE = 'hlaalu guard', '389001-1', '0x105ef89'
KEYS = ['world.saw_impact', 'world.saw_handling', 'world.heard', 'world.unknown']


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def replace_once(path, old, new):
    text = path.read_text()
    require(text.count(old) == 1, f'Unexpected fixture version: {path.name}')
    path.write_text(text.replace(old, new))


def stage(repo, english):
    files = ['scripts/travel_lab.sh', 'scripts/check_world.py', 'profiles/settings.cfg',
             'profiles/offline.toml', 'target/debug/harness', 'tests/world/harness-world-test.omwscripts']
    for folder, patterns in [('tests/world/scripts', ['*.lua']),
                             ('openmw/zdorpgai', ['*.omwscripts', '*.lua', '*.yaml'])]:
        for glob in patterns:
            files.extend(str(p.relative_to(ROOT)) for p in (ROOT / folder).rglob(glob))
    for name in files:
        src, dst = ROOT / name, repo / name
        require(src.is_file() and src == src.resolve(), f'Unexpected file or link: {name}')
        dst.parent.mkdir(exist_ok=True, parents=True)
        shutil.copy2(src, dst)

    replace_once(repo / 'profiles/offline.toml', 'voice = "mock-voice"', 'voice = "disabled"')
    script = repo / 'scripts/travel_lab.sh'
    replace_once(script, 'if [ "$fixture" = world ]; then\n', '''if [ "$fixture" = world ]; then
    "$repo/target/debug/harness" prepare "$id/Zdo"
    cp -R "$repo/openmw/zdorpgai/." "$id/Zdo/"
    touch "$id/openmw.log"
''')
    for key in ['data="./Zdo"', 'content=zdorpgai.omwscripts']:
        line = f'if [ "$fixture" = free ]; then echo \'{key}\'; fi'
        replace_once(script, line, line.replace('= free', '= world'))
    replace_once(script, 'if [ "$fixture" = free ]; then set -- run ',
                 'if [ "$fixture" = world ]; then set -- run ')
    if english:
        replace_once(script, '"--dialogue-dir=$PWD/Harness"; fi',
                     '"--dialogue-dir=$PWD/Harness" --en; fi')
    # Preserve the client's PID and traps. Background shell jobs normally lose stdin.
    client = '"$repo/target/debug/harness" "$@" > "$client_log" 2>&1 &'
    replace_once(script, client, '''exec 3<&0
printf '%s\\n' "$client_log" "$drive/$id/openmw.log" "$PWD/Harness" > "$repo/locations.tmp"
mv "$repo/locations.tmp" "$repo/locations"
"$repo/target/debug/harness" "$@" <&3 > "$client_log" 2>&1 &''')
    observer = repo / 'tests/world/scripts/harness_world/observe.lua'
    replace_once(observer, 'if now - changed >= 2 then', 'if now - changed >= 4 then')

    setup = repo / 'tests/world/scripts/harness_world/setup.lua'
    replace_once(setup, 'return {\n    engineHandlers = {', """local shop, position
local function visit()
    shop, position = player.cell, player.position
    local cell=world.getCellByName("Seyda Neen, Arrille's Tradehouse")
    for _,actor in ipairs(cell:getAll(types.NPC)) do
        if actor.recordId=='arrille' and actor.enabled and not types.Actor.isDead(actor) then
            print('[AWAY] leave')
            player:teleport(cell,actor.position + util.vector3(0,103,8),{onGround=true})
            return
        end
    end
    fail('missing_merchant')
end
return {
    eventHandlers={HarnessVisit=visit, HarnessReturn=function()
        if shop and position then
            player:teleport(shop, position, {onGround=true})
        end
    end},
    engineHandlers = {""")
    replace_once(observer, "    if phase == 'setup' then return end", """    if phase == 'setup' then return end
    if phase == 'returning' or phase == 'back' then
        if self.cell and self.cell.name == 'Balmora, Meldor: Armorer' then
            if phase == 'returning' then
                print('[AWAY] back')
                phase,changed='back',now
            elseif now-changed>5 then finish('done') end
        elseif phase=='back' or now-changed>12 then finish('error=return') end
        return
    end
    if phase == 'visit' or phase == 'away' then
        if self.cell and self.cell.name == "Seyda Neen, Arrille's Tradehouse" then
            if phase == 'visit' then
                print('[AWAY] arrived')
                phase = 'away'
                changed = now
            elseif now-changed>4 then
                changed,phase=now,'returning'
                core.sendGlobalEvent('HarnessReturn',{})
            end
        elseif phase=='away' or now-changed>12 then finish('error=visit') end
        return
    end""")
    replace_once(observer, "                finish('done')", """                phase='visit'
                changed=now
                core.sendGlobalEvent('HarnessVisit', {})""")
    # Observe the real, checked delivery path. Do not select or substitute an actor.
    lang = 'en' if english else 'ru'
    catalog = json.loads((ROOT / f'connectors/morrowind/{lang}.json').read_text())
    answers = [catalog[k] for k in KEYS]
    require(len(set(answers)) == len(KEYS), 'Ambiguous witness strings')

    def lua_string(value):
        return '"' + ''.join('\\%03d' % b for b in value.encode()) + '"'

    entries = ', '.join(f'[{lua_string(catalog[k])}]="{k}"' for k in KEYS)
    hook = """            if msg.type == 'HarnessSubtitle' then
                local answers = {%s}
                print('[WITNESS] ' .. (answers[data.text] or 'unknown_result') .. ' ' .. tostring(msg.id) .. ' ' .. npc.id)
            end
""" % entries
    module = repo / 'openmw/zdorpgai/scripts/zdorpgai/global.lua'
    anchor = "            respond('HarnessReceipt', msg.id,"
    replace_once(module, anchor, hook + anchor)
    subprocess.run(['sh', '-n', script], check=True)
    for path in [setup, observer, module]:
        subprocess.run(['luac', '-p', path], check=True)
    return script


def read(path):
    if not path.exists():
        return ''
    require(path.is_file() and not path.is_symlink(), 'Unexpected log or receipt path')
    return path.read_text(errors='replace')


def evidence(report):
    guards = [w for w in report['witnesses'] if w['uid'] == UID and w['recordId'] == NPC]
    require(len(guards) == 1, 'Expected one actual Hlaalu Guard witness in world-result.txt')
    w = guards[0]
    if w['impactSeen'] and report['status'] == 'hit':
        return KEYS[0]
    if w['seen']:
        return KEYS[1]
    if w['heard']:
        return KEYS[2]
    raise RuntimeError('Guard has no sensory evidence')


def delivery(log, expected, record, instance):
    matches = list(re.finditer(r'\[WITNESS\] ([\w.]+) (\S+) (\S+)', log))
    require(len(matches) == 1, 'Expected one subtitle in this cell')
    key, mid, npc = matches[0].groups()
    require(npc == instance, f'Wrong live target: {npc}')
    require(key == expected, f'Wrong answer: {key}, expected {expected}')
    receipts = []
    for line in log[matches[0].end():].splitlines():
        if '[ZDORPG_MSG]' not in line:
            continue
        msg, _ = json.JSONDecoder().raw_decode(line.partition('[ZDORPG_MSG]')[2])
        if msg['type'] == 'HarnessReceipt' and str(msg.get('responseTo')) == mid:
            receipts.append(msg['data'])
    require(len(receipts) == 1, 'Missing or duplicate matching HarnessReceipt')
    data = receipts[0]
    require(data['npcId'] == record and data['instanceId'] == instance and data['audio'] is False,
            'Invalid receipt or unexpected audio')
    return mid


def verify(log, expected):
    require(log.count('[HARNESS_WORLD] done') == 1 and 'Quitting peacefully' in log and ' E]' not in log,
            'Incomplete or failed run')
    first, leave, rest = log.partition('[AWAY] leave')
    second, back, last = rest.partition('[AWAY] back')
    require(leave and back and '[AWAY] arrived' in second, 'Incomplete scene changes')
    require(log.count('[WITNESS] ') == 3 and log.count('[AWAY] ') == 3, 'Unexpected extra evidence')
    cells = []
    for line in log.splitlines():
        if '[ZDORPG_MSG]' in line:
            msg, _ = json.JSONDecoder().raw_decode(line.partition('[ZDORPG_MSG]')[2])
            if msg['type'] == 'CellChange':
                cells.append(msg['data']['cellName'])
    shop = 'Balmora, Meldor: Armorer'
    require(cells == [shop, "Seyda Neen, Arrille's Tradehouse", shop], 'Wrong order of visited cells')
    require(not any(event in rest for event in ('GameSaveLoad', 'HarnessNewGame', 'StartSessionAck')),
            'Game session changed')
    ids = {
        delivery(first, expected, NPC, INSTANCE),
        delivery(second, 'world.unknown', 'arrille', '0x1050ed1'),
        delivery(last.partition('[HARNESS_WORLD] done')[0], expected, NPC, INSTANCE),
    }
    require(len(ids) == 3, 'Reused receipt')


def run(repo, script, artifact, mode, english):
    guard = 'Hlaalu Guard, what happened?' if english else 'Стражник Хлаалу, что здесь случилось?'
    merchant = 'Arrille, what happened?' if english else 'Аррилл, что случилось?'
    locations, expected, count = None, None, 0
    with subprocess.Popen(['sh', script, artifact, '--world', mode], cwd=repo,
                          stdin=subprocess.PIPE, text=True, encoding='utf-8') as proc:
        while proc.poll() is None:
            time.sleep(.08)
            if not locations and (repo / 'locations').is_file():
                locations = list(map(Path, read(repo / 'locations').splitlines()))
            if not locations or count == 3:
                continue
            client, game, mailbox = locations
            if count:
                if ('[AWAY] arrived' if count == 1 else '[AWAY] back') not in read(game):
                    continue
                time.sleep(1.0)  # let the new cell settle before requesting live candidates
            else:
                feedback = read(mailbox / 'world-feedback.txt')
                if not feedback:
                    continue
                report = json.loads(read(mailbox / 'world-result.txt'))
                if feedback.splitlines()[0] != report['id']:
                    continue
                status = read(client)
                if 'Connected to OpenMW' not in status or 'world verified status=' not in status:
                    continue
                expected = evidence(report)
            proc.stdin.write((merchant if count == 1 else guard) + '\n')
            proc.stdin.flush()
            count += 1
        require(proc.returncode == 0, 'Original travel_lab.sh / world checks failed')
        require(count == 3, 'Missing verified event or cell transition')
        verify(read(game), expected)
        require(len(re.findall(r'turn=\d+ .*audio_call=false t7=unmeasured', read(client))) == 3,
                'Client did not accept the three receipts')
        print(f'Guard {expected} -> Arrille world.unknown -> same guard {expected}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('artifact', type=Path)
    parser.add_argument('--world', choices=['take', 'throw', 'strike'], required=True)
    parser.add_argument('--en', action='store_true')
    args = parser.parse_args()
    require(Path.cwd() == ROOT, 'Run from the connector root')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix='witness-', dir=ROOT / 'target') as temp:
        repo = Path(temp)
        run(repo, stage(repo, args.en), args.artifact.resolve(strict=True), args.world, args.en)


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, ValueError, KeyError, OSError, subprocess.CalledProcessError) as exc:
        sys.exit(f'[WITNESS_TEST] FAIL: {exc}')
