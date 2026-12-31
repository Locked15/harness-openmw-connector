"""Verify an isolated OpenMW travel, cancellation or insufficient funds trial."""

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
    "opened": {"same"},
    "offer": {"destination", "price", "enabled"},
    "returned": {"cell", "grid", "x", "y", "z", "gold", "same"},
    "retry": {"retry"},
    "reopened": {"same"},
    "destination": {"destination"},
    "price": {"price"},
    "after": {"cell", "grid", "x", "y", "z", "gold"},
    "done": set(),
}
START = ("start", "route", "before", "dialogue", *DRAFT_STAGES, "question")
CANCEL = ("opened", "offer", "returned")
PAID = ("destination", "price", "after", "done")
STAGES = {
    "travel": START + PAID,
    "cancel": START + CANCEL + ("retry", "reopened") + PAID,
    "poor": START + CANCEL + ("done",),
}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def parse(lines, case="travel"):
    require(case in STAGES, "Unknown travel case")
    order = STAGES[case]
    stages = {}
    for number, line in enumerate(lines, 1):
        marker = DRAFT if DRAFT in line else MARKER
        if marker not in line:
            continue
        require(line.count(DRAFT) + line.count(MARKER) == 1, f"Multiple markers at line {number}")
        parts = line.partition(marker)[2].strip().split()
        require(bool(parts), f"Empty marker at line {number}")
        stage, sep, _ = parts[0].partition("=")
        require((stage in DRAFT_STAGES) == (marker == DRAFT), "Incorrect event source")
        if stage == "error":
            raise ValueError(f"Fixture failed: {parts[0]}")
        expected = order[len(stages)] if len(stages) < len(order) else "end of log"
        require(stage == expected, f"Expected {expected}, got {stage} at line {number}")
        require(bool(sep) == (FIELDS[stage] == {stage}), f"Malformed {stage} marker at line {number}")
        fields = {}
        for token in parts if sep else parts[1:]:
            name, _, value = token.partition("=")
            require(name and value and name not in fields, f"Malformed {stage} field at line {number}")
            fields[name] = value
        require(fields.keys() == FIELDS[stage], f"Unexpected fields in {stage} at line {number}")
        stages[stage] = fields
    if len(stages) < len(order):
        raise ValueError(f"Missing marker: {order[len(stages)]}")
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


def verify(lines, case="travel"):
    events = parse(lines, case)
    route, before = events["route"], events["before"]
    require(route.get("npc") == "darvame_hleran" and route.get("destination") == "Balmora",
            "Wrong transport provider or route")
    require(events["question"] == {"question": "sent"}, "Missing chat submission")
    require(before.get("cell") == "Seyda_Neen" and before.get("grid") == "-2,-9", "Wrong departure")
    require(0 <= float(before.get("range", "nan")) <= 180, "Carrier out of range")
    origin = position(before, (-2, -9))
    target = position(route, (-3, -3))
    initial, opening = integer(route, "initial"), integer(before, "gold")
    if case == "poor":
        require(initial == opening == 0, "Insufficient funds trial requires zero gold")
    else:
        require(opening == initial + 1000, "Incorrect test allowance")
    if case in ("cancel", "poor"):
        offer, returned = events["offer"], events["returned"]
        require(events["opened"]["same"] == returned["same"] == "1", "Carrier changed")
        require(offer["destination"] == route["destination"], "Wrong offered destination")
        fare = integer(offer, "price")
        require(fare > 0, "Invalid offered fare")
        require(returned["cell"] == before["cell"] and returned["grid"] == before["grid"],
                "Cell changed on cancellation")
        require(math.dist(origin, position(returned, (-2, -9))) <= 1, "Moved on cancellation")
        require(integer(returned, "gold") == opening, "Gold changed on cancellation")
        if case == "poor":
            require(offer["enabled"] == "0", "Unaffordable trip enabled")
            return f"Seyda Neen | Balmora disabled | fare {fare} | gold unchanged at 0"
        require(offer["enabled"] == "1" and fare <= opening, "Invalid affordable offer")
        require(events["retry"]["retry"] == "sent", "Missing retry submission")
        require(events["reopened"]["same"] == "1", "Carrier changed on retry")
        require(integer(events["price"], "price") == fare, "Fare changed on retry")

    after = events["after"]
    require(events["destination"] == {"destination": "Balmora"}, "Wrong selected destination")
    require(after.get("cell") == "Balmora" and after.get("grid") == "-3,-3", "Wrong arrival")
    observed = position(after, (-3, -3))
    # Compare against this carrier's travel record, allowing collision and ground adjustment.
    horizontal = math.dist(target[:2], observed[:2])
    vertical = abs(target[2] - observed[2])
    require(horizontal <= 128 and vertical <= 192, "Player did not reach the route endpoint")
    closing = integer(after, "gold")
    price = integer(events["price"], "price")
    require(price > 0 and opening - closing == price, "Gold delta does not match the fare")
    prefix = "Cancellation verified | " if case == "cancel" else ""
    return (f"{prefix}Seyda Neen -> Balmora | Darvame Hleran | gold {opening} - {price} = {closing} | "
            f"endpoint error XY={horizontal:.2f} Z={vertical:.2f} units")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--case", choices=STAGES, default="travel")
    args = parser.parse_args()
    try:
        with args.log.open(encoding="utf-8", errors="replace") as stream:
            print(verify(stream, case=args.case))
    except (OSError, ValueError) as error:
        print(f"Travel verification failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
