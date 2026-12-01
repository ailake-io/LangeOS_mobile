#!/usr/bin/env bash
# Módulo de sensores (sensors.c) p/ x86_64 e aarch64 com o NDK. Saída: build/sensors-ARCH.so
set -euo pipefail
cd "$(dirname "$0")"
NDK=${NDK:-$HOME/Android/android-ndk-r26d}
BIN=$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin
mkdir -p build
for a in x86_64 aarch64; do
  [ build/sensors-$a.so -nt sensors.c ] && continue
  "$BIN/$a-linux-android33-clang" -O2 -Wall -Werror -shared -fPIC -fvisibility=hidden -o build/sensors-$a.so sensors.c
  "$BIN/llvm-strip" build/sensors-$a.so
done
