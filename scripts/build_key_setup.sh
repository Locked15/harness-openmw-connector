#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
app=target/HarnessKeySetup.app/Contents
mkdir -p "$app/MacOS"
cat > "$app/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>HarnessKeySetup</string>
<key>CFBundleIdentifier</key><string>io.github.locked15.project-harness.keysetup</string>
<key>CFBundleExecutable</key><string>HarnessKeySetup</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
</dict></plist>
PLIST
clang -Wall -Wextra -Werror -fobjc-arc -framework AppKit native/macos/KeySetup.m -o "$app/MacOS/HarnessKeySetup"
plutil -lint "$app/Info.plist"
