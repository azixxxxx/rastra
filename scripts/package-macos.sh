#!/bin/sh
set -eu

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$script_dir/.." && pwd)
cd "$repo_root"

VERSION="${BP_VERSION:-${BLOODPAPER_VERSION:-${1:-1.0.0-rc1}}}"
BUILD_VERSION="${BP_BUILD_VERSION:-1.0.0}"
export COPYFILE_DISABLE=1

case "$VERSION" in
    *[!0-9A-Za-z._+-]*|*..*|-*|"" )
        echo "Invalid release version: $VERSION" >&2
        exit 1
        ;;
esac
if ! printf '%s\n' "$VERSION" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.+-]+)?$'; then
    echo "Release version must follow semver: $VERSION" >&2
    exit 1
fi

# Build binary and .app bundle with clean Info.plist metadata.
BP_VERSION="$VERSION" BP_BUILD_VERSION="$BUILD_VERSION" "$script_dir/build-macos.sh" --bundle

# Verify compiled binary version matches requested release version.
actual_ver=$(./dist/bloodpaper --version | awk '{print $2}')
if [ "$actual_ver" != "$VERSION" ]; then
    echo "Version mismatch: binary reports '$actual_ver', expected '$VERSION'" >&2
    exit 1
fi

app_bundle="dist/Bloodpaper.app"
release_dir="dist/release"
dmg_name="Bloodpaper-${VERSION}-macos-arm64.dmg"
tar_name="bloodpaper-${VERSION}-macos-arm64.tar.gz"
dmg_path="${release_dir}/${dmg_name}"
tar_path="${release_dir}/${tar_name}"

# Validate Info.plist and strip extended attributes before ad-hoc signing.
plutil -lint "$app_bundle/Contents/Info.plist" >/dev/null
xattr -crs "$app_bundle"
codesign --force --deep --sign - "$app_bundle"
codesign --verify --deep --strict "$app_bundle"

mkdir -p "$release_dir"
rm -f "$dmg_path" "$tar_path" "${release_dir}/SHA256SUMS.txt"

stage_root=$(mktemp -d "${TMPDIR:-/tmp}/bloodpaper-pkg.XXXXXX")
cleanup() {
    rm -rf "$stage_root"
}
trap cleanup EXIT INT TERM

# Stage DMG payload: clean xattrs on Bloodpaper.app BEFORE creating /Applications symlink.
dmg_stage="${stage_root}/dmg"
mkdir -p "$dmg_stage"
cp -pR "$app_bundle" "$dmg_stage/Bloodpaper.app"
find "$dmg_stage/Bloodpaper.app" -name '.DS_Store' -delete
find "$dmg_stage/Bloodpaper.app" -name '._*' -delete
xattr -crs "$dmg_stage/Bloodpaper.app"
ln -s /Applications "$dmg_stage/Applications"

hdiutil create \
    -ov \
    -format UDZO \
    -volname "Bloodpaper ${VERSION}" \
    -srcfolder "$dmg_stage" \
    "$dmg_path"
xattr -c "$dmg_path"

# Stage standalone CLI tar.gz payload: re-sign standalone binary (no Info.plist dependency) and strip xattrs/metadata.
tar_stage="${stage_root}/tar"
mkdir -p "$tar_stage"
cp "$repo_root/dist/bloodpaper" "$tar_stage/bloodpaper"
cp "$repo_root/LICENSE" "$tar_stage/LICENSE"
cp "$repo_root/README.md" "$tar_stage/README.md"
xattr -crs "$tar_stage"
codesign --force --sign - "$tar_stage/bloodpaper"
codesign --verify --strict "$tar_stage/bloodpaper"
COPYFILE_DISABLE=1 tar --no-xattrs --no-mac-metadata -czf "$tar_path" -C "$tar_stage" bloodpaper LICENSE README.md
xattr -c "$tar_path"

# Extract and verify the packaged tar.gz binary signature and version.
tar_verify="${stage_root}/verify_tar"
mkdir -p "$tar_verify"
tar -xzf "$tar_path" -C "$tar_verify"
codesign --verify --strict "$tar_verify/bloodpaper"
tar_ver=$("$tar_verify/bloodpaper" --version | awk '{print $2}')
if [ "$tar_ver" != "$VERSION" ]; then
    echo "Extracted tar.gz version mismatch: '$tar_ver' != '$VERSION'" >&2
    exit 1
fi

# Generate and verify relative SHA-256 checksums.
(
    cd "$release_dir"
    shasum -a 256 "$dmg_name" "$tar_name" > SHA256SUMS.txt
    shasum -a 256 -c SHA256SUMS.txt
)

echo "Packaged macOS release artifacts in $release_dir:"
ls -lh "$dmg_path" "$tar_path" "${release_dir}/SHA256SUMS.txt"
