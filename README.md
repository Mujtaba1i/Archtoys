<div align="center">

<img src="packaging/archtoys.png" width="112" alt="Archtoys logo">

# Archtoys

**The PowerToys experience on Linux. Pick colors, copy text from the screen, measure, tile windows and rename files in bulk, all from one small app in your tray.**

[![Latest release](https://img.shields.io/github/v/release/Mujtaba1i/Archtoys?label=release)](https://github.com/Mujtaba1i/Archtoys/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/Mujtaba1i/Archtoys/ci.yml?branch=main&label=CI)](https://github.com/Mujtaba1i/Archtoys/actions/workflows/ci.yml)
[![Downloads](https://img.shields.io/github/downloads/Mujtaba1i/Archtoys/total?label=downloads)](https://github.com/Mujtaba1i/Archtoys/releases)
[![License: MIT](https://img.shields.io/github/license/Mujtaba1i/Archtoys)](LICENSE)

[![AUR](https://img.shields.io/aur/version/archtoys?label=AUR)](https://aur.archlinux.org/packages/archtoys)
[![Fedora COPR](https://img.shields.io/badge/Fedora-COPR-51A2DA?logo=fedora&logoColor=white)](https://copr.fedorainfracloud.org/coprs/mujtaba1i/archtoys/)
[![openSUSE](https://img.shields.io/badge/openSUSE-zypper-73BA25?logo=opensuse&logoColor=white)](#install)
[![Debian / Ubuntu](https://img.shields.io/badge/Debian%20%2F%20Ubuntu-APT-A81D33?logo=debian&logoColor=white)](https://mujtaba1i.github.io/archtoys-apt)
[![AppImage](https://img.shields.io/badge/AppImage-any%20distro-informational)](https://github.com/Mujtaba1i/Archtoys/releases/latest)

<img src="docs/screenshots/picker.png" width="860" alt="Archtoys picking a color, with the pixel magnifier next to the cursor">

**[Install](#install)** | **[The toys](#the-toys)** | **[Desktop support](#desktop-support)** | **[Wiki](https://github.com/Mujtaba1i/Archtoys/wiki)** | **[What's new](https://github.com/Mujtaba1i/Archtoys/releases/latest)**

</div>

## Why Archtoys

The small jobs that need a separate app each on Linux, done by one native app with a hotkey for each. Wayland and X11, KDE Plasma and GNOME, works offline, no telemetry, and it updates itself.

## The toys

| Toy | What it does | Hotkey | Works on |
| --- | --- | --- | --- |
| [**Color Picker**](https://github.com/Mujtaba1i/Archtoys/wiki/Color-Picker) | Pick any pixel through a magnifier, see its name, copy it as HEX, RGB, HSL, OKLCH and more | `Ctrl+Super+C` | All |
| [**Text Extractor**](https://github.com/Mujtaba1i/Archtoys/wiki/Text-Extractor) | Copy the text in any part of the screen, even from pictures and videos, and find its font | `Ctrl+Super+T` | All |
| [**Screen Ruler**](https://github.com/Mujtaba1i/Archtoys/wiki/Screen-Ruler) | Measure a box, a gap, a width or a height in pixels, centimeters or inches | `Ctrl+Super+M` | All |
| [**FancyZones**](https://github.com/Mujtaba1i/Archtoys/wiki/FancyZones) | Cut each screen into zones and drop windows into them | `Shift` while dragging | KDE Plasma, GNOME with the helper, X11 |
| [**QRunner**](https://github.com/Mujtaba1i/Archtoys/wiki/QRunner) | Read the QR codes and barcodes on the screen, and make QR codes with short links | in the app | All |
| [**Awake**](https://github.com/Mujtaba1i/Archtoys/wiki/Awake) | Keep the computer from sleeping for as long as you choose | tray | All |
| [**PowerRename**](https://github.com/Mujtaba1i/Archtoys/wiki/PowerRename) | Rename many files at once, with a live preview and Undo | right-click | Dolphin, Nautilus, Nemo, Thunar |
| [**Image Resizer**](https://github.com/Mujtaba1i/Archtoys/wiki/Image-Resizer) | Resize, convert, rotate or shrink many pictures at once | right-click | Dolphin, Nautilus, Nemo, Thunar |
| [**File Locksmith**](https://github.com/Mujtaba1i/Archtoys/wiki/File-Locksmith) | See which programs are using a file or folder, and end them | right-click | Dolphin, Nautilus, Nemo, Thunar |
| [**Screenshot to clipboard**](https://github.com/Mujtaba1i/Archtoys/wiki/Micro-toys) | Drag over an area and it's copied as a picture, never saved | `Ctrl+Super+S` | All |

<div align="center">
<img src="docs/screenshots/home.png" width="720" alt="Home: the toys with their hotkeys, and the Micro-toys with their switches">
</div>

### Color Picker

A 10x magnifier on every monitor, Wayland included. Each color gets its name (the CSS name, or the closest of about 32,000), its shades, a contrast check against white and black text, and a place in your history. `Ctrl+F` finds colors by name or code.

| Light | Dark |
| :---: | :---: |
| <img src="docs/screenshots/main-light.png" width="600" alt="Archtoys main window, light theme"> | <img src="docs/screenshots/main-dark.png" width="600" alt="Archtoys main window, dark theme"> |

### Text Extractor

Drag over any text on screen: a picture, a video, a PDF, an app that won't let you select. The language is found by itself (24 languages tested, 98% of the text right) and nothing you capture leaves your computer. **Find font** names the font and its size.

<div align="center">
<img src="docs/screenshots/text-capture.png" width="720" alt="Text Extractor capturing a paragraph: each word it read is boxed, and the toolbar offers Copy, Copy as one line and Open">
</div>

### Screen Ruler

Freeze the screen and measure a button, the gap between two boxes, or a line of text. Edges are found where the color changes. On a scaled screen, measure in screen pixels or in scaled pixels, as apps see them.

<div align="center">
<img src="docs/screenshots/ruler.png" width="420" alt="The Screen Ruler measuring the space around the cursor, with the sizes next to the lines">
</div>

### FancyZones

Give each screen its own layout: halves, columns, or your own from the editor. Hold `Shift` while dragging a window and drop it on a zone, or drag it to the top of the screen and pick a zone from the Snap Assistant. `Win` + arrows move a window between zones, and `Win` + `Ctrl` + a number puts it in that zone.

<img src="docs/screenshots/FancyZones.png" width="1200" alt="FancyZones: a window dragged to the top of the screen opens the Snap Assistant, a strip of layouts, and the zone under the pointer is lit">

### QRunner

Color Picker, Text Extractor and Screen Ruler show the QR codes and barcodes on the frozen screen: hover one to open its link or copy what it says. **Scan the screen** in QRunner does the same on its own. Make QR codes from any text or link: links are packed into a short [ha.mr](https://github.com/p2r3/ha.mr) link, so the code comes out smaller and easier to scan. Copy the picture or save it as PNG or SVG. QRunner keeps the last 500 codes you made and the last 500 you scanned.

<div align="center">
<img src="docs/screenshots/QRunner.png" width="720" alt="QRunner: a QR code made from a link, with its short ha.mr link, and the buttons to copy or save it">
</div>

### PowerRename

Select files in your file manager and right-click **PowerRename**. Type what to find and what to put instead, and every new name shows in a preview as you type. **S.P.R** (Smart Pattern Recognition) suggests what the names share. Number files, change case, add the date a photo was taken. Names that would clash are never renamed over, and **Undo** puts everything back.

<img src="docs/screenshots/PowerRename.png" alt="PowerRename: what to look for and what to put instead, with a preview of every new name">

### File Locksmith

A USB drive won't eject, or a file seems stuck? Right-click it, or the folder it's in, and pick **File Locksmith**. It lists every program of yours using it, the files each one has open, and **End task** to close one. If one won't close, **Force end** stops it after 5 seconds. Your desktop's own programs are listed but never ended, and when nothing is left the window closes by itself. Not in the Flatpak, whose sandbox can't see your other programs.

<img src="docs/screenshots/FileLocksmith.png" alt="File Locksmith: the programs using a folder, with End task">

### Image Resizer

Right-click pictures to resize them, fit them in 1920 px, turn them into PNG, JPG or WebP, or make them smaller to send. **Custom...** adds centimeters and inches, fit, fill or stretch, rotate and flip with a preview, a size estimate, removing location data, and saved presets. Originals stay as they were unless you choose to replace them.

<img src="docs/screenshots/ImageResizer.png" alt="Image Resizer: size and fit, Rotate or flip with a preview of each picture, format and where to save">

### Awake

Downloading something big, or reading without touching the mouse? Keep the computer awake for 15 minutes, a few hours, until a time, or until you turn it off, with the screen on or off. On GNOME it has its own Quick Settings tile.

<img src="docs/screenshots/Awake.png" alt="Awake on for 30 minutes: the time left in a ring, Stop, how long, and Add or take time">

## Install

<table>
<tr><th>Distribution</th><th>Install</th></tr>
<tr><td><b>Fedora</b></td><td>

```sh
sudo dnf copr enable mujtaba1i/archtoys
sudo dnf install archtoys
```

</td></tr>
<tr><td><b>openSUSE Tumbleweed</b></td><td>

```sh
sudo zypper addrepo https://copr.fedorainfracloud.org/coprs/mujtaba1i/archtoys/repo/opensuse-tumbleweed/mujtaba1i-archtoys-opensuse-tumbleweed.repo
sudo zypper --gpg-auto-import-keys refresh
sudo zypper install archtoys
```

</td></tr>
<tr><td><b>openSUSE Leap 16</b></td><td>

```sh
sudo zypper addrepo https://copr.fedorainfracloud.org/coprs/mujtaba1i/archtoys/repo/opensuse-leap-16.0/mujtaba1i-archtoys-opensuse-leap-16.0.repo
sudo zypper --gpg-auto-import-keys refresh
sudo zypper install archtoys
```

</td></tr>
<tr><td><b>Arch and derivatives</b></td><td>

```sh
paru -S archtoys-bin   # prebuilt
paru -S archtoys       # built from source
```

</td></tr>
<tr><td><b>Debian, Ubuntu, Mint</b></td><td>

```sh
sudo curl -fsSL -o /usr/share/keyrings/archtoys.gpg https://mujtaba1i.github.io/archtoys-apt/archtoys.gpg
echo "deb [signed-by=/usr/share/keyrings/archtoys.gpg] https://mujtaba1i.github.io/archtoys-apt stable main" | sudo tee /etc/apt/sources.list.d/archtoys.list
sudo apt update && sudo apt install archtoys
```

</td></tr>
<tr><td><b>Any distribution</b><br>AppImage from <a href="https://github.com/Mujtaba1i/Archtoys/releases/latest">Releases</a></td><td>

```sh
chmod +x Archtoys-*-x86_64.AppImage
./Archtoys-*-x86_64.AppImage
```

</td></tr>
<tr><td><b>Any distribution</b><br>Tarball from <a href="https://github.com/Mujtaba1i/Archtoys/releases/latest">Releases</a></td><td>

```sh
mkdir archtoys && tar -xzf archtoys-linux-x86_64.tar.gz -C archtoys
./archtoys/archtoys
```

</td></tr>
</table>

The `.deb`, updates and more: [Install](https://github.com/Mujtaba1i/Archtoys/wiki/Install) in the wiki.

## Desktop support

| Desktop | Session | Status |
| --- | --- | --- |
| KDE Plasma 6 | Wayland | Everything, tested on every change |
| KDE Plasma 5 | Wayland | Everything, tested on every change |
| GNOME 46 to 51 | Wayland | Everything with the Archtoys helper, tested on every change with and without it |
| Older GNOME | Wayland | Most toys, a few need a step of your own, see [Desktop support](https://github.com/Mujtaba1i/Archtoys/wiki/Desktop-Support) |
| Any desktop | X11 | Everything, tested on every change |

**The GNOME helper** is a small GNOME extension Archtoys offers the first time it starts. It brings FancyZones to GNOME, keeps the mouse pointer out of captures, brings the window back where you left it, shows the tray icon without the AppIndicator extension, and adds the Awake tile to Quick Settings. Archtoys installs it in your user folder and keeps it up to date. GNOME starts it after you log out once. You can also turn it on later in Settings.

## Privacy

No telemetry, no accounts, no ads. Archtoys goes online only for these:

- **Update check**: once a day after it starts, it asks GitHub for the newest release. Turn it off in Settings.
- **Text Extractor**: turning it on installs Tesseract from your distribution's own packages (your desktop asks for the password, Archtoys never sees it). A language your system doesn't have is downloaded from Tesseract's GitHub the first time it's needed. What you capture is read on your computer and never sent anywhere.
- **Find font**: downloads the Google Fonts index (renewed monthly) and the few fonts it compares, from GitHub.
- **QRunner**: when you make a code for a link, it checks that ha.mr answers, at most once a week while it does. QRunner packs the short link on your computer and sends nothing to ha.mr. Whoever scans the code or opens the short link visits ha.mr, which unpacks it and sends them on. Turn it off in Settings. Reading codes on the screen never goes online.

## Roadmap

Next:

- [ ] **Always on Top**: pin any window above the others
- [ ] **MediaMorph**: shrink, trim and convert videos, audio, PDFs and pictures
- [ ] **Flathub**
- [ ] **ZoomIt**: zoom into the screen and draw on it

Which PowerToys feature do you miss most on Linux? [Open an issue](https://github.com/Mujtaba1i/Archtoys/issues) and say so.

## Help and more

The **[wiki](https://github.com/Mujtaba1i/Archtoys/wiki)** has every toy in detail, Settings and the terminal commands, [Troubleshooting](https://github.com/Mujtaba1i/Archtoys/wiki/Troubleshooting), and building from source and contributing. Found a bug? **Settings > Report a problem**.

Archtoys is free. If it saves you time, an optional tip on [Ko-fi](https://mujtaba1i.github.io/Archtoys/support/) helps, and named supporters are thanked in [SUPPORTERS.md](SUPPORTERS.md).

## Credits and license

Inspired by [Microsoft PowerToys](https://github.com/microsoft/PowerToys). Archtoys is an independent project, not affiliated with Microsoft. The Screen Ruler owes ideas to [PixelKit](https://github.com/Kuucheen/PixelKit) (MIT), Awake to [Vorssaint](https://github.com/vorssaint/vorssaint-utils), and the GNOME helper to domferr's [Tiling Shell](https://github.com/domferr/tilingshell) and [Linux-PowerToys](https://github.com/domferr/Linux-PowerToys), written for Archtoys with no code copied. Color names from [meodai/color-names](https://github.com/meodai/color-names) ([MIT](data/colornames-LICENSE.txt)), QRunner's short links from PortalRunner's [ha.mr](https://github.com/p2r3/ha.mr) ([MIT](data/hamr-LICENSE.txt)), text reading by [Tesseract](https://github.com/tesseract-ocr/tesseract) (Apache-2.0), interface by [Slint](https://slint.dev), fonts IBM Plex and Source Serif 4 ([OFL](ui/fonts/OFL.txt)). The full list is in the app: **Settings > About Archtoys > Open-source licences**.

Archtoys is [MIT](LICENSE) licensed. © 2026 Mujtaba1i
