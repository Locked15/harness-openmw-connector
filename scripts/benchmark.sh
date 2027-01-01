#!/bin/sh
# Launch only a disposable test scene. The benchmark script quits after sampling.
set -eu
umask 077
case "${1:-}" in
  baseline|idle|speech) mode="$1" ;;
  *) echo "Usage: sh scripts/benchmark.sh baseline|idle|speech" >&2; exit 2 ;;
esac
repo=$(cd "$(dirname "$0")/.." && pwd)
root="$HOME/Applications/HarnessLab"
cx=/Applications/CrossOver.app/Contents/SharedSupport/CrossOver
b="$root/Bottle"
test -d "$b" && test ! -L "$root" && test ! -L "$b" && test -s "$root/bottle.uuid" || exit 1
export TMPDIR="$root/Temp/"
test "$("$cx/bin/cxbottle" --bottle "$b" --get-uuid)" = "$(cat "$root/bottle.uuid")"
cd "$b/drive_c"
test -f GameData/Morrowind.esm
test -f GameData/Morrowind.bsa
test -f OpenMW52/openmw.exe
id="Bench-$mode-$(date +%Y%m%d-%H%M%S)"
mkdir "$id"
printf 'Benchmark %s, log Temp/%s.log\n' "$id" "$id" >> "$root/manifest.txt"
cp -R "$repo/tests/openmw/." "$id/"
cp "$repo/profiles/settings.cfg" "$id/"
{
    printf 'user-data="C:\\%s"\n' "$id"
    echo 'data="../GameData"'
    echo 'data-local="."'
    echo 'content=Morrowind.esm'
    echo 'fallback-archive=Morrowind.bsa'
    for dlc in Tribunal Bloodmoon; do
        test -f "GameData/$dlc.esm" && test -f "GameData/$dlc.bsa" || exit 1
        echo "content=$dlc.esm"
        echo "fallback-archive=$dlc.bsa"
    done
    if [ "$mode" != baseline ]; then
        mkdir "$id/Zdo52"
        cp -R "$repo/openmw/zdorpgai/." "$id/Zdo52/"
        cp -R Zdo52/Sound "$id/Zdo52/"
        printf 'session:bench-%s\n' "$id" > "$id/Zdo52/zdorpgai_to_mod.txt"
        echo 'data="./Zdo52"'
        echo 'content=zdorpgai.omwscripts'
    fi
    echo 'content=bench.omwscripts'
} > "$id/openmw.cfg"
export CX_GRAPHICS_BACKEND=d3dmetal GALLIUM_DRIVER=d3d12 WGL_DISABLE_ERROR_DIALOGS=1 MESA_SHADER_CACHE_DIR='C:\ShaderCache52'
unset OPENMW_DECOMPRESS_TEXTURES
if [ "$mode" = speech ]; then
    test -x "$repo/target/debug/harness"
    python3 "$repo/scripts/bench_client.py" "$PWD/$id" > "$root/Temp/$id-client.log" 2>&1 &
    client=$!
fi
cd OpenMW52
echo "$id"
"$cx/bin/wine" --bottle "$b" --no-gui --dll 'opengl32=n' --workdir 'C:\OpenMW52' 'C:\OpenMW52\openmw.exe' --replace config --config "C:\\$id" --no-grab --skip-menu --start "Seyda Neen, Arrille's Tradehouse" > "$root/Temp/$id.log" 2>&1
if [ "$mode" = speech ]; then
    wait "$client" || { cat "$root/Temp/$id-client.log"; exit 1; }
    cat "$root/Temp/$id-client.log"
fi
python3 "$repo/scripts/verify_bench.py" "$mode" "$b/drive_c/$id/openmw.log"
