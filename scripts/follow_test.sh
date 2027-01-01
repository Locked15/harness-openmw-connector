#!/bin/sh
# Use only the dedicated bottle and a fresh, disposable player profile.
set -eu
umask 077
actor=fargoth
if [ "$#" -eq 1 ] && [ "$1" = --eldafire ]; then
    actor=eldafire
elif [ "$#" -ne 0 ]; then
    echo 'Usage: sh scripts/follow_test.sh [--eldafire]' >&2
    exit 2
fi
repo=$(cd "$(dirname "$0")/.." && pwd -P)
root="$HOME/Applications/HarnessLab"
cx=/Applications/CrossOver.app/Contents/SharedSupport/CrossOver
b="$root/Bottle"
for path in "$root" "$b" "$root/Temp" "$b/drive_c" "$b/drive_c/GameData" "$b/drive_c/OpenMW52"; do
    test -d "$path" && test ! -L "$path" || exit 1
done
test -s "$root/bottle.uuid" && test ! -L "$root/manifest.txt" || exit 1
export TMPDIR="$root/Temp/"
uuid=$(cat "$root/bottle.uuid")
test -n "$uuid" && test "$("$cx/bin/cxbottle" --bottle "$b" --get-uuid)" = "$uuid" || {
    echo 'Unexpected bottle UUID' >&2
    exit 1
}
cd "$repo"
cargo build --offline --locked --features dev-cli --bin harness
cd "$b/drive_c"
for file in OpenMW52/openmw.exe GameData/Morrowind.esm GameData/Morrowind.bsa GameData/Tribunal.esm GameData/Tribunal.bsa GameData/Bloodmoon.esm GameData/Bloodmoon.bsa; do
    test -f "$file" || { echo "Missing $file" >&2; exit 1; }
done
id="Bench-follow-$(date +%Y%m%d-%H%M%S)"
bench="$PWD/$id"
mkdir "$bench"
printf 'Follow Bottle/drive_c/%s, log Temp/%s.log\n' "$id" "$id" >> "$root/manifest.txt"
"$repo/target/debug/harness" prepare "$bench/Zdo52"
cp -R "$repo/openmw/zdorpgai/." "$bench/Zdo52/"
mkdir -p "$bench/scripts/harness"
cp "$repo/tests/observe_follow.lua" "$repo/tests/stage_follow.lua" "$bench/scripts/harness/"
printf "return '%s'\n" "$actor" > "$bench/scripts/harness/trial_actor.lua"
# A PLAYER timer runs even when a menu pauses the world.
cat > "$bench/scripts/harness/quit.lua" <<'LUA'
local core = require('openmw.core')
local self = require('openmw.self')
local types = require('openmw.types')
local deadline, staged
return {engineHandlers={onUpdate=function()
    if not staged then
        types.NPC.stats.skills.speechcraft(self).base = 55
        staged = true
    end
end, onFrame=function()
    deadline = deadline or core.getRealTime() + 30
    if core.getRealTime() >= deadline then core.quit() end
end}}
LUA
cat > "$bench/bench.omwscripts" <<'EOF'
PLAYER: scripts/harness/quit.lua
NPC: scripts/harness/observe_follow.lua
GLOBAL: scripts/harness/stage_follow.lua
EOF
sed -e 's/^window mode = .*/window mode = 2/' -e 's/^vsync = .*/vsync mode = 0/' "$repo/profiles/settings.cfg" > "$bench/settings.cfg"
{
    printf 'user-data="C:\\%s"\n' "$id"
    echo 'data="../GameData"'
    echo 'data-local="."'
    echo 'data="./Zdo52"'
    for name in Morrowind Tribunal Bloodmoon; do
        echo "content=$name.esm"
        echo "fallback-archive=$name.bsa"
    done
    echo 'content=zdorpgai.omwscripts'
    echo 'content=harness-follow.omwscripts'
    echo 'content=bench.omwscripts'
} > "$bench/openmw.cfg"

export CX_GRAPHICS_BACKEND=d3dmetal GALLIUM_DRIVER=d3d12 WGL_DISABLE_ERROR_DIALOGS=1 MESA_SHADER_CACHE_DIR='C:\ShaderCache52'
unset OPENMW_DECOMPRESS_TEXTURES
cd OpenMW52
echo "$id"
python3 -B - "$bench" "$repo/scripts" "$root/Temp/$id.log" "$actor" \
    "$cx/bin/wine" --bottle "$b" --no-gui --dll 'opengl32=n' --workdir 'C:\OpenMW52' \
    'C:\OpenMW52\openmw.exe' --replace config --config "C:\\$id" --no-grab --skip-menu --start 'Seyda Neen' <<'PY'
from pathlib import Path
import re
import subprocess
import sys

bench = Path(sys.argv[1])
sys.path.insert(0, sys.argv[2])
import check_follow

# check_follow owns the Rust process and sends /quit in its finally block.
actor = sys.argv[4]
with Path(sys.argv[3]).open("x") as output:
    game = subprocess.Popen(sys.argv[5:], stdout=output, stderr=subprocess.STDOUT)
    try:
        client = subprocess.run([sys.executable, "-B", check_follow.__file__, str(bench), actor],
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        print(client.stdout, end="")
        if client.returncode:
            sys.exit("Follow client failed")
        expected = ["no_request", "distrust"] if actor == "eldafire" else ["no_request"]
        if re.findall(r"^action=Follow refused=(\w+)$", client.stdout, re.M) != expected:
            sys.exit("Wrong response to an unsupported invitation")
        if re.findall(r"^action=(\w+) confirmed=(\w+)$", client.stdout, re.M) != [
            ("Follow", "true"), ("Stop", "true")
        ]:
            sys.exit("Missing or repeated Rust confirmation")
        if game.wait(timeout=45):
            sys.exit("OpenMW failed")
    finally:
        if game.poll() is None:
            game.terminate()
            game.wait(timeout=5)

log = bench / "openmw.log"
records = list(check_follow.results(log))
if len(records) != 2 or records[0]["data"]["sessionId"] != records[1]["data"]["sessionId"]:
    sys.exit("Missing, repeated or cross-session action receipts")

# Corroborate both receipts with a different NPC script reading the actual AI.
text = log.read_text(encoding="utf-8", errors="replace")
if not re.search(r"\[FOLLOW_SETUP\] disposition=(?:[89][0-9]|100)\b", text):
    sys.exit("The favorable disposition fixture was not established")
samples = re.findall(r"\[FOLLOW_TEST\] (\w+) moved=([0-9.]+)", text)
modes = []
peak = 0.0
for mode, meters in samples:
    if not modes or modes[-1] != mode:
        modes.append(mode)
    if mode == "Follow":
        peak = max(peak, float(meters))
restored = check_follow.check_stop(records[1]["data"])
if modes != [restored, "Follow", restored] or peak <= 0.1:
    sys.exit(f"Independent {actor} observation failed: {modes} peak={peak:.3f}m")
post = re.findall(r"\[FOLLOW_POST\] mode=(\w+) elapsed=([0-9.]+) moved=([0-9.]+)", text)
if not any(mode == restored and float(elapsed) >= 0.4 for mode, elapsed, _ in post):
    sys.exit("Missing independent post-Follow observation")
print(f"{actor.title()}: {' -> '.join(modes)}, peak displacement {peak:.3f}m")
PY
