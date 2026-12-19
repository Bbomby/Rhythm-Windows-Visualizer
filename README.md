# Rhythm for Windows + Visualizer

[Rhythm for Windows](https://github.com/Bbomby/Rhythm-Windows) with its optional visualizer add-on. This repository is
Rhythm for Windows plus one add-on commit on top, kept in step by merging the core repository in.

The add-on adds:

- **A MilkDrop-compatible visualizer engine** in Rust (`native/rhythm-viz`). It runs `.milk` presets and Rhythm's own
  classic styles and scenes, and is fed directly by the player, so it also works in exclusive mode.
- **Scenes and layers:** several presets, classic styles, video clips and pictures layered with blend modes. They
  enter on drops, builds and breaks from the song's analysis. Auto scenes are made from a song's tempo, energy, genre
  and cover colours.
- **Image layer:** pictures from folders you choose. One per song is matched to the cover's colours, and a new one
  comes in on each drop.
- **Reactive rotation:** only presets that respond to the music are used. Datamosh hits on hard bass, and echo and
  reverb trails follow the mix's blend effects.
- **Flash safety:** a final-pass limiter keeps the picture under three flashes a second (WCAG 2.3.1), and strobes are
  held to the beat. It's on by default.
- **`rhythm-viz-win`:** a full-screen or windowed visualizer that follows Rhythm through `%APPDATA%\Rhythm\visualizer\live.txt`.
  Handy for capturing in OBS.

Without the add-on's sources (`desktopApp/src/viz`, `native/rhythm-viz`), the same build makes the core app.
`-PnoViz` forces that.

## Building

Windows 10 or 11, x64.

1. **JDK 21.** Any build works, for example Eclipse Temurin 21. Set `JAVA_HOME` to it.
2. **Rust** (stable) from https://rustup.rs, with the MSVC toolchain and the Visual Studio C++ build tools.
3. Build and install for your Windows user (no admin):

```
gradlew :desktopApp:createDistributable
powershell -File desktopApp\install-windows.ps1
```

`gradlew :desktopApp:run` starts it straight from the build. `gradlew :desktopApp:selfTest` runs the silent checks
(see `desktopApp/src/main/kotlin/chromahub/rhythm/desktop/SelfTest.kt` for the options).

The Android sources Rhythm for Windows shares with the phone app are under `app/src/main/java`. Only the files listed in
`desktopApp/shared-sources.txt` are included, and they compile unchanged against small JVM stand-ins in
`desktopApp/src/main/kotlin/android*`.

`native/rhythm-viz` builds on its own too: `cargo build --release --features desktop --bin rhythm-viz-win`.

## Credits and licence

Rhythm for Windows is a port of [Rhythm](https://github.com/cromaguy/Rhythm) by Anjishnu Nandi and its contributors.
It shares Rhythm's code where it can and keeps its licence: **GPL-3.0-or-later** (see `LICENSE`).
Music, artwork and visualizer preset packs you add yourself are not part of this project.

## Support

If you find this useful, you can buy me a coffee: https://buymeacoffee.com/bbomby

<a href="https://buymeacoffee.com/bbomby"><img src=".github/buymeacoffee-qr.png" alt="Buy Me a Coffee QR code" width="180"></a>
