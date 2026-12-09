# nidm

A download manager for the desktop, written in Rust with a [Slint](https://slint.dev) UI. Linux first; Windows and macOS later.

- **Segmented downloads**: each file is fetched over several connections (8 by default). When a connection finishes its part, it splits the largest remaining part in half, so every connection stays busy until the end.
- **Pause and resume**, including after quitting or a crash. Progress is saved every 2 seconds; if the file changed on the server (`ETag`, `Last-Modified` or size), the download restarts from zero.
- **Queue** with a limit on downloads at once, a global **speed limit** and a daily **schedule** window.
- **Browser extension** (Chrome, Chromium, Brave, Edge, Firefox) that sends downloads and links to nidm with the page's cookies and referrer, so downloads behind a login still work.
- **Tray icon**, **clipboard** watching for copied download links, and a notification when a download finishes or fails.

## Install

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

- `nidm [URL...]` opens the window and queues the URLs. If nidm is already running, the URLs go to it.
- Closing the window keeps nidm downloading in the tray; quit from the tray menu.
- On GNOME the tray icon needs the AppIndicator extension. Without it, run `nidm` again to bring the window back.

State lives in `~/.local/share/nidm/downloads.json`, settings in `~/.config/nidm/settings.json`.

## Layout

| Path | What |
| --- | --- |
| `crates/core` | Engine: probe, segmented download, queue, speed limit, schedule, state, single-instance socket |
| `crates/app` | Slint app, tray, clipboard, notifications |
| `crates/host` | Native messaging host the extension talks to |
| `extension` | WXT browser extension |
| `scripts/install.sh` | User install for Linux |
| `scripts/icons.py` | Regenerates the PNG icons |

## Limits

- Only `http` and `https`. Downloads that need a POST request or exist only in the browser (`blob:`, `data:`) stay in the browser.
- The single-instance socket and install script are Linux-only for now.

## Develop

```sh
cargo test          # engine tests run against a local HTTP server
cargo run -p nidm
```
