# NIDM

A download manager for the desktop, written in Rust. On Linux the UI is GTK 4 and libadwaita, so it looks and behaves like a GNOME app; Windows and macOS (later) get a [Slint](https://slint.dev) UI.

<p align="center">
  <img src="docs/screenshots/main.png" width="100%" alt="NIDM main window with an active, a paused and two finished downloads">
</p>
<p align="center">
  <img src="docs/screenshots/details.png" width="100%" alt="Download details with progress, a map of the file and one line per connection">
</p>
<p align="center">
  <img src="docs/screenshots/preferences.png" width="100%" alt="Preferences: download folder, connections, speed limit, schedule and clipboard">
</p>

- **Segmented downloads**: each file is fetched over several connections (8 by default). When a connection finishes its part, it splits the largest remaining part in half, so every connection stays busy until the end.
- **Pause and resume**, including after quitting or a crash. Progress is saved every 2 seconds; if the file changed on the server (`ETag`, `Last-Modified` or size), the download restarts from zero.
- **Queue** with a limit on downloads at once, a global **speed limit** and a daily **schedule** window.
- **Browser extension** (Chrome, Chromium, Brave, Edge, Firefox) that sends downloads and links to NIDM with the page's cookies and referrer, so downloads behind a login still work.
- **Tray icon**, **clipboard** watching for copied download links, and a notification when a download finishes or fails.

## Install

Get a package from [Releases](https://github.com/tuzkituan/nidm/releases):

| System | File | Install |
| --- | --- | --- |
| Debian 13+, Ubuntu 25.04+ | `nidm_*_amd64.deb` | `sudo apt install ./nidm_*_amd64.deb` |
| Fedora | `nidm-*.x86_64.rpm` | `sudo dnf install ./nidm-*.x86_64.rpm` |
| Arch | `nidm-*-x86_64.pkg.tar.zst` | `sudo pacman -U nidm-*-x86_64.pkg.tar.zst` |
| Any distro with GTK 4.12+ and libadwaita 1.6+ | `nidm-*-linux-x86_64.tar.gz` | extract, then `scripts/install.sh` (installs to `~/.local`, no root) |

The packages register the browser host for Chrome, Chromium, Brave, Edge and Firefox. For the extension, load `nidm-extension-*-chrome.zip` (unzipped) or `nidm-extension-*-firefox.zip` from the same release.

### From source

Building on Linux needs the GTK 4 and libadwaita headers (`sudo apt install libgtk-4-dev libadwaita-1-dev` on Debian and Ubuntu).

```sh
scripts/install.sh
```

This builds release binaries into `~/.local/bin` (`nidm` and `nidm-host`), adds a launcher entry and registers the native messaging host for every browser profile directory it finds.

Then load the extension:

```sh
cd extension && bun install && bun run build          # Chrome and friends: load .output/chrome-mv3 unpacked
bun run build:firefox                                  # Firefox: load .output/firefox-mv2 in about:debugging
```

The Chrome build pins its extension ID with a public key in `wxt.config.ts`, so the host manifest written by `install.sh` matches it.

## Use

- `nidm [URL...]` opens the window and queues the URLs. If NIDM is already running, the URLs go to it.
- Closing the window keeps NIDM downloading in the tray; quit from the tray menu.
- On GNOME the tray icon needs the AppIndicator extension. Without it, run `nidm` again to bring the window back.

State lives in `~/.local/share/nidm/downloads.json`, settings in `~/.config/nidm/settings.json`.

## Layout

| Path | What |
| --- | --- |
| `crates/core` | Engine: probe, segmented download, queue, speed limit, schedule, state, single-instance socket |
| `crates/app` | The app: GTK/libadwaita UI on Linux (`gtk_ui.rs`), Slint UI elsewhere (`slint_ui.rs`, `ui/`), tray, clipboard, notifications |
| `crates/host` | Native messaging host the extension talks to |
| `extension` | WXT browser extension |
| `scripts/install.sh` | User install for Linux |
| `scripts/icons.py` | Renders the PNG icons from the SVGs in `assets/` |

## Limits

- Only `http` and `https`. Downloads that need a POST request or exist only in the browser (`blob:`, `data:`) stay in the browser.
- The install script is Linux-only, and the Slint UI for Windows and macOS has not been built on those systems yet.

## Develop

```sh
cargo test          # engine tests run against a local HTTP server
cargo run -p nidm
scripts/package.sh  # Linux release files into dist/ (needs podman for the .rpm and Arch package)
```
