# Tını

<p align="center">
  <a href="https://github.com/kasimtmc/KompozR"><img src="https://raw.githubusercontent.com/kasimtmc/KompozR/main/docs/badges/kompozr-badge-animated.svg" alt="Powered by KompozR · Written in Rust"></a>
</p>

**𐰖𐰆𐰺𐱃 / Yurt** projesinin müzik çaları. Rust ile, [KompozR](https://github.com/kasimtmc/KompozR) üzerinde yazılıyor.
Android'de ve Linux'ta çalışır; Windows ardından gelecek. [Konrul](https://github.com/kasimtmc/Konrul) ile birlikte çalışır.

English: [README.md](README.md).

## Durum

0.3.1 sürümü Android'de (11 veya üstü, arm64) ve Linux'ta çalışır. [Konrul](https://github.com/kasimtmc/Konrul) ile birlikte çalışır.

- FLAC, MP3, Opus, Vorbis, WAV ve AAC çalar. Müziğin sanatçı, albüm, parça ve klasör olarak gösterilir; arama, çalma sırası, mini oynatıcı ve şarkının örnekleme hızını, bit derinliğini ve bit hızını da gösteren çalan parça ekranı vardır.
- ALAC, AIFF, DSD, WavPack ve APE dosyaları "henüz desteklenmiyor" diye gösterilir ve çalınmaz.
- Çalma listeleri: `Music/Playlists` klasöründe, başka oynatıcıların da okuyabildiği M3U listeleri; kapakları albümlerinden bir kolaj ya da senin seçtiğin bir resimdir.
- Bir şarkının ya da albümün etiketlerini düzenle: ad, sanatçı, albüm, numaralar, yıl, tür ve kapak.
- İstersen Ayarlar'dan açılan kendi ilerleme çubuğu: çizgi, dönen bir plağın çevresinde sesle titreşen tellere açılır.
- Dil sistemin dili, Türkçe ya da İngilizce olabilir (Ayarlar).
- Linux'ta: kendi müzik klasörlerin, değişiklikleri izlenerek; Boşluk tuşu çalar ve duraklatır; medya tuşları ve masaüstünün oynatıcı denetimleri çalışır.
- Konrul ve eşlenmiş cihazlarla: Cihazlar sekmesinde bir cihazın müziğine kapaklarıyla göz at, indirmeden çal (Konrul akıtır) ve `Music/Tını` klasörüne indir; çalan parçayı bir cihaza gönder, telefonu fırlatarak da; başka bir cihazın Tını'sında çal ve onu çalan parça ekranından, sesiyle birlikte yönet. Bir cihaz ötekine ancak bir kez izin verdikten sonra çalar. [Raf](https://github.com/kasimtmc/Raf), Tını'ya şarkı çaldırabilir; başka bir cihazdakileri de.
- Konrul yoksa Tını tek başına çalışır ve Cihazlar sekmesi nasıl edineceğini söyler.
- Android'de müzik Tını açıkken çalar; ekran kapalıyken yalnızca başka bir cihaz için çalarken sürer. Arka planda çalma ve bildirimi, boşluksuz çalma, ALAC, AIFF, DSD, WavPack ve APE ile yüksek çözünürlüklü çıkış KompozR'ın 21. aşamasını bekliyor.

## Derleme

### Android

Rust (`aarch64-linux-android` hedefiyle), [cargo-ndk](https://github.com/bbqsrc/cargo-ndk), NDK 29.0.14206865 ile Android SDK ve JDK 21 veya üstü gerekir.

```bash
cd android
./gradlew assembleRelease
```

APK `android/app/build/outputs/apk/release/` altında çıkar. `TINI_KEYSTORE`, `TINI_KEYSTORE_PASSWORD`, `TINI_KEY_ALIAS` ve `TINI_KEY_PASSWORD` verilmezse imzasızdır. Sürümlerin nasıl yapıldığı: [docs/releasing.md](docs/releasing.md).

### Linux

Rust gerekir.

```bash
cargo build --release -p tini
```

Program `target/release/tini` olarak çıkar.

## Lisans

GPL-3.0-or-later (bkz. [LICENSE](LICENSE)).

İkonlar Kryston Schwarze'nin coolicons setinin bulk-round stilidir, MIT lisanslı ([LICENSES/coolicons.txt](LICENSES/coolicons.txt), APK'nın içinde de taşınır).
