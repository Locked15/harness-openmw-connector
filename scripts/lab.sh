#!/bin/sh
# Operate only on an existing, privately provisioned lab.
set -eu
umask 077
root="$HOME/Applications/HarnessLab"
cx=/Applications/CrossOver.app/Contents/SharedSupport/CrossOver
b="$root/Bottle"
test -d "$b" && test ! -L "$root" && test ! -L "$b" && test -s "$root/bottle.uuid" || exit 1
export TMPDIR="$root/Temp/"
test "$("$cx/bin/cxbottle" --bottle "$b" --get-uuid)" = "$(cat "$root/bottle.uuid")"
case "${1:-}" in
  steam)
    exec "$cx/bin/wine" --bottle "$b" --no-gui --no-wait --workdir 'C:\Steam' 'C:\Steam\steam.exe'
    ;;
  game|arrille)
    if [ "$1" = arrille ]; then
        set -- --no-grab --skip-menu --start "Seyda Neen, Arrille's Tradehouse"
    else
        set --
    fi
    test ! -L "$b/drive_c" || exit 1
    cd "$b/drive_c"
    for path in GameData Profile52 Zdo52 Zdo52/Sound Zdo52/Sound/zdorpgai_mp3 OpenMW52; do
      test -d "$path" && test ! -L "$path" || exit 1
    done
    for file in GameData/Morrowind.esm GameData/Morrowind.bsa Profile52/openmw.cfg Zdo52/zdorpgai.omwscripts Zdo52/zdorpgai_to_mod.txt Zdo52/Sound/zdorpgai_mp3/voice_010.mp3 OpenMW52/openmw.exe; do
      test -f "$file" && test ! -L "$file" || { echo "Missing or unsafe $file" >&2; exit 1; }
    done
    # A renamed copy of the previous profile can still point back at its saves and IPC.
    cfg=Profile52/openmw.cfg
    grep -Fxq 'user-data="C:\Profile52"' "$cfg" &&
      grep -Fxq 'data-local="../Zdo52"' "$cfg" &&
      test "$(grep -Ec '^[[:space:]]*(config|user-data|data-local)[[:space:]]*=' "$cfg")" -eq 2 || {
        echo 'Unexpected Profile52 paths' >&2
        exit 1
      }
    export CX_GRAPHICS_BACKEND=d3dmetal GALLIUM_DRIVER=d3d12 WGL_DISABLE_ERROR_DIALOGS=1 MESA_SHADER_CACHE_DIR='C:\ShaderCache52'
    unset OPENMW_DECOMPRESS_TEXTURES
    cd OpenMW52
    exec "$cx/bin/wine" --bottle "$b" --no-gui --dll 'opengl32=n' --workdir 'C:\OpenMW52' 'C:\OpenMW52\openmw.exe' --replace config --config 'C:\Profile52' "$@"
    ;;
  *) echo 'Usage: sh scripts/lab.sh steam|game|arrille' >&2; exit 2 ;;
esac
