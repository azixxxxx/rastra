#!/bin/sh
set -eu

export PATH="$HOME/.blood/bin:$PATH"
script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
blood() { "$script_dir/blood" "$@"; }
if command -v xcrun >/dev/null 2>&1; then
    export SDKROOT="${SDKROOT:-$(xcrun --sdk macosx --show-sdk-path)}"
fi

mkdir -p dist
# host/package.blood links native Metal compositor, hardened WKWebView, and FX sources.
blood build bloodpaper.app.main -o dist/bloodpaper

if [ "${1:-}" = "--bundle" ]; then
    app="dist/Bloodpaper.app"
    bundle_ver="${BP_VERSION:-1.0.0-rc1}"
    bundle_build="${BP_BUILD_VERSION:-1.0.0}"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp dist/bloodpaper "$app/Contents/MacOS/bloodpaper"
    if [ -f assets/icon.svg ]; then
        cp assets/icon.svg "$app/Contents/Resources/icon.svg"
    fi
    cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key>
  <string>bloodpaper</string>
  <key>CFBundleIdentifier</key>
  <string>dev.bloodpaper.app</string>
  <key>CFBundleName</key>
  <string>Bloodpaper</string>
  <key>CFBundleDisplayName</key>
  <string>Bloodpaper</string>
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
    echo "Built dist/bloodpaper"
fi
