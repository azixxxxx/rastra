#!/bin/sh
# Regression test for the Blood 0.0.19 checkout-index mode normalizer.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
mkdir -p "$tmp/repo/pkg/ui/mac" "$tmp/repo/pkg/ui/win" "$tmp/export"
printf 'Package { name: "ui" }\n' > "$tmp/repo/pkg/ui/package.blood"
printf '#!/bin/sh\n' > "$tmp/repo/pkg/ui/build-shaders.sh"
printf '#!/bin/sh\n' > "$tmp/repo/pkg/ui/mac/build-metallib.sh"
printf '#!/bin/sh\n' > "$tmp/repo/pkg/ui/win/build-dxil.sh"
chmod 755 "$tmp/repo/pkg/ui/build-shaders.sh" "$tmp/repo/pkg/ui/mac/build-metallib.sh" "$tmp/repo/pkg/ui/win/build-dxil.sh"
git -C "$tmp/repo" init -q
git -C "$tmp/repo" add .
git -C "$tmp/repo" -c user.name=test -c user.email=test@example.invalid commit -qm fixture
BLOOD_REAL_GIT=$(command -v git) "$root/scripts/git-portable" --git-dir "$tmp/repo/.git" --work-tree "$tmp/export" checkout-index -a -f
for path in build-shaders.sh mac/build-metallib.sh win/build-dxil.sh; do
    test -f "$tmp/export/$path"
    test ! -x "$tmp/export/$path"
done
"$root/scripts/git-portable" --version >/dev/null
printf 'portable checkout-index: ok\n'
