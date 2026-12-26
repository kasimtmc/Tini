# Tını

<p align="center">
  <a href="https://github.com/kasimtmc/KompozR"><img src="https://raw.githubusercontent.com/kasimtmc/KompozR/main/docs/badges/kompozr-badge-animated.svg" alt="Powered by KompozR · Written in Rust"></a>
</p>

**𐰖𐰆𐰺𐱃 / Yurt** projesinin müzik çaları. Rust ile, [KompozR](https://github.com/kasimtmc/KompozR) üzerinde yazılıyor.
Önce Android gelecek, ardından Linux ve Windows. [Konrul](https://github.com/kasimtmc/Konrul) ile birlikte çalışır.

English: [README.md](README.md).

## Durum

0.1.0 sürümü Android için (11 veya üstü, arm64) ilk sürümdür.

- FLAC, MP3, Opus, Vorbis, WAV ve AAC çalar. Müziğin sanatçı, albüm, parça ve klasör olarak gösterilir; arama, çalma sırası, mini oynatıcı ve çalan parça ekranı vardır.
- ALAC, AIFF, DSD, WavPack ve APE dosyaları "henüz desteklenmiyor" diye gösterilir ve çalınmaz.
- Arka planda çalma henüz yok: müzik Tını açıkken çalar.
- Arka planda çalma ve bildirimi, boşluksuz çalma, etiket okuyucu, ALAC, AIFF, DSD, WavPack ve APE desteği ve yüksek çözünürlüklü çıkış KompozR'ın 21. aşamasını bekliyor.
- [Konrul](https://github.com/kasimtmc/Konrul) özellikleri (öteki cihazların müziği, akış, gönderme) sonraki bir sürümde gelecek.

## Derleme

Rust (`aarch64-linux-android` hedefiyle), [cargo-ndk](https://github.com/bbqsrc/cargo-ndk), NDK 29.0.14206865 ile Android SDK ve JDK 21 veya üstü gerekir.

```bash
cd android
./gradlew assembleRelease
```

APK `android/app/build/outputs/apk/release/` altında çıkar. `TINI_KEYSTORE`, `TINI_KEYSTORE_PASSWORD`, `TINI_KEY_ALIAS` ve `TINI_KEY_PASSWORD` verilmezse imzasızdır. Sürümlerin nasıl yapıldığı: [docs/releasing.md](docs/releasing.md).

## Lisans

GPL-3.0-or-later (bkz. [LICENSE](LICENSE)).
