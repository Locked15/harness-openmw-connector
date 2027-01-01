"""Run travel_lab.sh against a temporary stand-in for every native process."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[2]
CX = "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver"


def executable(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    path.chmod(0o700)


class LabTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="travel test ")
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.lab = self.home / "Applications/HarnessLab"
        self.drive = self.lab / "Bottle/drive_c"
        self.repo = self.home / "mock repo"
        self.cx = self.home / "fake cx"
        (self.lab / "Temp").mkdir(parents=True)
        (self.lab / "bottle.uuid").write_text("test-only\n")
        for file in ("OpenMW52/openmw.exe", "OpenMW52/resources/sample.txt",
                     "GameData/Morrowind.bsa", "GameData/Morrowind.esm", "GameData/Tribunal.esm",
                     "GameData/Tribunal.bsa", "GameData/Bloodmoon.esm", "GameData/Bloodmoon.bsa",
                     "Profile/saves/keep"):
            path = self.drive / file
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("original")
        for file in ("scripts/check_travel.py", "profiles/settings.cfg", "profiles/offline.toml"):
            path = self.repo / file
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(REPO / file, path)
        shutil.copytree(REPO / "tests/travel", self.repo / "tests/travel")
        self.script = self.repo / "scripts/travel_lab.sh"
        source = (REPO / "scripts/travel_lab.sh").read_text()
        self.assertIn("cx=" + CX, source)
        self.script.write_text(source.replace("cx=" + CX, 'cx="$HOME/fake cx"'))
        self.assertNotIn(CX, self.script.read_text())
        self.artifact = self.home / "CI artifact"
        self.artifact.mkdir()
        (self.artifact / "openmw-test.exe").write_text("candidate")
        (self.artifact / "REVISION.txt").write_text("test")
        entries = [f"{hashlib.sha256(p.read_bytes()).hexdigest().upper()}  {p.name}\r\n"
                   for p in self.artifact.iterdir()]
        self.checks = self.artifact / "SHA256SUMS"
        self.checks.write_bytes("".join(entries).encode("ascii"))

        executable(self.cx / "bin/cxbottle", """#!/bin/sh
test "$1" = --bottle && test "$2" = "$HOME/Applications/HarnessLab/Bottle" && test "$3" = --get-uuid || exit 1
echo test-only
""")
        executable(self.repo / "target/debug/harness", """#!/usr/bin/env python3
from pathlib import Path
import json, os, signal, sys
if os.getenv("FAIL_CLIENT"):
    sys.exit(1)
def stop(*args):
    Path("stopped").touch()
    sys.exit(0)
signal.signal(signal.SIGINT, stop)
Path("client.args").write_text(json.dumps(sys.argv[1:]))
print("Dialogue ready. Ctrl+C to stop.", flush=True)
signal.pause()
""")
        executable(self.cx / "bin/wine", """#!/usr/bin/env python3
import os, json, sys
from pathlib import Path
args = sys.argv[1:]
Path("wine.args").write_text(json.dumps(args))
if os.getenv("FAIL_WINE"):
    sys.exit(7)
profile = Path.cwd().parent / args[args.index("--config") + 1][3:]
(profile / "openmw.log").write_text(os.environ["SIMULATION"])
""")

    def launch(self, *args, **env):
        scenario = args[1] if len(args) == 2 and args[0] == "--travel" else "success"
        simulated = subprocess.check_output(["lua", str(REPO / "tests/travel/simulate.lua"), scenario], text=True)
        return subprocess.run(
            ["sh", str(self.script), str(self.artifact), *args],
            cwd=self.home, env=dict(os.environ, HOME=str(self.home), SIMULATION=simulated, **env),
            capture_output=True, text=True, timeout=15)

    def check_route(self, case):
        result = self.launch("--travel", case)
        self.assertEqual(result.returncode, 0, result.stderr)
        game, = self.drive.glob("Travel-*")
        scene, = self.drive.glob("Bench-travel-*")
        self.assertEqual((game / "Harness/travel-test.txt").read_text().strip(), case)
        self.assertEqual((scene / "scripts/harness_travel/mode.lua").read_text().strip(), f"return '{case}'")
        self.assertNotIn("--live", json.loads((game / "client.args").read_text()))
        self.assertTrue((game / "stopped").is_file())
        return result.stdout

    def test_cancel_and_reopen(self):
        self.assertIn("1000 - 24 = 976", self.check_route("cancel"))

    def test_no_funds(self):
        self.assertIn("Balmora disabled", self.check_route("poor"))

    def test_no_implicit_travel(self):
        self.assertNotEqual(self.launch("--travel", "unexpected").returncode, 0)
        self.assertFalse(list(self.drive.glob("Bench-travel-*")))

    def test_isolation(self):
        result = self.launch()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Seyda Neen -> Balmora", result.stdout)
        game, = self.drive.glob("Travel-*")
        profile, = self.drive.glob("Bench-travel-*")
        self.assertEqual(game.name[7:], profile.name[13:])
        self.assertEqual((self.drive / "Profile/saves/keep").read_text(), "original")
        self.assertFalse((self.drive / "OpenMW52/Harness").exists())
        self.assertEqual((game / "resources/sample.txt").read_text(), "original")
        self.assertEqual((game / "openmw-test.exe").read_text(), "candidate")
        self.assertEqual((game / "Harness/mode.txt").read_bytes(), b"rewrite\n")
        self.assertTrue((game / "stopped").exists())
        self.assertEqual(json.loads((game / "client.args").read_text()), [
            "dialogue", str(game / "Harness"), str(self.repo / "profiles/offline.toml")])
        wine = json.loads((game / "wine.args").read_text())
        self.assertEqual(wine[wine.index("--workdir")+1], "C:\\"+game.name)
        self.assertIn(f"C:\\{game.name}\\openmw-test.exe", wine)
        self.assertEqual(wine[-3:], ["--skip-menu", "--start", "Seyda Neen"])
        config = (profile / "openmw.cfg").read_text()
        self.assertIn(f'user-data="C:\\{profile.name}"', config)
        self.assertIn("content=harness-travel-test.omwscripts", config)
        self.assertIn("fallback-archive=Bloodmoon.bsa", config)
        self.assertIn("content=Tribunal.esm", config)
        self.assertNotIn("zdo", config.lower())
        self.assertTrue((profile / "scripts/harness_travel/observe.lua").exists())
        manifest = (self.lab / "manifest.txt").read_text()
        for name in (game.name, profile.name):
            self.assertIn(name, manifest)

    def test_live_args_and_cleanup_on_failure(self):
        (self.home / "test profile").write_text("synthetic")
        result = self.launch("--live", "test profile", FAIL_WINE="1")
        self.assertNotEqual(result.returncode, 0)
        game, = self.drive.glob("Travel-*")
        args = json.loads((game / "client.args").read_text())
        self.assertEqual(args[2:], [str(self.home / "test profile"), "--live", "--limit=8"])
        self.assertTrue((game / "stopped").exists())

    def test_invalid_artifact_or_bottle(self):
        initial = self.checks.read_bytes()
        for name in ("openmw-test.exe", "REVISION.txt"):
            file = self.artifact / name
            original = file.read_bytes()
            file.write_bytes(b"corrupt")
            self.assertNotEqual(self.launch().returncode, 0)
            file.write_bytes(original)
        self.checks.write_bytes(b"\n".join(line for line in initial.splitlines() if b".exe" not in line))
        self.assertNotEqual(self.launch().returncode, 0)
        self.checks.write_bytes(initial)
        (self.lab / "bottle.uuid").write_text("different")
        self.assertNotEqual(self.launch().returncode, 0)
        self.assertFalse(list(self.drive.glob("Travel-*")))
        self.assertFalse(list(self.drive.glob("Bench-travel-*")))

    def test_client_failure_prevents_launch(self):
        self.assertNotEqual(self.launch(FAIL_CLIENT="1").returncode, 0)
        game, = self.drive.glob("Travel-*")
        self.assertFalse((game / "wine.args").exists())


if __name__ == "__main__":
    unittest.main()
