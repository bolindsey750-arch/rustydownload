# rustydownload

**A fast, native download manager written in Rust.**

rustydownload is an open-source remake of Free Download Manager. It splits files into parallel pieces, picks up where interrupted transfers stopped, handles torrents and magnet links, and keeps everything organized in a clean, modern interface.

No ads. No account. No telemetry.

Website: [bolindsey750-arch.github.io/rustydownload](https://bolindsey750-arch.github.io/rustydownload/)

![rustydownload in dark mode](docs/screenshots/dark.png)

## Download

| Platform | Download |
| --- | --- |
| Windows 10/11 (64-bit) | [rustydownload-windows-x64-setup.exe](https://github.com/bolindsey750-arch/rustydownload/releases/latest/download/rustydownload-windows-x64-setup.exe) |
| macOS (Apple Silicon) | [rustydownload-macos-arm64.dmg](https://github.com/bolindsey750-arch/rustydownload/releases/latest/download/rustydownload-macos-arm64.dmg) |
| macOS (Intel) | [rustydownload-macos-x64.dmg](https://github.com/bolindsey750-arch/rustydownload/releases/latest/download/rustydownload-macos-x64.dmg) |
| Linux (Debian, Ubuntu) | [rustydownload-linux-x64.deb](https://github.com/bolindsey750-arch/rustydownload/releases/latest/download/rustydownload-linux-x64.deb) |
| Chrome, Edge, Brave extension | [Chrome Web Store](https://chromewebstore.google.com/detail/rustydownload/mdcndebaahldhkfgbhldboegllcegdbf) |
| Firefox extension | [rustydownload-extension-firefox.zip](https://github.com/bolindsey750-arch/rustydownload/releases/latest/download/rustydownload-extension-firefox.zip) |

On Windows, run the setup file. On macOS, open the `.dmg` and drag rustydownload into Applications. On Linux, open the `.deb` or run `sudo apt install ./rustydownload-linux-x64.deb`. All versions are on the [Releases page](https://github.com/bolindsey750-arch/rustydownload/releases).

## Speed

![rustydownload speed compared with Free Download Manager and a single-connection download](docs/screenshots/benchmark.png)

## Screenshots

![Light mode showing parallel connections](docs/screenshots/light.png)

<img src="docs/screenshots/settings.png" alt="Traffic settings" width="49%"> <img src="docs/screenshots/grid.png" alt="Grid view in light mode" width="49%">

## Features

### Downloading
- Segmented, multi-connection HTTP and HTTPS downloads with dynamic piece splitting
- Pause and resume, including after a restart
- FTP, `file://` and HLS (`.m3u8`) streams with quality selection
- Mirrors: pull one file from several servers at once
- Metalink (`.metalink`, `.meta4`) import
- Batch downloads with numbered patterns such as `file[001-100].zip`
- Checksum verification: CRC32, MD5, SHA-1, SHA-256 and SHA-512
- Retries, timeouts, custom headers, cookies, referrers and logins
- HTTP and SOCKS5 proxies and per-site rules

### BitTorrent
- `.torrent` files and magnet links
- Choose which files to download
- Seeding limits by ratio and time
- DHT, UPnP and configurable port
- Create your own torrents

### Control
- Traffic modes: Snail, Low, Medium and High, each with its own speed and connection limits
- Per-download speed limits, priorities and queue order
- Per-download and global schedules
- Pause or reconnect slow downloads
- Exit, sleep, hibernate or shut down when everything finishes

### Organization
- Automatic categories and custom tags
- Search, sorting, list and grid views, tabs
- Details pane with live connections, speed graph and logs
- Trash with restore
- CSV export and settings import/export

### Media and tools
- Preview and convert audio and video with FFmpeg
- [Add-ons](addons/example.json) that turn web pages into direct links, plus optional yt-dlp support
- Site explorer, HTML spider and remote ZIP browsing
- ZIP extraction

### Integration
- [Browser extension](extension/README.md) for [Chrome, Edge and Brave](https://chromewebstore.google.com/detail/rustydownload/mdcndebaahldhkfgbhldboegllcegdbf), and Firefox
- Remote control from your phone over your local network
- Notifications, launch at startup and a system tray on Windows
- Command line: `rustydownload <url>`
- Portable mode: put an empty file named `portable` next to the executable
- Dark, light and system themes, accent colors, and core interface labels in 24 languages

## Build from source

Install [Rust](https://rustup.rs), then:

```sh
git clone https://github.com/bolindsey750-arch/rustydownload
cd rustydownload
cargo build --release
```

The binary is `target/release/rustydownload` (`rustydownload.exe` on Windows).

On Linux you may need GTK and OpenGL development packages:

```sh
sudo apt install libgtk-3-dev libxkbcommon-dev libgl1-mesa-dev
```

Install [FFmpeg](https://ffmpeg.org) for media conversion and previews.

## Tests

```sh
cargo test --workspace
```

## Project layout

- `crates/rd-core`: download engine, queue, torrents, add-ons and remote control
- `crates/rd-app`: desktop interface
- `extension`: browser extension

## Credits

The interface is inspired by [rustyfiles](https://github.com/gelenmedya/rustyfiles). BitTorrent support uses [librqbit](https://github.com/ikatson/rqbit). Icons are from [Lucide](https://lucide.dev) ([license](LICENSE-LUCIDE)).

rustydownload is an independent project and is not affiliated with Free Download Manager.

## License

[MIT](LICENSE)
