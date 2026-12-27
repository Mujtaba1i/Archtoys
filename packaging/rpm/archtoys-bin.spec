# The RPM made from the binary the release built (v1.2.0). GitHub Actions
# builds Archtoys once (Ubuntu 22.04, .github/scripts/release-build.sh) and
# every package ships that build: COPR gets this spec and the binary in a
# source RPM (packaging/rpm/make-srpm.sh) and compiles nothing.
#
# The same package as ../../archtoys.spec, which compiles from source and is
# what COPR's webhook builds (still used when the COPR token is missing or
# refused, and by the "COPR from source" workflow): the same name, files,
# permissions, desktop entry, icons and Requires, and archtoys-debuginfo and
# archtoys-debugsource too. CI's RPM check compares the two. Keep them in step.
#
# v1.2.0: COPR also builds it for openSUSE Tumbleweed and Leap 16 (zypper).
# Where openSUSE names a package differently, the suse_version conditions pick
# its name. Fedora's lines are as before. COPR makes archtoys-debuginfo there too.
#
# make-srpm.sh fills in Version and copies %changelog from archtoys.spec.
Name:           archtoys
Version:        0
Release:        1%{?dist}
Summary:        PowerToys-style tools for Linux: color picker, text extractor, screen ruler

License:        MIT
URL:            https://github.com/Mujtaba1i/Archtoys
# The release commit (git archive): the files the package installs, and the
# sources archtoys-debugsource carries.
Source0:        Archtoys-%{version}.tar.gz
# The release's binary with its debug info, not stripped: rpmbuild strips it
# and puts what it takes out in archtoys-debuginfo.
Source1:        archtoys
ExclusiveArch:  x86_64
# Keep the release's build ID: debugedit would make a new one, and then
# archtoys-debuginfo would not match the AppImage, .deb or tarball (the same
# build, stripped). CI's RPM check compares them.
%global _no_recompute_build_ids 1
# Fedora seeds a unique build ID per package (--build-id-seed), which find-debuginfo refuses with -n
%undefine _unique_build_ids
# openSUSE may not define it (v1.2.0). Fedora does, so there this does nothing
%{!?_metainfodir:%global _metainfodir %{_datadir}/metainfo}

# cargo vendor: the libraries' sources, for archtoys-debugsource
BuildRequires:  cargo
BuildRequires:  desktop-file-utils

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
# The libraries' sources, where the binary's debug info says they are
# (release-build.sh maps them to vendor/name-version).
cargo vendor --locked --versioned-dirs vendor > /dev/null

%build
# Nothing to compile: the binary was built by the release (Source1).

%install
rm -rf %{buildroot}

# Binary
install -Dm 0755 %{SOURCE1} %{buildroot}%{_bindir}/archtoys

# .desktop file
install -Dm 0644 packaging/archtoys.desktop \
    %{buildroot}%{_datadir}/applications/archtoys.desktop

# what KDE Discover and GNOME Software show
install -Dm 0644 packaging/io.github.Mujtaba1i.Archtoys.metainfo.xml \
    %{buildroot}%{_metainfodir}/io.github.Mujtaba1i.Archtoys.metainfo.xml

# Icons, hicolor theme, all available sizes
for size in 16 22 24 32 48 64 128 256 512; do
    install -Dm 0644 packaging/archtoys-${size}.png \
        %{buildroot}%{_datadir}/icons/hicolor/${size}x${size}/apps/archtoys.png
done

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
