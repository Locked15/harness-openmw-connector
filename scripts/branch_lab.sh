#!/bin/sh
# Disposable offline test of one shared NPC memory across two save branches.
set -eu
umask 077
if [ "$#" -ne 1 ] || [ ! -d "$1" ]; then
    echo 'Usage: sh scripts/branch_lab.sh <artifact-directory>' >&2
    exit 2
fi
repo=$(cd "$(dirname "$0")/.." && pwd -P)
profile="$repo/profiles/offline.toml"
artifact=$(cd "$1" && pwd -P)
test -s "$profile" && test -x "$repo/target/debug/harness" || {
    echo 'Missing profile or target/debug/harness' >&2
    exit 1
}

# The Windows CI manifest has CRLF and uppercase hashes. Accept only plain
# files directly in the artifact directory and require the test executable.
digest=$(cd "$artifact" && python3 - <<'PY'
from pathlib import Path
import re
import subprocess
import sys

manifest = Path("SHA256SUMS")
if manifest.is_symlink() or not manifest.is_file():
    sys.exit("Missing SHA256SUMS")
checks = {}
for line in manifest.read_text(encoding="ascii").splitlines():
    match = re.fullmatch(r"([a-fA-F0-9]{64})  ([a-zA-Z0-9][a-zA-Z0-9._-]*)", line)
    if not match:
        sys.exit("Invalid checksum entry")
    value, name = match.groups()
    path = Path(name)
    if name in checks or path.is_symlink() or not path.is_file():
        sys.exit("Missing, duplicate or unsafe artifact member")
    checks[name] = value.lower()
if "openmw-test.exe" not in checks:
    sys.exit("Expected openmw-test.exe in SHA256SUMS")
normalized = "".join(f"{digest}  {name}\n" for name, digest in checks.items())
subprocess.run(["shasum", "-a", "256", "-c", "-"], text=True, input=normalized,
               stdout=sys.stderr, check=True)
print(checks["openmw-test.exe"])
PY
)

root="$HOME/Applications/HarnessLab"
cx=/Applications/CrossOver.app/Contents/SharedSupport/CrossOver
b="$root/Bottle"
drive="$b/drive_c"
for path in "$root" "$b" "$drive" "$root/Temp" "$drive/OpenMW52" "$drive/GameData"; do
    test -d "$path" && test ! -L "$path" || exit 1
done
test -s "$root/bottle.uuid" && test ! -L "$root/manifest.txt" || exit 1
export TMPDIR="$root/Temp/"
uuid=$(cat "$root/bottle.uuid")
test -n "$uuid" && test "$("$cx/bin/cxbottle" --bottle "$b" --get-uuid)" = "$uuid" || {
    echo 'Unexpected bottle UUID' >&2
    exit 1
}
cd "$drive"
for file in GameData/Morrowind.esm GameData/Morrowind.bsa OpenMW52/openmw.exe; do
    test -f "$file" || { echo "Missing $file" >&2; exit 1; }
done
stamp=$(date +%Y%m%d-%H%M%S)
id="Bench-branch-$stamp"
game="Branch-$stamp"
log="$root/Temp/$id.log"
client_log="$root/Temp/$id-client.log"
for path in "$id" "$game" "$log" "$client_log" OpenMW52/Harness OpenMW52/openmw-test.exe; do
    test ! -e "$path" && test ! -L "$path" || { echo "Path already exists: $path" >&2; exit 1; }
done
for suffix in sqlite lock sqlite-wal sqlite-shm sqlite-journal; do
    file="$repo/.local/worlds/$id.$suffix"
    test ! -e "$file" && test ! -L "$file" || exit 1
done
mkdir "$id"
printf 'Branch profile Bottle/drive_c/%s\n' "$id" >> "$root/manifest.txt"
mkdir "$game"
printf 'Branch runtime Bottle/drive_c/%s, SHA256 %s, logs Temp/%s.log Temp/%s-client.log\n' \
    "$game" "$digest" "$id" "$id" >> "$root/manifest.txt"
cp -R OpenMW52/. "$game/"
cp "$artifact/openmw-test.exe" "$game/"
printf '%s  %s/openmw-test.exe\n' "$digest" "$game" | shasum -a 256 -c -
mkdir "$game/Harness" "$id/scripts"
printf 'rewrite\n' > "$game/Harness/mode.txt"
cp "$repo/profiles/settings.cfg" "$id/"
printf 'Branch saves and private memory .local/worlds/%s.sqlite (.lock)\n' "$id" >> "$root/manifest.txt"
printf '%s\n' 'Мою лодку зовут Три луны.' > "$game/Harness/branch-test.txt"
"$repo/target/debug/harness" prepare "$id/Zdo"
cp -R "$repo/openmw/zdorpgai/." "$id/Zdo/"
cp "$repo/tests/branch/harness-branch-test.omwscripts" "$id/"
cp -R "$repo/tests/branch/scripts/harness_branch" "$id/scripts/"
printf 'wait' > "$id/branch-step.txt"
touch "$id/openmw.log"
{
    printf 'user-data="C:\\%s"\n' "$id"
    echo 'data="../GameData"'
    echo 'data-local="."'
    echo 'data="./Zdo"'
    echo 'content=Morrowind.esm'
    echo 'fallback-archive=Morrowind.bsa'
    for dlc in Tribunal Bloodmoon; do
        test -f "GameData/$dlc.esm" && test -f "GameData/$dlc.bsa" || exit 1
        echo "content=$dlc.esm"
        echo "fallback-archive=$dlc.bsa"
    done
    echo 'content=zdorpgai.omwscripts'
    echo "content=harness-branch-test.omwscripts"
} > "$id/openmw.cfg"

start="Seyda Neen, Arrille's Tradehouse"
echo "$id"
cd "$repo"
python3 -B tests/branch/check.py "$drive/$id" "$drive/$game/Harness" > "$client_log" 2>&1 &
driver=$!
cleanup() {
    if [ -n "$driver" ]; then
        kill -TERM "$driver" 2>/dev/null || :
        wait "$driver" 2>/dev/null || :
    fi
}
trap cleanup EXIT
trap 'exit 130' INT HUP TERM
attempts=0
until grep -Fq 'Branch client ready' "$client_log"; do
    if ! kill -0 "$driver" 2>/dev/null || [ "$attempts" -ge 120 ]; then
        echo "Client startup failed. See $client_log" >&2
        exit 1
    fi
    attempts=$((attempts+1))
    sleep 0.1
done
cd "$drive/$game"
export CX_GRAPHICS_BACKEND=d3dmetal GALLIUM_DRIVER=d3d12 WGL_DISABLE_ERROR_DIALOGS=1 MESA_SHADER_CACHE_DIR='C:\ShaderCache52'
unset OPENMW_DECOMPRESS_TEXTURES
rc=0
"$cx/bin/wine" --bottle "$b" --no-gui --dll 'opengl32=n' --workdir "C:\\$game" \
    "C:\\$game\\openmw-test.exe" --replace config --config "C:\\$id" --no-grab \
    --skip-menu --start "$start" > "$log" 2>&1 || rc=$?
wait "$driver" || rc=1
driver=
cat "$client_log"
exit "$rc"
