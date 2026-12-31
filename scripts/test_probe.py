"""Run native Rust and the Lua bridge as two processes sharing only the IPC files."""
from pathlib import Path
from subprocess import Popen, run
from tempfile import TemporaryDirectory

with TemporaryDirectory() as tmp:
    mod = Path(tmp) / "Zdo"
    log = Path(tmp) / "openmw.log"
    log.touch()
    cargo = ["cargo", "run", "--features", "dev-cli", "--quiet", "--locked", "--"]
    run([*cargo, "prepare", mod], check=True)
    (mod / "zdorpgai.omwscripts").touch()
    commands = mod / "zdorpgai_to_mod.txt"
    with Popen([*cargo, "probe", mod, log]) as client:
        try:
            run(["lua", "tests/lua_smoke.lua", "--live", commands, log], timeout=15, check=True)
            assert client.wait(timeout=5) == 0
            assert len(commands.read_text().splitlines()) == 1
        finally:
            if client.poll() is None:
                client.terminate()
