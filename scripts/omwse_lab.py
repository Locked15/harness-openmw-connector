"""Run a dialogue-only OMWSE consumer on the unmodified OpenMW 0.52 lab."""
import argparse
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import time

from dialogue_lab import (CX, LAB, ROOT, append_manifest, check_tree, checked_path,
                          game_config, plain, sha256, stop_client)

STOCK = 'f897f1e38f6ddd5bdcff9de15436a8fe145f2483e1983a67d603d992cad64e71'


def evidence(body, reply):
    marks = re.findall(r'\[EXT_TEST\] (\w+)', body)
    requests = re.findall(r'\[OMWSE1\] (\w+) (\d+) harness\.chat ([0-9a-f]+) ([0-9a-f]+) ', body)
    if marks != ['activated', 'inside', 'received', 'displayed'] or len(requests) != 1:
        raise RuntimeError(f"Trial incomplete. Markers {marks}, requests {len(requests)}")
    nonce, number, record, instance = requests[0]
    if (record != '617272696c6c65' or not instance or not re.fullmatch(
            rf'OMWSE1 {nonce} {number} ok (?:[0-9a-f]{{2}})+\n', reply)):
        raise RuntimeError('Invalid reply or actor')
    if 'Quitting peacefully' not in body or ' E]' in body:
        raise RuntimeError('Game reported an error')


def inspect_dialogue(body):
    """Check the observation, not native Travel support."""
    markers = re.findall(r'\[STOCK_DIALOGUE\] ([^\r\n]+)', body)
    fields = dict(m.split('=', 1) for m in markers if '=' in m)
    expected = {
        "mode_target": "darvame hleran", "same_instance": "true", "visible": "true",
        "actor": "darvame hleran", "travel_record": "true", "before_gold": "1000",
        "before_cell": "Seyda Neen", "control_enumerated": "true", "chat_returned": "true",
        "after_mode": "Dialogue", "after_gold": "1000", "after_cell": "Seyda Neen",
        "done": "true",
    }
    if (any(fields.get(k) != v for k,v in expected.items())
            or 'response_type=greeting' not in markers or 'mode=Travel' in markers
            or 'Quitting peacefully' not in body or ' E]' in body):
        raise RuntimeError('Incomplete stock dialogue observation or different engine behavior')
    return markers


def launch(args):
    project = checked_path(args.project, directory=True)
    profile = checked_path(args.live or ROOT/'profiles/offline.toml')
    host = checked_path(project/'target/debug/omwse')
    plugin = checked_path(ROOT/'target/debug/harness')
    bottle = checked_path(LAB/'Bottle', directory=True)
    drive = checked_path(bottle/'drive_c', directory=True)
    game = checked_path(drive/'OpenMW52', directory=True)
    if sha256(game/'openmw.exe') != STOCK or (game/'Harness').exists():
        raise RuntimeError('Expected the stock OpenMW 0.52.0 lab')
    env = dict(os.environ, TMPDIR=str(checked_path(LAB/'Temp', True))+'/')
    uuid = subprocess.check_output([CX/'cxbottle','--bottle',bottle,'--get-uuid'],env=env,text=True).strip()
    if not uuid or uuid != plain(LAB/'bottle.uuid').read_text().strip():
        raise RuntimeError('Wrong lab bottle')
    scene = drive / time.strftime('Extension-%Y%m%d-%H%M%S')
    scene.mkdir()
    append_manifest(f'OMWSE stock trial Bottle/drive_c/{scene.name} executable {STOCK}')
    print(scene.name,flush=True)
    config = game_config(scene.name,drive/'GameData')
    for source, name in [(project/'openmw','Ext'), (ROOT/'openmw/harness-omwse','Client')]:
        check_tree(source)
        shutil.copytree(source,scene/name)
        config += f'data="./{name}"\n'
    config += 'content=omwse.omwscripts\ncontent=harness-omwse.omwscripts\n'
    if args.inspect:
        config = config.replace('content=harness-omwse.omwscripts\n','')
        scripts = scene/'Client/scripts/harness_omwse'
        travel = ROOT/'tests/travel/scripts/harness_travel'
        shutil.copyfile(plain(travel/'setup.lua'),scripts/'setup.lua')
        support = scripts.parent/'harness_travel'
        support.mkdir()
        shutil.copyfile(plain(travel/'mode.lua'),support/'mode.lua')
        shutil.copyfile(plain(ROOT/'tests/omwse/darvame.lua'),scripts/'darvame.lua')
        (scene/'test.omwscripts').write_text('GLOBAL: scripts/harness_omwse/setup.lua\nPLAYER: scripts/harness_omwse/darvame.lua\n')
        config += 'content=test.omwscripts\n'
    if args.test:
        script = scene/'Client/scripts/harness_omwse/chat.lua'
        body, sep, _ = script.read_text().rpartition('\nreturn {engineHandlers=')
        if not sep:
            raise RuntimeError('No fixture insertion point')
        script.write_text(body+'\n'+plain(ROOT/'tests/omwse/fixture.lua').read_text())
        shutil.copyfile(plain(ROOT/'tests/omwse/setup.lua'),scene/'Client/scripts/harness_omwse/setup.lua')
        (scene/'test.omwscripts').write_text('GLOBAL: scripts/harness_omwse/setup.lua\n')
        config += 'content=test.omwscripts\n'
    (scene/'openmw.cfg').write_text(config)
    shutil.copyfile(plain(ROOT/'profiles/settings.cfg'),scene/'settings.cfg')
    (scene/'ShaderCache').mkdir()
    log = scene/'openmw.log'
    log.touch()
    reply = scene/'Ext/omwse/reply.txt'
    reply.parent.mkdir(exist_ok=True)
    cmd = [host,'serve',log,reply,'harness.chat','--',plugin,'omwse',profile]
    if args.live:
        cmd.append('--live')
    win = 'C:\\'+game.name
    cfg = 'C:\\'+scene.name
    options = [CX/'wine','--bottle',bottle,'--no-gui','--dll','opengl32=n','--workdir',win,
               win+'\\openmw.exe','--replace','config','--config',cfg,'--no-grab','--skip-menu',
               '--start',"Seyda Neen" if args.inspect else "Seyda Neen, Arrille's Tradehouse"]
    env.update(CX_GRAPHICS_BACKEND='d3dmetal',GALLIUM_DRIVER='d3d12',
               WGL_DISABLE_ERROR_DIALOGS='1',MESA_SHADER_CACHE_DIR=cfg+'\\ShaderCache')
    env.pop('OPENMW_DECOMPRESS_TEXTURES', None)
    with (scene/'host.log').open('xb') as out, (scene/'game.log').open('xb') as game_out:
        client = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True)
        try:
            end = time.monotonic()+7
            while not reply.is_file():
                if client.poll() is not None or time.monotonic()>end:
                    raise RuntimeError('Host failed to initialize')
                time.sleep(.05)
            if not re.fullmatch(r'OMWSE1 [0-9a-f]{16,32} 0 ready -\n',reply.read_text()):
                raise RuntimeError('Invalid handshake')
            subprocess.run(options,cwd=game,env=env,stdin=subprocess.DEVNULL,stdout=game_out,
                           stderr=game_out,start_new_session=True,check=True)
            if client.poll() is not None:
                raise RuntimeError('Host exited early')
        finally:
            stop_client(client)
    if sha256(game/'openmw.exe') != STOCK:
        raise RuntimeError('Stock binary changed')
    if args.inspect:
        body=log.read_text(errors='replace')
        print('Stock before and after', STOCK)
        for marker in inspect_dialogue(body):
            print(marker)
    if args.test:
        evidence(log.read_text(errors='replace'),reply.read_text())
        print('Stock 0.52 Dialogue / Arrille / OMWSE -> Harness -> PLAYER verified')


if __name__ == '__main__':
    os.umask(0o077)
    signal.signal(signal.SIGHUP, signal.default_int_handler)
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('project',type=Path)
    parser.add_argument('--live',type=Path)
    modes=parser.add_mutually_exclusive_group()
    modes.add_argument('--test',action='store_true')
    modes.add_argument('--inspect',action='store_true')
    try:
        launch(parser.parse_args())
    except (OSError,RuntimeError,subprocess.SubprocessError) as error:
        sys.exit(str(error))
