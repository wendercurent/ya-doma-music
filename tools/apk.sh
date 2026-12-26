#!/bin/bash
# Собирает APK для arm64-v8a или armeabi-v7a без Gradle, как android/build.ps1, но на Linux (для CI).
# Нужны ANDROID_HOME (SDK с NDK, build-tools и platforms) и JAVA_HOME.
# Подпись: ключ из ANDROID_KEYSTORE (base64), ANDROID_KEYSTORE_PASSWORD и ANDROID_KEY_ALIAS.
# Без них APK подписывается временным отладочным ключом: такой годится только для проверки.
# tools/apk.sh [arm64-v8a|armeabi-v7a] создаёт target/apk/ya-doma-music-<ABI>.apk.
set -euo pipefail
cd "$(dirname "$0")/.."

: "${ANDROID_HOME:?ANDROID_HOME не задан}"
: "${JAVA_HOME:?JAVA_HOME не задан}"
latest() { ls -d "$1"/*/ | sort -V | tail -1 | sed 's:/$::'; }
# Skia из Slint 1.19 собрана под libc++ из NDK r30: с libc++_shared.so из NDK постарше APK
# падает при запуске (нет std::__hash_memory).
NDK_VERSION=30.0.16248370
NDK="$ANDROID_HOME/ndk/$NDK_VERSION"
[ -d "$NDK" ] || { echo "Нет NDK $NDK_VERSION: sdkmanager \"ndk;$NDK_VERSION\"" >&2; exit 1; }
BT=$(latest "$ANDROID_HOME/build-tools")
# Как targetSdkVersion в манифесте: у раннера самая новая платформа бывает предварительной.
PLATFORM="$ANDROID_HOME/platforms/android-35"
[ -d "$PLATFORM" ] || PLATFORM=$(ls -d "$ANDROID_HOME"/platforms/android-*/ | sed 's:/$::' | sort -t- -k2 -n | tail -1)

ABI=${1:-arm64-v8a}
case "$ABI" in
  arm64-v8a)
    TRIPLE=aarch64-linux-android
    CLANG_TRIPLE=$TRIPLE
    SYSROOT_TRIPLE=$TRIPLE
    ;;
  armeabi-v7a)
    TRIPLE=armv7-linux-androideabi
    CLANG_TRIPLE=armv7a-linux-androideabi
    SYSROOT_TRIPLE=arm-linux-androideabi
    ;;
  *) echo "Неподдерживаемая архитектура $ABI" >&2; exit 2 ;;
esac
API=26
LLVM="$NDK/toolchains/llvm/prebuilt/linux-x86_64"
key=${TRIPLE//-/_}
clang="$LLVM/bin/$CLANG_TRIPLE$API-clang"
export "CC_$key=$clang"
export "CXX_$key=$LLVM/bin/$CLANG_TRIPLE$API-clang++"
export "AR_$key=$LLVM/bin/llvm-ar"
export "CARGO_TARGET_${key^^}_LINKER=$clang"
export ANDROID_NDK_ROOT="$NDK" ANDROID_NDK="$NDK" ANDROID_NDK_HOME="$NDK"

TARGET="${CARGO_TARGET_DIR:-android/target}"
cargo build --locked --release --target "$TRIPLE" --manifest-path android/Cargo.toml --target-dir "$TARGET"

mkdir -p target/apk
OUT=$(mktemp -d "target/apk/$ABI.XXXXXXXX")
trap 'rm -rf -- "$OUT"' EXIT
STAGE="$OUT/stage"
mkdir -p "$STAGE/lib/$ABI"
cp "$TARGET/$TRIPLE/release/libyamusic.so" "$STAGE/lib/$ABI/"
# oboe собран с c++_shared: библиотеку надо положить рядом.
cp "$LLVM/sysroot/usr/lib/$SYSROOT_TRIPLE/libc++_shared.so" "$STAGE/lib/$ABI/"

UNSIGNED="$OUT/unsigned.apk"
"$BT/aapt2" compile --dir android/res -o "$OUT/res.zip"
"$BT/aapt2" link -o "$UNSIGNED" --manifest android/AndroidManifest.xml -I "$PLATFORM/android.jar" --java "$OUT/gen" "$OUT/res.zip"

# Java нужен только сервису шторки: у NativeActivity своего кода нет.
find android/java "$OUT/gen" -name '*.java' > "$OUT/sources.txt"
"$JAVA_HOME/bin/javac" --release 11 -nowarn -encoding UTF-8 -classpath "$PLATFORM/android.jar" -d "$OUT/classes" @"$OUT/sources.txt"
"$BT/d8" --release --min-api "$API" --lib "$PLATFORM/android.jar" --output "$STAGE" $(find "$OUT/classes" -name '*.class')

(cd "$STAGE" && zip -q -r ../unsigned.apk .)
"$BT/zipalign" -P 16 -f 4 "$UNSIGNED" "$OUT/aligned.apk"

APK="target/apk/ya-doma-music-$ABI.apk"
# Подпись v1 apksigner при minSdk 26 пропускает, а установщики некоторых оболочек без неё пишут «нет сертификата».
SIGN="--v1-signing-enabled true"
if [ -n "${ANDROID_KEYSTORE:-}" ]; then
  KS="$OUT/release.keystore"
  : "${ANDROID_KEYSTORE_PASSWORD:?Задайте пароль хранилища}" "${ANDROID_KEY_ALIAS:?Задайте имя ключа}"
  printf '%s' "$ANDROID_KEYSTORE" | base64 -d > "$KS"
  "$BT/apksigner" sign $SIGN --ks "$KS" --ks-pass env:ANDROID_KEYSTORE_PASSWORD --ks-key-alias "$ANDROID_KEY_ALIAS" --out "$APK" "$OUT/aligned.apk"
else
  echo "::warning::Нет ключа выпуска: APK подписан временным ключом, в релиз он не годится"
  KS="$OUT/debug.keystore"
  "$JAVA_HOME/bin/keytool" -genkeypair -keystore "$KS" -storepass android -alias debug -keypass android \
    -dname 'CN=Debug' -keyalg RSA -keysize 2048 -validity 30 >/dev/null
  "$BT/apksigner" sign $SIGN --ks "$KS" --ks-pass pass:android --out "$APK" "$OUT/aligned.apk"
fi
"$BT/apksigner" verify "$APK"
ls -l "$APK"
