"""Check the launcher's handshake and cleanup without opening the real game."""
import unittest
from unittest.mock import patch, Mock
from pathlib import Path
import tempfile
import signal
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
            self.assertIn(play.ROOT / "profiles/offline.toml", args)
            self.assertFalse(any(flag in args for flag in ["--live", "--mic", "--mic-once"]))
            client.send_signal.assert_called_once_with(signal.SIGINT)
            game.terminate.assert_not_called()


if __name__ == "__main__":
    unittest.main()
