"""Check the launcher's handshake and cleanup without opening the real game."""
import unittest
from unittest.mock import patch, Mock
from pathlib import Path
import tempfile
import signal
import subprocess
import play


class Launcher(unittest.TestCase):
    def test_wait_for_new_handshake(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / "openmw.log"
            game = Mock()
            game.poll.return_value = None
            with patch.object(play, "LOG", log):
                self.assertIsNone(play.stamp())
                log.write_text("Loading cell Seyda Neen, Arrille's Tradehouse\nStartSessionAck")
                play.wait_scene(game, None)
                with patch.object(play.time, "monotonic", side_effect=[0, 1, 100]), patch.object(play.time, "sleep"):
                    with self.assertRaises(RuntimeError):
                        play.wait_scene(game, play.stamp())
                game.poll.return_value = 1
                with self.assertRaises(RuntimeError):
                    play.wait_scene(game, None)

    def test_no_live_or_mic_by_default(self):
        game, client = Mock(), Mock()
        game.poll.return_value = 0
        client.poll.return_value = None
        client.returncode = 0
        with (patch.object(play.sys, "platform", "darwin"), patch.object(play, "LAB") as lab,
              patch.object(play, "stamp", return_value=None), patch.object(play, "wait_scene"),
              patch.object(play.os, "umask"), patch.object(play.subprocess, "run"),
              patch.object(play.subprocess, "Popen", side_effect=[game, client]) as spawn):
            lab.is_dir.return_value = True
            self.assertEqual(play.start(False), 0)
            args = spawn.call_args_list[-1].args[0]
            self.assertEqual(args[2:4], [play.DRIVE / "Zdo52", play.DRIVE / "Profile52/openmw.log"])
            self.assertIn(play.ROOT / "profiles/offline.toml", args)
            self.assertFalse(any(flag in args for flag in ["--live", "--mic", "--mic-once"]))
            client.send_signal.assert_called_once_with(signal.SIGINT)
            game.terminate.assert_not_called()

    def test_isolated_voice_profile_and_rejected_legacy_config(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            lab = root / "Applications/HarnessLab"
            drive = lab / "Bottle/drive_c"
            for name in ("GameData/Morrowind.esm", "GameData/Morrowind.bsa", "OpenMW52/openmw.exe",
                         "Zdo52/zdorpgai.omwscripts", "Zdo52/zdorpgai_to_mod.txt",
                         "Zdo52/Sound/zdorpgai_mp3/voice_010.mp3", "Profile/openmw.cfg"):
                file = drive / name
                file.parent.mkdir(parents=True, exist_ok=True)
                file.touch()
            (lab / "bottle.uuid").write_text("test-only")
            (lab / "Temp").mkdir()
            (root / "bin").mkdir()
            for name, script in [("cxbottle", "echo test-only"), ("wine", 'printf "%s\\n" "$PWD" "$@"')]:
                stub = root / "bin" / name
                stub.write_text("#!/bin/sh\n" + script + "\n")
                stub.chmod(0o700)
            script = (play.ROOT / "scripts/lab.sh").read_text()
            cx = "cx=/Applications/CrossOver.app/Contents/SharedSupport/CrossOver"
            self.assertEqual(script.count(cx), 1)
            script = script.replace(cx, 'cx="$HOME"')

            def invoke():
                return subprocess.run(["sh", "-s", "arrille"], input=script, text=True,
                                      capture_output=True, env={"HOME": str(root), "PATH": "/bin:/usr/bin"})

            config = drive / "Profile52/openmw.cfg"
            config.parent.mkdir()
            config.write_text('user-data="C:\\Profile"\ndata-local="../Zdo"\n')
            self.assertNotEqual(invoke().returncode, 0)
            config.write_text('user-data="C:\\Profile52"\ndata-local="../Zdo52"\n')
            result = invoke()
            self.assertEqual(result.returncode, 0, result.stderr)
            args = result.stdout.splitlines()
            self.assertEqual(args[0], str(drive / "OpenMW52"))
            self.assertIn(r"C:\OpenMW52\openmw.exe", args)
            self.assertIn(r"C:\Profile52", args)
            self.assertIn("--start", args)
            self.assertEqual((drive / "Profile/openmw.cfg").read_bytes(), b"")


if __name__ == "__main__":
    unittest.main()
