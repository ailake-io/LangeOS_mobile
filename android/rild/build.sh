#!/usr/bin/env bash
# rild p/ x86_64 e aarch64 com o NDK (NDK=caminho; padrão ~/Android/android-ndk-r26d). Saída: build/rild-ARCH
set -euo pipefail
cd "$(dirname "$0")"
NDK=${NDK:-$HOME/Android/android-ndk-r26d}
BIN=$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin
mkdir -p build
for a in x86_64 aarch64; do
  [ build/rild-$a -nt rild.c ] && continue
  "$BIN/$a-linux-android33-clang" -O2 -Wall -Werror -o build/rild-$a rild.c -ldl
  "$BIN/llvm-strip" build/rild-$a
done
