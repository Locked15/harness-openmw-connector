"""Interactive client with the actual Lua adapter, stub engine and no hardware."""
from pathlib import Path
from subprocess import Popen, run, PIPE, STDOUT
from tempfile import TemporaryDirectory
import time

with TemporaryDirectory() as tmp:
    mod = Path(tmp) / "Zdo"
    log = Path(tmp) / "openmw.log"
    log.touch()
    cargo = ["cargo", "run", "--features", "dev-cli", "--quiet", "--locked", "--"]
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

    # A truncated prefix must not become a spoken command or silently succeed.
    result = run([*cmd, "--pcm-once=10"], input=b"short", capture_output=True, timeout=10)
    assert result.returncode != 0 and b"Incomplete PCM probe" in result.stderr
    assert b"turn=" not in result.stdout
    assert not commands.read_text().startswith("session:h1-")

    profile = Path(tmp) / "subtitles.toml"
    profile.write_text(Path("profiles/offline.toml").read_text().replace("mock-voice", "disabled"))
    cmd = [*cargo, "run", mod, log, profile, "--pcm-once=1600"]
    with Popen(cmd, stdin=PIPE, stdout=PIPE, stderr=STDOUT) as client, \
            Popen(["lua", "tests/lua_ptt.lua", "--client", commands, log, "--pcm-once"]) as game:
        try:
            for marker, data in [("ready", b"\x01\x00"*1600), ("first", "Аррилл, привет!\n".encode())]:
                end = time.monotonic() + 8
                while "[PROBE] " + marker not in log.read_text(errors="replace"):
                    assert time.monotonic() < end and game.poll() is None, marker
                    time.sleep(0.02)
                client.stdin.write(data)
                client.stdin.flush()
            assert game.wait(timeout=10) == 0
            result = client.communicate(b"/quit\n", timeout=5)[0]
            assert client.returncode == 0 and result.count(b"audio_call=false") == 2, result
            assert b"Speech unavailable" not in result
        finally:
            for process in (game, client):
                if process.poll() is None:
                    process.terminate()
