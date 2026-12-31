"""Verify one isolated OpenMW trip from the combined Lua and C++ log."""

import argparse
import math
from pathlib import Path
import re
import sys

MARKER = "[HARNESS_TRAVEL]"
DRAFT = "[DRAFT_INPUT]"
DRAFT_STAGES = ("preview_inserted", "edit_preserved", "changed_intent", "click_inserted")
FIELDS = {
    "start": set(),
    "route": {"npc", "destination", "x", "y", "z", "initial"},
    "before": {"cell", "grid", "x", "y", "z", "gold", "range"},
    "dialogue": set(),
    **dict.fromkeys(DRAFT_STAGES, frozenset()),
    "question": {"question"},
    "destination": {"destination"},
    "price": {"price"},
    "after": {"cell", "grid", "x", "y", "z", "gold"},
    "done": set(),
}
STAGES = tuple(FIELDS)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def parse(lines):
    stages = {}
    for number, line in enumerate(lines, 1):
        marker = DRAFT if DRAFT in line else MARKER
        if marker not in line:
            continue
        parts = line.partition(marker)[2].strip().split()
        require(bool(parts), f"Empty marker at line {number}")
        stage, sep, _ = parts[0].partition("=")
        require((stage in DRAFT_STAGES) == (marker == DRAFT), "Incorrect event source")
        if stage == "error":
            raise ValueError(f"Fixture failed: {parts[0]}")
        expected = STAGES[len(stages)] if len(stages) < len(STAGES) else "end of log"
        require(stage == expected, f"Expected {expected}, got {stage} at line {number}")
        fields = {}
        for token in parts if sep else parts[1:]:
            name, _, value = token.partition("=")
            require(name and value and name not in fields, f"Malformed {stage} field at line {number}")
            fields[name] = value
        require(fields.keys() == FIELDS[stage], f"Unexpected fields in {stage} at line {number}")
        stages[stage] = fields
    if len(stages) < len(STAGES):
        raise ValueError(f"Missing marker: {STAGES[len(stages)]}")
    return stages


def integer(fields, name):
    text = fields.get(name, "")
    require(re.fullmatch(r"[0-9]{1,10}", text), f"Invalid {name}")
    return int(text)


def position(fields, expected):
    xyz = tuple(float(fields.get(axis, "nan")) for axis in "xyz")
    require(all(math.isfinite(x) for x in xyz), "Missing or non-finite position")
    require(tuple(math.floor(x / 8192) for x in xyz[:2]) == expected, "Wrong exterior coordinates")
    return xyz


def verify(lines):
    events = parse(lines)
    route, before, after = (events[key] for key in ("route", "before", "after"))
    require(route.get("npc") == "darvame_hleran" and route.get("destination") == "Balmora",
            "Wrong transport provider or route")
    require(events["question"] == {"question": "sent"}, "Missing chat submission")
    require(events["destination"] == {"destination": "Balmora"}, "Wrong selected destination")
    require(before.get("cell") == "Seyda_Neen" and before.get("grid") == "-2,-9", "Wrong departure")
    require(0 <= float(before.get("range", "nan")) <= 180, "Carrier out of range")
    require(after.get("cell") == "Balmora" and after.get("grid") == "-3,-3", "Wrong arrival")
    position(before, (-2, -9))
    target = position(route, (-3, -3))
    observed = position(after, (-3, -3))
    # Compare against this carrier's travel record, allowing collision and ground adjustment.
    horizontal = math.dist(target[:2], observed[:2])
    vertical = abs(target[2] - observed[2])
    require(horizontal <= 128 and vertical <= 192, "Player did not reach the route endpoint")
    opening, closing = integer(before, "gold"), integer(after, "gold")
    price = integer(events["price"], "price")
    require(opening == integer(route, "initial") + 1000, "Incorrect test allowance")
    require(price > 0 and opening - closing == price, "Gold delta does not match the fare")
    return (f"Seyda Neen -> Balmora | Darvame Hleran | gold {opening} - {price} = {closing} | "
            f"endpoint error XY={horizontal:.2f} Z={vertical:.2f} units")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    try:
        with args.log.open(encoding="utf-8", errors="replace") as stream:
            print(verify(stream))
    except (OSError, ValueError) as error:
        print(f"Travel verification failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
