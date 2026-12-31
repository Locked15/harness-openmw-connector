"""Filesystem tests with a simulated bottle, Cargo, Rust client and game."""
import fcntl
import hashlib
from pathlib import Path
import signal
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch

import dialogue_lab as lab


class DialogueLab(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name).resolve()
        self.lab = root / "HarnessLab"
        self.artifact = root / "Artifact directory"
        self.drive = self.lab / "Bottle/drive_c"
        self.base = self.drive / "OpenMW52"
        for folder in (self.lab / "Temp", self.drive / "GameData", self.base, self.artifact):
            folder.mkdir(parents=True)
        for data in ("Morrowind", "Tribunal", "Bloodmoon"):
            for ext in (".esm", ".bsa"):
                (self.drive / "GameData" / (data + ext)).write_bytes(b"fixture")
        (self.lab / "bottle.uuid").write_text("1800-test")
        (self.base / "openmw.exe").write_bytes(b"original")
        (self.base / "opengl32.dll").write_bytes(b"renderer")
        (self.artifact / "openmw.exe").write_bytes(b"production")
        (self.artifact / "openmw-test.exe").write_bytes(b"test")
        self.sums = self.artifact / "SHA256SUMS"
        self.digest = hashlib.sha256(b"production").hexdigest()
        self.sums.write_bytes("".join(
            f"{hashlib.sha256(p.read_bytes()).hexdigest().upper()}  {p.name}\r\n"
            for p in self.artifact.glob("*.exe")).encode("ascii"))
        self.game = self.drive / f"Dialogue-{self.digest[:12]}"
        self.profile = self.drive / f"Profile-{self.game.name}"
        self.client = Mock()
        self.client.poll.return_value = None
        self.process = Mock()
        self.process.wait.return_value = 0

        def stub_run(cmd, **kwargs):
            if cmd[0] == lab.CX / "cxbottle":
                self.assertEqual(cmd[1:], ["--bottle", self.lab / "Bottle", "--get-uuid"])
                return subprocess.CompletedProcess(cmd, 0, stdout="1800-test\n")
            if cmd[0] == "/usr/sbin/lsof":
                return subprocess.CompletedProcess(cmd, 1)
            if cmd[0] == lab.ROOT / "target/debug/harness" and cmd[1] == "prepare":
                cmd[2].mkdir()
                (cmd[2]/"zdorpgai_to_mod.txt").touch()
                return subprocess.CompletedProcess(cmd, 0)
            self.assertEqual(cmd, ["cargo", "build", "--locked", "--features", "dev-cli"])
            return subprocess.CompletedProcess(cmd, 0)

        def stub_spawn(cmd, **kwargs):
            self.assertEqual(kwargs["cwd"], lab.ROOT if "--world=pilot" in cmd else self.game)
            self.assertTrue(kwargs["start_new_session"])
            if cmd[0] == lab.ROOT / "target/debug/harness":
                if cmd[1] == "run":
                    self.assertIn(f"--dialogue-dir={self.game / 'Harness'}",cmd)
                else:
                    self.assertEqual(cmd[1:3], ["dialogue", self.game / "Harness"])
                (self.game / "Harness/ui.txt").write_text("label\n" * 16)
                kwargs["stdout"].write(b"Dialogue ready.\n")
                kwargs["stdout"].flush()
                return self.client
            self.assertEqual(cmd[0], lab.CX / "wine")
            self.assertTrue((self.game / "Harness/ui.txt").is_file())
            return self.process

        for target, name, value in [
            (lab, "LAB", self.lab), (lab.sys, "platform", "darwin"),
            (lab.subprocess, "run", Mock(side_effect=stub_run)),
            (lab.subprocess, "Popen", Mock(side_effect=stub_spawn)),
        ]:
            p = patch.object(target, name, value)
            p.start()
            self.addCleanup(p.stop)

    def launch(self, *flags):
        with patch("builtins.print"):
            return lab.start(lab.options([str(self.artifact), *flags]))

    def test_isolated_default_and_persistent_profile(self):
        self.assertEqual(self.launch(), 0)
        client, wine = lab.subprocess.Popen.call_args_list
        self.assertEqual(client.args[0][3:], [lab.ROOT / "profiles/offline.toml"])
        self.assertIn(f"C:\\{self.game.name}\\openmw.exe", wine.args[0])
        self.assertIn(f"C:\\{self.profile.name}", wine.args[0])
        self.assertNotIn("--skip-menu", wine.args[0])
        self.assertNotIn("openmw-test.exe", str(wine.args))
        self.assertEqual(wine.kwargs["env"]["GALLIUM_DRIVER"], "d3d12")
        self.assertEqual((self.game / "openmw.exe").read_bytes(), b"production")
        self.assertFalse((self.game / "openmw-test.exe").exists())
        self.assertEqual((self.game / "opengl32.dll").read_bytes(), b"renderer")
        self.assertEqual((self.base / "openmw.exe").read_bytes(), b"original")
        self.assertEqual((self.game / "Harness/mode.txt").read_text(), "full\n")
        config = (self.profile / "openmw.cfg").read_text()
        self.assertIn(f'user-data="C:\\{self.profile.name}"', config)
        self.assertIn("content=Bloodmoon.esm", config)
        self.assertIn('data-local="."', config)
        self.assertNotIn("omwscripts", config)
        self.assertNotIn("Zdo", config)
        self.assertFalse((self.drive / "Profile").exists())
        self.client.send_signal.assert_called_once_with(signal.SIGINT)
        self.process.terminate.assert_not_called()
        for name in (self.game.name, self.profile.name, self.digest):
            self.assertIn(name, (self.lab / "manifest.txt").read_text())
        saves = self.profile / "saves"
        saves.mkdir()
        (saves / "player.omwsave").write_bytes(b"keep")
        (self.profile / "settings.cfg").write_text("custom")
        self.assertEqual(self.launch("--mode", "basic"), 0)
        self.assertEqual((self.game / "Harness/mode.txt").read_text(), "basic\n")
        self.assertEqual((saves / "player.omwsave").read_bytes(), b"keep")
        self.assertEqual((self.profile / "settings.cfg").read_text(), "custom")

    def test_in_world_uses_a_separate_profile_and_one_client(self):
        self.launch("--in-world", "--ui", "ru")
        profile = self.drive / f"World-{self.game.name}"
        self.assertFalse(self.profile.exists())
        self.assertTrue((profile / "Zdo/scripts/zdorpgai/free.lua").is_file())
        self.assertIn("content=zdorpgai.omwscripts", (profile / "openmw.cfg").read_text())
        client, wine = lab.subprocess.Popen.call_args_list
        self.assertEqual(client.args[0][1:4],["run",profile/"Zdo",profile/"openmw.log"])
        self.assertIn("--ui=ru",client.args[0])
        self.assertNotIn("--mic",client.args[0])
        self.assertNotIn("--live",client.args[0])
        self.assertIn(f"C:\\{profile.name}",wine.args[0])

    def test_named_memory_is_explicit_and_outside_the_bottle(self):
        for flags in (["--world", "pilot"], ["--in-world", "--world", "../escape"]):
            with patch("sys.stderr"), self.assertRaises(SystemExit):
                self.launch(*flags)
        lab.subprocess.Popen.assert_not_called()
        self.launch("--in-world", "--world", "pilot")
        client, wine = lab.subprocess.Popen.call_args_list
        self.assertIn("--world=pilot", client.args[0])
        self.assertEqual(client.kwargs["cwd"], lab.ROOT)
        self.assertNotIn("--world=pilot", wine.args[0])
        self.assertEqual(wine.kwargs["cwd"], self.game)

    def test_explicit_chat_language_and_cell(self):
        profile = self.lab / "custom.toml"
        profile.write_text("fixture")
        cell = "Seyda Neen, Arrille's Tradehouse"
        self.launch("--live", str(profile), "--en", "--ui", "ru", "--mode", "rewrite", "--start", cell)
        client, wine = lab.subprocess.Popen.call_args_list
        self.assertEqual(client.args[0][3:], [profile, "--live", "--ui=ru", "--en"])
        self.assertEqual(wine.args[0][-3:], ["--skip-menu", "--start", cell])
        self.assertEqual((self.game / "Harness/mode.txt").read_text(), "rewrite\n")

    def test_bad_artifact_and_bottle_are_rejected_before_start(self):
        original = self.sums.read_bytes()
        for sums in (original + original, original.replace(b"openmw.exe", b"../openmw.exe"),
                     original.replace(self.digest.upper().encode(), b"0"*64),
                     b"\n".join(line for line in original.splitlines() if b"-test" in line)):
            self.sums.write_bytes(sums)
            with self.assertRaises(RuntimeError):
                self.launch()
        self.sums.write_bytes(original)
        (self.lab / "bottle.uuid").write_text("other")
        with self.assertRaisesRegex(RuntimeError, "UUID"):
            self.launch()
        lab.subprocess.Popen.assert_not_called()

    def test_symlinks_are_refused_in_source_and_saved_runtime(self):
        link = self.base / "outside"
        link.symlink_to(self.artifact, target_is_directory=True)
        with self.assertRaises(RuntimeError):
            self.launch()
        link.unlink()
        self.launch()
        mode = self.game / "Harness/mode.txt"
        mode.unlink()
        mode.symlink_to(self.lab / "bottle.uuid")
        with self.assertRaises(RuntimeError):
            self.launch()
        self.assertEqual((self.lab / "bottle.uuid").read_text(), "1800-test")

    def test_second_launch_refused_while_locked(self):
        lock = self.lab / f".dialogue-{self.digest[:12]}.lock"
        with lock.open("a") as stream:
            fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with self.assertRaisesRegex(RuntimeError, "already running"):
                self.launch()
        lab.subprocess.Popen.assert_not_called()

    def test_existing_unmanaged_profile_is_preserved(self):
        self.profile.mkdir()
        original = self.profile / "openmw.cfg"
        original.write_text("custom")
        with self.assertRaises(RuntimeError):
            self.launch()
        self.assertEqual(original.read_text(), "custom")
        self.assertFalse(self.game.exists())
        lab.subprocess.Popen.assert_not_called()

    def test_early_client_failure_or_interrupt_only_stops_own_client(self):
        self.client.poll.return_value = 1
        with self.assertRaises(RuntimeError):
            self.launch()
        self.assertEqual(lab.subprocess.Popen.call_count, 1)
        self.client.poll.return_value = None
        self.process.wait.side_effect = KeyboardInterrupt
        with self.assertRaises(KeyboardInterrupt):
            self.launch()
        self.client.send_signal.assert_called_once_with(signal.SIGINT)
        self.process.terminate.assert_not_called()
        self.process.send_signal.assert_not_called()


if __name__ == "__main__":
    unittest.main()
