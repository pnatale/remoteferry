# RemoteFerry for Android

A viewer: it controls a computer that runs RemoteFerry (0.1.6 or later).
The phone itself cannot be controlled.

- Kotlin + Jetpack Compose, package `com.remoteferry.android`, Android 8.0+ (API 26).
- The connection, encryption and WebRTC are the same Rust core as the iOS app
  (`crates/mobile`), with a thin JNI layer in `crates/android` (`librf_android.so`).
- Video: H.264 from the host, decoded in hardware with `MediaCodec` onto a `TextureView`.
- Input travels on the data channel as on the desktop viewer: `mm`, `mb`, `wh`
  (mouse and wheel), `k` (physical keys), `tx` (typed text, hosts that announce `text`).
- English and Italian.

## What you need

- JDK 17 or later (Gradle runs fine on JDK 25).
- Android SDK with platform 37 and build tools, and an NDK (r27 or later).
  `local.properties` points at the SDK: `sdk.dir=/path/to/sdk`
  (on this Mac: `/opt/homebrew/share/android-commandlinetools`).
- Rust with the Android targets and cargo-ndk:

```bash
rustup target add aarch64-linux-android x86_64-linux-android
```

```bash
cargo install cargo-ndk
```

## Build

```bash
cd android && ./gradlew assembleDebug
```

Gradle first runs `build-rust.sh`, which builds the Rust core for arm64-v8a
(phones) and x86_64 (emulators on Intel) into `app/src/main/jniLibs`
(not in git). `-PskipRust` reuses the libraries already there.

The debug APK is `app/build/outputs/apk/debug/app-debug.apk`:

```bash
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

**On a network share** (the NAS): Gradle cannot lock files there, and
thousands of small files are slow. Keep its caches and outputs on the local disk:

```bash
RF_ANDROID_BUILD_DIR=~/Library/Caches/RemoteFerry/android-build ./gradlew -Dorg.gradle.projectcachedir=$HOME/Library/Caches/RemoteFerry/android-gradle assembleDebug
```

Outputs are then under `~/Library/Caches/RemoteFerry/android-build/app/outputs`.
Rust builds go to `~/Library/Caches/RemoteFerry/target-android` in any case.

## Release for Google Play

The upload key is **not** in the repository. It was created on the
developer's Mac in `~/RemoteFerry-keys/`:

- `remoteferry-upload.jks`: the key (PKCS12, alias `upload`);
- `remoteferry-upload.properties`: its path and passwords, read by Gradle.

**Back up both files** (password manager or encrypted disk). With Play App
Signing, Google keeps the real signing key; if the upload key is lost, the
Play Console can register a new one (it takes a few days).

Gradle looks for the properties in `RF_KEYSTORE_PROPERTIES` (a file path),
then `android/keystore.properties`, then `~/RemoteFerry-keys/remoteferry-upload.properties`.
Without any of them the release build is unsigned.

```bash
cd android && ./gradlew bundleRelease
```

The signed bundle is `app/build/outputs/bundle/release/app-release.aab`.
Before each upload raise `versionCode` (and `versionName`) in `app/build.gradle.kts`.

### First upload (closed test)

1. Play Console → *Create app*: name RemoteFerry, app, free.
2. *Test and release → Testing → Closed testing*: create a track, add the
   testers' e-mail list (new personal accounts need **12 testers opted in
   for 14 days** before production access).
3. *Create new release*: accept Play App Signing, upload `app-release.aab`,
   release notes in English and Italian.
4. Complete *App content*: privacy policy `https://remoteferry.com/privacy.html`;
   ads: none; data safety: no data collected or shared by the app (the
   connection is end-to-end encrypted, the rendezvous server only sees device
   IDs and IP addresses to connect them); target audience 18+; no news app.
5. *Store listing*: short and full description, icon 512×512
   (`assets/logo-1024.png` scaled), feature graphic 1024×500, at least two
   phone screenshots.
6. Send the release for review, then share the opt-in link with the testers.

## Layout

```
android/
  build-rust.sh            Rust core → app/src/main/jniLibs
  app/src/main/java/com/remoteferry/android/
    core/                  NativeCore (JNI), CoreEvent (engine events)
    model/                 AppModel, RemoteSession, contacts/passwords/prefs, KeyMap
    video/VideoDecoder.kt  MediaCodec + SPS size parsing
    ui/                    Compose screens, RemoteScreenView (video, gestures, keyboard)
crates/android/            JNI bindings over crates/mobile
```
