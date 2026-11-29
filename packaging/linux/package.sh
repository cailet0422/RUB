#!/usr/bin/env bash
# Builds the Linux release files from target/release/rub:
#   dist/rub-linux-x64                          raw binary (used by the auto updater)
#   dist/RUB-v<ver>-portable-linux-x64.tar.gz   portable folder (data stays inside)
#   dist/rub_<ver>_amd64.deb                     installer: /opt/RUB + menu entry + icons
set -euo pipefail
cd "$(dirname "$0")/../.."

VER=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
BIN=target/release/rub
OUT=dist
rm -rf "$OUT" && mkdir -p "$OUT"

cp "$BIN" "$OUT/rub-linux-x64"

# ---- portable
P="$OUT/portable/RUB"
mkdir -p "$P"
cp "$BIN" "$P/rub"
cp packaging/RUB-portable.txt README.md "$P/"
cp assets/icon/linux/rub-256.png "$P/rub.png"
tar -C "$OUT/portable" -czf "$OUT/RUB-v$VER-portable-linux-x64.tar.gz" RUB

# ---- .deb (installs into /opt/RUB)
D="$OUT/deb"
mkdir -p "$D/DEBIAN" "$D/opt/RUB" "$D/usr/bin" "$D/usr/share/applications"
install -m 755 "$BIN" "$D/opt/RUB/rub"
ln -s /opt/RUB/rub "$D/usr/bin/rub"
install -m 644 packaging/linux/rub.desktop "$D/usr/share/applications/rub.desktop"
for s in 16 24 32 48 64 128 256 512; do
  mkdir -p "$D/usr/share/icons/hicolor/${s}x${s}/apps"
  install -m 644 "assets/icon/linux/rub-$s.png" "$D/usr/share/icons/hicolor/${s}x${s}/apps/rub.png"
done
SIZE=$(du -sk "$D/opt" "$D/usr" | awk '{s+=$1} END {print s}')
sed -e "s/@VERSION@/$VER/" -e "s/@SIZE@/$SIZE/" packaging/linux/control > "$D/DEBIAN/control"
install -m 755 packaging/linux/postinst "$D/DEBIAN/postinst"
install -m 755 packaging/linux/postrm "$D/DEBIAN/postrm"
dpkg-deb --root-owner-group --build "$D" "$OUT/rub_${VER}_amd64.deb"

rm -rf "$OUT/portable" "$D"
(cd "$OUT" && sha256sum * > SHA256SUMS.txt)
ls -la "$OUT"
