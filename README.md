# Tını

<p align="center">
  <a href="https://github.com/kasimtmc/KompozR"><img src="https://raw.githubusercontent.com/kasimtmc/KompozR/main/docs/badges/kompozr-badge-animated.svg" alt="Powered by KompozR · Written in Rust"></a>
</p>

A music player for project **𐰖𐰆𐰺𐱃 / Yurt**, written in Rust on [KompozR](https://github.com/kasimtmc/KompozR).
It runs on Android and Linux; Windows will follow. It works together with [Konrul](https://github.com/kasimtmc/Konrul).

Türkçesi: [README.tr.md](README.tr.md).

## Status

Version 0.3.1 runs on Android (11 or newer, arm64) and on Linux. It works with [Konrul](https://github.com/kasimtmc/Konrul).

- Plays FLAC, MP3, Opus, Vorbis, WAV and AAC. Your music is shown as artists, albums, tracks and folders, with search, a queue, a mini player and a Now playing screen that shows a song's sample rate, bits and bitrate.
- Files in ALAC, AIFF, DSD, WavPack and APE are shown as "not supported yet" and are not played.
- Playlists: M3U lists in `Music/Playlists`, readable by other players, with a collage of their albums or a picture you choose as cover.
- Edit a song's or an album's tags: title, artist, album, numbers, year, genre and cover.
- An optional progress bar of its own (Settings): the line opens into strings that move with the sound around a turning record.
- The language is the system's, Turkish or English (Settings).
- On Linux: your own music folders, watched for changes; Space plays and pauses; the media keys and the desktop's player controls work.
- With Konrul and paired devices: a Devices tab to browse a device's music with covers, play it without downloading (Konrul streams it) and download it to `Music/Tını`; send the playing track to a device, also by flinging the phone; play on another device's Tını and steer it from Now playing, with its volume. A device plays for another only after you allow it once. [Raf](https://github.com/kasimtmc/Raf) can have Tını play songs, also ones on another device.
- Without Konrul, Tını works on its own and the Devices tab says how to get it.
- On Android the music plays while Tını is open; it keeps playing with the screen off only while it plays for another device. Background playback with its notification, gapless playback, ALAC, AIFF, DSD, WavPack and APE, and hi-res output wait for KompozR's stage 21.

## Building

### Android

You need Rust (with the `aarch64-linux-android` target), [cargo-ndk](https://github.com/bbqsrc/cargo-ndk), the Android SDK with NDK 29.0.14206865, and JDK 21 or newer.

```bash
cd android
./gradlew assembleRelease
```

The APK is left in `android/app/build/outputs/apk/release/`. It is unsigned unless `TINI_KEYSTORE`, `TINI_KEYSTORE_PASSWORD`, `TINI_KEY_ALIAS` and `TINI_KEY_PASSWORD` are set. How releases are made: [docs/releasing.md](docs/releasing.md).

### Linux

You need Rust.

```bash
cargo build --release -p tini
```

The program is left at `target/release/tini`.

## License

GPL-3.0-or-later (see [LICENSE](LICENSE)).

The icons are coolicons' bulk-round set by Kryston Schwarze, under the MIT license ([LICENSES/coolicons.txt](LICENSES/coolicons.txt), also shipped in the APK).
