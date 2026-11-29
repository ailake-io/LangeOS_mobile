#!/usr/bin/env bash
# Wi-Fi do LangeOS: wpa_supplicant + iw + hostapd (AP simulado do teste) + busybox (ip, udhcpd, nsenter)
# dos pacotes do Alpine (musl). Uso: ./fetch-wifi.sh x86_64|aarch64 DEST  -> DEST/{lib,usr,bin}
# ponytail: binários prontos do Alpine; compilar nós mesmos se precisar cortar tamanho/dependências.
set -euo pipefail
ARCH=$1 DEST=$2
[ -x "$DEST/bin/busybox-extras" ] && exit 0
REL=v3.20; URL=https://dl-cdn.alpinelinux.org/alpine/$REL/main/$ARCH
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
curl -fsSL "$URL/APKINDEX.tar.gz" | tar xz -C "$TMP" APKINDEX
mkdir -p "$DEST"
for p in musl busybox-static busybox-extras wpa_supplicant iw hostapd libnl3 libssl3 libcrypto3 dbus-libs pcsc-lite-libs; do
  V=$(awk -v RS= -v p="$p" '$0 ~ "(^|\n)P:" p "\n" { match($0, /\nV:[^\n]*/); print substr($0, RSTART+3, RLENGTH-3) }' "$TMP/APKINDEX")
  [ -n "$V" ] || { echo "pacote $p não achado" >&2; exit 1; }
  curl -fsSL "$URL/$p-$V.apk" | tar xz -C "$DEST" --warning=no-unknown-keyword --exclude='.*' 2>/dev/null || true
done
mkdir -p "$DEST/bin" && mv "$DEST/bin/busybox.static" "$DEST/bin/busybox"
rm -rf "$DEST"/{etc,usr/share,var,sbin/openrc*} "$DEST"/usr/lib/pkgconfig
[ -x "$DEST/sbin/wpa_supplicant" ] && [ -x "$DEST/usr/sbin/hostapd" ] && [ -x "$DEST/usr/sbin/iw" ]
