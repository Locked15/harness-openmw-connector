"""Exercise the local setup wizard without touching the actual user's profile."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import subprocess
import setup_profile


class Setup(unittest.TestCase):
    def test_wizard(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            args = ["https://example.invalid", "chat", "", "", "whisper", "fish", "local", "", "нет"]
            real_run = subprocess.run
            def validate(cmd, **kwargs):
                return real_run(cmd, capture_output=True)
            with (patch.object(setup_profile, "__file__", str(root / "scripts/setup_profile.py")),
                  patch.object(Path, "home", return_value=root),
                  patch.object(setup_profile.subprocess, "run", side_effect=validate),
                  patch.object(setup_profile.getpass, "getpass", return_value="synthetic-key"),
                  patch("builtins.input", side_effect=args)):
                setup_profile.configure("test")
                with self.assertRaises(SystemExit):
                    setup_profile.configure("test")
            config = (root / ".local/test.toml").read_text()
            self.assertNotIn("synthetic-key", config)
            self.assertIn('target = "chat"', config)
            self.assertIn('speech_enabled = false', config)
            self.assertIn('voice = "local"', config)
            self.assertEqual((root / ".config/project-harness/keys/test").read_text(), "synthetic-key")


if __name__ == "__main__":
    unittest.main()
