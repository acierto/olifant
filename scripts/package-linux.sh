#!/bin/bash
# Packages the release binary as dist/olifant_<version>_<arch>.deb and a .tar.gz.
# Run on Linux after `cargo build --release -p olifant-app --bin olifant`
# (GPUI's build dependencies are listed in CONTRIBUTING.md).
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="olifant-app"))')
case "$(uname -m)" in
  x86_64) DEB_ARCH=amd64 ;;
  aarch64) DEB_ARCH=arm64 ;;
  *) echo "unsupported architecture $(uname -m)"; exit 1 ;;
esac
cargo build --release -p olifant-app --bin olifant

rm -rf dist && mkdir -p dist
PKG=dist/pkg
mkdir -p "$PKG/DEBIAN" "$PKG/usr/bin" "$PKG/usr/share/applications" "$PKG/usr/share/icons/hicolor/scalable/apps" "$PKG/usr/share/icons/hicolor/512x512/apps"
install -m 0755 target/release/olifant "$PKG/usr/bin/olifant"
cp assets/icon.svg "$PKG/usr/share/icons/hicolor/scalable/apps/olifant.svg"
if command -v rsvg-convert >/dev/null; then
  rsvg-convert -w 512 -h 512 assets/icon.svg -o "$PKG/usr/share/icons/hicolor/512x512/apps/olifant.png"
else
  rmdir "$PKG/usr/share/icons/hicolor/512x512/apps" "$PKG/usr/share/icons/hicolor/512x512"
fi
cat > "$PKG/usr/share/applications/olifant.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Olifant
Comment=A Postgres client that never forgets
Exec=olifant
Icon=olifant
Categories=Development;Database;
Terminal=false
StartupWMClass=olifant
DESKTOP
cat > "$PKG/DEBIAN/control" <<CONTROL
Package: olifant
Version: $VERSION
Section: database
Priority: optional
Architecture: $DEB_ARCH
Maintainer: Olifant contributors <noreply@users.noreply.github.com>
Depends: libc6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libxcb1, libfontconfig1, libvulkan1
Homepage: https://github.com/acierto/olifant
Description: Native Postgres client
 Browse schemas, run queries, read plans and edit data, with every
 change shown as SQL before it runs.
CONTROL
DEB="dist/olifant_${VERSION}_${DEB_ARCH}.deb"
dpkg-deb --root-owner-group --build "$PKG" "$DEB" >/dev/null
rm -rf "$PKG"

TAR="dist/olifant-$VERSION-linux-$(uname -m).tar.gz"
STAGE=$(mktemp -d)/olifant-$VERSION
mkdir -p "$STAGE" && install -m 0755 target/release/olifant "$STAGE/olifant" && cp assets/icon.svg README.md "$STAGE/"
tar -C "$(dirname "$STAGE")" -czf "$TAR" "olifant-$VERSION"
( cd dist && sha256sum ./*.deb ./*.tar.gz > "SHA256SUMS-linux-$(uname -m).txt" )
ls -la dist
