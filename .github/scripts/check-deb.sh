#!/usr/bin/env bash
# Checks a built .deb's run-time dependencies and installed files.
# The libraries are loaded at run time, so cargo-deb's $auto misses them: keep in step with
# depends in [package.metadata.deb] in Cargo.toml.
set -euo pipefail

DEB="${1:?Usage: check-deb.sh file.deb}"
fail() { echo "::error title=The .deb is not right::$*"; exit 1; }

[ -f "$DEB" ] || fail "$DEB does not exist"
depends="$(dpkg-deb -f "$DEB" Depends)"
echo "Depends: $depends"

for pkg in libc6 libfontconfig1 libx11-6 libxkbcommon0 libxkbcommon-x11-0 libxcursor1 libxi6 libxrender1 libgl1 libegl1; do
  grep -qE "(^|[ ,])$pkg([ ,(]|$)" <<<"$depends" \
    || fail "the package does not depend on $pkg. Add it to depends in [package.metadata.deb] in Cargo.toml."
done

files="$(dpkg-deb -c "$DEB")"
for path in \
  ./usr/bin/archtoys \
  ./usr/share/applications/archtoys.desktop \
  ./usr/share/metainfo/io.github.Mujtaba1i.Archtoys.metainfo.xml \
  ./usr/share/icons/hicolor/16x16/apps/archtoys.png \
  ./usr/share/icons/hicolor/256x256/apps/archtoys.png \
  ./usr/share/icons/hicolor/1024x1024/apps/archtoys.png \
  ./usr/share/doc/archtoys/copyright \
  ./usr/share/doc/archtoys/colornames-LICENSE.txt \
  ./usr/share/doc/archtoys/hamr-LICENSE.txt
do
  grep -qF " $path" <<<"$files" \
    || fail "the package does not install $path. Check assets in [package.metadata.deb] in Cargo.toml."
done

name="$(dpkg-deb -f "$DEB" Package)"
[ "$name" = "archtoys" ] || fail "the package is called '$name', not archtoys."
echo "Package: $name $(dpkg-deb -f "$DEB" Version), $(grep -c . <<<"$files") entries. OK"
