"""Check an isolated OpenMW performance run without printing game dialogue."""
from pathlib import Path
import json
import re
import sys


def verify(mode, path):
    text = path.read_text(encoding="utf-8", errors="replace")
    if mode not in ("baseline", "idle", "speech"):
        raise ValueError("Unknown benchmark mode")
    checks = [
        "OpenGL Renderer: D3D12",
        "Opened \"OpenAL Soft",
        "Loading cell Seyda Neen, Arrille's Tradehouse",
        "[HARNESS_BENCH] warmup 1280x800",
        "[HARNESS_BENCH] arrille active",
        "Quitting peacefully.",
    ]
    if mode != "baseline":
        checks.extend(("[ZDORPG] Global script loaded", "[ZDORPG] Player script loaded"))
    for pattern in checks:
        if pattern not in text:
            raise ValueError("Missing game marker " + pattern)
    if " E] " in text or (mode == "baseline" and "[ZDORPG_MSG]" in text):
        raise ValueError("Game errors or unexpected mod in baseline")
    samples = re.findall(r"\[HARNESS_BENCH\] n=(\d+) elapsed=([.\d]+) fps=([.\d]+) p95_ms=([.\d]+)", text)
    if len(samples) != 1:
        raise ValueError("Expected a single result")
    n, seconds, fps, p95 = map(float, samples[0])
    if seconds < 15 or abs(n / seconds - fps) > 0.1 or p95 <= 0:
        raise ValueError("Invalid benchmark sample")
    messages = [json.loads(line.split("[ZDORPG_MSG]", 1)[1])
                for line in text.splitlines() if "[ZDORPG_MSG]" in line]
    if mode != "baseline" and not any(m["type"] == "StartSessionAck" for m in messages):
        raise ValueError("Handshake missing")
    receipts = [m for m in messages if m["type"] == "HarnessReceipt"]
    if mode == "speech":
        if len(receipts) != 2 or len({m["responseTo"] for m in receipts}) != 2:
            raise ValueError("Expected two independent speech receipts")
        for m in receipts:
            if m["data"].get("audio") is not True or m["data"].get("npcId") != "arrille":
                raise ValueError("Unexpected recipient or audio API failure")
        if text.count("[HARNESS_BENCH] voice_active=true") < 2:
            raise ValueError("Engine did not report two periods of active voice")
    elif receipts:
        raise ValueError("Unexpected speech command")
    return f"{mode}: n={int(n)} seconds={seconds} fps={fps} p95_ms={p95} receipts={len(receipts)}"


if __name__ == "__main__":
    print(verify(sys.argv[1], Path(sys.argv[2])))
