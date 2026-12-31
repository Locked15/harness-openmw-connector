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
    cd "$b/drive_c"
    for file in GameData/Morrowind.esm GameData/Morrowind.bsa Profile/openmw.cfg Zdo/zdorpgai.omwscripts Zdo/zdorpgai_to_mod.txt Zdo/Sound/zdorpgai_mp3/voice_010.mp3 OpenMW51/openmw.exe; do
      test -f "$file" || { echo "Missing $file" >&2; exit 1; }
    done
    export CX_GRAPHICS_BACKEND=d3dmetal GALLIUM_DRIVER=d3d12 WGL_DISABLE_ERROR_DIALOGS=1 MESA_SHADER_CACHE_DIR='C:\ShaderCache'
    unset OPENMW_DECOMPRESS_TEXTURES
    cd OpenMW51
    exec "$cx/bin/wine" --bottle "$b" --no-gui --dll 'opengl32=n' --workdir 'C:\OpenMW51' 'C:\OpenMW51\openmw.exe' --replace config --config 'C:\Profile' "$@"
    ;;
  *) echo 'Usage: sh scripts/lab.sh steam|game|arrille' >&2; exit 2 ;;
esac
