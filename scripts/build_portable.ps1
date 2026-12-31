# The companion and the UI library are built and versioned independently.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location "$PSScriptRoot/.."
cargo build --locked --release --no-default-features --bin harness
$out = "$PWD/target/portable"
New-Item -ItemType Directory -Force "$out/OMWSE" | Out-Null
$launcher = "$out/Start Harness.exe"
Copy-Item target/release/harness.exe $launcher
$profile = Get-Content -Raw profiles/offline.toml
if ($profile -notmatch 'mode = "mock"' -or $profile -match 'key_file') {
    throw 'Only the public offline profile can be bundled'
}
$profile.Replace('voice = "mock-voice"', 'voice = "disabled"') | Set-Content "$out/OMWSE/offline.toml" -Encoding utf8NoBOM
& $launcher check-profile "$out/OMWSE/offline.toml"
$report = & $launcher contracts
$api = $report | ConvertFrom-Json
if ($api.omwse.version -ne 1 -or $api.core.api.features -contains 'audio.capture') {
    throw 'Unexpected API version or audio support'
}
$report | Set-Content "$out/OMWSE/client.json" -Encoding utf8NoBOM
& $launcher replay
Copy-Item LICENSE "$out/OMWSE/Connector-LICENSE.txt"
