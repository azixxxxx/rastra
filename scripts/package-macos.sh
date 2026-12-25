#!/bin/sh
set -eu

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$script_dir/.." && pwd)
cd "$repo_root"

VERSION="${BP_VERSION:-${BLOODPAPER_VERSION:-${1:-1.0.0-rc1}}}"
BUILD_VERSION="${BP_BUILD_VERSION:-1.0.0}"
export COPYFILE_DISABLE=1

# Build binary and .app bundle with clean Info.plist metadata.
BP_VERSION="$VERSION" BP_BUILD_VERSION="$BUILD_VERSION" "$script_dir/build-macos.sh" --bundle

app_bundle="dist/Bloodpaper.app"
release_dir="dist/release"
dmg_name="Bloodpaper-${VERSION}-macos-arm64.dmg"
tar_name="bloodpaper-${VERSION}-macos-arm64.tar.gz"
dmg_path="${release_dir}/${dmg_name}"
tar_path="${release_dir}/${tar_name}"

# Validate Info.plist and strip extended attributes before ad-hoc signing.
plutil -lint "$app_bundle/Contents/Info.plist" >/dev/null
xattr -cr "$app_bundle"
codesign --force --deep --sign - "$app_bundle"
codesign --verify --deep --strict "$app_bundle"

mkdir -p "$release_dir"
rm -f "$dmg_path" "$tar_path" "${release_dir}/SHA256SUMS.txt"

stage_root=$(mktemp -d "${TMPDIR:-/tmp}/bloodpaper-pkg.XXXXXX")
cleanup() {
    rm -rf "$stage_root"
}
trap cleanup EXIT INT TERM

# Stage DMG payload (Bloodpaper.app + /Applications symlink, stripped of xattrs/.DS_Store).
dmg_stage="${stage_root}/dmg"
mkdir -p "$dmg_stage"
cp -R "$app_bundle" "$dmg_stage/Bloodpaper.app"
ln -s /Applications "$dmg_stage/Applications"
find "$dmg_stage" -name '.DS_Store' -delete
find "$dmg_stage" -name '._*' -delete
xattr -cr "$dmg_stage"

hdiutil create \
    -ov \
    -format UDZO \
    -volname "Bloodpaper ${VERSION}" \
    -srcfolder "$dmg_stage" \
    "$dmg_path"
xattr -c "$dmg_path"

# Stage CLI tar.gz payload (signed bloodpaper binary + LICENSE + README.md, no AppleDouble).
tar_stage="${stage_root}/tar"
mkdir -p "$tar_stage"
cp "$app_bundle/Contents/MacOS/bloodpaper" "$tar_stage/bloodpaper"
cp "$repo_root/LICENSE" "$tar_stage/LICENSE"
cp "$repo_root/README.md" "$tar_stage/README.md"
xattr -cr "$tar_stage"
COPYFILE_DISABLE=1 tar -czf "$tar_path" -C "$tar_stage" bloodpaper LICENSE README.md
xattr -c "$tar_path"

# Generate and verify relative SHA-256 checksums.
(
    cd "$release_dir"
    shasum -a 256 "$dmg_name" "$tar_name" > SHA256SUMS.txt
    shasum -a 256 -c SHA256SUMS.txt
)

echo "Packaged macOS release artifacts in $release_dir:"
ls -lh "$dmg_path" "$tar_path" "${release_dir}/SHA256SUMS.txt"
