#!/usr/bin/env bash
# Package the exact local build. Do not delete unrelated dist/ files.
set -euo pipefail
umask 022
cd "$(dirname "$0")/../.."
version=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
binary="${CARGO_TARGET_DIR:-target}/release/rub"
out="${RUB_DIST_DIR:-dist}"
test -x "$binary"
test "$(dpkg --print-architecture)" = amd64
mkdir -p "$out"
work=$(mktemp -d "$out/.packaging-XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+-beta\.[0-9]+$ ]] || { echo "Expected a numbered beta" >&2; exit 1; }
deb_version=${version/-beta./~beta.}
name="RUB-v$version-portable-linux-x64.tar.gz"
# Use the release tag in the asset name and Debian prerelease ordering in control.
deb="rub_${version}_amd64.deb"
updater=rub-beta-linux-x64
install -m 755 "$binary" "$work/$updater"

# Keep the MPL source notice and the source revision with each distribution.
# Container checkouts can have a different owner, so Git may decline to
# inspect checkout metadata. Actions already supplies the exact push SHA.
revision=${GITHUB_SHA:-$(git rev-parse --verify HEAD 2>/dev/null || :)}
if [[ ${GITHUB_ACTIONS:-} == true || -n $revision ]]; then
  [[ $revision =~ ^[[:xdigit:]]{40}$ ]] || { echo "Expected a full source revision" >&2; exit 1; }
fi
source_url="https://github.com/cailet0422/RUB/tree/$revision"
install_docs() {
  local dest=$1
  mkdir -p "$dest"
  install -m 644 README.md "$dest/"
  mkdir -p "$dest/docs"
  install -m 644 docs/*.md "$dest/docs/"
  mkdir -p "$dest/docs/device"
  install -m 644 docs/device/{README.md,RUB-check.html,RUB-Hangul.html,serve.py} "$dest/docs/device/"
  mkdir -p "$dest/docs/benchmarks"
  install -m 644 docs/benchmarks/*.json "$dest/docs/benchmarks/"
  mkdir -p "$dest/docs/benchmarks/standards"
  install -m 644 docs/benchmarks/standards/{README.md,*.json} "$dest/docs/benchmarks/standards/"
  install -m 644 vendor/servo-paint/LICENSE "$dest/MPL-2.0.txt"
  if [[ -n $revision ]]; then
    printf '%s\n' "$source_url" > "$dest/SOURCE.txt"
  fi
}
portable="$work/portable/RUB"
mkdir -p "$portable"
install -m 755 "$binary" "$portable/rub"
install_docs "$portable"
install -m 644 packaging/RUB-portable.txt "$portable/"
install -m 644 assets/icon/linux/rub-256.png "$portable/rub.png"
tar -C "$work/portable" --owner=0 --group=0 -czf "$work/$name" RUB

root="$work/deb"
mkdir -p "$root/DEBIAN" "$root/opt/RUB" "$root/usr/bin" "$root/usr/share/applications"
install -m 755 "$binary" "$root/opt/RUB/rub"
install_docs "$root/usr/share/doc/rub"
ln -s /opt/RUB/rub "$root/usr/bin/rub"
install -m 644 packaging/linux/rub.desktop "$root/usr/share/applications/rub.desktop"
for s in 16 24 32 48 64 128 256 512; do
  install -Dm 644 "assets/icon/linux/rub-$s.png" "$root/usr/share/icons/hicolor/${s}x${s}/apps/rub.png"
done
size=$(du -sk "$root/opt" "$root/usr" | awk '{s+=$1} END {print s}')
sed -e "s/@VERSION@/$deb_version/" -e "s/@SIZE@/$size/" packaging/linux/control > "$root/DEBIAN/control"
install -m 755 packaging/linux/postinst "$root/DEBIAN/postinst"
install -m 755 packaging/linux/postrm "$root/DEBIAN/postrm"
dpkg-deb -Zxz -z4 --root-owner-group --build "$root" "$work/$deb"
[[ $(dpkg-deb -f "$work/$deb" Version) == "$deb_version" ]]
if [[ -n $revision ]]; then
  [[ $(tar -xOzf "$work/$name" RUB/SOURCE.txt) == "$source_url" ]]
  [[ $(dpkg-deb --fsys-tarfile "$work/$deb" | tar -xOf - ./usr/share/doc/rub/SOURCE.txt) == "$source_url" ]]
fi
tar -xOzf "$work/$name" RUB/rub | cmp - "$work/$updater"
dpkg-deb --fsys-tarfile "$work/$deb" | tar -xOf - ./opt/RUB/rub | cmp - "$work/$updater"
(cd "$work" && sha256sum "$updater" "$name" "$deb" > SHA256SUMS-linux.txt)
mv -- "$work/$updater" "$work/$name" "$work/$deb" "$work/SHA256SUMS-linux.txt" "$out/"
(cd "$out" && sha256sum -c SHA256SUMS-linux.txt)
