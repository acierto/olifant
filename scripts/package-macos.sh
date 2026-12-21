#!/bin/bash
# Builds a release binary and packages it as dist/Olifant-<version>-macos-<arch>.dmg.
# With a Developer ID Application certificate in the keychain and a notarytool profile
# (`xcrun notarytool store-credentials olifant ...`) the app and dmg are signed, notarized and
# stapled. Without them (CI) the app is ad-hoc signed and macOS shows a warning on first open.
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="olifant-app"))')
ARCH=$(uname -m)
cargo build --release -p olifant-app --bin olifant

APP=dist/Olifant.app
rm -rf dist && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/olifant "$APP/Contents/MacOS/olifant"
ICONSET=$(mktemp -d)/Olifant.iconset
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  rsvg-convert -w $s -h $s assets/icon-macos.svg -o "$ICONSET/icon_${s}x${s}.png"
  rsvg-convert -w $((s*2)) -h $((s*2)) assets/icon-macos.svg -o "$ICONSET/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Olifant.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Olifant</string>
  <key>CFBundleDisplayName</key><string>Olifant</string>
  <key>CFBundleIdentifier</key><string>dev.olifant.app</string>
  <key>CFBundleIconFile</key><string>Olifant</string>
  <key>CFBundleExecutable</key><string>olifant</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
IDENTITY=$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)
PROFILE=${NOTARY_PROFILE:-olifant}
NOTARIZE=0
if [ -n "$IDENTITY" ] && xcrun notarytool history --keychain-profile "$PROFILE" >/dev/null 2>&1; then NOTARIZE=1; fi
if [ "$NOTARIZE" = 1 ]; then
  codesign --force --options runtime --timestamp --sign "$IDENTITY" "$APP"
else
  codesign --force --deep --sign - "$APP"
fi
codesign --verify --deep --strict "$APP"

DMG="dist/Olifant-$VERSION-macos-$ARCH.dmg"
# Styled drag-to-Applications window, built without Finder or AppleScript.
VENV=target/dmgvenv
[ -x "$VENV/bin/dmgbuild" ] || { python3 -m venv "$VENV" && "$VENV/bin/pip" install -q dmgbuild; }
BG=$(mktemp -d)/background.png
rsvg-convert -w 660 -h 400 assets/dmg-background.svg -o "$BG"
"$VENV/bin/dmgbuild" -s scripts/dmg-settings.py -D app="$APP" -D background="$BG" "Olifant $VERSION" "$DMG" >/dev/null
if [ "$NOTARIZE" = 1 ]; then
  codesign --force --timestamp --sign "$IDENTITY" "$DMG"
  xcrun notarytool submit "$DMG" --keychain-profile "$PROFILE" --wait
  xcrun stapler staple "$DMG"
  xcrun stapler validate "$DMG"
fi
shasum -a 256 "$DMG" | tee "$DMG.sha256"
echo "$DMG"
