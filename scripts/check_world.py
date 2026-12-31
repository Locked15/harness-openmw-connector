"""Cross-check one isolated smith fixture against a fresh engine receipt."""

import argparse
import json
import math
from pathlib import Path
import re
import sys

CELL = "Balmora, Meldor: Armorer"
ITEMS = {"take": "iron war axe", "throw": "misc_com_wood_cup_01", "strike": "iron war axe"}
SAMPLE = set("actor target record ref owner pos world inv hp dead range reach".split())
WORLD, INPUT = "[HARNESS_WORLD]", "[WORLD_INPUT]"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def parse(lines):
    stages = {}
    events = []
    for line in lines:
        if WORLD in line:
            parts = line.partition(WORLD)[2].split()
            require(parts, "Empty scene marker")
            stage = parts[0]
            if stage.startswith("error="):
                raise ValueError(f"Fixture failed: {stage}")
            fields = {}
            for token in parts[1:]:
                key, sep, value = token.partition("=")
                require(sep and key and value and key not in fields, "Malformed scene marker")
                fields[key] = value
            expected = SAMPLE if stage in ("before", "after") else {"mode"} if stage == "start" else set()
            require(set(fields) == expected, "Unexpected scene fields")
            stages[stage] = fields
            events.append(stage)
        elif INPUT in line:
            key, _, value = line.partition(INPUT)[2].strip().partition("=")
            require(key and value and key not in stages, "Malformed input marker")
            stages[key] = value
            events.append(key)
    require(events == ["start", "before", "dialogue", "insult", "disposition",
                       "action", "confirmed", "after", "done"], "Missing, duplicate or out-of-order marker")
    require(stages["insult"] == stages["action"] == "sent" and stages["confirmed"] == "yes",
            "Missing player input or confirmation")
    require(re.fullmatch(r"-?\d+(?:\.\d+)?,-?\d+(?:\.\d+)?", stages["disposition"]),
            "Malformed disposition marker")
    old, new = map(float, stages["disposition"].split(","))
    require(0 <= new < old <= 100, "Insult did not lower disposition")
    return stages


def uid(reference):
    # Lua exposes a FormId; the native adapter serializes index-contentfile.
    dynamic = reference.startswith("@")
    text = reference.removeprefix("@")
    require(re.fullmatch(r"0[xX][0-9a-fA-F]{1,16}|[0-9]{1,20}", text), "Bad object ID")
    number = int(text, 16 if text.lower().startswith("0x") else 10)
    modulus = 2 ** (32 if dynamic else 24)
    file_index, index = divmod(number, modulus)
    return f"{index}-{-file_index-1 if dynamic else file_index}"


def number(value):
    require(type(value) in (str, int, float), "Invalid number")
    result = float(value)
    require(math.isfinite(result), "Non-finite number")
    return result


def vector(values):
    require(isinstance(values, list) and len(values) == 3, "Missing position")
    return tuple(map(number, values))


def verify(lines, mode, receipt):
    stages = parse(lines)
    require(mode in ITEMS and stages["start"]["mode"] == mode, "Wrong mode")
    before, after = stages["before"], stages["after"]
    require(isinstance(receipt, dict) and receipt.get("version") == "v1", "Missing world receipt")
    require(isinstance(receipt.get("id"), str) and re.fullmatch(r"[a-zA-Z0-9_-]{1,96}", receipt["id"]),
            "Missing request ID")
    require(receipt.get("verb") == mode and receipt.get("recordId") == ITEMS[mode], "Wrong item or action")
    require(str(receipt.get("cell", "")).casefold() == CELL.casefold(), "Wrong receipt cell")
    require(type(receipt.get("sameInstance")) is bool and isinstance(receipt.get("witnesses"), list),
            "Incomplete world receipt")
    for row in (before, after):
        require(row["actor"] == "meldor" and row["target"] == before["target"], "Wrong smith")
        require(row["record"] == ITEMS[mode].replace(" ", "_"), "Wrong item in scene")
        require(row["dead"] in ("0", "1") and number(row["range"]) >= 0, "Invalid actor state")
    require(before["world"] == "1" and before["inv"] == "0", "Expected one loose item")
    require(before["owner"] == ("meldor" if mode == "take" else "-"), "Wrong owner")
    require(0 < number(before["range"]) <= (200 if mode == "throw" else 100), "Smith out of reach")
    require(0 < number(before["reach"]) <= 180, "Item out of reach")
    require(receipt.get("uid") == uid(before["ref"]), "Wrong world reference")
    require(receipt.get("theft") is (mode == "take"), "Ownership mismatch")
    initial = vector(before["pos"].split(","))
    native = vector(receipt.get("position"))
    thrown = mode == "throw"
    require(receipt.get("removed") is (not thrown), "Wrong world removal flag")
    require(type(receipt.get("inventoryDelta")) is int and receipt["inventoryDelta"] == int(not thrown),
            "Wrong receipt inventory delta")
    if thrown:
        require(receipt.get("sameInstance") is True and before["ref"] == after["ref"], "Object replaced")
        require(after["inv"] == "0" and after["world"] == "1" and after["owner"] == "-",
                "Throw duplicated or consumed the object")
        observed = vector(after["pos"].split(","))
        require(math.dist(initial, observed) > 0.01 and math.dist(native, observed) <= 0.1,
                "Throw did not move the same object to the reported position")
    else:
        require(math.dist(initial, native) <= 0.1, "Pickup position disagrees with engine receipt")
        require(after["inv"] == "1" and after["world"] == "0" and after["ref"] == "-"
                and after["pos"] == "-" and after["owner"] == "-" and number(after["reach"]) == -1,
                "Pickup did not transfer one item to inventory")
    status = receipt.get("status")
    require(status in (("taken",) if mode == "take" else ("hit", "miss")), "Unconfirmed action")
    hp0, hp1 = number(before["hp"]), number(after["hp"])
    require(before["dead"] == "0" and hp0 > 0 and hp1 <= hp0, "Invalid health transition")
    dead = after["dead"] == "1"
    require(receipt.get("dead") is dead and dead == (hp1 <= 0), "Death evidence mismatch")
    if status == "hit":
        require(receipt.get("hitUid") == uid(before["target"]), "Wrong victim")
        require(abs(number(receipt.get("hpBefore")) - hp0) <= 0.01
                and abs(number(receipt.get("hpAfter")) - hp1) <= 0.01, "Damage mismatch")
    else:
        require(hp1 == hp0 and receipt.get("hitUid") == "" and not dead
                and number(receipt.get("hpBefore")) == number(receipt.get("hpAfter")) == 0,
                "HP changed without a confirmed hit")
    return (f"Meldor | disposition {stages['disposition']} | {mode} {status} | HP {hp0:g} -> {hp1:g} | "
            f"inventory 0 -> {after['inv']} | theft={receipt['theft']}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("mode", choices=ITEMS)
    parser.add_argument("receipt", type=Path)
    args = parser.parse_args()
    try:
        receipt = json.loads(args.receipt.read_text(encoding="utf-8"))
        with args.log.open(encoding="utf-8", errors="replace") as stream:
            print(verify(stream, args.mode, receipt))
    except (OSError, ValueError, OverflowError) as error:
        print(f"World verification failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
