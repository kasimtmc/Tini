# Tını

<p align="center">
  <a href="https://github.com/kasimtmc/KompozR"><img src="https://raw.githubusercontent.com/kasimtmc/KompozR/main/docs/badges/kompozr-badge-animated.svg" alt="Powered by KompozR · Written in Rust"></a>
</p>

A music player for project **𐰖𐰆𐰺𐱃 / Yurt**, written in Rust on [KompozR](https://github.com/kasimtmc/KompozR).
Android comes first; Linux and Windows will follow. It works together with [Konrul](https://github.com/kasimtmc/Konrul).

Türkçesi: [README.tr.md](README.tr.md).

## Status

Version 0.2.0 is for Android (11 or newer, arm64). It works with [Konrul](https://github.com/kasimtmc/Konrul).

- Plays FLAC, MP3, Opus, Vorbis, WAV and AAC. Your music is shown as artists, albums, tracks and folders, with search, a queue, a mini player and a Now playing screen.
- Files in ALAC, AIFF, DSD, WavPack and APE are shown as "not supported yet" and are not played.
- No background playback yet: the music plays while Tını is open.
- Background playback and its notification, gapless playback, a tag reader, ALAC, AIFF, DSD, WavPack and APE support, and hi-res output wait for KompozR's stage 21.
- With Konrul installed and paired: a Devices tab lists your devices; browse a device's music with covers and play it without downloading (Konrul streams it); download tracks to `Music/Tını`; send the playing track to a device with one tap, and flinging the phone sends it too. Both work for a track on this phone, not for one streamed from another device.
- Without Konrul, Tını works as before and the Devices tab says how to get it.

## Building

You need Rust (with the `aarch64-linux-android` target), [cargo-ndk](https://github.com/bbqsrc/cargo-ndk), the Android SDK with NDK 29.0.14206865, and JDK 21 or newer.

```bash
cd android
./gradlew assembleRelease
```

The APK is left in `android/app/build/outputs/apk/release/`. It is unsigned unless `TINI_KEYSTORE`, `TINI_KEYSTORE_PASSWORD`, `TINI_KEY_ALIAS` and `TINI_KEY_PASSWORD` are set. How releases are made: [docs/releasing.md](docs/releasing.md).

## License

GPL-3.0-or-later (see [LICENSE](LICENSE)).

The icons are coolicons' bulk-round set by Kryston Schwarze, under the MIT license ([LICENSES/coolicons.txt](LICENSES/coolicons.txt), also shipped in the APK).
