"""Exercise metadata and actual git apply --check on synthetic inputs, offline."""

from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

if __package__:
    from . import check_openmw as check
else:
    import check_openmw as check


class OpenMWTests(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name) / "OpenMW checkout"
        (self.root / "CI").mkdir(parents=True)
        self.cmake = self.root / "CMakeLists.txt"
        self.deps = self.root / "CI" / "deps_versions.msvc.sh"
        self.source = self.root / "source.cpp"
        self.diff = self.root.parent / "harness.patch"
        self.cmake.write_text(
            'set(OPENMW_VERSION_MAJOR 0)\nset(OPENMW_VERSION_MINOR 52)\n'
            'set(OPENMW_VERSION_RELEASE 0)\nset(OPENMW_LUA_API_REVISION 167)\n',
            encoding="utf-8",
        )
        self.deps.write_text("QT_VER=6.6.3\nVCPKG_TAG=2026-11-05\n", encoding="utf-8")
        self.source.write_bytes(b"old\n")
        self.diff.write_bytes(b"--- a/source.cpp\n+++ b/source.cpp\n@@ -1 +1 @@\n-old\n+new\n")

    def invoke(self, *args, revision=check.PINNED_REVISION):
        out = StringIO()
        with patch.object(check, "revision", return_value=revision), patch.object(check, "PATCH", self.diff):
            with redirect_stdout(out), redirect_stderr(out):
                status = check.main([str(self.root), *args])
        return status, out.getvalue()

    def test_pinned_success_is_read_only(self):
        status, output = self.invoke("--pinned")
        self.assertEqual(status, 0, output)
        self.assertIn("0.52.0", output)
        self.assertIn("LuaAPI=167", output)
        self.assertIn("Compilation and runtime were not tested", output)
        self.assertEqual(self.source.read_bytes(), b"old\n")

    def test_patch_conflict_fails_on_unpinned_head(self):
        self.source.write_bytes(b"upstream changed\n")
        status, output = self.invoke()
        self.assertEqual(status, 1)
        self.assertIn("git apply failed", output)
        self.assertEqual(self.source.read_bytes(), b"upstream changed\n")

    def test_revision_and_metadata_pins_are_independent(self):
        other = "a" * 40
        self.assertEqual(self.invoke(revision=other)[0], 0)
        self.assertIn("HEAD: expected", self.invoke("--pinned", revision=other)[1])
        self.deps.write_text("VCPKG_TAG='2027-01-01'\n", encoding="utf-8")
        self.assertIn("VCPKG_TAG: expected", self.invoke("--pinned")[1])
        self.cmake.write_text(self.cmake.read_text(encoding="utf-8").replace("MINOR 52", "MINOR 53"),
                              encoding="utf-8")
        self.assertIn("OpenMW: expected", self.invoke("--pinned")[1])
        status, output = self.invoke(revision=other)
        self.assertEqual(status, 0, output)
        self.assertIn("0.53.0", output)
        self.assertIn("VCPKG_TAG=2027-01-01", output)

    def test_metadata_must_be_unambiguous_literals(self):
        for text in ["", "VCPKG_TAG=$(date)", "VCPKG_TAG='broken", "VCPKG_TAG=a\nVCPKG_TAG=b"]:
            with self.subTest(text=text):
                self.deps.write_text(text, encoding="utf-8")
                self.assertEqual(self.invoke()[0], 1)
        self.deps.write_text('VCPKG_TAG="2026-11-05"\n', encoding="utf-8")
        with self.cmake.open("a", encoding="utf-8") as file:
            file.write("set(OPENMW_VERSION_MINOR 53)\n")
        self.assertEqual(self.invoke()[0], 1)

    def test_subdirectory_and_dirty_checkout_are_rejected(self):
        with patch.object(check, "git", return_value=str(self.root)):
            with self.assertRaisesRegex(ValueError, "root"):
                check.revision(self.root / "CI")
        with patch.object(check, "git", side_effect=[str(self.root), "M source.cpp"]):
            with self.assertRaisesRegex(ValueError, "tracked changes"):
                check.revision(self.root)


if __name__ == "__main__":
    unittest.main()
