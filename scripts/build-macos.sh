#!/bin/sh
set -eu

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$script_dir/.." && pwd)
cd "$repo_root"

mkdir -p dist
cargo build --release -p bp-app
cp target/release/rastra dist/rastra

if [ "${1:-}" = "--bundle" ]; then
    app="dist/Rastra.app"
    bundle_ver="${BP_VERSION:-1.0.0}"
    bundle_build="${BP_BUILD_VERSION:-1.0.0}"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp dist/rastra "$app/Contents/MacOS/rastra"
    if [ -f assets/icon.icns ]; then
        cp assets/icon.icns "$app/Contents/Resources/Rastra.icns"
    fi
    if [ -f assets/icon.svg ]; then
        cp assets/icon.svg "$app/Contents/Resources/icon.svg"
    fi
    cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key>
  <string>rastra</string>
  <key>CFBundleIdentifier</key>
  <string>dev.rastra.app</string>
  <key>CFBundleIconFile</key>
  <string>Rastra.icns</string>
  <key>CFBundleName</key>
  <string>Rastra</string>
  <key>CFBundleDisplayName</key>
  <string>Rastra</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${bundle_ver}</string>
  <key>CFBundleVersion</key>
  <string>${bundle_build}</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>LSMinimumSystemVersion</key>
  <string>15.0</string>
</dict>
</plist>
PLIST
    echo "Bundled $app ($bundle_ver)"
else
    echo "Built dist/rastra"
fi
