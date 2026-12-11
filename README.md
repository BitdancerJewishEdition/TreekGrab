# TreekGrab

Unofficial desktop GUI for [yt-dlp](https://github.com/yt-dlp/yt-dlp). Download audio/video as MP3, MP4 or MOV.
Written in Rust (egui), fully vibecoded with Claude.

## Features
- Paste one or more links (one per line), pick a format and quality, click Download
- MP3: 128-320 kbps. MP4 / MOV: best, 1080p, 720p, 480p, 360p
- Optional playlist download, cancel button, "Update engine" button
- Editable save location (text box, Browse, Default), remembered between runs.
  Default: a `downloads` folder next to the exe
- Automatically downloads yt-dlp and FFmpeg on first run into
  `%LOCALAPPDATA%\treekgrab\bin` (uses copies already on your PATH if found)

## Usage
1. Download `treekgrab.exe` from the Releases page
2. Run it (Windows SmartScreen may warn since it's unsigned: More info > Run anyway)
3. Wait for the first-run setup, paste a link, pick a format, Download

## Build from source
```
cargo build --release
```
Output: `target\release\treekgrab.exe`

Cross-compile from Linux (needs mingw-w64):
```
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

## Credits
This project does not bundle third-party binaries. At runtime it downloads:
- [yt-dlp](https://github.com/yt-dlp/yt-dlp) (Unlicense)
- [FFmpeg builds](https://github.com/yt-dlp/FFmpeg-Builds) (GPL)

## Disclaimer
TreekGrab is not affiliated with or endorsed by yt-dlp, FFmpeg, Anthropic, or any video platform.
Only download content you own or have permission to download, and follow the terms of the sites you use.
You are responsible for how you use this tool.

## License
GNU v3 (see LICENSE)
