#!/usr/bin/env bash
# Overlay estático (RRO) do framework-res: liga voz/SMS/dados. aapt2 do Google Maven (baixado uma
# vez), framework-res.apk da imagem como base, assinatura v1 (targetSdk 29 aceita) com chave local
# de build (overlay da partição vendor: qualquer chave serve, não é a da plataforma).
# Uso: build.sh SYSTEM_IMG -> build/LangeTelephony.apk
set -euo pipefail
IMG=$(realpath "$1")
cd "$(dirname "$0")"
V=8.5.0-11315950
OUT=build/LangeTelephony.apk
mkdir -p build
[ $OUT -nt res/values/config.xml ] && [ $OUT -nt AndroidManifest.xml ] && exit 0
if [ ! -x build/aapt2 ]; then
  curl -sfL -o build/aapt2.jar https://dl.google.com/android/maven2/com/android/tools/build/aapt2/$V/aapt2-$V-linux.jar
  unzip -qo build/aapt2.jar aapt2 -d build && chmod +x build/aapt2 && rm build/aapt2.jar
fi
[ -f build/framework-res.apk ] || debugfs -R "dump /system/framework/framework-res.apk build/framework-res.apk" "$IMG" 2>/dev/null
build/aapt2 compile --dir res -o build/res.zip
build/aapt2 link -o build/unsigned.apk -I build/framework-res.apk --manifest AndroidManifest.xml build/res.zip
[ -f build/key.jks ] || keytool -genkeypair -keystore build/key.jks -storepass lange123 -keypass lange123 -alias lange -keyalg RSA -keysize 2048 -validity 10000 -dname CN=LangeOS >/dev/null 2>&1
cp build/unsigned.apk $OUT.tmp
jarsigner -keystore build/key.jks -storepass lange123 -sigalg SHA256withRSA -digestalg SHA-256 $OUT.tmp lange >/dev/null
mv $OUT.tmp $OUT
