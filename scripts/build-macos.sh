#!/bin/sh
set -eu

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$script_dir/.." && pwd)
cd "$repo_root"

mkdir -p dist
cargo build --release --locked -p bp-app
bytes=$(stat -f%z target/release/rastra)
echo "rastra: $bytes bytes"
if [ "$bytes" -gt 10485760 ]; then echo "Exceeded 10 MiB ceiling" >&2; exit 1; fi
if [ "$bytes" -gt 5767168 ]; then echo "Exceeded 5.5 MiB target" >&2; exit 1; fi
cp target/release/rastra dist/rastra

if [ "${1:-}" = "--bundle" ]; then
    app="dist/Rastra.app"
    bundle_ver="${BP_VERSION:-$(dist/rastra --version | awk '{print $2}')}"
    bundle_build="${BP_BUILD_VERSION:-$bundle_ver}"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp dist/rastra "$app/Contents/MacOS/rastra"
    cp LICENSE README.md "$app/Contents/Resources/"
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
