# Build only the library. Never package a development CLI or stale binaries.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location "$PSScriptRoot/.."
cargo build --locked --lib --release --no-default-features
$out = "$PWD/target/portable"
if (Test-Path $out) { throw 'Use an empty output location for target/portable' }
$dir = "$out/OMWSE"
New-Item -ItemType Directory -Path $dir -Force | Out-Null
$profile = Get-Content -Raw profiles/offline.toml
if ($profile -notmatch 'mode = "mock"' -or $profile -match 'key_file') {
    throw 'Only the public offline profile can be bundled'
}
$profile.Replace('voice = "mock-voice"', 'voice = "disabled"') | Set-Content "$dir/offline.toml" -Encoding utf8NoBOM
$manifest = cargo metadata --format-version 1 --locked --no-default-features | ConvertFrom-Json
$core = $manifest.packages | Where-Object name -eq 'harness-core'
$connector = $manifest.packages | Where-Object name -eq 'harness-openmw-connector'
@{
    connector = $connector.version
    library = 'dialogue.dll'
    entry = 'omwse_dialogue_v1'
    core = @{ package = $core.version; source = $core.source }
    mode = 'mock'
} | ConvertTo-Json | Set-Content "$dir/client.json" -Encoding utf8NoBOM
[IO.File]::WriteAllText("$dir/dialogue.enabled", "v1`n")
Copy-Item target/release/harness.dll "$dir/dialogue.dll"
Copy-Item LICENSE "$dir/Connector-LICENSE.txt"
if (Get-ChildItem "$out" -Recurse -Filter '*.exe') { throw 'Unexpected executable in module' }
$vfs = "$out/resources/vfs"
New-Item -ItemType Directory -Force $vfs | Out-Null
Copy-Item -Recurse openmw/project-harness/* $vfs
if (-not (Test-Path "$vfs/ProjectHarness.omwscripts")) { throw 'Settings script missing' }
