#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo fmt --check
cargo test --locked --features dev-cli
cargo clippy --locked --features dev-cli --all-targets -- -D warnings
cargo run --locked --features dev-cli --quiet -- contracts
cargo run --locked --features dev-cli --quiet -- check-profile profiles/litellm.example.toml
cargo run --locked --features dev-cli --quiet -- check-gateway profiles/offline.toml --mock
temp=$(mktemp -d)
trap 'rm -f "$temp/commands.txt"; rmdir "$temp"' EXIT
cargo run --locked --features dev-cli --quiet -- replay > "$temp/commands.txt"
lua tests/lua_smoke.lua "$temp/commands.txt"
lua tests/lua_follow.lua
python3 -B scripts/test_probe.py
python3 -B scripts/test_voice.py
python3 -B scripts/test_key.py
python3 -B scripts/test_setup_profile.py
python3 -B scripts/test_check_docs.py
python3 -B scripts/check_docs.py
python3 -B scripts/test_bench.py
python3 -B scripts/test_play.py
python3 -B tests/travel/test_travel.py
lua tests/travel/simulate.lua | python3 -B scripts/check_travel.py /dev/stdin
python3 -B tests/travel/test_travel_lab.py
python3 -B tests/escort/test_escort.py
for source in tests/escort/scripts/harness_escort/*.lua; do luac -p "$source"; done
python3 -B tests/world/test_world.py
python3 -B scripts/test_witness_lab.py
python3 -B tests/free/test_free.py
for source in tests/free/scripts/harness_free/*.lua; do luac -p "$source"; done
python3 -B -m unittest discover -s tests/branch
sh -n scripts/branch_lab.sh
for source in tests/branch/scripts/harness_branch/*.lua; do luac -p "$source"; done
python3 -B scripts/test_dialogue_lab.py
python3 -B scripts/test_check_openmw.py
python3 -B scripts/test_omwse_lab.py
for source in openmw/harness-omwse/scripts/harness_omwse/*.lua tests/omwse/*.lua; do luac -p "$source"; done
luac -p openmw/project-harness/scripts/project_harness/settings.lua
lua tests/settings.lua
lua tests/topic_response_lua.lua
lua tests/field_editor_lua.lua
lua tests/journal_lua.lua
lua tests/observations_lua.lua
lua tests/perception_lua.lua
lua tests/tavern/simulate.lua
for file in tests/tavern/scripts/harness_tavern/*.lua; do luac -p "$file"; done
lua tests/chronicle/simulate.lua
for file in tests/chronicle/scripts/harness_chronicle/*.lua; do luac -p "$file"; done
for file in openmw/project-harness/scripts/project_harness/*.lua; do luac -p "$file"; done
lua tests/approach_lua.lua
lua tests/theft_lua.lua
lua tests/strike_lua.lua
lua tests/outfit_lua.lua
for file in tests/balmora/scripts/harness_balmora/*.lua; do luac -p "$file"; done
for file in tests/native-world/scripts/*/*.lua; do luac -p "$file"; done
