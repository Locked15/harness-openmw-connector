"""Feed two fixed text turns through a disposable OpenMW bench, offline only."""
from pathlib import Path
import subprocess
import sys
import time


def wait_log(log, marker, deadline, count=1):
    while time.monotonic() < deadline:
        if log.exists():
            lines = log.read_text(encoding="utf-8", errors="replace")
            if lines.count(marker) >= count:
                return lines
            if 'Quitting peacefully' in lines:
                break
        time.sleep(0.05)
    raise RuntimeError(f"Missing game event {marker}")


scene = Path(sys.argv[1])
repo = Path(__file__).resolve().parents[1]
log = scene / "openmw.log"
deadline = time.monotonic() + 50
wait_log(log, '[HARNESS_BENCH] arrille active', deadline)
cmd = [repo / "target/debug/harness", "run", scene / "Zdo52", log, repo / "profiles/offline.toml"]
with subprocess.Popen(cmd, stdin=subprocess.PIPE, text=True, encoding="utf-8") as client:
    try:
        wait_log(log, 'h1-', deadline)
        wait_log(log, '[HARNESS_BENCH] measuring', deadline)
        for i, question in enumerate(["Аррилл, как тебя зовут?", "Аррилл, чем ты торгуешь?"], 1):
            client.stdin.write(question+"\n")
            client.stdin.flush()
            wait_log(log, 'HarnessReceipt', min(deadline, time.monotonic()+5), i)
            time.sleep(3)
    finally:
        if client.poll() is None:
            client.stdin.write("/quit\n")
            client.stdin.flush()
            client.wait(timeout=5)
    if client.returncode:
        raise RuntimeError("Harness client failed")
