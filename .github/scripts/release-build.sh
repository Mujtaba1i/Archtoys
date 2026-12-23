#!/usr/bin/env bash
# The release's one build, also used by CI's RPM check:  release-build.sh VERSION
# Unstripped copy in rpm-binary/ with debug paths where COPR unpacks the source (see archtoys-bin.spec),
# so COPR makes debuginfo from it. The stripped one keeps the same build ID, so debuginfo matches any package.
set -euo pipefail
version="${1:?version}"
src="/builddir/build/BUILD/archtoys-${version}-build/Archtoys-${version}"

registry="$(cargo metadata --format-version 1 --locked | python3 -c '
import json, os, sys
for p in json.load(sys.stdin)["packages"]:
    if (p.get("source") or "").startswith(("registry+", "sparse+")):
        print(os.path.dirname(os.path.dirname(p["manifest_path"])))
        break')"
if [ ! -d "$registry" ]; then
  echo "::error::Could not find where cargo keeps the libraries' sources"
  exit 1
fi
# -C force-unwind-tables=no: panic = "abort" never unwinds, 1.3 MB smaller
export RUSTFLAGS="--remap-path-prefix=$PWD=$src --remap-path-prefix=$registry=$src/vendor -C force-unwind-tables=no"
cargo build --release --locked --config profile.release.strip=false --config profile.release.debug=2

mkdir -p rpm-binary
cp target/release/archtoys rpm-binary/archtoys
strip --strip-all target/release/archtoys

build_id() { readelf -n "$1" | awk '/Build ID/ { print $3 }'; }
id="$(build_id rpm-binary/archtoys)"
if [ -z "$id" ] || [ "$id" != "$(build_id target/release/archtoys)" ]; then
  echo "::error::The binary has no build ID, or stripping changed it: the RPM's debuginfo would not match it"
  exit 1
fi
echo "Build ID $id, $(du -h rpm-binary/archtoys | cut -f1) with debug info, $(du -h target/release/archtoys | cut -f1) stripped"
