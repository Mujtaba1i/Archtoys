#!/usr/bin/env bash
# CI's RPM check (v1.2.0), in a Fedora container with the repository mounted
# (v1.2.0: or openSUSE Tumbleweed or Leap 16, which COPR builds too; compare
# always runs in Fedora). COPR makes the RPMs two ways, and both must give the
# same package:
#
#   rpm-check.sh source    archtoys.spec compiled from source (COPR's webhook,
#                          the "COPR from source" workflow) -> rpms/source/
#   rpm-check.sh binary    packaging/rpm/archtoys-bin.spec with the binary
#                          release-build.sh made (rpm-binary/archtoys), the way
#                          a release sends it -> rpms/binary/
#   rpm-check.sh compare   the same files with the same permissions, the same
#                          desktop entry, Requires (the glibc symbol versions
#                          aside: the release builds on Ubuntu 22.04), Provides,
#                          Recommends, Suggests and scriptlets; archtoys-debuginfo
#                          made for the very binary in the package (its build
#                          ID, and for the binary way the release's own); and
#                          archtoys-debugsource with the app's sources.
#
# rpmbuild works in mock's folders (/builddir/build), like on COPR, so the
# source paths in the binary's debug info match (release-build.sh).
set -euo pipefail
# never grep -q at the end of a pipe: SIGPIPE + pipefail fails the check (issue #47)
cmd="${1:?source, binary or compare}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
version="$(sed -n 's/^Version:[[:space:]]*//p' archtoys.spec)"
top=/builddir/build

. /etc/os-release
suse=""
# Fedora has no ID_LIKE (set -u)
case " $ID ${ID_LIKE:-} " in *suse*) suse=1 ;; esac

# zypper's downloads get 3 tries with a pause between: openSUSE's CDN once
# timed out (tesseract-install-test.sh)
zyp_install() {
  local n
  for n in 1 2 3; do
    zypper --non-interactive --quiet install --no-recommends "$@" > /tmp/zypper.log 2>&1 && return 0
    if [ "$n" = 3 ]; then tail -n 30 /tmp/zypper.log; return 1; fi
    echo "::warning::zypper install failed ($n of 3), most likely the download. Trying again in $((n * 20)) s"
    sleep $((n * 20))
  done
}

rpmbuild_in() {
  if [ -n "$suse" ]; then
    # what COPR's openSUSE build roots start from
    zyp_install patterns-devel-base-devel_rpm_build git-core
  else
    dnf install -y -q rpm-build git-core 'dnf-command(builddep)' >/dev/null
  fi
  git config --global --add safe.directory "$root"
  mkdir -p "$top/SOURCES"
}

# builddep SPEC_OR_SRPM: what it needs to build (zypper has no builddep for a file)
builddep() {
  if [ -z "$suse" ]; then
    dnf builddep -y -q "$1" >/dev/null
    return
  fi
  local deps
  case "$1" in
    *.src.rpm) deps="$(rpm -qp --requires "$1" | grep -v '^rpmlib(')" ;;
    *) deps="$(rpmspec -q --buildrequires "$1")" ;;
  esac
  mapfile -t deps <<< "$deps"
  zyp_install "${deps[@]}"
}

case "$cmd" in
  source)
    rpmbuild_in
    git archive --format=tar.gz --prefix="Archtoys-${version}/" -o "$top/SOURCES/Archtoys-${version}.tar.gz" HEAD
    builddep archtoys.spec
    rpmbuild -bb --define "_topdir $top" archtoys.spec
    mkdir -p rpms/source
    cp "$top"/RPMS/x86_64/*.rpm rpms/source/
    ls -la rpms/source
    ;;
  binary)
    rpmbuild_in
    bash packaging/rpm/make-srpm.sh "$version" rpm-binary/archtoys "$top/SRPM"
    builddep "$(ls "$top"/SRPM/*.src.rpm)"
    rpmbuild --rebuild --define "_topdir $top" "$top"/SRPM/*.src.rpm
    mkdir -p rpms/binary
    cp "$top"/RPMS/x86_64/*.rpm rpms/binary/
    ls -la rpms/binary
    ;;
  compare)
    dnf install -y -q rpm cpio binutils diffutils >/dev/null
    failed=0
    say() { echo "$1"; [ -n "${GITHUB_STEP_SUMMARY:-}" ] && echo "- $1" >> "$GITHUB_STEP_SUMMARY" || true; }
    check() {  # check NAME COMMAND...
      local name="$1"
      shift
      "$@" rpms/source/main.rpm > /tmp/source.txt 2>&1 || true
      "$@" rpms/binary/main.rpm > /tmp/binary.txt 2>&1 || true
      if diff -u /tmp/source.txt /tmp/binary.txt > /tmp/diff.txt; then
        say "✅ $name: the same"
      else
        say "❌ $name: they differ (- from source, + from the binary)"
        cat /tmp/diff.txt
        failed=1
      fi
    }
    for way in source binary; do
      main="$(ls rpms/$way/archtoys-"$version"-*.x86_64.rpm | grep -v -e debuginfo -e debugsource)"
      cp "$main" "rpms/$way/main.rpm"
    done
    # .build-id links are named after each build's ID (checked below)
    files() { rpm -qp --qf '[%{FILEMODES:perms} %{FILEUSERNAME}:%{FILEGROUPNAME} %{FILEFLAGS:fflags} %{FILENAMES}\n]' "$1" | grep -v ' /usr/lib/\.build-id' | sort; }
    desktop() { rpm2cpio "$1" | cpio -i --quiet --to-stdout ./usr/share/applications/archtoys.desktop; }
    requires() { rpm -qp --requires "$1" | sed -E 's/\((GLIBC|GCC)_[0-9.]+\)//' | sort -u; }
    provides() { rpm -qp --provides "$1" | sort; }
    weak() { rpm -qp --recommends --suggests "$1" | sort; }
    scripts() { rpm -qp --scripts "$1"; }
    check "Files and permissions" files
    check "Desktop entry" desktop
    check "Requires (glibc symbol versions aside)" requires
    check "Provides" provides
    check "Recommends and Suggests" weak
    check "Install scriptlets" scripts

    build_id() { readelf -n "$1" | awk '/Build ID/ { print $3 }'; }
    for way in source binary; do
      dir="$(mktemp -d)"
      (cd "$dir" && rpm2cpio "$root/rpms/$way/main.rpm" | cpio -id --quiet ./usr/bin/archtoys)
      id="$(build_id "$dir/usr/bin/archtoys")"
      debuginfo="$(ls rpms/$way/archtoys-debuginfo-*.rpm 2>/dev/null || true)"
      debugsource="$(ls rpms/$way/archtoys-debugsource-*.rpm 2>/dev/null || true)"
      if [ -z "$id" ] || [ -z "$debuginfo" ] || ! rpm -qpl "$debuginfo" | grep "^/usr/lib/debug/\.build-id/${id:0:2}/${id:2}\.debug$" > /dev/null; then
        say "❌ $way: archtoys-debuginfo is missing or isn't for the packaged binary (build ID ${id:-none})"
        failed=1
      else
        say "✅ $way: archtoys-debuginfo is for the packaged binary (build ID $id)"
      fi
      if readelf -S "$dir/usr/bin/archtoys" | grep -e '\.debug_info' -e '\.symtab' > /dev/null; then
        say "❌ $way: the packaged binary is not stripped"
        failed=1
      fi
      if [ -z "$debugsource" ] || ! rpm -qpl "$debugsource" | grep '/src/main\.rs$' > /dev/null; then
        say "❌ $way: archtoys-debugsource is missing or has no src/main.rs"
        failed=1
      else
        say "✅ $way: archtoys-debugsource has the sources ($(rpm -qpl "$debugsource" | grep -c '\.rs$') .rs files)"
      fi
      if [ "$way" = binary ]; then
        release="$(build_id target/release/archtoys)"
        if [ "$id" = "$release" ]; then
          say "✅ binary: the RPM packs the release's build (build ID $id)"
        else
          say "❌ binary: the RPM's binary (build ID ${id:-none}) is not the release's (${release:-none})"
          failed=1
        fi
      fi
      rm -rf "$dir"
    done
    exit "$failed"
    ;;
  *)
    echo "rpm-check.sh source, binary or compare" >&2
    exit 2
    ;;
esac
