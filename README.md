<div align="center">

<img src="packaging/archtoys-128.png" width="88" alt="">

# Archtoys

**PowerToys-style tools for Linux, inspired by Microsoft PowerToys.**

**Color Picker** | **Text Extractor** | **Screen Ruler** | **Awake** | **FancyZones** | **Micro-toys**<br>
Wayland and X11 | at home on KDE Plasma | works offline

[![Latest release](https://img.shields.io/github/v/release/Mujtaba1i/Archtoys?label=release)](https://github.com/Mujtaba1i/Archtoys/releases/latest)
[![AUR](https://img.shields.io/aur/version/archtoys?label=AUR)](https://aur.archlinux.org/packages/archtoys)
[![AUR-bin](https://img.shields.io/aur/version/archtoys-bin?label=AUR-bin)](https://aur.archlinux.org/packages/archtoys-bin)
[![Fedora COPR](https://img.shields.io/badge/Fedora-COPR-51A2DA?logo=fedora&logoColor=white)](https://copr.fedorainfracloud.org/coprs/mujtaba1i/archtoys/)
[![Debian / Ubuntu](https://img.shields.io/badge/Debian%20%2F%20Ubuntu-APT-A81D33?logo=debian&logoColor=white)](https://mujtaba1i.github.io/archtoys-apt)
[![AppImage](https://img.shields.io/badge/AppImage-any%20distro-informational)](https://github.com/Mujtaba1i/Archtoys/releases/latest)
[![License: MIT](https://img.shields.io/github/license/Mujtaba1i/Archtoys)](LICENSE)

[![Buy me a coffee](https://img.shields.io/badge/Buy%20me%20a%20coffee-FF5E5B?style=for-the-badge&logo=ko-fi&logoColor=white)](https://mujtaba1i.github.io/Archtoys/support/)

![Archtoys picking a color, with the pixel magnifier next to the cursor](docs/screenshots/picker.png)

**[Install](#install)** | **[Wiki](https://github.com/Mujtaba1i/Archtoys/wiki)** | **[What's new](https://github.com/Mujtaba1i/Archtoys/releases/latest)**

</div>

## The toys

Each toy has its own hotkey and works from anywhere. Archtoys lives in the tray, starts on login if you like, and updates itself.

| Toy | What it does | Hotkey |
| --- | --- | --- |
| [**Color Picker**](https://github.com/Mujtaba1i/Archtoys/wiki/Color-Picker) | Pick any pixel, see it magnified and named, find colors by name, copy them in the format you need | `Ctrl+Super+C` |
| [**Text Extractor**](https://github.com/Mujtaba1i/Archtoys/wiki/Text-Extractor) | Copy the text in any part of the screen, even from images and videos, and find which font it's in | `Ctrl+Super+T` |
| [**Screen Ruler**](https://github.com/Mujtaba1i/Archtoys/wiki/Screen-Ruler) | Measure anything on screen: a box, the space around a point, a width or a height | `Ctrl+Super+M` |
| [**Awake**](https://github.com/Mujtaba1i/Archtoys/wiki/Awake) | Keep your computer from sleeping for as long as you choose, with the screen on or off | from the tray |
| [**FancyZones**](https://github.com/Mujtaba1i/Archtoys/wiki/FancyZones) | Cut each screen into zones and drop windows into them, or drag a window to the top of the screen and pick a zone there | `Shift` while dragging |

| Micro-toy | What it does | Hotkey |
| --- | --- | --- |
| **Screenshot to clipboard** | Drag over an area of the screen and it's copied as a picture, never saved | `Ctrl+Super+S` |
| **Image Resizer** | Right-click pictures in your file manager to resize them or change their format, many at once | right-click |
| **PowerRename** | Right-click files in your file manager to rename many at once, with a preview of every new name before anything changes | right-click |

<div align="center">

![Home: the toys with their hotkeys, and the Micro-toys with their switches](docs/screenshots/home.png)

</div>

### Color Picker

A 10x magnifier next to your cursor, on every monitor, and on Wayland too. Every color gets its name (the CSS name, or the closest of ~32,000), its shades and a place in your history, in the formats you choose: HEX, RGB, HSL, HSV, CMYK, OKLCH, OKLab and more. Press `Ctrl+F` to find colors by name, word or code (_sky_, _dark red_, `#FF46A2`), and open the editor to fine-tune one or compare two by their contrast. Under the shades, **Compare** shows at a glance if white or black text reads well on your color. Click either one to compare with any color you like.

|                                 Light                                 |                                Dark                                 |
| :-------------------------------------------------------------------: | :-----------------------------------------------------------------: |
| ![Archtoys main window, light theme](docs/screenshots/main-light.png) | ![Archtoys main window, dark theme](docs/screenshots/main-dark.png) |

### Text Extractor

Drag over any text on screen and copy it: a picture, a video, a PDF, an app that won't let you select its text. Archtoys finds the language by itself (24 languages tested, 98% of the text right) and nothing you capture leaves your computer. **Find font** tells you which font the text is in, and its size.

![Text Extractor capturing a paragraph: the selected area is outlined, each word it read is boxed, and the toolbar under it offers Copy, Copy as one line and Open](docs/screenshots/text-capture.png)

### Screen Ruler

Freeze the screen and measure a button, the gap between two boxes, or a line of text, in pixels, centimeters or inches. The edges are found where the color changes.

![The Screen Ruler measuring the space around the cursor: lines reach to the edges each way, with the size next to them](docs/screenshots/ruler.png)

### Awake

Downloading something big, or reading without touching the mouse? Pick 15 minutes, a few hours, until a time, or until you turn it off. Add or take time while it runs, and choose whether the screen stays on too. The cup in the tray opens it in one click.

### FancyZones

Give each screen its own layout of zones: two halves, three columns, a big one with two beside it, or your own, split and resized in the editor. Hold `Shift` while you drag a window and drop it on a zone, or drag it to the top of the screen and drop it on a zone of one of the layouts shown there (the Snap Assistant). `Win` + the arrow keys move a window from zone to zone. Works on KDE Plasma, on GNOME with the Archtoys helper, and on X11. On KDE Plasma 6 the Snap Assistant shows while you hold `Shift`: a small tab at the top opens the layouts.

### Image Resizer

Select pictures in Dolphin, Nautilus, Nemo or Thunar and right-click: resize them to a size or a percent, fit them in 1920 px, turn them into PNG, JPG or WebP, or make them smaller to send. **Custom...** has the rest: centimeters and inches, fit, fill or stretch, a size estimate before you start, removing the location and camera details, and presets you save. The originals stay as they were unless you choose to replace them.

### PowerRename

Select files or folders in Dolphin, Nautilus, Nemo or Thunar and right-click **Rename with PowerRename**. Type what to look for and what to put instead, and every new name shows in a preview as you type. Rename only the part before the dot, the extension or both, change the case, number the files, or put in the date a photo was taken or its camera, with patterns for the harder ones. Names that would clash, or that a file already has, show under **Problems** and are never renamed over. Save what you use often, and put everything back with **Undo** right after.

## Install

| Distribution             | How                                                                                                                                                                  |
| ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Fedora**               | `sudo dnf copr enable mujtaba1i/archtoys && sudo dnf install archtoys`                                                                                               |
| **Arch** and derivatives | `paru -S archtoys-bin` (prebuilt) or `paru -S archtoys` (from source). `yay` works too.                                                                              |
| **Debian, Ubuntu, Mint** | Add the [APT repository](https://mujtaba1i.github.io/archtoys-apt) (three commands on that page), then `sudo apt install archtoys`. Updates come with your system's. Or install the `.deb` from [Releases](https://github.com/Mujtaba1i/Archtoys/releases/latest) |
| **Any distribution**     | Download `Archtoys-<version>-x86_64.AppImage` from [Releases](https://github.com/Mujtaba1i/Archtoys/releases/latest), then `chmod +x Archtoys-*.AppImage` and run it |

More about each package, and how updates work, in the wiki: [Install](https://github.com/Mujtaba1i/Archtoys/wiki/Install) and [Updates](https://github.com/Mujtaba1i/Archtoys/wiki/Updates).

## Works on

KDE Plasma and GNOME on Wayland, and any desktop on X11. Every change is tested on X11, KDE Plasma 5, KDE Plasma 6 and GNOME 46 (with and without its helper). On older GNOME versions a few things need a step of your own: see [Desktop support](https://github.com/Mujtaba1i/Archtoys/wiki/Desktop-Support).

**On GNOME,** Archtoys offers its helper the first time it starts: a small GNOME extension that lets it do there what it does on KDE. Captures leave the mouse pointer out, the window comes back where you left it, and the tray icon shows without the AppIndicator extension. Archtoys installs it in your user folder and keeps it up to date, and GNOME starts it after you log out once. It's also in Settings while it's off.

## Learn more

The **[wiki](https://github.com/Mujtaba1i/Archtoys/wiki)** has everything else:

- every toy in detail: [Color Picker](https://github.com/Mujtaba1i/Archtoys/wiki/Color-Picker), [Text Extractor](https://github.com/Mujtaba1i/Archtoys/wiki/Text-Extractor), [Screen Ruler](https://github.com/Mujtaba1i/Archtoys/wiki/Screen-Ruler), [Awake](https://github.com/Mujtaba1i/Archtoys/wiki/Awake), [Micro-toys](https://github.com/Mujtaba1i/Archtoys/wiki/Micro-toys) (with Image Resizer and PowerRename)
- [Using Archtoys](https://github.com/Mujtaba1i/Archtoys/wiki/Using-Archtoys): the sidebar, Settings and the terminal commands
- [Troubleshooting](https://github.com/Mujtaba1i/Archtoys/wiki/Troubleshooting) and [Building from source](https://github.com/Mujtaba1i/Archtoys/wiki/Building-from-Source)

## Roadmap

Archtoys is growing into a **PowerToys-style toolkit for Linux**, one tool at a time.
What's done is in the toys above, and every release's changes are in [Releases](https://github.com/Mujtaba1i/Archtoys/releases).

- [ ] **Flathub**

Which PowerToys feature do you miss most on Linux? [Open an issue](https://github.com/Mujtaba1i/Archtoys/issues) and say so.

## Support Archtoys

Archtoys is free forever. If you find it useful, you can leave an optional, one-time tip on [Ko-fi](https://mujtaba1i.github.io/Archtoys/support/) Named supporters are thanked in [SUPPORTERS.md](SUPPORTERS.md).

## Contributing

Bug reports, ideas, and PRs are welcome, see [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md). Report bugs easily via **Settings -> Report a problem**.

## Acknowledgements and license

* **Inspiration:** [Microsoft PowerToys](https://github.com/microsoft/PowerToys) (independent project, unaffiliated with Microsoft), [PixelKit](https://github.com/Kuucheen/PixelKit) (MIT) for the Screen Ruler and [Vorssaint](https://github.com/vorssaint/vorssaint-utils) for Awake, and domferr's [Tiling Shell](https://github.com/domferr/tilingshell) and [Linux-PowerToys](https://github.com/domferr/Linux-PowerToys) (GPL) for the GNOME helper, written for Archtoys with no code copied.
* **Libraries & Data:** [color-names](https://github.com/meodai/color-names) ([MIT](data/colornames-LICENSE.txt)), local [Tesseract OCR](https://github.com/tesseract-ocr/tesseract) & [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast) (Apache-2.0), [ImageMagick](https://imagemagick.org) (installed from your system's packages for Image Resizer), [whatlang](https://github.com/greyblake/whatlang-rs) (MIT), and [Slint](https://slint.dev). Full license list in **Settings -> About Archtoys -> Open-source licences**.

[MIT](LICENSE) © 2026 Mujtaba1i
