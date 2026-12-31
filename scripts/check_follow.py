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


def check_stop(data):
    proof = data.get("stopEvidence")
    if not isinstance(proof, dict):
        raise RuntimeError("Missing package transition")
    mode = proof.get("activePackage")
    elapsed = proof.get("observedSeconds")
    if (data.get("followsPlayer") is not False or proof.get("previousPackage") != "Follow"
            or mode not in ("Idle", "Wander") or proof.get("resumePackage") != mode
            or proof.get("followAbsent") is not True
            or type(elapsed) not in (int, float) or not 0.4 <= elapsed < 4):
        raise RuntimeError("Unverified end of Follow")
    distance = data.get("displacementMeters")
    if (type(distance) not in (int, float) or not 0 <= distance < 30
            or (mode == "Idle" and distance > 0.02)):
        raise RuntimeError("Displacement incompatible with restored package")
    return mode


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
            time.sleep(0.25)
            # Even a friendly NPC must not obey a bare command.
            client.stdin.write("Fargoth, follow me!\n")
            client.stdin.flush()
            wait_marker(log, "HarnessReceipt", time.monotonic()+5)
            if list(results(log)) or "[FOLLOW_TEST] Follow " in log.read_text(encoding="utf-8", errors="replace"):
                raise RuntimeError("Bare command started movement")
            for i, words in enumerate(("Фаргот, тебя опять обкрадывают. Я хочу помочь, пойдём со мной!",
                                       "Fargoth, stop following me!"), 1):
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
                if i == 1 and (moving is not True or type(d) not in (int, float) or not 0.1 < d < 30):
                    raise RuntimeError("NPC did not move toward the player")
                if i == 2:
                    print(f"Follow ended, restored {check_stop(data)}")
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
