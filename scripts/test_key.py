import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from set_key import save


@unittest.skipUnless(os.name == "posix", "POSIX permissions required")
class Credentials(unittest.TestCase):
    def test_isolated_key(self):
        with TemporaryDirectory() as root:
            directory = Path(root).resolve() / "keys"
            save(directory, "lab", "synthetic")
            with self.assertRaises(FileExistsError):
                save(directory, "lab", "other")
            for name, value in [("../escape", "x"), ("lab1", ""), ("lab2", "a\nb")]:
                with self.assertRaises(ValueError):
                    save(directory, name, value)
            key = directory / "lab"
            self.assertEqual(key.stat().st_mode & 0o777, 0o600)
            self.assertEqual(key.read_text(), "synthetic")


if __name__ == "__main__":
    unittest.main()
