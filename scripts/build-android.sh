#!/usr/bin/env bash
# Builds the core as JNI libraries for Android, with the Kotlin bindings.
#
#   ./scripts/build-android.sh [--release]
#
# Needs the Android NDK and cargo-ndk (`cargo install cargo-ndk`).
#
# ANDROID_NDK_HOME has to point at the NDK itself, not at the SDK root.
# cargo-ndk also accepts ANDROID_NDK_ROOT or an `ndk/` inside ANDROID_HOME.
set -euo pipefail

cd "$(dirname "$0")/.."

PROFILE_DIR=debug
CARGO_FLAGS=()
if [[ "${1:-}" == "--release" ]]; then
  PROFILE_DIR=release
  CARGO_FLAGS+=(--release)
fi

OUT=build/android
TARGETS=(
  aarch64-linux-android      # arm64-v8a: almost every current phone
  armv7-linux-androideabi    # armeabi-v7a: older 32-bit devices
  x86_64-linux-android       # emulator on a PC or Intel Mac
)

echo "==> Adding targets"
for target in "${TARGETS[@]}"; do
  rustup target add "$target"
done

rm -rf "$OUT"
mkdir -p "$OUT/jniLibs" "$OUT/kotlin"

echo "==> Building the shared libraries"
# cargo-ndk lays the output out the way Gradle expects under jniLibs/.
cargo ndk -o "$OUT/jniLibs" \
  $(printf -- '-t %s ' "${TARGETS[@]}") \
  build -p mfa-ffi "${CARGO_FLAGS[@]}"

echo "==> Generating the Kotlin bindings"
# Generated from the arm64 Android library that cargo-ndk just produced, not
# from a host build of the same crate. Two reasons, and the first one is a bug
# this used to have: a host build on macOS is `libmfa_ffi.dylib`, so asking for
# `.so` failed with a bare "No such file or directory (os error 2)" and nothing
# to say which file. The second is that these are the bindings for *this*
# artifact, so they cannot describe a different build of it.
cargo run -q -p mfa-ffi --bin uniffi-bindgen -- generate \
  --library "$OUT/jniLibs/arm64-v8a/libmfa_ffi.so" \
  --language kotlin --out-dir "$OUT/kotlin"

echo
echo "Done:"
echo "  $OUT/jniLibs/   copy to app/src/main/jniLibs/"
echo "  $OUT/kotlin/    add to the module's source set"
echo
echo "The Kotlin bindings need net.java.dev.jna:jna with the 'aar' artifact:"
echo "  implementation(\"net.java.dev.jna:jna:5.14.0@aar\")"
