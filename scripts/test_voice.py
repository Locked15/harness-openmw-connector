"""Interactive client with the actual Lua adapter, stub engine and no hardware."""
from pathlib import Path
from subprocess import Popen, run, PIPE, STDOUT
from tempfile import TemporaryDirectory

with TemporaryDirectory() as tmp:
    mod = Path(tmp) / "Zdo"
    log = Path(tmp) / "openmw.log"
    log.touch()
    cargo = ["cargo", "run", "--quiet", "--locked", "--"]
    run([*cargo, "prepare", mod], check=True)
    (mod / "zdorpgai.omwscripts").touch()
    commands = mod / "zdorpgai_to_mod.txt"
    cmd = [*cargo, "run", mod, log, "profiles/offline.toml"]
    with Popen(cmd, stdin=PIPE, stdout=PIPE, stderr=STDOUT, text=True) as client:
        try:
            run(["lua", "tests/lua_ptt.lua", "--client", commands, log], timeout=30, check=True)
            out = client.communicate("/quit\n", timeout=5)[0]
            print(out)
            assert client.returncode == 0
            assert out.count("audio_call=true") == 4
            assert "Аррилл" not in out
            assert not commands.read_text().startswith("session:h1-")
            assert all(slot.stat().st_size for slot in mod.rglob("*.mp3"))
        finally:
            if client.poll() is None:
                client.terminate()
