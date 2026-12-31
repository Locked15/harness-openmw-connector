#!/bin/sh
# One disposable dialogue acceptance run in the provisioned CrossOver lab.
set -eu
umask 077
usage() {
    echo 'Usage: sh scripts/travel_lab.sh <artifact-directory> [--live <profile.toml> | --travel cancel|poor | --world take|throw|strike | --escort | --free barter|pickup]' >&2
    exit 2
}
repo=$(cd "$(dirname "$0")/.." && pwd -P)
mode=travel
scenario=travel
if [ "${2:-}" = --travel ]; then
    test "$#" -eq 3 || usage
    case "$3" in cancel|poor) scenario=$3 ;; *) usage ;; esac
    set -- "$1"
elif [ "${2:-}" = --free ]; then
    test "$#" -eq 3 || usage
    case "$3" in barter|pickup) mode=$3 ;; *) usage ;; esac
    set -- "$1"
elif [ "${2:-}" = --escort ]; then
    test "$#" -eq 2 || usage
    mode=escort
    set -- "$1"
elif [ "${2:-}" = --world ]; then
    test "$#" -eq 3 || usage
    case "$3" in take|throw|strike) mode=$3 ;; *) usage ;; esac
    set -- "$1"
fi
case $# in
    1) profile="$repo/profiles/offline.toml"; live=no ;;
    3)
        test "$2" = --live || usage
        profile=$(cd "$(dirname "$3")" && pwd -P)/$(basename "$3")
        live=yes ;;
    *) usage ;;
esac
test -d "$1" || usage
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
id="Bench-travel-$stamp"
game="Travel-$stamp"
log="$root/Temp/$id.log"
client_log="$root/Temp/$id-client.log"
for path in "$id" "$game" "$log" "$client_log" OpenMW52/Harness OpenMW52/openmw-test.exe; do
    test ! -e "$path" && test ! -L "$path" || { echo "Path already exists: $path" >&2; exit 1; }
done
mkdir "$id"
printf 'Travel profile Bottle/drive_c/%s\n' "$id" >> "$root/manifest.txt"
mkdir "$game"
printf 'Travel runtime Bottle/drive_c/%s, SHA256 %s, logs Temp/%s.log Temp/%s-client.log\n' \
    "$game" "$digest" "$id" "$id" >> "$root/manifest.txt"
cp -R OpenMW52/. "$game/"
cp "$artifact/openmw-test.exe" "$game/"
printf '%s  %s/openmw-test.exe\n' "$digest" "$game" | shasum -a 256 -c -
mkdir "$game/Harness" "$id/scripts"
printf 'rewrite\n' > "$game/Harness/mode.txt"
cp "$repo/profiles/settings.cfg" "$id/"
if [ "$mode" = barter ] || [ "$mode" = pickup ]; then
    fixture=free
    start="Seyda Neen, Arrille's Tradehouse"
    if [ "$mode" = pickup ]; then start='Seyda Neen'; fi
elif [ "$mode" = travel ] || [ "$mode" = escort ]; then
    start='Seyda Neen'
    fixture="$mode"
    if [ "$mode" = escort ]; then
        cp "$repo/tests/escort/requests.txt" "$game/Harness/escort-test.txt"
    fi
else
    start='Balmora, Meldor: Armorer'
    fixture=world
    printf '%s\n' "$mode" > "$game/Harness/world-mode.txt"
fi
cp "$repo/tests/$fixture/harness-$fixture-test.omwscripts" "$id/"
cp -R "$repo/tests/$fixture/scripts/harness_$fixture" "$id/scripts/"
if [ "$fixture" = travel ]; then
    printf "return '%s'\n" "$scenario" > "$id/scripts/harness_travel/mode.lua"
    printf '%s\n' "$scenario" > "$game/Harness/travel-test.txt"
fi
if [ "$fixture" = free ]; then
    printf "return '%s'\n" "$mode" > "$id/scripts/harness_free/mode.lua"
    "$repo/target/debug/harness" prepare "$id/Zdo"
    cp -R "$repo/openmw/zdorpgai/." "$id/Zdo/"
    python3 -B - "$id/Zdo/scripts/zdorpgai" "$repo/tests/free/fixture.lua" <<'STAGE'
from pathlib import Path
import sys
folder=Path(sys.argv[1])
p=folder/'free.lua'
p.write_text(p.read_text().removesuffix('return editor\n')+Path(sys.argv[2]).read_text())
p=folder/'player.lua'
p.write_text(p.read_text().replace('        HarnessBarter = openBarter,','        FreeTest = free.test,\n        HarnessBarter = openBarter,'))
STAGE
    touch "$id/openmw.log" "$game/Harness/test-purchase.flag"
fi
if [ "$fixture" = world ]; then
    printf "return '%s'\n" "$mode" > "$id/scripts/harness_world/mode.lua"
fi
{
    printf 'user-data="C:\\%s"\n' "$id"
    echo 'data="../GameData"'
    echo 'data-local="."'
    if [ "$fixture" = free ]; then echo 'data="./Zdo"'; fi
    echo 'content=Morrowind.esm'
    echo 'fallback-archive=Morrowind.bsa'
    for dlc in Tribunal Bloodmoon; do
        test -f "GameData/$dlc.esm" && test -f "GameData/$dlc.bsa" || exit 1
        echo "content=$dlc.esm"
        echo "fallback-archive=$dlc.bsa"
    done
    if [ "$fixture" = free ]; then echo 'content=zdorpgai.omwscripts'; fi
    echo "content=harness-$fixture-test.omwscripts"
} > "$id/openmw.cfg"

client=
stop_client() {
    if [ -n "$client" ]; then
        kill -INT "$client" 2>/dev/null || :
        attempts=0
        while kill -0 "$client" 2>/dev/null && [ "$attempts" -lt 20 ]; do
            attempts=$((attempts+1))
            sleep 0.1
        done
        if [ "$attempts" -ge 20 ]; then kill -TERM "$client" 2>/dev/null || :; fi
        wait "$client" 2>/dev/null || :
        client=
    fi
}
trap stop_client EXIT
trap 'exit 130' INT HUP TERM
echo "$id"
cd "$game"
set -- dialogue "$PWD/Harness" "$profile"
if [ "$fixture" = free ]; then set -- run "$drive/$id/Zdo" "$drive/$id/openmw.log" "$profile" "--dialogue-dir=$PWD/Harness"; fi
if [ "$live" = yes ]; then set -- "$@" --live --limit=8; fi
"$repo/target/debug/harness" "$@" > "$client_log" 2>&1 &
client=$!
attempts=0
until grep -Fq 'Dialogue ready.' "$client_log"; do
    if ! kill -0 "$client" 2>/dev/null || [ "$attempts" -ge 100 ]; then
        echo "Dialogue client not ready. Check $client_log" >&2
        exit 1
    fi
    attempts=$((attempts+1))
    sleep 0.1
done

export CX_GRAPHICS_BACKEND=d3dmetal GALLIUM_DRIVER=d3d12 WGL_DISABLE_ERROR_DIALOGS=1 MESA_SHADER_CACHE_DIR='C:\ShaderCache52'
unset OPENMW_DECOMPRESS_TEXTURES
rc=0
"$cx/bin/wine" --bottle "$b" --no-gui --dll 'opengl32=n' --workdir "C:\\$game" \
    "C:\\$game\\openmw-test.exe" --replace config --config "C:\\$id" --no-grab \
    --skip-menu --start "$start" > "$log" 2>&1 || rc=$?
kill -0 "$client" 2>/dev/null || { echo 'Dialogue client exited early' >&2; rc=1; }
stop_client
if [ "$fixture" = travel ]; then
    python3 "$repo/scripts/check_travel.py" "$drive/$id/openmw.log" --case "$scenario"
elif [ "$fixture" = free ]; then
    python3 -B "$repo/scripts/check_free.py" "$drive/$id/openmw.log" "$mode"
elif [ "$fixture" = escort ]; then
    python3 -B "$repo/scripts/check_escort.py" "$drive/$id/openmw.log"
else
    python3 "$repo/scripts/check_world.py" "$drive/$id/openmw.log" "$mode" "$PWD/Harness/world-result.txt"
fi
exit "$rc"
