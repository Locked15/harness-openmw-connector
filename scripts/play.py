"""Start the offline Arrille test scene and stop its client on game exit."""
from pathlib import Path
import argparse
import os
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
LAB = Path.home() / "Applications/HarnessLab"
DRIVE = LAB / "Bottle/drive_c"
LOG = DRIVE / "Profile52/openmw.log"


def stamp():
    try:
        info = LOG.stat()
        return info.st_ino, info.st_mtime_ns
    except FileNotFoundError:
        return None


def wait_scene(game, old):
    end = time.monotonic() + 90
    while time.monotonic() < end:
        if game.poll() is not None:
            raise RuntimeError("The game exited before loading the test scene.")
        if stamp() not in (None, old):
            text = LOG.read_text(encoding="utf-8", errors="replace")
            if "Loading cell Seyda Neen, Arrille's Tradehouse" in text and "StartSessionAck" in text:
                return
        time.sleep(0.2)
    raise RuntimeError("No current handshake. Check Profile52/openmw.log.")


def start(microphone):
    if sys.platform != "darwin" or not LAB.is_dir():
        raise RuntimeError("This launcher requires the isolated macOS lab.")
    os.umask(0o077)
    build = ["cargo", "build", "--locked", "--features", "dev-cli"]
    if microphone:
        build.extend(["--features", "microphone"])
    subprocess.run(build, cwd=ROOT, check=True)
    old = stamp()
    if old and subprocess.run(["/usr/sbin/lsof", "-t", str(LOG)],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
        raise RuntimeError("Close the previous game instance before starting another.")
    game = subprocess.Popen(["sh", "scripts/lab.sh", "arrille"], cwd=ROOT,
                            stdin=subprocess.DEVNULL, start_new_session=True)
    wait_scene(game, old)
    cmd = [ROOT / "target/debug/harness", "run", DRIVE / "Zdo52", LOG, ROOT / "profiles/offline.toml"]
    if microphone:
        cmd.append("--mic-once")
    # Keep terminal input and Ctrl+C on the client. Never terminate the game or Steam.
    client = subprocess.Popen(cmd, cwd=ROOT)
    try:
        while game.poll() is None and client.poll() is None:
            time.sleep(0.25)
    except KeyboardInterrupt:
        pass
    finally:
        if client.poll() is None:
            import signal
            client.send_signal(signal.SIGINT)
        client.wait(timeout=10)
    if game.poll() is None:
        print("Client stopped. Exit OpenMW normally to close the test scene.")
    return client.returncode


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mic-once", action="store_true", help="Enable one local microphone test.")
    try:
        sys.exit(start(parser.parse_args().mic_once))
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
