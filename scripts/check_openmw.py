"""Check whether the Harness patch applies to an OpenMW checkout without building it."""

import argparse
from dataclasses import dataclass
from pathlib import Path
import re
import subprocess
import sys


PATCH = Path(__file__).resolve().parents[1] / "engine" / "openmw-0.52.patch"
PINNED_VERSION = "0.52.0"
PINNED_REVISION = "6624b6b9355a58d3f6f79a629c9694d904dc1b3c"
PINNED_VCPKG = "2026-11-05"


def git(root, *args):
    result = subprocess.run(
        ["git", "--no-optional-locks", "-C", str(root), *args],
        capture_output=True, encoding="utf-8", errors="replace", timeout=60,
    )
    if result.returncode:
        raise ValueError(f"git {args[0]} failed: {result.stderr.strip()}")
    return result.stdout.strip()


def revision(root):
    # Running git apply in a subdirectory can silently skip paths outside it.
    if not root.samefile(git(root, "rev-parse", "--show-toplevel")):
        raise ValueError("Pass the root of a separate OpenMW checkout")
    if git(root, "status", "--porcelain", "--untracked-files=no"):
        raise ValueError("OpenMW checkout has tracked changes; use a clean checkout")
    return git(root, "rev-parse", "--verify", "HEAD")


def one(pattern, text, key):
    values = re.findall(pattern, text, flags=re.MULTILINE)
    if len(values) != 1:
        raise ValueError(f"Expected one literal assignment for {key}")
    return values[0]


@dataclass(frozen=True)
class Metadata:
    version: str
    revision: str
    lua_api: str
    vcpkg: str

    def check_pins(self):
        for label, value, expected in (
            ("OpenMW", self.version, PINNED_VERSION),
            ("HEAD", self.revision, PINNED_REVISION),
            ("VCPKG_TAG", self.vcpkg, PINNED_VCPKG),
        ):
            if value != expected:
                raise ValueError(f"{label}: expected {expected}, found {value}")


def metadata(root):
    head = revision(root)
    cmake = (root / "CMakeLists.txt").read_text(encoding="utf-8")
    deps = (root / "CI" / "deps_versions.msvc.sh").read_text(encoding="utf-8")

    def setting(key):
        pattern = rf'^[ \t]*(?i:set)\s*\(\s*{key}\s+("[0-9]+"|[0-9]+)\s*\)'
        return one(pattern, cmake, key).strip('"')

    version = ".".join(setting("OPENMW_VERSION_" + part) for part in ("MAJOR", "MINOR", "RELEASE"))
    # Parse the manifest as data. Never source scripts from an upstream checkout.
    tag = one(r'''^[ \t]*VCPKG_TAG=(["']?[A-Za-z0-9._+-]+["']?)[ \t]*(?:#.*)?$''', deps, "VCPKG_TAG")
    if tag.startswith(("'", '"')) and tag.endswith(tag[0]):
        tag = tag[1:-1]
    if not re.fullmatch(r"[A-Za-z0-9._+-]+", tag):
        raise ValueError("Malformed VCPKG_TAG")
    return Metadata(version, head, setting("OPENMW_LUA_API_REVISION"), tag)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path, help="root of a clean OpenMW Git checkout")
    parser.add_argument("--pinned", action="store_true", help="require the pinned release, commit and MSVC dependencies")
    args = parser.parse_args(argv)
    try:
        info = metadata(args.checkout)
        print(f"OpenMW {info.version} HEAD={info.revision} LuaAPI={info.lua_api} VCPKG_TAG={info.vcpkg}", flush=True)
        if args.pinned:
            info.check_pins()
        git(args.checkout, "apply", "--check", str(PATCH))
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        print(f"OpenMW patch check failed: {error}", file=sys.stderr)
        return 1
    print(f"{PATCH.name} applies cleanly. Compilation and runtime were not tested.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
