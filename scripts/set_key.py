"""Store a named LiteLLM key from a local TTY. Never take secrets in argv."""
from getpass import GetPassWarning, getpass
import os
from pathlib import Path
import re
import sys
import warnings


def save(base, name, value):
    if not re.fullmatch(r"[a-zA-Z0-9_-]+", name):
        raise ValueError("Invalid key name")
    if not value or len(value)>4096 or not value.isascii() or any(not 33 <= ord(c) <= 126 for c in value):
        raise ValueError("Expected a single non-empty token")
    if any(p.is_symlink() for p in (base, *base.parents)):
        raise PermissionError("Expected a path without symbolic links")
    base.mkdir(mode=0o700, parents=True, exist_ok=True)
    if base.is_symlink() or base.stat().st_uid != os.getuid() or base.stat().st_mode & 0o077:
        raise PermissionError("Expected a private key directory (0700)")
    with os.fdopen(os.open(base / name, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "w") as f:
        f.write(value)


if __name__ == "__main__":
    if os.name != "posix" or len(sys.argv) != 2 or not sys.stdin.isatty():
        sys.exit("Usage on macOS/Linux in a terminal: python3 scripts/set_key.py <name>")
    warnings.simplefilter("error", GetPassWarning)
    os.umask(0o077)
    directory = Path.home() / ".config/project-harness/keys"
    try:
        save(directory, sys.argv[1], getpass("LiteLLM key (hidden): "))
    except FileExistsError:
        sys.exit("Key already exists. Use a new name and update key_file.")
    except (OSError, ValueError, GetPassWarning):
        sys.exit("Cannot store key. Check name, directory permissions and terminal.")
    print("Key stored. No network request made.")
