#!/usr/bin/env bash
# Runs inside a clean distro container for package-check.yml.
#
#   package-test.sh install <channel>   put the published package on the system
#   package-test.sh start <channel>     the app must still run after 10 seconds
#   package-test.sh update <channel>    the release before (PREV) updates itself to VERSION
#
# Channels: appimage, deb, aur-bin, aur, rpm, zypper. Needs VERSION (0.3.2) and REPO.
# update also has appimage-zsync: AppImageUpdate's appimageupdatetool updates
# the AppImage through its update information and the release's .zsync (v1.2.0).
# Every install checks it got exactly VERSION, so it can never test the old one.
set -euo pipefail
# Never grep -q in a pipe: it quits early, the writer gets SIGPIPE and pipefail fails the check (issue #47).

cmd="${1:?install or start}"
channel="${2:?channel}"
: "${VERSION:?}" "${REPO:?}"
want="$VERSION"
. /etc/os-release
VERSION="$want"  # os-release sets its own VERSION
fail() { echo "::error title=$channel on $PRETTY_NAME::$*"; exit 1; }
# fail with the log's last lines in the annotation, so the real reason shows
fail_log() {
  local file="$1" text
  shift
  text="$(tail -n 8 "$file" 2>/dev/null || true)"
  text="${text//$'\r'/}"
  text="${text//%/%25}"
  text="${text//$'\n'/%0A}"
  echo "::error title=$channel on $PRETTY_NAME::$*%0A$text"
  exit 1
}

. "$(dirname "$0")/mirror-try.sh"

pkgs() {
  case "$ID" in
    ubuntu|debian) mirror_try apt-get update -qq && DEBIAN_FRONTEND=noninteractive mirror_try apt-get install -y -qq "$@" >/dev/null ;;
    fedora) dnf install -y -q "$@" ;;
    arch) pacman -Syu --noconfirm --needed --quiet "$@" >/dev/null ;;
    # capabilities, not package names: python3-python-xlib is python313-python-xlib today
    opensuse-*) zyp install --no-recommends "$@" >/dev/null ;;
  esac
}

# libraries the AppImage expects the host to have (see packaging/build-appimage.sh)
appimage_host_libs() {
  case "$ID" in
    ubuntu|debian) pkgs curl ca-certificates xvfb xdotool libgl1 libegl1 libgl1-mesa-dri libfontconfig1 libx11-6 libx11-xcb1 libxcb1 libwayland-client0 ;;
    fedora) pkgs curl xorg-x11-server-Xvfb xdotool mesa-libGL mesa-libEGL mesa-dri-drivers fontconfig libX11 libX11-xcb libxcb libwayland-client ;;
    # Arch's fontconfig brings no fonts, a real desktop always has some
    arch) pkgs curl xorg-server-xvfb xdotool libglvnd mesa fontconfig ttf-dejavu libx11 libxcb wayland ;;
  esac
}

aur_install() {
  local name="$1"
  # beyond base-devel and git: what a desktop supplies, not the package's own deps
  pkgs base-devel git sudo xorg-server-xvfb xdotool ttf-dejavu mesa
  id builder >/dev/null 2>&1 || useradd -m builder
  echo "builder ALL=(ALL) NOPASSWD: ALL" > /etc/sudoers.d/builder
  local n
  for n in 1 2 3 4 5; do
    rm -rf "/home/builder/$name"
    if sudo -u builder git clone -q "https://aur.archlinux.org/$name.git" "/home/builder/$name"; then
      break
    fi
    [ "$n" = 5 ] && fail "could not clone $name from the AUR after 5 tries"
    echo "AUR clone failed ($n/5); retrying in 15 s"
    sleep 15
  done
  local aur_ver c
  aur_ver="$(sed -n 's/^pkgver=//p' "/home/builder/$name/PKGBUILD")"
  # the update check needs the previous release's PKGBUILD from the AUR's history
  if [ "$aur_ver" != "$VERSION" ] && [ -n "${OLD_FROM_HISTORY:-}" ]; then
    for c in $(sudo -u builder git -C "/home/builder/$name" rev-list HEAD -- PKGBUILD); do
      if sudo -u builder git -C "/home/builder/$name" show "$c:PKGBUILD" | grep -x "pkgver=$VERSION" > /dev/null; then
        sudo -u builder git -C "/home/builder/$name" checkout -q "$c"
        aur_ver="$VERSION"
        break
      fi
    done
  fi
  [ "$aur_ver" = "$VERSION" ] || fail "the AUR has $name $aur_ver, not $VERSION"
  (cd "/home/builder/$name" && sudo -u builder makepkg -si --noconfirm)
  pacman -Q "$name" | grep " $VERSION-" > /dev/null || fail "pacman did not install $name $VERSION"
}

rpm_install() {
  # dnf-command(copr) is dnf5-plugins on new Fedora, dnf-plugins-core on old.
  # Only desktop-supplied bits here: the app's libraries must come from the package.
  pkgs 'dnf-command(copr)' xorg-x11-server-Xvfb xdotool mesa-dri-drivers
  dnf copr enable -y mujtaba1i/archtoys
  # COPR takes a while to publish a build
  for i in $(seq 1 30); do
    if dnf --refresh -q list --showduplicates archtoys 2>/dev/null | grep "[[:space:]]$VERSION-" > /dev/null; then
      dnf install -y "archtoys-$VERSION"
      [ "$(rpm -q --qf '%{VERSION}' archtoys)" = "$VERSION" ] || fail "dnf did not install archtoys $VERSION"
      return
    fi
    echo "COPR's repository does not list $VERSION yet ($i/30); waiting 30 s"
    sleep 30
  done
  fail "archtoys $VERSION never showed up in COPR's repository for $PRETTY_NAME (waited 15 minutes)"
}

# openSUSE Tumbleweed and Leap 16 (v1.2.0): COPR's repository for this
# openSUSE, added with zypper the way the README says. zypper gets 3 tries
# with a pause between: openSUSE's CDN once timed out (tesseract-install-test.sh).
zyp() {
  local n
  for n in 1 2 3; do
    zypper --non-interactive --gpg-auto-import-keys "$@" && return 0
    [ "$n" = 3 ] && return 1
    echo "::warning::zypper $1 failed ($n of 3), most likely the download. Trying again in $((n * 20)) s"
    sleep $((n * 20))
  done
}

zypper_install() {
  # only what a desktop has (the container image has no awk, every desktop does): the app's own
  # libraries must come from the package
  pkgs xorg-x11-server-Xvfb xdotool Mesa-dri gawk
  # COPR names the repository after the release: opensuse-tumbleweed, opensuse-leap-16.0
  local rel="$ID"
  [ "$ID" = opensuse-tumbleweed ] || rel="$ID-$VERSION_ID"
  local url="https://copr.fedorainfracloud.org/coprs/mujtaba1i/archtoys/repo/$rel/mujtaba1i-archtoys-$rel.repo"
  zyp addrepo "$url" || fail "could not add COPR's repository $url"
  # COPR needs a little time to publish a build; wait until zypper sees it.
  for i in $(seq 1 30); do
    zyp refresh > /tmp/zypper.log 2>&1 || { cat /tmp/zypper.log; fail_log /tmp/zypper.log "zypper refresh failed 3 times with COPR's repository added:"; }
    if zypper --non-interactive search --details --match-exact --type package archtoys | grep "| $VERSION-" > /dev/null; then
      # this version exactly: the update test installs the release before
      zyp install "archtoys = $VERSION" || fail "zypper could not install archtoys $VERSION"
      [ "$(rpm -q --qf '%{VERSION}' archtoys)" = "$VERSION" ] || fail "zypper did not install archtoys $VERSION"
      return
    fi
    echo "COPR's repository does not list $VERSION yet ($i/30); waiting 30 s. zypper sees:"
    zypper --non-interactive search --details --match-exact --type package archtoys | sed 's/^/  /' || true
    sleep 30
  done
  fail "archtoys $VERSION never showed up in COPR's repository for $PRETTY_NAME (waited 15 minutes)"
}

# The APT repository (v0.9.0), added the way its page says.
apt_install() {
  local apt_url=${APT_URL:-https://mujtaba1i.github.io/archtoys-apt}
  pkgs curl ca-certificates xvfb xdotool
  curl -fsSL -o /usr/share/keyrings/archtoys.gpg "$apt_url/archtoys.gpg" \
    || fail "could not download the APT repository's key from $apt_url/archtoys.gpg"
  echo "deb [signed-by=/usr/share/keyrings/archtoys.gpg] $apt_url stable main" > /etc/apt/sources.list.d/archtoys.list
  # GitHub Pages can take a few minutes to publish the push
  for i in $(seq 1 20); do
    # apt-get update only warns when an index fails, so show warnings: they say why a version is missing
    mirror_try apt-get update -q > /tmp/apt-update.log 2>&1 \
      || { cat /tmp/apt-update.log; fail "apt-get update failed with the APT repository added (a bad signature?)"; }
    grep -E '^(W|E|Err):|archtoys-apt' /tmp/apt-update.log || true
    if apt-cache madison archtoys | grep "| *$VERSION *|" > /dev/null; then
      mirror_try apt-get install -y -qq archtoys
      [ "$(dpkg-query -W -f='${Version}' archtoys)" = "$VERSION" ] || fail "apt did not install archtoys $VERSION"
      return
    fi
    echo "The APT repository doesn't list $VERSION yet ($i/20); waiting 30 s. apt sees:"
    apt-cache policy archtoys | sed 's/^/  /'
    sleep 30
  done
  fail "archtoys $VERSION never showed up in the APT repository (waited 10 minutes)"
}

install() {
  local url="https://github.com/$REPO/releases/download/v$VERSION"
  case "$channel" in
    appimage|appimage-zsync)
      appimage_host_libs
      curl -fsSL -o /opt/archtoys.AppImage "$url/Archtoys-$VERSION-x86_64.AppImage" \
        || fail "could not download Archtoys-$VERSION-x86_64.AppImage from the release"
      chmod +x /opt/archtoys.AppImage ;;
    deb)
      pkgs curl ca-certificates xvfb xdotool
      curl -fsSL -o /tmp/archtoys.deb "$url/archtoys_${VERSION}_amd64.deb" \
        || fail "could not download archtoys_${VERSION}_amd64.deb from the release"
      mirror_try apt-get install -y -qq /tmp/archtoys.deb
      [ "$(dpkg-query -W -f='${Version}' archtoys)" = "$VERSION" ] || fail "apt did not install archtoys $VERSION" ;;
    apt) apt_install ;;
    aur-bin) aur_install archtoys-bin ;;
    aur) aur_install archtoys ;;
    rpm) rpm_install ;;
    zypper) zypper_install ;;
    *) fail "unknown channel $channel" ;;
  esac
}

start() {
  local app=(archtoys)
  if [ "$channel" = appimage ]; then
    export APPIMAGE_EXTRACT_AND_RUN=1  # containers have no FUSE
    app=(/opt/archtoys.AppImage)
  fi
  HOME="$(mktemp -d)"
  export HOME DISPLAY=:99
  # -noreset: else Xvfb resets when its last client leaves and refuses the next app meanwhile
  Xvfb :99 -screen 0 1280x1024x24 -noreset >/tmp/xvfb.log 2>&1 &
  local xvfb=$!
  local x
  for x in $(seq 1 40); do
    xdotool getdisplaygeometry >/dev/null 2>&1 && break
    kill -0 "$xvfb" 2>/dev/null || break
    sleep 0.5
  done
  xdotool getdisplaygeometry >/dev/null 2>&1 || { cat /tmp/xvfb.log; fail_log /tmp/xvfb.log "the virtual display (Xvfb) is not accepting connections:"; }
  "${app[@]}" > /tmp/smoke.log 2>&1 &
  local pid=$!

  # running is not enough: the app could hang before drawing
  local window=""
  for _ in $(seq 1 20); do
    window="$(xdotool search --name '^Archtoys$' 2>/dev/null | head -n 1 || true)"
    [ -n "$window" ] && break
    sleep 0.5
  done
  sleep 8   # about 10 s in total
  if ! kill -0 "$pid" 2>/dev/null; then
    cat /tmp/smoke.log
    fail_log /tmp/smoke.log "the installed app exited within 10 seconds. Its last output:"
  fi
  if [ -z "$window" ]; then
    cat /tmp/smoke.log
    fail_log /tmp/smoke.log "the app is running but no window titled Archtoys appeared. Its last output:"
  fi
  echo "The app is running with its window after 10 s: OK"

  # a second launch must end by itself and leave exactly one copy
  timeout 30 "${app[@]}" > /tmp/second.log 2>&1 || { cat /tmp/second.log; fail_log /tmp/second.log "a second launch did not end by itself. Its last output:"; }
  cat /tmp/second.log
  local copies=0 dir name
  for dir in /proc/[0-9]*; do
    name="$(cat "$dir/comm" 2>/dev/null || true)"
    # a zombie isn't a running copy
    [ "$(awk '{print $3}' "$dir/stat" 2>/dev/null)" = Z ] && continue
    case "$name" in
        archtoys|archtoys-bin) copies=$((copies + 1));;
    esac
  done
  [ "$copies" = 1 ] || fail "after a second launch $copies copies of archtoys are running; it must be exactly 1"
  echo "A second launch left exactly one copy running: OK"
  cat /tmp/smoke.log
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null || true  # killed: not a failure
  # the AppImage's $pid is only its launcher: the app would keep the one-copy lock (no pkill here)
  for dir in /proc/[0-9]*; do
    case "$(cat "$dir/comm" 2>/dev/null || true)" in
      archtoys|archtoys-bin) kill "${dir#/proc/}" 2>/dev/null || true ;;
    esac
  done
  local left
  for _ in $(seq 1 50); do
    left=0
    for dir in /proc/[0-9]*; do
      case "$(cat "$dir/comm" 2>/dev/null || true)" in
        archtoys|archtoys-bin) [ "$(awk '{print $3}' "$dir/stat" 2>/dev/null)" = Z ] || left=1 ;;
      esac
    done
    [ "$left" = 0 ] && break
    sleep 0.2
  done

  # Issue #11: at SLINT_SCALE_FACTOR=1.5 the window lost a third of its size on each reopen.
  # Only a reopened window shrank, so close and reopen 3 times.
  case "$ID" in
    ubuntu|debian) pkgs dbus python3-xlib ;;
    fedora) pkgs dbus-daemon python3-xlib ;;
    arch) pkgs dbus python-xlib ;;
    opensuse-*) pkgs dbus-1-daemon python3 python3-python-xlib ;;
  esac
  # WM_DELETE_WINDOW like a close button (xdotool's windowclose destroys the window)
  cat > /tmp/close.py <<'PY'
import sys
from Xlib import display, X, protocol
d = display.Display()
w = d.create_resource_object("window", int(sys.argv[1]))
proto, delete = d.intern_atom("WM_PROTOCOLS"), d.intern_atom("WM_DELETE_WINDOW")
w.send_event(protocol.event.ClientMessage(window=w, client_type=proto, data=(32, [delete, X.CurrentTime, 0, 0, 0])), event_mask=X.NoEventMask)
# sync, not flush: the X server has the request before the connection closes (a busy one dropped it, v1.0.1)
d.sync()
PY
  HOME="$(mktemp -d)"
  export APP="${app[*]}" SLINT_SCALE_FACTOR=1.5
  local size w h
  size="$(dbus-run-session -- bash -c '
    win() { xdotool search --onlyvisible --name "^Archtoys\$" 2>/dev/null | head -n 1; }
    size() { xdotool getwindowgeometry "$(win)" 2>/dev/null | awk "/Geometry/ {print \$2}"; }
    # shown, and its size held for half a second (the app sets it as it shows), up to 20 s
    shown() { local last="" now; for _ in $(seq 1 40); do now="$(size)"; [ -n "$now" ] && [ "$now" = "$last" ] && return; last="$now"; sleep 0.5; done; }
    $APP > /tmp/scaled.log 2>&1 &
    app=$!
    shown
    xdotool windowsize "$(win)" 1000 760
    for _ in $(seq 1 50); do [ "$(size)" = 1000x760 ] && break; sleep 0.2; done
    for _ in 1 2 3; do
      python3 /tmp/close.py "$(win)"
      for _ in $(seq 1 50); do [ -z "$(win)" ] && break; sleep 0.2; done  # hidden
      timeout 30 $APP >/dev/null 2>&1; shown
    done
    xdotool getwindowgeometry "$(win)" 2>/dev/null | awk "/Geometry/ {print \$2}"
    kill $app 2>/dev/null' || true)"
  unset SLINT_SCALE_FACTOR
  w="${size%x*}"; h="${size#*x}"
  if [ -z "$size" ] || [ "$w" -lt 998 ] || [ "$w" -gt 1002 ] || [ "$h" -lt 758 ] || [ "$h" -gt 762 ]; then
    cat /tmp/scaled.log
    fail_log /tmp/scaled.log "with SLINT_SCALE_FACTOR=1.5 the window resized to 1000x760 was ${size:-gone} after 3 closes and reopens; it must stay 1000x760 (issue #11). Its output:"
  fi
  echo "The window keeps its size through closes at SLINT_SCALE_FACTOR=1.5 ($size): OK"
}

# Updates like AppImageUpdate and Gear Lever do, via the update information and the .zsync.
# Releases before 1.1.1 have none, so they get the one 1.1.1 embeds.
appimage_zsync_update() {
  local tool=/opt/appimageupdatetool info
  curl -fsSL --retry 3 -o "$tool" \
    "https://github.com/AppImageCommunity/AppImageUpdate/releases/download/2.0.0-alpha-1-20251018/appimageupdatetool-x86_64.AppImage" \
    || fail "could not download appimageupdatetool"
  echo "d976cdac667b03dee8cb23fb95ef74b042c406c5cbab3ff294d2b16efeaff84f  $tool" | sha256sum -c --quiet - \
    || fail "appimageupdatetool does not match its SHA-256"
  chmod +x "$tool"
  # no APPIMAGE_EXTRACT_AND_RUN: with it the runtime would start the app instead
  info="$(/opt/archtoys.AppImage --appimage-updateinformation 2>/dev/null | tr -d '\0' || true)"
  if [ -z "$info" ]; then
    info="gh-releases-zsync|Mujtaba1i|Archtoys|latest|Archtoys-*-x86_64.AppImage.zsync"
    echo "$PREV has no update information (it came before 1.1.1), so it is given: $info"
  else
    echo "$PREV's update information: $info"
  fi
  # The tool asks GitHub's API without a token, and runners share addresses: GitHub refused it 3
  # times in a row (HTTP 403, v1.3.0). So the .zsync is found here the way the tool finds it (the
  # files matching "*" and the pattern, the highest name first) in /release.json, which the
  # workflow fetched with its token, and the tool updates from that file
  case "$info" in
    "gh-releases-zsync|Mujtaba1i|Archtoys|latest|"*) ;;
    *) fail "unexpected update information: $info" ;;
  esac
  local pattern="*${info##*|}" url="" u
  for u in $(grep -o '"browser_download_url": *"[^"]*"' /release.json | sed 's/.*"\(https:[^"]*\)"/\1/'); do
    # shellcheck disable=SC2053 # the pattern is a glob on purpose, like the tool's fnmatch
    if [[ ${u##*/} == $pattern ]] && [[ $u > $url ]]; then url="$u"; fi
  done
  [ -n "$url" ] || fail "no file of v$VERSION matches the update information's pattern $pattern"
  echo "The update information leads to $url"
  APPIMAGE_EXTRACT_AND_RUN=1 "$tool" -u "zsync|$url" -O /opt/archtoys.AppImage > /tmp/update.log 2>&1 \
    || fail_log /tmp/update.log "appimageupdatetool failed:"
  cat /tmp/update.log
}

# PREV must update itself to VERSION with `archtoys --update`, reading this release from ARCHTOYS_UPDATE_API
update() {
  : "${PREV:?}" "${ARCHTOYS_UPDATE_API:?}"
  # openSUSE packages start with 1.2.0: no release before it to update from
  if [ "$channel" = zypper ] && [ "$(printf '%s\n' "$PREV" 1.2.0 | sort -V | head -n 1)" != 1.2.0 ]; then
    echo "$PREV had no openSUSE package: nothing to check."
    return 0
  fi
  local new="$VERSION"
  VERSION="$PREV" OLD_FROM_HISTORY=1 install
  VERSION="$new"
  local got
  case "$channel" in
    appimage-zsync)
      # appimageupdatetool follows the newest release, so only the newest tag can be checked
      if [ -n "${LATEST:-}" ] && [ "$LATEST" != "v$VERSION" ]; then
        echo "The newest release is $LATEST, not v$VERSION: appimageupdatetool would update to that one, so there is nothing to check."
        return 0
      fi
      appimage_zsync_update
      got="$(APPIMAGE_EXTRACT_AND_RUN=1 /opt/archtoys.AppImage --version 2>/dev/null | awk '{ print $2 }')" ;;
    appimage)
      APPIMAGE_EXTRACT_AND_RUN=1 APPIMAGE=/opt/archtoys.AppImage /opt/archtoys.AppImage --update 2>&1 | tee /tmp/update.log \
        || fail_log /tmp/update.log "archtoys --update failed:"
      got="$(APPIMAGE_EXTRACT_AND_RUN=1 /opt/archtoys.AppImage --version 2>/dev/null | awk '{ print $2 }')" ;;
    deb)
      archtoys --update 2>&1 | tee /tmp/update.log || fail_log /tmp/update.log "archtoys --update failed:"
      got="$(dpkg-query -W -f='${Version}' archtoys)"
      ! ls /tmp/tmp.*.deb >/dev/null 2>&1 || fail "the downloaded .deb was left behind in /tmp" ;;
    aur-bin|aur)
      ARCHTOYS_UPDATE_USER=builder archtoys --update 2>&1 | tee /tmp/update.log || fail_log /tmp/update.log "archtoys --update failed:"
      got="$(pacman -Q "archtoys${channel#aur}" | awk '{ print $2 }')"
      got="${got%-*}" ;;
    rpm|zypper)
      archtoys --update 2>&1 | tee /tmp/update.log || fail_log /tmp/update.log "archtoys --update failed:"
      got="$(rpm -q --qf '%{VERSION}' archtoys)" ;;
    *) fail "unknown channel $channel" ;;
  esac
  [ "$got" = "$VERSION" ] || fail_log /tmp/update.log "after archtoys --update the installed version is ${got:-unknown}, not $VERSION:"
  echo "$PREV updated itself to $VERSION: OK"
}

case "$cmd" in
  install|start|update) "$cmd" ;;
  *) fail "unknown command $cmd" ;;
esac
