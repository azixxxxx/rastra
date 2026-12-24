#!/bin/sh
# Regression test for the Blood 0.0.19 checkout-index mode normalizer.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
mkdir -p "$tmp/repo/mac" "$tmp/repo/win" "$tmp/export"
printf 'Package { name: "ui" }\n' > "$tmp/repo/package.blood"
printf '#!/bin/sh\n' > "$tmp/repo/build-shaders.sh"
printf '#!/bin/sh\n' > "$tmp/repo/mac/build-metallib.sh"
printf '#!/bin/sh\n' > "$tmp/repo/win/build-dxil.sh"
chmod 755 "$tmp/repo/build-shaders.sh" "$tmp/repo/mac/build-metallib.sh" "$tmp/repo/win/build-dxil.sh"
git -C "$tmp/repo" init -q
git -C "$tmp/repo" add .
git -C "$tmp/repo" -c user.name=test -c user.email=test@example.invalid commit -qm fixture
export BLOOD_REAL_GIT=$(command -v git)
"$root/scripts/git-portable" --git-dir "$tmp/repo/.git" --work-tree "$tmp/export" checkout-index -a -f
for path in build-shaders.sh mac/build-metallib.sh win/build-dxil.sh; do
    test -f "$tmp/export/$path"
    test ! -x "$tmp/export/$path"
done
"$root/scripts/git-portable" --version >/dev/null
mkdir -p "$tmp/export-prefixed/pkg"
"$root/scripts/git-portable" --git-dir="$tmp/repo/.git" --work-tree="$tmp/export-prefixed" checkout-index --prefix=pkg/ -a -f
test ! -x "$tmp/export-prefixed/pkg/build-shaders.sh"
mkdir -p "$tmp/export-c/sub"
"$root/scripts/git-portable" -C "$tmp/export-c" --git-dir="$tmp/repo/.git" --work-tree=sub checkout-index -a -f
test ! -x "$tmp/export-c/sub/build-shaders.sh"
"$root/scripts/git-portable" --git-dir="$tmp/repo/.git" --work-tree="$tmp/export-prefixed" checkout-index --prefix pkg/ -a -f
test ! -x "$tmp/export-prefixed/pkg/build-shaders.sh"
mkdir -p "$tmp/absolute"
"$root/scripts/git-portable" --git-dir="$tmp/repo/.git" checkout-index --prefix="$tmp/absolute/" -a -f
test ! -x "$tmp/absolute/build-shaders.sh"
printf '#!/bin/sh\n' > "$tmp/export-prefixed/pkg/build-shaders.sh"
chmod 755 "$tmp/export-prefixed/pkg/build-shaders.sh"
"$root/scripts/git-portable" --git-dir="$tmp/repo/.git" --work-tree="$tmp/export-prefixed" checkout-index --prefix=pkg -a -f
test -x "$tmp/export-prefixed/pkg/build-shaders.sh"
printf 'portable checkout-index: ok\n'
