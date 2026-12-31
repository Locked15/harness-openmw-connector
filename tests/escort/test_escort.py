"""Synthetic parser cases only. These are never written to a game log."""
from pathlib import Path
import runpy
import unittest

check = runpy.run_path(str(Path(__file__).resolve().parents[2] / "scripts/check_escort.py"))["check"]


def trial():
    def observation(t, mode, x, px):
        target = "P" if mode == "Follow" else "-"
        return (f"[HARNESS_ESCORT] sample t={t} mode={mode} target={target} player=P "
                f"npc={x},0,0 pos={px},0,0")
    yield "[HARNESS_ESCORT] start"
    yield observation(0, "Wander", 0, 96)
    yield "[HARNESS_ESCORT] setup disposition=90.0 speech=95.0"
    yield "[HARNESS_ESCORT] open"
    for i in range(1, 4):
        yield f"[ESCORT_INPUT] sent={i}"
    yield "[ESCORT_INPUT] accepted=known_theft"
    yield observation(1, "Follow", 0, 96)
    yield "[HARNESS_ESCORT] closed"
    yield "[HARNESS_ESCORT] withdraw"
    for i in range(30):
        yield observation(i+1.1, "Follow", min(i*50, 350), 490)
    yield observation(31, "Wander", 350, 490)
    yield observation(32, "Wander", 350, 490)
    yield "[HARNESS_ESCORT] done"


class LogParser(unittest.TestCase):
    def test_complete_record(self):
        self.assertIn("350.0 units", check(trial()))

    def test_rejects_bad_evidence(self):
        record = "\n".join(trial())
        for needle, replacement in (
            ("sent=2", "sent=3"), ("sent=1", "error=unexpected_response"),
            ("accepted=known_theft", "accepted=inspect"), ("target=P", "target=Q"),
            ("pos=490", "pos=120"), ("npc=", "npc=-"),
            ("t=31 ", "t=27 "), ("t=32 ", "t=31.2 "), ("done", "error=timeout"),
        ):
            with self.subTest(needle=needle), self.assertRaises(ValueError):
                check(record.replace(needle, replacement).splitlines())

    def test_stationary_npc_cannot_prove_progress(self):
        for player_moves in (True, False):
            lines = []
            for line in trial():
                if "pos=490" in line:
                    player = 490
                    if player_moves:
                        player -= int(line.split("npc=")[1].split(",")[0])
                    line = line.split("npc=")[0] + f"npc=0,0,0 pos={player},0,0"
                lines.append(line)
            with self.subTest(player_moves=player_moves), self.assertRaises(ValueError):
                check(lines)


if __name__ == "__main__":
    unittest.main()
