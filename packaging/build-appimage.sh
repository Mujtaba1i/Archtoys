#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT_DIR}"

ARCH="${ARCH:-x86_64}"
VERSION="${1:-$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)}"

DIST_DIR="${ROOT_DIR}/dist"
APPDIR="${DIST_DIR}/AppDir"
TOOLS_DIR="${DIST_DIR}/tools"
APPIMAGE_NAME="Archtoys-${VERSION}-${ARCH}.AppImage"
APPIMAGE_PATH="${DIST_DIR}/${APPIMAGE_NAME}"

mkdir -p "${DIST_DIR}" "${TOOLS_DIR}"
rm -rf "${APPDIR}"
mkdir -p \
  "${APPDIR}/usr/bin" \
  "${APPDIR}/usr/share/applications" \
  "${APPDIR}/usr/share/icons/hicolor/256x256/apps"

# The release builds the binary once and passes it to every package
# (ARCHTOYS_PREBUILT=1 with target/release/archtoys already there).
if [ -n "${ARCHTOYS_PREBUILT:-}" ]; then
  echo "[1/5] Using the prebuilt target/release/archtoys"
  test -x target/release/archtoys
else
  echo "[1/5] Building release binary..."
  # No unwind tables: panic = "abort" never unwinds, 1.3 MB smaller (Cargo.toml)
  RUSTFLAGS="${RUSTFLAGS:-} -C force-unwind-tables=no" cargo build --release --locked
fi

echo "[2/5] Preparing AppDir..."
install -Dm755 "${ROOT_DIR}/target/release/archtoys" "${APPDIR}/usr/bin/archtoys-bin"
cat > "${APPDIR}/usr/bin/archtoys" <<'SH'
#!/usr/bin/env sh
HERE="$(dirname "$(readlink -f "$0")")"
export SLINT_BACKEND="${SLINT_BACKEND:-winit}"
exec "${HERE}/archtoys-bin" "$@"
SH
chmod +x "${APPDIR}/usr/bin/archtoys"

install -Dm644 "${ROOT_DIR}/packaging/archtoys.desktop" "${APPDIR}/usr/share/applications/archtoys.desktop"
install -Dm644 "${ROOT_DIR}/LICENSE" "${APPDIR}/usr/share/licenses/archtoys/LICENSE"
install -Dm644 "${ROOT_DIR}/data/colornames-LICENSE.txt" "${APPDIR}/usr/share/licenses/archtoys/colornames-LICENSE.txt"
install -Dm644 "${ROOT_DIR}/data/hamr-LICENSE.txt" "${APPDIR}/usr/share/licenses/archtoys/hamr-LICENSE.txt"
install -Dm644 "${ROOT_DIR}/packaging/archtoys-256.png" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/archtoys.png"
# AppStream metadata (v0.9.1): AppImageHub and software centers show its description
install -Dm644 "${ROOT_DIR}/packaging/io.github.Mujtaba1i.Archtoys.metainfo.xml" "${APPDIR}/usr/share/metainfo/io.github.Mujtaba1i.Archtoys.metainfo.xml"

cat > "${APPDIR}/AppRun" <<'SH'
#!/usr/bin/env sh
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="${HERE}/usr/bin:${PATH}"
# Programs the app starts (a browser) must not load our bundled libraries. The
# app hands them back the library path this AppImage was started with.
if [ "${LD_LIBRARY_PATH+set}" = set ]; then export ARCHTOYS_HOST_LD_LIBRARY_PATH="${LD_LIBRARY_PATH}"; fi
# Bundled libraries in usr/lib are loaded at runtime (dlopen) by winit.
export LD_LIBRARY_PATH="${HERE}/usr/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}"
exec "${HERE}/usr/bin/archtoys" "$@"
SH
chmod +x "${APPDIR}/AppRun"

# Libraries the binary loads at runtime with dlopen (winit: keyboard, cursor,
# input). linuxdeploy only bundles libraries the binary links to directly, so
# these would be missing on systems without them, and the app would exit with
# "Failed to open connection to X server". None of them are on the AppImage
# excludelist, so bundling them is safe. (GL, EGL, X11, xcb, fontconfig and
# wayland-client must come from the host and are not bundled.)
RUNTIME_LIBS=(
  libxkbcommon.so.0
  libxkbcommon-x11.so.0
  libXcursor.so.1
  libXi.so.6
  libXrender.so.1
)
mkdir -p "${APPDIR}/usr/lib"
for lib in "${RUNTIME_LIBS[@]}"; do
  path="$(ldconfig -p | awk -v l="${lib}" '$1 == l && /x86-64/ { print $NF; exit }')"
  if [[ -z "${path}" ]]; then
    echo "ERROR: ${lib} is not installed on the build machine, cannot bundle it." >&2
    exit 1
  fi
  cp -L "${path}" "${APPDIR}/usr/lib/${lib}"
  echo "Bundled ${lib} (from ${path})"
done

cp "${APPDIR}/usr/share/applications/archtoys.desktop" "${APPDIR}/archtoys.desktop"
cp "${APPDIR}/usr/share/icons/hicolor/256x256/apps/archtoys.png" "${APPDIR}/archtoys.png"

LINUXDEPLOY="${TOOLS_DIR}/linuxdeploy-${ARCH}.AppImage"
APPIMAGETOOL="${TOOLS_DIR}/appimagetool-${ARCH}.AppImage"

# linuxdeploy and appimagetool are our own copies on this repo's "build-tools"
# release (v1.2.0), each checked against packaging/build-tools.sha256 on every
# build, so a release never changes because an upstream "continuous" build did.
# The Build tools workflow tries the newest ones every week and opens a pull
# request that moves the pin. A copy is saved as <first 12 of its SHA-256>-<name>,
# so an older pin still downloads. TOOLS_URL: where the copies are.
TOOLS_URL="${TOOLS_URL:-https://github.com/Mujtaba1i/Archtoys/releases/download/build-tools}"
PINS="${ROOT_DIR}/packaging/build-tools.sha256"
for tool in "${LINUXDEPLOY}" "${APPIMAGETOOL}"; do
  name="$(basename "${tool}")"
  sum="$(awk -v n="${name}" '$2 == n { print $1 }' "${PINS}")"
  if [[ -z "${sum}" ]]; then
    echo "ERROR: ${name} has no SHA-256 in ${PINS}." >&2
    exit 1
  fi
  if ! echo "${sum}  ${tool}" | sha256sum -c --quiet - >/dev/null 2>&1; then
    echo "[3/5] Downloading ${name} (pinned ${sum:0:12})..."
    curl -fL --retry 3 -o "${tool}" "${TOOLS_URL}/${sum:0:12}-${name}"
    if ! echo "${sum}  ${tool}" | sha256sum -c --quiet -; then
      echo "ERROR: ${name} does not match its SHA-256 in ${PINS}." >&2
      exit 1
    fi
  fi
  chmod +x "${tool}"
done

# Update information (issue #72): AppImageUpdate, AppImageLauncher and Gear
# Lever find the newest AppImage through the .zsync file next to it on the
# newest GitHub release, and download only the parts that changed. appimagetool
# embeds it and writes the .zsync with zsyncmake. VERSION also becomes
# X-AppImage-Version in the AppImage's desktop file.
UPDATE_INFORMATION="gh-releases-zsync|Mujtaba1i|Archtoys|latest|Archtoys-*-${ARCH}.AppImage.zsync"
if ! command -v zsyncmake >/dev/null; then
  echo "ERROR: zsyncmake is missing (the zsync package): the AppImage's .zsync file can't be made." >&2
  exit 1
fi

echo "[4/5] Building AppImage..."
rm -f "${DIST_DIR}"/*.AppImage "${DIST_DIR}"/*.zsync

set +e
(
  cd "${DIST_DIR}"
  APPIMAGE_EXTRACT_AND_RUN=1 ARCH="${ARCH}" VERSION="${VERSION}" \
    LDAI_OUTPUT="${APPIMAGE_NAME}" LDAI_UPDATE_INFORMATION="${UPDATE_INFORMATION}" \
    "${LINUXDEPLOY}" \
    --appdir "${APPDIR}" \
    -e "${APPDIR}/usr/bin/archtoys-bin" \
    -d "${APPDIR}/usr/share/applications/archtoys.desktop" \
    -i "${APPDIR}/usr/share/icons/hicolor/256x256/apps/archtoys.png" \
    --output appimage
)
LINUXDEPLOY_EXIT=$?
set -e

if [[ ${LINUXDEPLOY_EXIT} -ne 0 ]]; then
  echo "linuxdeploy failed, falling back to appimagetool..."
  rm -f "${DIST_DIR}"/*.AppImage "${DIST_DIR}"/*.zsync
  # in dist/, where zsyncmake writes the .zsync
  (
    cd "${DIST_DIR}"
    APPIMAGE_EXTRACT_AND_RUN=1 ARCH="${ARCH}" VERSION="${VERSION}" \
      "${APPIMAGETOOL}" -u "${UPDATE_INFORMATION}" "${APPDIR}" "${APPIMAGE_PATH}"
  )
fi
if [[ ! -f "${APPIMAGE_PATH}" ]]; then
  echo "No ${APPIMAGE_NAME} was made." >&2
  exit 1
fi

echo "[5/5] Checking the update information..."
# no APPIMAGE_EXTRACT_AND_RUN here: with it the runtime would start the app
# instead of answering --appimage-updateinformation (it needs no FUSE)
GOT="$("${APPIMAGE_PATH}" --appimage-updateinformation | tr -d '\0')"
if [[ "${GOT}" != "${UPDATE_INFORMATION}" ]]; then
  echo "ERROR: --appimage-updateinformation says '${GOT}', not '${UPDATE_INFORMATION}'." >&2
  exit 1
fi
# the .zsync points at the AppImage by its name on the release
if ! grep -aqx "URL: ${APPIMAGE_NAME}" "${APPIMAGE_PATH}.zsync" 2>/dev/null; then
  echo "ERROR: ${APPIMAGE_NAME}.zsync is missing or doesn't point at ${APPIMAGE_NAME}." >&2
  exit 1
fi
CHECK_DIR="$(mktemp -d)"
(cd "${CHECK_DIR}" && "${APPIMAGE_PATH}" --appimage-extract archtoys.desktop >/dev/null)
if ! grep -qx "X-AppImage-Version=${VERSION}" "${CHECK_DIR}/squashfs-root/archtoys.desktop"; then
  echo "ERROR: the AppImage's desktop file has no X-AppImage-Version=${VERSION}." >&2
  exit 1
fi
rm -rf "${CHECK_DIR}"
echo "Update information: ${GOT}"

echo "Done."
echo "AppImage: ${APPIMAGE_PATH}"
echo "zsync:    ${APPIMAGE_PATH}.zsync"
