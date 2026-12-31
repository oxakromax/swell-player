<div align="center">

**English** · [Español](README.es.md) · [Français](README.fr.md) · [Deutsch](README.de.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt_BR.md) · [Русский](README.ru.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [简体中文](README.zh_CN.md) · [繁體中文](README.zh_TW.md)

<img src="data/icons/scalable/apps/io.github.oxakromax.SwellPlayer.svg" width="112" alt="">

# Swell

**A fast, native TIDAL client with bit-perfect Hi-Res playback.**

[![CI](https://github.com/oxakromax/swell-player/actions/workflows/ci.yml/badge.svg)](https://github.com/oxakromax/swell-player/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/oxakromax/swell-player)](https://github.com/oxakromax/swell-player/releases/latest)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](COPYING)

![Swell playing a song: its cover is a sun setting over the sea, and the song's loudness is the wave that seeks](docs/screenshots/now-playing.png)

</div>

Swell is written in Rust with [GPUI](https://gpui.rs) and
[GStreamer](https://gstreamer.freedesktop.org/). The cover of what is
playing inks the whole window and sets like a sun as the song goes by. Your
library opens instantly from a local cache, Hi-Res FLAC reaches the sound
server untouched, and the interface adapts from phone-sized windows to wide
desktops.

> [!NOTE]
> Swell is not affiliated with, endorsed by or supported by TIDAL. It uses
> TIDAL's unofficial APIs, which can change without notice, and needs a paid
> TIDAL subscription.

## Contents

- [Features](#features)
- [Screenshots](#screenshots)
- [Installation](#installation)
- [Signing in and audio quality](#signing-in-and-audio-quality)
- [Bit-perfect playback](#bit-perfect-playback)
- [Languages](#languages)
- [Privacy](#privacy)
- [Development](#development)
- [License](#license)

## Features

**Browse**
- Home: your personalised TIDAL feed (shortcuts, mixes, recommendations,
  recently played), loading more as you scroll. Explore: editorial pages,
  genres, moods and decades.
- Search as you type, with filters (tracks, albums, artists, playlists), a
  top hit, recent searches and paging; pasting a TIDAL link opens it.
- Album, artist, playlist, mix and radio pages, with credits, reviews, bios,
  similar artists and "View all" pages.
- `tidal://` and `https://tidal.com/…` links open in Swell.

**Your collection**
- Thousands of favourite tracks, virtualised, with instant filter and sort;
  favourite albums, artists, playlists and mixes; recently played.
- Hearts on everything (tracks, albums, artists, playlists, mixes), from a
  single request for the whole library.
- Create, rename, describe, publish and delete playlists; add tracks from a
  menu or by dragging them onto a sidebar playlist; remove and reorder them,
  with undo.

**Playback**
- Hi-Res Lossless (FLAC up to 24-bit/192 kHz), [bit-perfect](#bit-perfect-playback).
- Gapless playback, optional ReplayGain (track or album), choice of output
  device.
- A real queue: play next, add to queue, jump, remove, reorder, clear with
  undo; shuffle, repeat all/one, history.
- Survives network drops and expired stream URLs, resuming at the same
  position.
- Synced lyrics that follow the song and seek on click.
- Restores your queue and position at startup; sleep timer; desktop
  notifications; keeps the system awake while playing.
- MPRIS on Linux: media keys, desktop widgets and `playerctl` work.

**Interface**
- The window takes its colours from the cover, always with readable text.
  The cover, animated if the album has one, sets as the song advances, and
  the song's own loudness is the wave you seek on, moving to its beat.
- Three views at hand: your collection, what is playing and the lyrics,
  with a sidebar and a queue panel that open in any of them.
- At rest when it isn't seen: a paused song or a hidden window draws nothing.
- Full keyboard control (Space, ←/→, 1/2/3, /, Q…; Ctrl+? lists every
  shortcut), right-click menus and drag and drop.
- In English, Spanish, French, German, Italian, Brazilian Portuguese,
  Russian, Japanese, Korean and Chinese (Simplified and Traditional).

## Screenshots

| An album | Synced lyrics |
|---|---|
| ![An album page with its tracks, the sidebar and the player](docs/screenshots/album.png) | ![Synced lyrics rising out of the water](docs/screenshots/lyrics.png) |
| **Search** | **The queue** |
| ![Search results with a top hit and tracks](docs/screenshots/search.png) | ![The queue panel open beside an album](docs/screenshots/queue.png) |

<p align="center">
  <img src="docs/screenshots/narrow.png" width="300" alt="The player in a narrow window">
</p>

The songs, artists and covers in these pictures are made up.

## Installation

Packages for each release are on the
[Releases page](https://github.com/oxakromax/swell-player/releases).
Swell needs a graphics driver with Vulkan or OpenGL ES, and GStreamer with
the base and good plugins; the packages pull these in.

### Arch Linux (AUR)

The AUR package is on its way. Until then, build the same PKGBUILD from
this repository:

```bash
git clone https://github.com/oxakromax/swell-player.git
cd swell-player/packaging/aur/swell-player   # or swell-player-git
makepkg -si
```

Once it is on the AUR: `yay -S swell-player` (or `swell-player-git`).

### Flatpak

Download the `.flatpak` bundle from the Releases page and install it (it
uses the GNOME runtime from Flathub). A Flathub listing is planned.

```bash
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user ./swell-player-*.flatpak
flatpak run io.github.oxakromax.SwellPlayer
```

### Debian and Ubuntu

Requires Ubuntu 24.04, Debian 13 (trixie) or newer. Download the `.deb` from
the Releases page:

```bash
sudo apt install ./swell-player_*.deb
```

### Fedora

Download the `.rpm` from the Releases page:

```bash
sudo dnf install ./swell-player-*.rpm
```

### Windows

Download the installer (or the portable `.zip`) from the Releases page.
The builds are not code-signed yet, so SmartScreen may warn about an
unrecognised app: choose **More info → Run anyway**.

### macOS

Download the `.dmg` from the Releases page and drag Swell to
Applications. The app is not notarised yet, so the first time,
right-click (or Control-click) it and choose **Open**; on macOS 15 and
later, open it once, then allow it in **System Settings → Privacy &
Security → Open Anyway**. Since each release is signed ad hoc, macOS may
ask again for access to Swell's Keychain item after an update: choose
**Always Allow**. `tidal://` links don't open Swell on macOS yet, and the
Intel (x86_64) disk image is best effort, so a release may lack it.

Windows and macOS builds are newer than the Linux one: MPRIS and the
bit-perfect notes below are Linux-specific.

### From source

You need Rust ≥ 1.96 ([rustup](https://rustup.rs) if your distribution's is
older), a C compiler, CMake, GLib ≥ 2.80, GStreamer ≥ 1.24, SQLite and the
libraries below.

<details>
<summary>Build dependencies per distribution</summary>

```bash
# Arch Linux
sudo pacman -S --needed rust cmake pkgconf sqlite fontconfig wayland libxcb \
    libxkbcommon libxkbcommon-x11 gstreamer gst-plugins-base gst-plugins-good

# Ubuntu 24.04 / Debian 13: their rustc is too old, so install Rust with rustup
sudo apt install build-essential cmake pkg-config libsqlite3-dev \
    libfontconfig-dev libfreetype-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libgstreamer1.0-dev \
    libgstreamer-plugins-base1.0-dev gstreamer1.0-plugins-good

# Fedora
sudo dnf install cargo gcc-c++ cmake pkgconf-pkg-config sqlite-devel glib2-devel \
    fontconfig-devel freetype-devel wayland-devel libxcb-devel libxkbcommon-devel \
    libxkbcommon-x11-devel gstreamer1-devel gstreamer1-plugins-base-devel \
    gstreamer1-plugins-good
```

`gst-plugins-good` provides the DASH demuxer (`dashdemux2`) used for Hi-Res
streams.

</details>

```bash
make                  # cargo build --release --locked
sudo make install     # binary, desktop entry, icon, metainfo under /usr/local
```

`make install PREFIX=/usr DESTDIR=…` stages an install for packaging, and
`sudo make uninstall` removes it. The binary also runs straight from
`target/release/swell-player`, since icons and translations are embedded.

### Updates

Swell looks for a new release on GitHub shortly after it starts and then
once a day; **Preferences → General → Updates** turns this off or checks
at once. What happens to a new release depends on how Swell was installed:

| Installed with | A new release |
|---|---|
| Windows installer, for you only (the default) | Downloaded, checked against the release's `SHA256SUMS` and installed when you quit Swell, or at once with **Restart** |
| macOS `.dmg` | The same, when Swell may write to the folder the app is in; otherwise Swell downloads the new disk image and offers to open it |
| Linux packages, Flatpak, tarball, Windows portable `.zip`, Windows installer for all users | A notification that links to the release: update the way you installed |

Distributions that deliver updates themselves can build Swell without the
checks (see [packaging/README.md](packaging/README.md#update-checks)), and
builds run from the source tree don't check.

## Signing in and audio quality

TIDAL does not let third-party apps register their own OAuth clients, so
Swell, like every open-source TIDAL client, signs in as one of TIDAL's own
apps. The login flow you pick decides which, and that caps the quality:

| Login | How it works | Best quality |
|---|---|---|
| **Browser** (recommended) | Swell opens TIDAL's login page in your browser. After you sign in, TIDAL lands on a page that says "Oops"; copy that page's address back into Swell. | **Hi-Res Lossless**: FLAC up to 24-bit/192 kHz |
| **Device code** | Swell shows a short code; approve it at `link.tidal.com` from any device. | **Lossless**: FLAC 16-bit/44.1 kHz |

Choose the streaming quality in **Preferences → Playback**. The format badge
in the player bar shows what is actually being delivered.

## Bit-perfect playback

With normalisation off and volume at 100 %, Swell keeps the stream's format
all the way to PipeWire: a 24-bit/96 kHz track reaches it as 24-bit at
96 kHz. The format badge in the player bar opens a popover that says
whether the output is bit-perfect and, if not, why.

PipeWire then decides what the sound card gets. By default it runs at one
rate (often 48 kHz) and resamples everything else. To let it follow each
track's rate, allow the common rates, for example in
`~/.config/pipewire/pipewire.conf.d/10-rates.conf`:

```
context.properties = {
    default.clock.allowed-rates = [ 44100 48000 88200 96000 176400 192000 ]
}
```

then restart PipeWire (`systemctl --user restart pipewire`). `pw-top` shows
what reaches the device.

## Languages

Swell speaks **English**, **Spanish**, **French**, **German**,
**Italian**, **Brazilian Portuguese**, **Russian**, **Japanese**,
**Korean** and **Chinese** (Simplified and Traditional). It follows the
system language automatically (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`,
`LANG`, like gettext), and you can override it in **Preferences**.
TIDAL's own content (editorial texts, page titles) is requested in the
same language, so a screen never mixes two.

Want Swell in your language? See [docs/translating.md](docs/translating.md).

## Privacy

- **Tokens** live in your system keyring (on Linux, the Secret Service:
  GNOME Keyring, KWallet, KeePassXC…, or the secret portal in Flatpak),
  never on disk in plain text. They are refreshed shortly before they
  expire, and network trouble never signs you out.
- **Cached on your computer:** TIDAL's answers and your library
  (`~/.cache/swell-player/library.sqlite3`), artwork, the first seconds of
  tracks you played or were about to play (`~/.cache/swell-player/audio/`,
  audio only, at most 512 MB), your settings, the saved queue and recent
  searches. Preferences can clear the cache; signing out deletes the tokens,
  the cache, the saved queue and the search history.
- **No telemetry.** Swell connects only to TIDAL's servers, for what you
  ask it to show or play, and once a day to GitHub to look for a new
  version, which sends nothing but Swell's version (see
  [Updates](#updates)). It has no analytics, crash reporting or other
  third-party services.

## Development

```bash
cargo run --release
cargo test --release
cargo clippy --release --all-targets
```

[CONTRIBUTING.md](CONTRIBUTING.md) covers building, testing, the debugging
environment variables (open a page, play a track, or render the window to a
PNG without a display) and how to send changes.
[docs/architecture.md](docs/architecture.md) explains how the code is
organised; [docs/features.md](docs/features.md) is the feature scope and
[docs/design.md](docs/design.md) the interface specification.
Release notes are in [CHANGELOG.md](CHANGELOG.md).

Found a security problem? Please report it privately: see
[SECURITY.md](SECURITY.md).

## License

Swell is free software: you can redistribute it and/or modify it under the
terms of the GNU General Public License as published by the Free Software
Foundation, either version 3 of the License, or (at your option) any later
version. See [COPYING](COPYING).

TIDAL is a trademark of its owner, used here only to say what Swell works
with.
