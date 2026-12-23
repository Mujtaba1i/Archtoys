#!/usr/bin/env bash
# The source RPM COPR makes the release's RPMs from (v1.2.0): archtoys-bin.spec
# with this version and archtoys.spec's %changelog, the release commit as a
# tarball, and the binary .github/scripts/release-build.sh made.
#
#   make-srpm.sh VERSION BINARY OUTPUT_FOLDER     (in the git checkout, needs rpmbuild)
set -euo pipefail
version="${1:?version}"
binary="${2:?binary}"
out="${3:?output folder}"
root="$(git rev-parse --show-toplevel)"
top="$(mktemp -d)"
mkdir -p "$top/SOURCES" "$top/SPECS" "$out"

git -C "$root" archive --format=tar.gz --prefix="Archtoys-${version}/" -o "$top/SOURCES/Archtoys-${version}.tar.gz" HEAD
install -m 0755 "$binary" "$top/SOURCES/archtoys"
{
  sed -E "s/^(Version:[[:space:]]+).*/\1${version}/" "$root/packaging/rpm/archtoys-bin.spec"
  # the from-source spec's changelog (prepare-release.sh writes it), without its %changelog line
  sed -n '/^%changelog/,$p' "$root/archtoys.spec" | tail -n +2
} > "$top/SPECS/archtoys.spec"
if ! grep -Eq "^Version:[[:space:]]+${version//./\\.}$" "$top/SPECS/archtoys.spec"; then
  echo "::error::Could not set Version ${version} in archtoys-bin.spec"
  exit 1
fi

rpmbuild -bs --define "_topdir $top" --define "dist %{nil}" "$top/SPECS/archtoys.spec"
mv "$top"/SRPMS/*.src.rpm "$out/"
rm -rf "$top"
ls -la "$out"
