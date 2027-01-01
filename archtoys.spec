Name:           archtoys
Version:        1.3.5
Release:        1%{?dist}
Summary:        PowerToys-style tools for Linux: color picker, text extractor, screen ruler

License:        MIT
URL:            https://github.com/Mujtaba1i/Archtoys
Source0:        %{url}/archive/v%{version}/Archtoys-%{version}.tar.gz

# openSUSE may not define it (v1.2.0). Fedora does, so there this does nothing
%{!?_metainfodir:%global _metainfodir %{_datadir}/metainfo}

%if 0%{?suse_version}
# openSUSE Tumbleweed and Leap 16 (v1.2.0): the same libraries by their
# pkg-config names. Fedora's list follows, as before.
BuildRequires:  rust
BuildRequires:  cargo
BuildRequires:  pkgconfig
BuildRequires:  pkgconfig(x11)
BuildRequires:  pkgconfig(xcb)
BuildRequires:  pkgconfig(xcursor)
BuildRequires:  pkgconfig(xi)
BuildRequires:  pkgconfig(xrandr)
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(freetype2)
BuildRequires:  pkgconfig(gl)
BuildRequires:  pkgconfig(egl)
BuildRequires:  pkgconfig(dbus-1)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(wayland-protocols)
BuildRequires:  pkgconfig(xkbcommon)
BuildRequires:  pkgconfig(libpipewire-0.3)
BuildRequires:  desktop-file-utils
%else
# --- Core build toolchain ---
BuildRequires:  rust
BuildRequires:  cargo
BuildRequires:  pkgconf-pkg-config

# --- X11 / graphics libraries ---
BuildRequires:  libX11-devel
BuildRequires:  libxcb-devel
BuildRequires:  libXcursor-devel
BuildRequires:  libXi-devel
BuildRequires:  libXrandr-devel

# --- Font rendering ---
BuildRequires:  fontconfig-devel
BuildRequires:  freetype-devel

# --- OpenGL / GPU renderer (femtovg backend) ---
BuildRequires:  mesa-libGL-devel
BuildRequires:  mesa-libEGL-devel

# --- D-Bus (ksni tray + zbus portal) ---
BuildRequires:  dbus-devel

# --- Wayland ---
BuildRequires:  wayland-devel
BuildRequires:  wayland-protocols-devel
BuildRequires:  libxkbcommon-devel

# --- PipeWire (transitive dep pulled by scrap) ---
BuildRequires:  pipewire-devel

# --- Desktop integration ---
BuildRequires:  desktop-file-utils
%endif

Requires:       hicolor-icon-theme

# Libraries the app opens by name while it runs (winit and the renderer load
# them), so rpmbuild cannot see them in the binary. Written as sonames, so the
# package names do not matter. Without them a minimal install fails to start.
Requires:       libX11.so.6()(64bit)
Requires:       libxkbcommon.so.0()(64bit)
Requires:       libxkbcommon-x11.so.0()(64bit)
Requires:       libXcursor.so.1()(64bit)
Requires:       libXi.so.6()(64bit)
Requires:       libXrender.so.1()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libwayland-egl.so.1()(64bit)
Requires:       libEGL.so.1()(64bit)
Requires:       libGL.so.1()(64bit)
Recommends:     xdg-desktop-portal
%if 0%{?suse_version}
# openSUSE's names for the same packages (v1.2.0)
Recommends:     Mesa-dri
# Text Extractor (v0.7.0); Archtoys can also install it when it is turned on
Suggests:       tesseract-ocr
Suggests:       tesseract-ocr-traineddata-eng
%else
Recommends:     mesa-dri-drivers
# Text Extractor (v0.7.0); Archtoys can also install it when it is turned on
Suggests:       tesseract
Suggests:       tesseract-langpack-eng
%endif

%description
Archtoys is a set of PowerToys-style tools for Linux, inspired by Microsoft
PowerToys: a Color Picker, a Text Extractor and a Screen Ruler. It is built to
feel native on KDE Plasma and works on both Wayland and X11, with a hotkey for
each tool, light and dark themes and a system tray icon.

%prep
%autosetup -n Archtoys-%{version}

# Vendor all crate dependencies so the offline mock buildroot can compile
# without network access.
cargo vendor --locked vendor
mkdir -p .cargo
cat > .cargo/config.toml << 'EOF'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
EOF

%build
# Cargo.toml strips the binary; rpmbuild strips it itself and needs the symbols
# to make the debuginfo package, so keep them here. No unwind tables: panic =
# "abort" never unwinds, 1.3 MB smaller (30.03 MB -> 28.72 MB, see Cargo.toml).
export RUSTFLAGS="${RUSTFLAGS:-} -C force-unwind-tables=no"
cargo build --release --frozen --offline --config profile.release.strip=false

%install
rm -rf %{buildroot}

# Binary
install -Dm 0755 target/release/archtoys %{buildroot}%{_bindir}/archtoys

# .desktop file
install -Dm 0644 packaging/archtoys.desktop \
    %{buildroot}%{_datadir}/applications/archtoys.desktop

# what KDE Discover and GNOME Software show
install -Dm 0644 packaging/io.github.Mujtaba1i.Archtoys.metainfo.xml \
    %{buildroot}%{_metainfodir}/io.github.Mujtaba1i.Archtoys.metainfo.xml

# Icons — hicolor theme, all available sizes
install -Dm 0644 packaging/archtoys-16.png  \
    %{buildroot}%{_datadir}/icons/hicolor/16x16/apps/archtoys.png
install -Dm 0644 packaging/archtoys-22.png  \
    %{buildroot}%{_datadir}/icons/hicolor/22x22/apps/archtoys.png
install -Dm 0644 packaging/archtoys-24.png  \
    %{buildroot}%{_datadir}/icons/hicolor/24x24/apps/archtoys.png
install -Dm 0644 packaging/archtoys-32.png  \
    %{buildroot}%{_datadir}/icons/hicolor/32x32/apps/archtoys.png
install -Dm 0644 packaging/archtoys-48.png  \
    %{buildroot}%{_datadir}/icons/hicolor/48x48/apps/archtoys.png
install -Dm 0644 packaging/archtoys-64.png  \
    %{buildroot}%{_datadir}/icons/hicolor/64x64/apps/archtoys.png
install -Dm 0644 packaging/archtoys-128.png \
    %{buildroot}%{_datadir}/icons/hicolor/128x128/apps/archtoys.png
install -Dm 0644 packaging/archtoys-256.png \
    %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/archtoys.png
install -Dm 0644 packaging/archtoys-512.png \
    %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/archtoys.png

# Validate the installed .desktop entry
desktop-file-validate %{buildroot}%{_datadir}/applications/archtoys.desktop

%post
/usr/bin/update-desktop-database &>/dev/null || :
/usr/bin/gtk-update-icon-cache -q -t -f %{_datadir}/icons/hicolor &>/dev/null || :

%postun
/usr/bin/update-desktop-database &>/dev/null || :
/usr/bin/gtk-update-icon-cache -q -t -f %{_datadir}/icons/hicolor &>/dev/null || :

%files
%license LICENSE data/colornames-LICENSE.txt data/hamr-LICENSE.txt
%doc README.md
%{_bindir}/archtoys
%{_datadir}/applications/archtoys.desktop
%{_metainfodir}/io.github.Mujtaba1i.Archtoys.metainfo.xml
%{_datadir}/icons/hicolor/16x16/apps/archtoys.png
%{_datadir}/icons/hicolor/22x22/apps/archtoys.png
%{_datadir}/icons/hicolor/24x24/apps/archtoys.png
%{_datadir}/icons/hicolor/32x32/apps/archtoys.png
%{_datadir}/icons/hicolor/48x48/apps/archtoys.png
%{_datadir}/icons/hicolor/64x64/apps/archtoys.png
%{_datadir}/icons/hicolor/128x128/apps/archtoys.png
%{_datadir}/icons/hicolor/256x256/apps/archtoys.png
%{_datadir}/icons/hicolor/512x512/apps/archtoys.png

%changelog
* Fri Jan 01 2027 Mujtaba1i <mujtaba1i@github> - 1.3.5-1
- the frozen screen stays sharp on monitors with a lower scale than the highest one
- mixed scaling: the pointer's exact pixel, all monitors captured at once
- mixed scaling: pointer pixels at every scale, box corners and sizes, one-output captures
- mixed scaling: arrow keys across monitors, kept boxes and their size
- File Locksmith: see which programs are using a file or folder, from the right-click menu, and end them
- CI: File Locksmith's end to end tests
- Releases: people whose pull requests are merged are thanked by name
- File Locksmith in the README, and the roadmap: Always on Top, MediaMorph, Flathub, ZoomIt
- Adding File Locksmith image to the README
- zbus 5.19.3, it fixes a D-Bus deadlock (RUSTSEC-2026-0752)
- mixed scaling: Shift+Arrow across monitors moves 10 screen pixels in all
- mixed scaling: arrow keys keep their row across monitors, and each monitor's own screenshot is used on more layouts
- Screen Ruler and Text Extractor: a box at the screen's far right or bottom edge keeps its last pixel
- CI: the box corner test: a box crossing from the 100%% monitor onto the 125%% one, and the pointer's last pixel

* Wed Dec 30 2026 Mujtaba1i <mujtaba1i@github> - 1.3.3-1
- QRunner: a long link under To scrolls (#93)
- CI: the search speed test times each keystroke 500 times
- CI: the benchmark's text capture, QRunner and PowerRename rows measure (#90, #91, #92)
- CI: fuzzing reports what it ran and found, on 7 parts of the app (#94)
- CI: the Actions cache keeps what gets used (#89)
- CI runs again, its cache settings were in the wrong place
- the D-Bus library's security fixes (RUSTSEC-2026-0740, RUSTSEC-2026-0741)

* Mon Dec 28 2026 Mujtaba1i <mujtaba1i@github> - 1.3.2-1
- QRunner: a ha.mr code shows the link it leads to (#86)
- Archtoys no longer does at every start what it only needs later
- CI: the benchmark's text capture row measures, and QRunner has its rows (#87)
- CI: pull requests skip the RPM jobs (#88)
- CI: fuzz tests with ClusterFuzzLite (#88)

* Mon Dec 28 2026 Mujtaba1i <mujtaba1i@github> - 1.3.1-1
- QRunner: reads hard codes, and a code's box fits the code
- QRunner: in Scan the screen, click codes to keep up to 3 boxes open
- QRunner: a ha.mr link is never shortened again
- CI: the AppImage update check finds its .zsync with the workflow's token
- CI: the benchmark's text capture row and leak test measure again
- README with the install commands in one table, and QRunner's screenshot

* Sun Dec 27 2026 Mujtaba1i <mujtaba1i@github> - 1.3.0-1
- FancyZones: on GNOME 51, the zones show again while dragging a window with Shift
- Updates: a change's details show as sub-points under it, in the release notes and the update dialog
- CI: a failed Color names run opens an issue, and the next good run closes it
- CI: the update notes code is formatted as cargo fmt wants
- Packages: every download on the release comes with signed proof of where it was built
- CI: Color names opens its pull request as its own app, so CI runs on it without an approval
- CI: the Tesseract install check waits longer between tries when a mirror fails
- CI: Scorecard skips the 7 unmaintained libraries that come through Slint, ksni and zbus 5
- Color Picker: color names updated from meodai/color-names v14.90.0 (32008 names)
- Packages: x11rb 0.13 again, the version winit, arboard and softbuffer use, so it is built once
- QRunner: a new toy that reads QR codes and barcodes on the screen and makes QR codes
- Settings: a search at the top finds any setting by its name or description
- App: when Archtoys crashes, the reason is kept and Report a problem adds it to the bug report
- FancyZones: on KDE, the Snap Assistant opens once, not twice at the end of its animation
- CI: the GNOME check passes on GNOME 51 (issue #80)
- SECURITY.md, how to report a security problem privately
- README with QRunner, the install section as a table, and a privacy note about ha.mr
- CI: zbus's security advisory RUSTSEC-2026-0724 waits until 2027-02-28
- App: bug reports hide your user name only where it is a word of its own

* Wed Dec 23 2026 Mujtaba1i <mujtaba1i@github> - 1.2.1-1
- CI: a draft made public by hand still gets the AUR, APT, Flathub and the checks
- CI: copr-cli installed pinned by hash, and the package check's image pull gets 3 tries
- Color Picker: the color names are read inside the app again, not unpacked and copied at every start
- FancyZones: on GNOME, a window dropped while letting go of Shift lands in its zone
- CI: the release benchmark compares 4 releases, warns about slow drift, and gives each build its own cache folder
- CI: GNOME's portal pick in the benchmark gets numbers again
- CI: openSUSE gets the window checks and the update from the release before
- CI: a startup budget fails a change that makes starting read or keep much more than the latest release
- README images described, PowerRename and Image Resizer link to their own wiki pages

* Wed Dec 23 2026 Mujtaba1i <mujtaba1i@github> - 1.2.0-1
- PowerRename: S.P.R fills in Search for with what the names share, pictures change format with ImageMagick, and the All tab lists everything
- Image Resizer: rotate and flip in Custom, each picture its own turn or the same turn for all
- FancyZones: Win + Ctrl + a number puts a window in a zone, Win + Ctrl + Page Down cycles the windows in a zone, and a new Snap Assistant strip
- Awake: a GNOME Quick Settings tile, hidden when Caffeine has its own
- Screen Ruler: measure in scaled pixels, as apps see them, instead of screen pixels
- Color Picker: 32,007 color names from meodai/color-names v14.89.0, the index stored compressed and unpacked once
- Size: Archtoys is 2.2 MB smaller, the licenses page is stored compressed
- 28 bugs found by bug hunts and the end-to-end tests, each with a test so it can't come back
- Packages: openSUSE Tumbleweed and Leap 16 RPMs through COPR, and AppImage update information for AppImageUpdate (issue #72)
- CI: RPMs built and compared on Fedora and openSUSE, COPR packs the release's binary, pinned AppImage tools, zizmor and Scorecard, and end-to-end checks for every new feature
- README redone, install commands for every channel, desktop support and places for screenshots
- CI: the RPM check runs on Fedora again, and the build-tools pre-release no longer starts a Flathub update
- Packages: the RPM packed from the release's binary builds on Fedora again
- FancyZones: Win + Ctrl + a number works on GNOME, whose own Super + Ctrl + 1 to 9 the helper takes over while on
- CI: the Text Extractor's Tesseract install is checked on openSUSE Leap 16 too

* Fri Dec 18 2026 Mujtaba1i <mujtaba1i@github> - 1.1.0-1
- CI: the benchmark can't hang any more: a second start that finds no running copy is ended after 10 s, and the leak test stops when the copy is gone
- Text Extractor: openSUSE gets its own install and update check (zypper), and a Tesseract that's already installed is offered at once on any system
- Home: Home lists only the toys' names and how to start them, with a Settings switch, Show what each toy does, off at first
- PowerRename: rename many files at once from the right-click menu, with a preview of every new name
- chacha20poly1305 0.11
- FancyZones: on GNOME the window goes to the zone where you let go
- Text Extractor: the Find the font button fits its text
- CI: apt tries downloads again, and says why when it still fails
- CI: the benchmark is its own workflow, started with the package check
- CI: a release stays a draft until every package is attached
- CI: tests wait for what they check instead of fixed pauses, and PowerRename's end to end tests
- PowerRename: the right-click entry says just PowerRename
- FancyZones: on KDE Plasma 6 the Snap Assistant lights the zone the window will go to
- CI: the Plasma window checks wait for the window by the clock, and the GNOME formats check waits for its panel
- CI: the GNOME formats check scrolls to Customize, below the window since Settings has its Home section

* Sat Dec 12 2026 Mujtaba1i <mujtaba1i@github> - 1.0.2-1
- Hotkeys: on X11 Archtoys waits for its hotkeys instead of looking every 50 ms (20 wakeups a second at idle, now none), and a press is seen at once
- FancyZones: the Snap Assistant on KDE Plasma 6 while Shift is held, and on X11 drags are followed by events (no wakeups until a drag)
- Text Extractor, Screen Ruler: on X11 the screen is taken straight from memory, never through a picture file in /tmp
- Text Extractor: asks the package manager about a Tesseract update once a day, not at every start
- Updates: the release notes come in sections (Features, Fixes, Pull requests and more), on GitHub and in the update window
- CI: GNOME's late overview no longer takes the clicks (the GNOME X11 failure), every wait gives a busy machine more time, and FancyZones on X11 and the Snap Assistant on KDE are checked
- CI: the benchmark compares three releases, also on GNOME and KDE Plasma (Wayland), all machines at once, with new rows (text capture, the hotkey, FancyZones on, disk writes, 2 minutes idle, a full history) and fewer runs dropped as outliers
- README: the Snap Assistant on KDE Plasma 6, and the roadmap

* Thu Dec 10 2026 Mujtaba1i <mujtaba1i@github> - 1.0.1-1
- Slint 1.19 (PR #62): copying on Wayland works again, the window keeps its smallest size on every show, and big buffers give their memory back
- Updates: the memory of GitHub's answer goes back to the system after each check
- Text history: the key comes from getrandom and the tests use random keys (CodeQL)
- Text Extractor: Find font and Search again open the font finder again
- Color Picker: Compare checks against white and black (click one to change it), the formats drag smoothly, and the card's gradient goes lighter in light mode
- Awake: the tray window opens above the panel and grows upward
- FancyZones: the Snap Assistant works on KDE Plasma, and the X11 watcher sleeps while FancyZones is off
- CI: the close check waits for the X server (the X11 flake), and Compare and five closes in a row are checked
- CI: each automation reuses one issue, and the GNOME check runs at 17:12 UTC on the 3rd
- Dependabot: skips blocking 1.7.0 (its idle threads wake every 500 ms), the lock file keeps 1.6.2 until a fixed release
- CI: the benchmark's leak line says how many picks it made
- README: FancyZones, Compare against white and black, and a shorter roadmap (only what is next)
- Security: serde_json 1.0.157 (RUSTSEC-2026-0649 and two more), and the quick-xml ignores go (Slint 1.19 brings 0.41)
- Screenshot to clipboard: switching it on also turns on images in Plasma's clipboard history (Meta+V), never off again
- Window: it keeps its smallest size when it comes back from the tray on Wayland (Slint makes it again without its limits), set by Slint itself, nothing done to the shown window
- Awake: the tray window stays where it opened when a length is clicked (it climbed to the top on Plasma 6)
- FancyZones: the Snap Assistant can be switched off, and on KDE Plasma (Wayland) it waits for v1.0.2 (with Shift), so KWin's own tiles and previews work as before
- CI: the window keeps its smallest size after a close, and on KDE a dragged window shows nothing of Archtoys
- README: the Snap Assistant on GNOME and X11, on KDE Plasma in v1.0.2
- CI: an empty answer from a KWin script is seen at once, so the Plasma 5 window checks no longer run out of time

* Fri Dec 04 2026 Mujtaba1i <mujtaba1i@github> - 1.0.0-1
- KDE: the frozen screen keeps the Archtoys window when Minimize on pick is off (#54)
- CI: the benchmark checks memory over 50 runs, 4K captures and the Screen Ruler's speed, and runs on GNOME too (#55)
- CI: the GNOME X11 checks run again
- GNOME: the helper extension is only offered on GNOME 46 and newer
- Updates: the update dialog shows what's new in the release (#53), and Check now still works while GitHub's API is limiting requests
- Find the font: Google fonts download without asking GitHub's API, which allows 60 asks an hour (once used up, the guesses weren't drawn and Check now failed)
- Text Extractor: the history and its pictures are encrypted on disk, and every entry keeps its picture for 30 days
- Image Resizer: pictures are recognized by what they are, not their name, and the Custom window says what happens to each file
- Screen Ruler: a measured box can be moved and resized, also with Ctrl + arrows (#56)
- Color Picker: the scroll wheel zooms the magnifier and a middle click resets it
- FancyZones (off until switched on): cut each screen into zones, hold Shift while dragging a window to drop it on one, use the Snap Assistant at the top of the screen or Win + arrow keys (KDE Plasma uses KWin's own tiles)
- The new look: a sidebar, new fonts and icons, and every page redesigned in light and dark
- README: New look in place
- Color Picker: a search button beside the hotkey opens the color search, as Ctrl+F does
- CI: the checks click the Screenshot switch where Home has it now, and the saved window size is above v1.0.0's smallest
- Frozen screen: waits for GNOME on X11 to make the window full screen, instead of giving up while it's still under the top bar
- CI: the app runs without an input method, so a dead ibus can't swallow the close button's message
- Release: the Flatpak sources job pushes to main with the deploy key, like the release commit does
- Release: a failing Flatpak sources job opens an issue, and a test keeps every release job in the report
- Color Picker: a quick Esc tap cancels a pick on X11 (it was missed, and the magnifier stayed on the screen)
- CI: each click waits until the window is shown and stays put, and the input method setting is gone again

* Wed Dec 02 2026 Mujtaba1i <mujtaba1i@github> - 0.9.4-1
- GNOME: the Archtoys helper, and captures without the mouse pointer on KDE and GNOME
- CI: GNOME (Wayland, and with the helper), Awake and Image Resizer checks, and a GNOME check every 3 months
- CI: the release benchmark runs on two machines and leaves out runs far from the others

* Fri Nov 27 2026 Mujtaba1i <mujtaba1i@github> - 0.9.3-1
- CI: the package checks no longer fail at random when apt, dnf or pacman lists several versions
- Archtoys starts fast again: the window shows about 5 times sooner than in v0.9.1 and v0.9.2
- Image Resizer: a notification when it's done instead of a window (Settings, Micro-toys turns it off)
- CI: the benchmark measures more times, for steadier numbers

* Fri Nov 27 2026 Mujtaba1i <mujtaba1i@github> - 0.9.2-1
- Release: each new version is sent to Flathub as a pull request
- Software centers and Flathub: the app's description lists each release and its changes
- APT repository: its index no longer lists its own previous copy
- CI: the APT package check shows apt's warnings when a version doesn't show up
- Flatpak: built on the newer 26.08 runtime

* Fri Nov 27 2026 Mujtaba1i <mujtaba1i@github> - 0.9.1-1
- Flatpak: Archtoys runs as a Flatpak with every toy working, ready for Flathub
- New CI job to automatically update cargo-sources.json + AppImage: it carries the app's description, for AppImageHub and app stores

* Thu Nov 26 2026 Mujtaba1i <mujtaba1i@github> - 0.9.0-1
- Fixed readme
- Awake: keep your computer awake for as long as you choose, from its page or the tray (inspired by Vorssaint)
- Debian and Ubuntu: an APT repository, so updates come with apt
- CI: the end-to-end test also opens Awake and resizes a picture with Image Resizer
- README and the app's description: Awake, Image Resizer and the APT repository
- Fix APT repository package path

* Wed Nov 25 2026 Mujtaba1i <mujtaba1i@github> - 0.8.4-1
- Maintenance release

* Wed Nov 25 2026 Mujtaba1i <mujtaba1i@github> - 0.8.3-1
- Updates: a Check now button in Settings, and the first check comes 5 seconds after the start
- CI: the search speed is timed in the real app, against a 5 ms budget
- Release: the version bump and new supporters no longer run CI a second time
- README: shorter, with the details moved to the wiki

* Tue Nov 24 2026 Mujtaba1i <mujtaba1i@github> - 0.8.2-1
- Home: the toy icons' corners are smooth again
- Release: only the files users download are attached

* Mon Nov 23 2026 Mujtaba1i <mujtaba1i@github> - 0.8.1-1
- README: Updated Homepage image
- Security: a library the app uses gets its fix for a reported flaw
- CI: steadier and faster: slow Ubuntu servers switch to another mirror, downloaded packages are kept, and updates are tested
- Release: the app is built once for every package, and the release commit gets past the Require CI rule
- NEW! Archtoys tells you when a new version is out and updates itself the way you installed it
- CI: skipping the screen ruler in Wayland, Plasma 6

* Thu Nov 19 2026 Mujtaba1i <mujtaba1i@github> - 0.8.0-1
- Small wording change in readme
- Contributing: say that CodeRabbit reviews pull requests
- CI: a job for each kind of check, side by side, and the app tested on KDE Plasma (Wayland)
- NEW! Micro-toys, starting with Screenshot to clipboard, and a safer, smaller Archtoys
- CI: runs on Ubuntu 24.04, opens an issue when it fails, and folds what passed
- Micro-toys: switched on only on Home, a second hotkey shows, and archtoys --screenshot always works
- CI: the unit tests run on Ubuntu 26.04 again
- Two icons nothing used are gone
- CI: on KDE Plasma 6, the sidebar's ruler check is skipped with the reason
- CI: Text Extractor's install check runs on Ubuntu 26.04 again

* Sat Nov 14 2026 Mujtaba1i <mujtaba1i@github> - 0.7.5-1
- CI: the package check no longer races the X server, and its issue shows the log
- Screen Ruler: a box across two screens is filled on both
- NEW! Font finder: which font is that text in? And Text Extractor reads better

* Thu Nov 12 2026 Mujtaba1i <mujtaba1i@github> - 0.7.4-1
- Slint 1.18: smaller and lighter
- CI: the end-to-end test runs on every push, failures name the real error, and the benchmark is fair to both builds
- CI: fixed e2e test profile
- Dependabot: major versions come as thier oen pull request
- Restructure files:the frozen screen is shared, the interface is split by toy, and each toy wires its own buttons
- NEW TOY! Screen Ruler: measure anything on screen
- README changes plus conduct and a contributing guide
- CI: the end-to-end test keeps each app in its own profile
- CI: the release works with the newer checkout step

* Tue Nov 10 2026 Mujtaba1i <mujtaba1i@github> - 0.7.3-1
- Tests: the appimage package check closes the app not the launcher
- The window opens at its saved size straight away when Archtoys is scaled on its own (SLINT_SCALE_FACTOR), instead of jumping to it, which on KDE could move it (issue #11). Report a problem counts each screen once and names the picker used last time. The menu button lines up with the sidebar's icons and the page name with the page. Buy me a coffee in Settings: a one-time tip on Ko-fi
- Tests: libraries with known security holes fail CI (cargo deny advisories)
- KDE Discover and GNOME Software show Archtoys' description, a screenshot and a Donate link; supporters who choose to be public are thanked in SUPPORTERS.md; releases come with SHA256SUMS
- Tests: CI checks formatting, common mistakes, libraries with known security holes, the software-center file and the support page, each explaining what failed; failure issues show the job's log again; a fairer benchmark with more numbers, also for pull requests; Dependabot
- README: Buy me a coffee, v0.7.3 done, the font finder moves to v0.7.4, then the Screen Ruler and Awake
- Tests: the window-place test waits longer
- fixed 2 known security holes (webbrowser , pulldown-cmark)

* Sun Nov 08 2026 Mujtaba1i <mujtaba1i@github> - 0.7.2-1
- CI: a shorter text extractor report
- The color picker works again on two or more monitors on KDE Plasma (Wayland): the screens no longer stay black (issue #12). Report a problem also adds Archtoys' last messages, and fills in the desktop's version, the screens and their scale, Archtoys' own scale, CPU or OpenGL, and Text Extractor's state. archtoys --version (or -v) prints the version. The window keeps its size and its place: with Archtoys scaled on its own (SLINT_SCALE_FACTOR) it no longer gets a third smaller each time it is opened again, and on KDE Plasma (Wayland) it opens where you left it, also after a restart. Drag the bar at the top to move the window, for desktops that show no title bar (issue #11)
- Tests: on KDE Plasma 5 and 6 (Wayland) the window must open where it was closed and the color picker must get ready on 1 and 2 monitors (a new CI job); package checks: the window must keep its size through closes and reopens with SLINT_SCALE_FACTOR=1.5, and zombie processes no longer count as running copies
- CI e2e test (NOT IMPLEMENTED YET WILL BE IMPLEMENTED WHEN THE DEVELOPER WANT TO!)
- README: v0.7.1 and v0.7.2 done, the font finder moves to v0.7.3; Text Extractor uses the internet only to download languages; moving the window by its top bar
- Fixed window for the window to open where is closed on slow computer (KDE Plasma, Wayland)
- the window opens where is closes
- the color picker no longer freezes with two or more moniters
- Tests: the window-place test reads the settings it writes

* Fri Nov 06 2026 Mujtaba1i <mujtaba1i@github> - 0.7.1-1
- Text Extractor reads other languages far better: 98%% of the text right across 24 languages (80%% before), from a word to a paragraph, in images and headings too; Arabic, Korean, Thai, Hindi, Bengali, Urdu and Chinese went from under 65%% to over 93%%. The first time it meets text that isn't clearly English it downloads its languages once (about 32 MB). Archtoys is also 12%% smaller and starts with less memory and CPU
- Benchmark: both builds start equally cold (the first build measured paid a fresh machine's one-off costs, which showed as a slow first start)
- README: a Text Extractor section with pictures, which languages it reads, Home; roadmap: v0.7.1 improvements, the font finder in v0.7.2
- README: updated old images to the new interface redesign

* Thu Nov 05 2026 Mujtaba1i <mujtaba1i@github> - 0.7.0-1
- Text Extractor, the second toy: drag over any text on screen to copy it, on every monitor, Wayland and X11; it finds the language by itself and downloads a language's data the first time it's needed, shows a toolbar on the selection (Copy, Copy as one line, Open) or copies and closes at once, and keeps a history of the last 500 texts with their language, how sure it is and the text size. It's off until you press Turn on, which installs Tesseract with your password on Arch, Fedora, Debian, Ubuntu and their families. Hotkey Ctrl+Super+T, or archtoys --extract. Enter copies at any moment, and only what you copy or open goes to the history. Your own languages (system language, keyboard layouts, input methods) are read first, so Arabic, Korean and mixed text read right; Chinese, Japanese and Thai keep their text unspaced. Archtoys now has a sidebar (only its icons, or all of it) and a Home page with your recent color and text to move between toys, settings for the app and each toy, and an About page with credits and every open-source licence. Color history keeps the last 500 colors
- CI: checks Text Extractor's accuracy, tests Turn on on Arch, Fedora and Debian, checks every dependency's licence; releases include the licence list
- README: Text Extractor, the sidebar and Home, and the roadmap
- CI: Arabic below 90%% gives warning not a failure

* Wed Nov 04 2026 Mujtaba1i <mujtaba1i@github> - 0.6.2-1
- The release benchmark installs the app's libraries and shows why a build didn't start
- Color editor with compare: the pen on the middle shade opens it to change saturation, brightness and hue or type in your first two formats, and Compare puts a picked or typed color next to yours with their contrast ratio. Clicking anywhere on a format box now puts the cursor in it
- Tests: pick colors on a virtual screen with two monitors in CI
- Picking works on every monitor: on Wayland the frozen screenshot covers all your monitors (also with different scaling per monitor) and the magnifier shows at once; on X11 the preview stays on the monitor you pick on. The arrow keys move the pick one pixel and Enter picks it, and the value next to the cursor is in your first format. Lighter and quicker: the window is now drawn on the CPU instead of with OpenGL, so Archtoys uses about a third of the memory (about 35 MB), starts in half the time and looks the same; the color names and the search index come ready-built instead of being worked out at every start, and memory the app no longer needs goes back to the system. Also: the color editor's Cancel and Use buttons and its two format boxes are the same width, on black or white only the middle shade has the pen, the little square in the picker's magnifier is sharp, and no thin dark lines between the shades
- Benchmark: shows the first (cold) start apart from the later ones and the app's own memory, and warns above 100 MB; the search speed test takes the median of 7 timings
- README: the color editor, picking on every monitor and with the arrow keys, and the window drawn on the CPU (and how to build the OpenGL version)
- New README images

* Fri Oct 30 2026 Mujtaba1i <mujtaba1i@github> - 0.5.1-1
- fixed corrupted package-test script
- New HWB color format, typed values like hsl(50, 60%%, 70%%) stay as typed, the window remembers its size, the theme fades between light and dark, typing works right after Ctrl+F, the selected shade is marked, and history skips repeats
- Release notes list only the changes since the previous release, and every release is benchmarked against the previous one
- README: HWB and new screenshots
- Fixed the release script stopping before publishing

* Wed Oct 28 2026 Mujtaba1i <mujtaba1i@github> - 0.5.0-1
- UI finished
- README
- functionality DONE!
- ready to publish
- changed dependencies
- test
- v0.1.1 and fix AUR build
- v0.1.2
- fixed
- Fix light-mode text and icon install
- fixed a bug v0.1.5
- Release 0.1.6 with updated lockfile
- fix
- Fix tray icon + install proper icon sizes
- Add GitHub Actions release workflow
- Install fontconfig deps in CI
- Install X11 deps in CI
- Install xcb-shm deps in CI
- Fix release artifact name
- Grant release write permissions to workflow
- Fix picker overlay window lifecycle and release v0.1.8
- Fix settings panel overflow and release v0.1.9
- Prepare v0.2.1: tray-start fix, AppImage pipeline, repo cleanup
- Added Fedora Copr .spec file
- Copr build bug fix
- bug fix copr and rpm file workflow added
- bug fix copr
- bug fixes & copr release
- fix: vendor crates and fix spec for offline Copr buildroot
- ci: add manual trigger option for release-rpm workflow
- release-rpm fix
- modifified README.md
- Configure separate automated AUR deployment workflows
- Consolidate release workflows, fix AUR packaging, add one-time AUR hotfix
- Remove one-time AUR hotfix
- Build release binaries on ubuntu 22.04
- Bundle runtime and add smoke test
- Automate version bump, changelog and failure reports on release
- Add pixel magnifier and live preview on Wayland, desktop-managed hotkey, input validation, and fix color accuracy and crash bugs
- New README with screenshots
- Fixing README image missing
- README added aur link
- fix app icon wayland
- making releases wait for CI
- add color names, CMYK, HSLA, OKLCH and OKLab
- Color name license and readme update
- Follow COPR builds until the RPMs are attached
- New workflow to create .deb file
- fixed a bug with copr watcher in the CI
- new testing and releasing methods
- adding a report button and fixing a text color big
- The Fedora package now requires the libraries Archtoys loads while it runs
- Say so when no fonts or no browser are available, and keep the AppImage's libraries away from the browser
- Package checks now confirm a window appears and a second launch leaves one copy
- fixing package-test script to include archtoys-bin
- Added a search bar for name hex rgb and so, fixed a wayland pick bug, removed unused compiled crates
- Starting hidden at login no longer leaves a stuck window in the taskbar, and the tray icon appears even when the panel starts after Archtoys (#7)
- Minimize on Pick now keeps the window where you put it on KDE Plasma (Wayland)
- Fixed a bug in package-test for .deb:ubuntu24.04 and a bug for the last log lines not appearing in opened issue by the script
- New logo and app icon
- New look:first format in big on a color card, typing numbers like 255, 70, 162 in rgb is fine, named shades, a settings page, Light/Dark/System theme, and a tray dot with picked color
- CI reports how fast color search answers each keystroke
- README: new screenshots and the new look

* Mon Oct 26 2026 Mujtaba1i <mujtaba1i@github> - 0.4.1-1
- Starting hidden at login no longer leaves a stuck window in the taskbar, and the tray icon appears even when the panel starts after Archtoys (#7)
- Minimize on Pick now keeps the window where you put it on KDE Plasma (Wayland)

* Sat Oct 24 2026 Mujtaba1i <mujtaba1i@github> - 0.4.0-1
- fixing package-test script to include archtoys-bin
- Added a search bar for name hex rgb and so, fixed a wayland pick bug, removed unused compiled crates

* Sat Oct 17 2026 Mujtaba1i <mujtaba1i@github> - 0.3.3-1
- The Fedora package now requires the libraries Archtoys loads while it runs
- Say so when no fonts or no browser are available, and keep the AppImage's libraries away from the browser
- Package checks now confirm a window appears and a second launch leaves one copy

* Sat Oct 17 2026 Mujtaba1i <mujtaba1i@github> - 0.3.2-1
- fixed a bug with copr watcher in the CI
- new testing and releasing methods
- adding a report button and fixing a text color big

* Fri Oct 09 2026 Mujtaba1i <mujtaba1i@github> - 0.3.1-1
- Follow COPR builds until the RPMs are attached
- New workflow to create .deb file

* Fri Oct 02 2026 Mujtaba1i <mujtaba1i@github> - 0.3.0-1
- add color names, CMYK, HSLA, OKLCH and OKLab
- Color name license and readme update

* Fri Oct 02 2026 Mujtaba1i <mujtaba1i@github> - 0.2.7-1
- Fixing README image missing
- README added aur link
- fix app icon wayland
- making releases wait for CI

* Thu Oct 01 2026 Mujtaba1i <mujtaba1i@github> - 0.2.6-1
- Automate version bump, changelog and failure reports on release
- Add pixel magnifier and live preview on Wayland, desktop-managed hotkey, input validation, and fix color accuracy and crash bugs
- New README with screenshots

* Wed Sep 30 2026 Mujtaba1i <mujtaba1i@github> - 0.2.5-1
- Bundle runtime libraries in the AppImage and add a smoke test

* Wed Sep 30 2026 Mujtaba1i <mujtaba1i@github> - 0.2.4-1
- Build release binaries on Ubuntu 22.04

* Wed Sep 30 2026 Mujtaba1i <mujtaba1i@github> - 0.2.3-1
- Vendor crates and fix spec for offline Copr buildroot
- Add manual trigger option for release-rpm workflow
- Consolidate release workflows and fix AUR packaging

* Thu Jul 16 2026 Mujtaba1i <mujtaba1i@github> - 0.2.2-1
- Fix StartupWMClass and StartupNotify in .desktop for correct icon in KDE/GNOME
- Minimize-to-tray on close (no modal), new setting-minimize-tray toggle
- Fix ghost taskbar icon on KDE autostart via StartupNotify=false
- Install hicolor icons at all available sizes
- Add missing BuildRequires: mesa, dbus, wayland, freetype, libXi, libXrandr
- Vendor crate dependencies for offline mock buildroot compatibility

* Thu Jun 12 2025 Mujtaba1i <mujtaba1i@github> - 0.2.1-1
-  Initial Fedora Copr release
