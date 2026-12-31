"""Check one follow/stop exchange in an explicitly disposable, offline test scene."""
import json
from pathlib import Path
import subprocess
import sys
import time


def wait_marker(log, name, deadline):
    while time.monotonic() < deadline:
        if log.exists() and name in log.read_text(encoding="utf-8", errors="replace"):
            return
        time.sleep(0.05)
    raise RuntimeError("Missing game event " + name)


def results(log):
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if "[ZDORPG_MSG]" not in line:
            continue
        msg = json.loads(line.split("[ZDORPG_MSG]", 1)[1])
        if msg["type"] == "HarnessActionResult":
            yield msg


def main():
    directory = Path(sys.argv[1]).resolve()
    if not directory.name.startswith("Bench-follow-") or not (directory / "bench.omwscripts").is_file():
        raise ValueError("Requires a new disposable follow scene")
    repo = Path(__file__).resolve().parents[1]
    log = directory / "openmw.log"
    wait_marker(log, "[FOLLOW_FIXTURE]", time.monotonic() + 40)
    command = [repo / "target/debug/harness", "run", directory / "Zdo52", log,
               repo / "profiles/offline.toml", "--allow-follow"]
    with subprocess.Popen(command, text=True, stdin=subprocess.PIPE, encoding="utf-8") as client:
        try:
            wait_marker(log, "h1-", time.monotonic()+3)
            time.sleep(2)
            for i, words in enumerate(("Fargoth, follow me!", "Fargoth, stop following me!"), 1):
                client.stdin.write(words + "\n")
                client.stdin.flush()
                deadline = time.monotonic()+6
                while time.monotonic() < deadline and len(list(results(log))) < i:
                    time.sleep(0.05)
                records = list(results(log))
                if len(records) != i:
                    raise RuntimeError("Missing or repeated result")
                data = records[-1]["data"]
                if data.get("npcId") != "fargoth" or "error" in data:
                    raise RuntimeError("Action refused: " + data.get("error", "recipient mismatch"))
                d = data["displacementMeters"]
                moving = data["followsPlayer"]
                print(f"Follow active: {moving}, displacement: {d:.3f}m")
                if i == 1 and (not moving or d <= 0.1):
                    raise RuntimeError("NPC did not move toward the player")
                if i == 2 and (moving or not 0 <= d <= 0.02):
                    raise RuntimeError("NPC did not stop")
                time.sleep(2)
        finally:
            if client.poll() is None:
                client.stdin.write("/quit\n")
                client.stdin.flush()
                client.wait(timeout=5)
        if client.returncode:
            raise RuntimeError("Client failed")


if __name__ == "__main__":
    main()
