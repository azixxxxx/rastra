#!/bin/sh
set -eu

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$script_dir/.." && pwd)
cd "$repo_root"

workspace_version=$(awk -F '"' '/^version = /{print $2; exit}' Cargo.toml)
VERSION="${BP_VERSION:-${RASTRA_VERSION:-${1:-$workspace_version}}}"
BUILD_VERSION="${BP_BUILD_VERSION:-$VERSION}"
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
actual_ver=$(./dist/rastra --version | awk '{print $2}')
if [ "$actual_ver" != "$VERSION" ]; then
    echo "Version mismatch: binary reports '$actual_ver', expected '$VERSION'" >&2
    exit 1
fi

app_bundle="dist/Rastra.app"
release_dir="dist/release"
dmg_name="Rastra-${VERSION}-macos-arm64.dmg"
tar_name="rastra-${VERSION}-macos-arm64.tar.gz"
dmg_path="${release_dir}/${dmg_name}"
tar_path="${release_dir}/${tar_name}"

# Keep catalog/ in Contents/Resources/ for macOS .app bundles and alongside CLI tarballs.
copy_catalog() {
    mkdir -p "$1/catalog/v1" "$1/catalog/v2"
    cp catalog/v1/index.json "$1/catalog/v1/"
    cp catalog/v2/manifest.json catalog/v2/index.lz4 catalog/v2/details-*.lz4 "$1/catalog/v2/"
}
verify_catalog() {
    for file in catalog/v1/index.json catalog/v2/manifest.json catalog/v2/index.lz4 catalog/v2/details-*.lz4; do
        test -s "$1/$file"
        cmp "$file" "$1/$file"
    done
    python3 - "$1/catalog/v2" <<'PYTHON'
import hashlib, json, pathlib, sys
root = pathlib.Path(sys.argv[1])
manifest = json.loads((root / "manifest.json").read_bytes())
files = {"index.lz4": manifest["index_lz4_sha256"]}
files.update({shard["file"]: shard["sha256"] for shard in manifest["details_shards"]})
for name, digest in files.items():
    if pathlib.Path(name).name != name or hashlib.sha256((root / name).read_bytes()).hexdigest() != digest:
        sys.exit(f"Invalid catalog entry {name}")
PYTHON
}
dist/rastra catalog --verify catalog/v1/index.json
dist/rastra catalog --verify catalog/v2/manifest.json
copy_catalog "$app_bundle/Contents/Resources"

# Validate Info.plist and strip extended attributes before ad-hoc signing.
plutil -lint "$app_bundle/Contents/Info.plist" >/dev/null
xattr -crs "$app_bundle"
codesign --force --deep --sign - "$app_bundle"
codesign --verify --deep --strict "$app_bundle"

mkdir -p "$release_dir"
rm -f "$dmg_path" "$tar_path" "${release_dir}/SHA256SUMS.txt"

stage_root=$(mktemp -d "${TMPDIR:-/tmp}/rastra-pkg.XXXXXX")
cleanup() {
    if [ -n "${mounted:-}" ]; then
        hdiutil detach "$mounted" || exit 1
    fi
    rm -rf "$stage_root"
}
trap cleanup EXIT INT TERM

# Stage DMG payload: clean xattrs on Rastra.app BEFORE creating /Applications symlink.
dmg_stage="${stage_root}/dmg"
mkdir -p "$dmg_stage"
cp -pR "$app_bundle" "$dmg_stage/Rastra.app"
find "$dmg_stage/Rastra.app" -name '.DS_Store' -delete
find "$dmg_stage/Rastra.app" -name '._*' -delete
xattr -crs "$dmg_stage/Rastra.app"
ln -s /Applications "$dmg_stage/Applications"

hdiutil create \
    -ov \
    -format UDZO \
    -volname "Rastra ${VERSION}" \
    -srcfolder "$dmg_stage" \
    "$dmg_path"
xattr -c "$dmg_path"
mountpoint="$stage_root/mounted"
mkdir "$mountpoint"
hdiutil attach -nobrowse -readonly -mountpoint "$mountpoint" "$dmg_path"
mounted="$mountpoint"
verify_catalog "$mounted/Rastra.app/Contents/Resources"
codesign --verify --deep --strict "$mounted/Rastra.app"
hdiutil detach "$mounted"
mounted=""

# Stage standalone CLI tar.gz payload: re-sign standalone binary (no Info.plist dependency) and strip xattrs/metadata.
tar_stage="${stage_root}/tar"
mkdir -p "$tar_stage"
cp "$repo_root/dist/rastra" "$tar_stage/rastra"
cp "$repo_root/LICENSE" "$tar_stage/LICENSE"
cp "$repo_root/README.md" "$tar_stage/README.md"
copy_catalog "$tar_stage"
xattr -crs "$tar_stage"
codesign --force --sign - "$tar_stage/rastra"
codesign --verify --strict "$tar_stage/rastra"
COPYFILE_DISABLE=1 tar --no-xattrs --no-mac-metadata -czf "$tar_path" -C "$tar_stage" rastra LICENSE README.md catalog
xattr -c "$tar_path"

# Extract and verify the packaged tar.gz binary signature and version.
tar_verify="${stage_root}/verify_tar"
mkdir -p "$tar_verify"
tar -xzf "$tar_path" -C "$tar_verify"
verify_catalog "$tar_verify"
codesign --verify --strict "$tar_verify/rastra"
tar_ver=$("$tar_verify/rastra" --version | awk '{print $2}')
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
