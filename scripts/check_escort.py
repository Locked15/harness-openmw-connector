"""Verify one isolated OpenMW Dialogue escort trial, using the NPC's own AI samples."""
import math
from pathlib import Path
import re
import sys


STEPS = [
    "start", "setup", "open", "sent=1", "sent=2", "sent=3",
    "accepted=known_theft", "closed", "withdraw", "done",
]
MARKER = re.compile(r"\[(HARNESS_ESCORT|ESCORT_INPUT)\] (.*)")
SAMPLE = re.compile(r"sample t=([\d.]+) mode=(\w+) target=(\S+) player=(\S+) npc=(\S+) pos=(\S+)")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def point(raw):
    coords = tuple(map(float, raw.split(",")))
    require(len(coords) == 3 and all(math.isfinite(x) for x in coords), "Invalid coordinates")
    return coords


def check(lines):
    step = 0
    player_id = last_time = initial = follow = restored = origin = None
    best = 0
    for line in lines:
        tag = MARKER.search(line)
        if not tag:
            continue
        source, event = tag[1], tag[2].strip()
        require(step < len(STEPS), "Unexpected event after completion")
        if source == "ESCORT_INPUT":
            require(event in STEPS[3:7], f"Unexpected C++ result: {event}")
        elif event.startswith("sample "):
            sample = SAMPLE.fullmatch(event)
            require(sample and step > 0, "Invalid AI observation")
            t, mode, target, player, n, p = sample.groups()
            t, npc, pos = float(t), point(n), point(p)
            require(math.isfinite(t) and player != "-" and player_id in (None, player),
                    "Invalid timestamp or player changed")
            player_id = player
            if last_time is not None:
                require(t >= last_time, "Simulation time reversed")
                if follow is not None:
                    require(t - last_time <= 1.5, "Gap in NPC observations")
            last_time = t
            if mode == "Wander":
                require(target == "-", "Unexpected Wander target")
                if follow is None:
                    require(step <= 7, "Missing Follow after acceptance")
                    initial = math.dist(npc, pos)
                elif restored is None:
                    require(step == 9 and 29 <= t - follow <= 32, "Wrong Follow duration")
                    restored = t
                continue
            require(mode == "Follow" and target == player, "Expected Follow targeting the player")
            require(step in (7, 8, 9) and restored is None, "Premature or repeated Follow")
            if follow is None:
                follow = t
            if step == 9:
                if origin is None:
                    # Teleport is queued. Wait for actual separation before measuring progress.
                    if 440 <= pos[0] - npc[0] <= 510 and abs(pos[1] - npc[1]) <= 40:
                        origin = npc, pos
                else:
                    start, goal = origin
                    require(math.dist(goal[:2], pos[:2]) < 40, "Player moved during observation")
                    # Progress toward both the fixed goal and the current player.
                    progress = math.dist(start, goal) - max(math.dist(npc, goal), math.dist(npc, pos))
                    best = max(best, min(progress, math.dist(start[:2], npc[:2])))
            continue
        elif event.startswith("setup "):
            setup = re.fullmatch(r"setup disposition=([\d.]+) speech=([\d.]+)", event)
            require(setup and 40 <= float(setup[1]) <= 100 and float(setup[2]) == 95, "Setup stats")
            event = "setup"
        else:
            require(event in ("start", "open", "closed", "withdraw", "done"), f"Unexpected Lua result: {event}")
        require(event == STEPS[step], f"Expected {STEPS[step]}, got {event}")
        if event == "open":
            require(initial is not None and initial < 160, "Missing nearby initial Wander")
        step += 1
    require(step == len(STEPS), f"Incomplete trial after {step} steps")
    require(best >= 140, "No verified approach by Fargoth")
    require(restored is not None and last_time - restored >= 0.99, "Wander not sustained")
    return f"Fargoth approached by {best:.1f} units, Follow lasted {restored - follow:.2f}s, Wander restored"


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Usage: python3 -B scripts/check_escort.py path/to/openmw.log")
    try:
        with Path(sys.argv[1]).open(encoding="utf-8", errors="replace") as log:
            print(check(log))
    except (OSError, ValueError) as error:
        sys.exit(f"Escort check failed: {error}")
