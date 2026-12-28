# Releasing

Releases are built by the [Release workflow](../.github/workflows/release.yml) on GitHub Actions. A version tag makes
a draft pre-release with the APK, the Linux tar.gz and `SHA256SUMS`; it is checked and published by hand.

| Job | Runs on | Makes |
|---|---|---|
| `android` | Ubuntu 24.04 | `tini-<v>-android-arm64.apk` (Rust built by cargo-ndk with NDK 29.0.14206865) |
| `linux` | Ubuntu 22.04 | `tini-<v>-linux-x86_64.tar.gz` (`scripts/release/package-linux.sh`: the program, its menu entry, icons and `install.sh`; glibc 2.35 or newer) |
| `release` | Ubuntu 24.04 | the draft pre-release with the APK, the tar.gz and `SHA256SUMS` |

The jobs' artifacts are kept for 7 days; the files that matter live on the Release.

## Steps

1. Put the new version in `VERSION` and `Cargo.toml` (`[workspace.package] version`). Android's `versionCode`
   follows from it (major·10000 + minor·100 + patch; 0.1.0 → 100).
2. Write the release notes in `docs/releases/v<version>.md`.
3. Commit, then tag and push the tag:

   ```bash
   git tag v0.1.0 && git push origin v0.1.0
   ```

   The tag must equal `v` plus the contents of `VERSION`, or the release job stops.
4. When the workflow is done, open the draft on the Releases page, check the files and publish it.

Running the workflow by hand (Actions → Release → Run workflow) builds the APK and the tar.gz as artifacts without a release.

## Android signing

The APK is signed with Konrul's release key, which the plyGround apps share. The key is kept outside the repository.
The workflow takes it from the repository's secrets (Settings → Secrets and variables → Actions):

- `ANDROID_KEYSTORE_BASE64`: the keystore file, base64 encoded
- `ANDROID_KEYSTORE_PASSWORD`
- `ANDROID_KEY_ALIAS`
- `ANDROID_KEY_PASSWORD`

Without them the APK is unsigned (and the workflow warns). Locally, `TINI_KEYSTORE` (the keystore's path),
`TINI_KEYSTORE_PASSWORD`, `TINI_KEY_ALIAS` and `TINI_KEY_PASSWORD` sign `./gradlew assembleRelease`.

A release-signed APK can't update a debug build installed with `installDebug` (another key): uninstall the debug
build first.
