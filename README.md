# BMPlayer

A small, fast media player for videos, music and pictures, built with Rust, egui and libmpv.

The design follows the Windows "Media Player" app: one window, a dark interface, and previous/next buttons
that step through the files in the folder. Playback goes through mpv, so every format mpv supports works,
HEVC/H.265 and AV1 included, with no codec packs and hardware decoding where available.

BMPlayer keeps no history. Settings (volume, gallery view, sorting, seek steps, languages) are saved;
what you watched is not. On Windows it also removes the "Recent" section from its taskbar and Start menu
Jump List and clears the files Windows recorded there.

## Features

- Video, audio and images in one window, with previous/next through the current folder
  (natural sort: `Episode 2` comes before `Episode 10`), and optional auto-play of the next file.
- Folder gallery (`G`): a translucent overlay with a thumbnail grid or a detail list
  (length, resolution, size, date), sorting, an All/Videos/Images filter and navigation into subfolders.
- Timeline with chapter marks, a chapter list and a frame preview on hover.
- Playback speed, frame stepping, volume up to 200 %, audio normalization.
- Video enhancements: brightness, contrast, saturation, hue and gamma. They carry over from file to file
  and reset when the app restarts.
- Audio and subtitle track selection, audio/subtitle delay, subtitle size; subtitle files next to the video
  load automatically and can be dropped onto the window.
- Aspect ratio override and fill/zoom to crop.
- Screenshots with or without subtitles.
- Images: fit / 100 % / mouse-wheel zoom and pan; animated GIF, WebP and APNG; AVIF, HEIC and JXL through mpv.
- File properties panel (codecs, bitrate, tracks).
- Drag and drop, double-click for fullscreen, mouse wheel for volume, media keys and the system
  media overlay (SMTC on Windows, MPRIS on Linux).
- Single instance: opening another file reuses the running window.
- "Open with" registration for the current user (Settings → System).
- Windows: installs itself for the current user (no administrator rights), offers updates when a
  newer download is started, and uninstalls from Settings → Apps.
- Windows Explorer thumbnails for every video format mpv can play (HEVC, AV1, MKV, ...) via a
  thumbnail provider DLL.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| `Space / K` | Play / pause |
| `Left / Right` | Seek 5 s (images: previous / next) |
| `Shift+Left / Right` | Seek 1 s |
| `Ctrl+Left / Right` | Back 10 s / forward 30 s |
| `Home` | Jump to start |
| `, / .` | Previous / next frame |
| `Up / Down, mouse wheel` | Volume |
| `M` | Mute |
| `[ / ]  ·  Backspace` | Speed −/+ 0.1  ·  reset speed |
| `PageUp / PageDown, P / N` | Previous / next file |
| `Shift+PageUp / PageDown` | Previous / next chapter |
| `V / B` | Next subtitle / audio track |
| `Z / X` | Subtitle delay −/+ 100 ms |
| `Shift+Z / Shift+X` | Audio delay −/+ 100 ms |
| `A` | Cycle aspect ratio |
| `Ctrl+Shift+Z` | Fill (zoom to crop) |
| `Ctrl+Shift+V` | Video enhancements |
| `S / Shift+S` | Screenshot with / without subtitles |
| `F / F11 / Enter / double-click` | Fullscreen |
| `Esc` | Close dialogs / exit fullscreen |
| `G / Tab / right-click` | Folder gallery |
| `+ / − / 0 / 1, wheel, drag` | Image zoom in / out / fit / 100%, pan |
| `Ctrl+I` | Properties |
| `Ctrl+O / Ctrl+Shift+O` | Open file / folder |
| `Ctrl+,` | Settings |
| `F1` | This list |

## Installing on Windows

Download the `BMPlayer-windows-x64` artifact from the latest CI run, unzip it and start `BMPlayer.exe`.
It offers to install itself into `%LOCALAPPDATA%\Programs\BMPlayer` with:

- Start menu shortcut (desktop shortcut optional)
- an entry in Settings → Apps with an uninstaller
- "Open with" registration for media files
- video frames as Explorer thumbnails

Starting a newer download later offers to update the installed copy; settings are kept.
Set `BMPLAYER_NO_INSTALL=1` to run a copy without the prompt.

If Explorer still shows icons after turning thumbnails on, clear its cache once:
Disk Cleanup → Thumbnails.

## Running

BMPlayer loads libmpv when it starts.

- **Windows:** `libmpv-2.dll` must be next to `BMPlayer.exe` (and `bmthumb.dll`). The CI build in
  `.github/workflows/build.yml` produces a ready folder (artifact `BMPlayer-windows-x64`). The DLL comes
  from the `mpv-dev-x86_64-*.7z` archives of
  [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases).
- **Linux:** install libmpv (`libmpv2` on Debian/Ubuntu, `mpv-libs` on Fedora, `mpv` on Arch).
- **macOS:** `brew install mpv`; not tested.

Without libmpv, images still work; video and audio show an error.

Pass files or folders on the command line: `bmplayer movie.mkv` or `bmplayer ~/Pictures`.

## Building

Rust 1.95 or newer.

```bash
cargo build --release --workspace
```

The executable is `target/release/bmplayer` (`bmplayer.exe` on Windows). On Windows the icon in
`assets/icon.ico` is embedded at build time, and `target/release/bmthumb.dll` is the Explorer
thumbnail provider (crate `thumbnailer/`).

### Environment variables

- `BMPLAYER_MPV_OPTS="key=value;key=value"`: extra mpv options, for example `hwdec=no;vo-dmabuf=no`.
- `BMPLAYER_DEBUG=1`: print render timings.

Settings are stored in `%APPDATA%\BMPlayer\settings.json` on Windows and `~/.config/BMPlayer/settings.json` on Linux.

## License

MIT
