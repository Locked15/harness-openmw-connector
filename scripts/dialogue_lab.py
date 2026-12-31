"""Play the production OpenMW dialogue build in an isolated CrossOver profile."""
import argparse
import fcntl
import hashlib
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
LAB = Path.home() / "Applications/HarnessLab"
CX = Path("/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin")


def options(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("artifact", type=Path, help="Extracted CI artifact containing SHA256SUMS")
    parser.add_argument("--mode", choices=("full", "rewrite", "basic"), default="full")
    parser.add_argument("--live", type=Path, metavar="PROFILE", help="Explicitly enable live chat")
    parser.add_argument("--ui", choices=("ru", "en"), help="Default: match dialogue language")
    parser.add_argument("--in-world", action="store_true", help="Enable H and the Lua bridge in a dedicated profile")
    parser.add_argument("--world", help="Opt into private SQLite text history for this world (--in-world)")
    parser.add_argument("--en", action="store_true", help="Use English dialogue")
    parser.add_argument("--start", metavar="CELL", help="Skip the menu and start a new game here")
    args = parser.parse_args(argv)
    if args.world is not None and (not args.in_world or not re.fullmatch(r"[a-zA-Z0-9_-]{1,64}", args.world)):
        parser.error("--world requires --in-world and a simple world identifier")
    return args


def plain(path, directory=False):
    if path.is_symlink() or not (path.is_dir() if directory else path.is_file()):
        raise RuntimeError(f"Missing or unsafe path: {path}")
    if not directory and path.stat().st_nlink != 1:
        raise RuntimeError(f"Hard link refused: {path}")
    return path


def checked_path(path, directory=False):
    path = path.expanduser().absolute()
    for parent in path.parents:
        plain(parent, directory=True)
    return plain(path, directory)


def check_tree(folder):
    plain(folder, directory=True)
    for child in folder.iterdir():
        if child.is_dir() and not child.is_symlink():
            check_tree(child)
        else:
            plain(child)


def sha256(path):
    digest = hashlib.sha256()
    with plain(path).open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def verify(artifact):
    manifest = plain(artifact / "SHA256SUMS").read_text(encoding="ascii")
    hashes = {}
    for line in manifest.splitlines():
        match = re.fullmatch(r"([a-fA-F0-9]{64})  ([a-zA-Z0-9][a-zA-Z0-9._-]*)", line)
        if not match:
            raise RuntimeError("Invalid artifact checksum entry")
        digest, name = match.groups()
        if name.casefold() in hashes or sha256(artifact / name) != digest.lower():
            raise RuntimeError(f"Duplicate or invalid artifact member: {name}")
        hashes[name.casefold()] = digest.lower()
    digest = hashes.get("openmw.exe")
    if not digest or digest == hashes.get("openmw-test.exe"):
        raise RuntimeError("Expected distinct production openmw.exe in SHA256SUMS")
    return digest


def append_manifest(line):
    manifest = LAB / "manifest.txt"
    if manifest.exists() or manifest.is_symlink():
        plain(manifest)
    with manifest.open("a", encoding="utf-8") as log:
        log.write(line + "\n")


def game_config(profile_name, data):
    lines = [f'user-data="C:\\{profile_name}"', 'data="../GameData"', 'data-local="."']
    template = plain(ROOT / "profiles/openmw-goty.cfg").read_text(encoding="utf-8")
    for line in template.splitlines():
        if re.fullmatch(r"(content|fallback-archive)=(Morrowind|Tribunal|Bloodmoon)\.(esm|bsa)", line):
            plain(data / line.split("=", 1)[1])
            lines.append(line)
    if len(set(lines)) != 9:
        raise RuntimeError("Incomplete GOTY configuration")
    return "\n".join(lines) + "\n"


def prepare(drive, artifact, digest, in_world=False):
    game = drive / f"Dialogue-{digest[:12]}"
    profile = drive / f"Profile-{game.name}"
    if in_world:
        profile = drive / f"World-{game.name}"
    source = drive / "OpenMW52"
    config = game_config(profile.name, drive / "GameData")
    if in_world:
        config += 'data="./Zdo"\ncontent=zdorpgai.omwscripts\ncontent=harness-follow.omwscripts\n'
    for folder in (game, profile):
        if folder.is_symlink() or folder.exists():
            check_tree(folder)
            marker = plain(folder / ".harness-sha256")
            if marker.read_text(encoding="ascii").strip() != digest:
                raise RuntimeError(f"Unmanaged directory or build collision: {folder}")
    if not game.exists():
        check_tree(source)
        plain(source / "openmw.exe")
        with tempfile.TemporaryDirectory(dir=drive) as tmp:
            stage = Path(tmp) / game.name
            ignore = shutil.ignore_patterns("openmw.exe", "openmw-test.exe", "Harness", ".harness-sha256")
            shutil.copytree(source, stage, ignore=ignore)
            shutil.copyfile(plain(artifact / "openmw.exe"), stage / "openmw.exe")
            if sha256(stage / "openmw.exe") != digest:
                raise RuntimeError("Copied executable checksum mismatch")
            (stage / "Harness").mkdir()
            (stage / ".harness-sha256").write_text(digest, encoding="ascii")
            append_manifest(f"Dialogue runtime Bottle/drive_c/{game.name} SHA256 {digest}")
            stage.rename(game)
    if sha256(game / "openmw.exe") != digest or (game / "openmw-test.exe").exists():
        raise RuntimeError("Unexpected executable in dialogue runtime")
    plain(game / "Harness", directory=True)
    if not profile.exists():
        with tempfile.TemporaryDirectory(dir=drive) as tmp:
            stage = Path(tmp) / profile.name
            stage.mkdir()
            (stage / ".harness-sha256").write_text(digest, encoding="ascii")
            (stage / "openmw.cfg").write_text(config, encoding="utf-8")
            shutil.copyfile(plain(ROOT / "profiles/settings.cfg"), stage / "settings.cfg")
            (stage / "ShaderCache").mkdir()
            if in_world:
                mod = stage / "Zdo"
                source_mod = ROOT / "openmw/zdorpgai"
                check_tree(source_mod)
                subprocess.run([ROOT / "target/debug/harness", "prepare", mod], check=True)
                shutil.copytree(source_mod, mod, dirs_exist_ok=True)
            append_manifest(f"Dialogue profile and saves Bottle/drive_c/{profile.name}")
            stage.rename(profile)
    if plain(profile / "openmw.cfg").read_text(encoding="utf-8") != config:
        raise RuntimeError("Unexpected dialogue profile configuration")
    return game, profile


def stop_client(client):
    if client.poll() is not None:
        return
    client.send_signal(signal.SIGINT)
    try:
        client.wait(timeout=5)
    except subprocess.TimeoutExpired:
        client.terminate()
        client.wait(timeout=5)


def launch(args, artifact, digest, dialogue_profile, env):
    bottle = LAB / "Bottle"
    drive = bottle / "drive_c"
    subprocess.run(["cargo", "build", "--locked", "--features", "dev-cli"], cwd=ROOT, check=True)
    game, profile = prepare(drive, artifact, digest, args.in_world)
    ipc = game / "Harness"
    # Also detect a game left running after an interrupted launcher.
    for path in (game / "openmw.exe", profile / "openmw.log", ipc / ".harness-dialogue.lock"):
        if path.exists() and subprocess.run(
            ["/usr/sbin/lsof", "-t", path], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
        ).returncode == 0:
            raise RuntimeError("Close the previous instance of this dialogue build first.")
    client_cmd = [ROOT / "target/debug/harness", "dialogue", ipc, dialogue_profile]
    if args.in_world:
        (profile / "openmw.log").touch(exist_ok=True)
        client_cmd = [ROOT / "target/debug/harness", "run", profile / "Zdo",
                      profile / "openmw.log", dialogue_profile, "--allow-follow", f"--dialogue-dir={ipc}"]
    if args.world:
        client_cmd.append(f"--world={args.world}")
    if args.live:
        client_cmd.append("--live")
    if args.ui:
        client_cmd.append(f"--ui={args.ui}")
    if args.en:
        client_cmd.append("--en")
    win_game = f"C:\\{game.name}"
    win_profile = f"C:\\{profile.name}"
    game_cmd = [CX / "wine", "--bottle", bottle, "--no-gui", "--dll", "opengl32=n",
                "--workdir", win_game, win_game + "\\openmw.exe", "--replace", "config",
                "--config", win_profile, "--no-grab"]
    if args.start:
        game_cmd.extend(["--skip-menu", "--start", args.start])
    env.update(CX_GRAPHICS_BACKEND="d3dmetal", GALLIUM_DRIVER="d3d12",
               WGL_DISABLE_ERROR_DIALOGS="1", MESA_SHADER_CACHE_DIR=win_profile + "\\ShaderCache")
    env.pop("OPENMW_DECOMPRESS_TEXTURES", None)
    (ipc / "mode.txt").write_text(args.mode + "\n", encoding="ascii")
    client_log = profile / "dialogue-client.log"
    print(f"Profile: {profile}\nClient log: {client_log}", flush=True)
    with client_log.open("wb") as out, (profile / "dialogue-game.log").open("wb") as game_log:
        client = subprocess.Popen(client_cmd, cwd=ROOT if args.world else game, stdin=subprocess.DEVNULL, stdout=out,
                                  stderr=subprocess.STDOUT, start_new_session=True)
        try:
            end = time.monotonic() + 10
            while b"Dialogue ready." not in client_log.read_bytes():
                if client.poll() is not None or time.monotonic() >= end:
                    raise RuntimeError("Dialogue client did not start. Check its log.")
                time.sleep(0.1)
            ui = plain(ipc / "ui.txt").read_text(encoding="utf-8").splitlines()
            if client.poll() is not None or len(ui) < 16 or not all(ui[:16]):
                raise RuntimeError("Dialogue client failed to prepare the UI")
            process = subprocess.Popen(game_cmd, cwd=game, env=env, stdin=subprocess.DEVNULL,
                                       stdout=game_log, stderr=subprocess.STDOUT, start_new_session=True)
            result = process.wait()
            if client.poll() is not None:
                raise RuntimeError("Dialogue client exited early. Check its log.")
            return result
        finally:
            stop_client(client)


def start(args):
    if sys.platform != "darwin":
        raise RuntimeError("This launcher requires the isolated macOS lab.")
    artifact = checked_path(args.artifact, directory=True)
    digest = verify(artifact)
    profile = checked_path(args.live or ROOT / "profiles/offline.toml")
    bottle = LAB / "Bottle"
    checked_path(LAB, directory=True)
    for folder in (LAB / "Temp", bottle, bottle / "drive_c", bottle / "drive_c/GameData"):
        plain(folder, directory=True)
    env = dict(os.environ, TMPDIR=str(LAB / "Temp") + "/")
    expected = plain(LAB / "bottle.uuid").read_text(encoding="ascii").strip()
    actual = subprocess.run([CX / "cxbottle", "--bottle", bottle, "--get-uuid"],
                            env=env, capture_output=True, text=True, check=True).stdout.strip()
    if not expected or actual != expected:
        raise RuntimeError("Unexpected bottle UUID")
    lock_path = LAB / f".dialogue-{digest[:12]}.lock"
    if lock_path.exists() or lock_path.is_symlink():
        plain(lock_path)
    else:
        append_manifest(f"Dialogue lock {lock_path.name}")
    with lock_path.open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as e:
            raise RuntimeError("This build is already running") from e
        return launch(args, artifact, digest, profile, env)


if __name__ == "__main__":
    os.umask(0o077)
    if sys.platform == "darwin":
        # A terminal closing should unwind the same client-only cleanup as Ctrl+C.
        signal.signal(signal.SIGHUP, signal.default_int_handler)
        signal.signal(signal.SIGTERM, signal.default_int_handler)
    try:
        sys.exit(start(options()))
    except KeyboardInterrupt:
        sys.exit("Client stopped. Close the game normally if it is still running.")
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
