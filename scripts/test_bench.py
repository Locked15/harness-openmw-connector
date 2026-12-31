"""Check that the bench rejects misleading success markers."""
from pathlib import Path
import tempfile
import unittest

from verify_bench import verify

LOG = """OpenGL Renderer: D3D12 (AMD Compatibility Mode)
Opened "OpenAL Soft on Mock"
Loading cell Seyda Neen, Arrille's Tradehouse
[HARNESS_BENCH] warmup 1280x800
[HARNESS_BENCH] arrille active
[HARNESS_BENCH] n=1800 elapsed=15.000 fps=120.00 p95_ms=8.33
Quitting peacefully.
"""
MOD = """[ZDORPG] Global script loaded
[ZDORPG] Player script loaded
[ZDORPG_MSG]{"type":"StartSessionAck"}
"""
SPEECH = """[ZDORPG_MSG]{"type":"HarnessReceipt","responseTo":10,"data":{"npcId":"arrille","audio":true}}
[HARNESS_BENCH] voice_active=true
[ZDORPG_MSG]{"type":"HarnessReceipt","responseTo":18,"data":{"npcId":"arrille","audio":true}}
[HARNESS_BENCH] voice_active=true
"""


class Bench(unittest.TestCase):
    def test_controlled_runs(self):
        with tempfile.TemporaryDirectory() as loc:
            path = Path(loc) / "openmw.log"
            for mode, extra in [("baseline", ""), ("idle", MOD), ("speech", MOD + SPEECH)]:
                path.write_text(LOG + extra)
                self.assertIn("fps=120.0", verify(mode, path))

    def test_false_success(self):
        complete = LOG + MOD + SPEECH
        with tempfile.TemporaryDirectory() as loc:
            path = Path(loc) / "openmw.log"
            for old, new in [
                ('"arrille"', '"guard"'), ("1280x800", "1512x982"), ("D3D12", "llvmpipe"),
                ("voice_active=true", ""), ("1800", "800"), ("audio\":true", "audio\":false"),
                ('"responseTo":18', '"responseTo":10'), ("Quitting peacefully.", " E] crash"),
            ]:
                path.write_text(complete.replace(old, new))
                with self.assertRaises(ValueError):
                    verify("speech", path)


if __name__ == "__main__":
    unittest.main()
