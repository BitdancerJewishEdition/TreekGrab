# TreekGrab

A small Windows desktop app (Rust + egui) that downloads audio/video as MP3, MP4 or MOV.

- Paste one or more links (one per line), choose format and quality, click Download.
- MP3: 128-320 kbps. MP4 / MOV: best, 1080p, 720p, 480p, 360p.
- Save location is editable (text box, Browse, Default) and remembered between runs.
  Default: a `downloads` folder next to the exe.
- On first run (or when needed) it automatically downloads the yt-dlp and FFmpeg
  binaries into `%LOCALAPPDATA%\treekgrab\bin`. Existing copies on PATH are used if found.

## Build
    cargo build --release
Output: `target\release\treekgrab.exe`

Cross-compile from Linux (needs mingw-w64):
    rustup target add x86_64-pc-windows-gnu
    cargo build --release --target x86_64-pc-windows-gnu

## Showcase
<img width="662" height="592" alt="image" src="https://github.com/user-attachments/assets/d5e1a501-0de4-4ebc-8c2f-a3a0608b3d03" />

## Credits / licenses
This project does not bundle third-party binaries. At runtime it downloads:
- yt-dlp (Unlicense) - https://github.com/yt-dlp/yt-dlp
- FFmpeg builds (GPL) - https://github.com/yt-dlp/FFmpeg-Builds

Not affiliated with or endorsed by yt-dlp, FFmpeg, or any video platform.
Only download content you own or have permission to download, and follow the terms of the sites you use.
