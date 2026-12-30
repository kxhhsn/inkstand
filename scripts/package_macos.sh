#!/usr/bin/env bash
# Make an application out of a finished build, and a disk image to install it from:
# scripts/package_macos.sh <program> <version> <output folder>
# LICENSES names a finished list of licences if there is no cargo here.
#
# macOS remembers permissions for the signature of a program. SIGNING names a
# file with a certificate and its key (.p12), and SIGNING_PASSWORD its password,
# so that every version is the same program for macOS. Without them, or with an
# empty file, everybody has to give the permissions again after an update.
set -euo pipefail
cd "$(dirname "$0")/.."
program=$1; version=$2; out=$3; mkdir -p "$out"
work=$(mktemp -d); keychain=
# Deleting the keychain also takes it off the list of keychains.
finish() { [ -z "$keychain" ] || security delete-keychain "$keychain"; rm -rf "$work"; }
trap finish EXIT
app="$work/Inkstand.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources" "$work/icon.iconset"
install -m755 "$program" "$app/MacOS/inkstand"
if [ -n "${LICENSES:-}" ]; then cp "$LICENSES" "$app/Resources/THIRD-PARTY-LICENSES.txt"
else python3 scripts/licenses.py "$app/Resources/THIRD-PARTY-LICENSES.txt"; fi
cp LICENSE "$app/Resources/"
for size in 16 32 128 256 512; do
  double=$((size * 2))
  sips -z $size $size assets/icon/inkstand-mac.png --out "$work/icon.iconset/icon_${size}x$size.png" >/dev/null
  sips -z $double $double assets/icon/inkstand-mac.png --out "$work/icon.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$work/icon.iconset" -o "$app/Resources/inkstand.icns"
# The folder has a name that every system can write; people see this one.
mkdir "$app/Resources/zh-Hans.lproj"
printf 'CFBundleName = "砚屏";\nCFBundleDisplayName = "砚屏";\n' > "$app/Resources/zh-Hans.lproj/InfoPlist.strings"
cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Inkstand</string>
  <key>CFBundleDisplayName</key><string>Inkstand</string>
  <key>LSHasLocalizedDisplayName</key><true/>
  <key>CFBundleIdentifier</key><string>io.github.kxhhsn.inkstand</string>
  <key>CFBundleExecutable</key><string>inkstand</string>
  <key>CFBundleDevelopmentRegion</key><string>zh-Hans</string>
  <key>CFBundleLocalizations</key><array><string>zh-Hans</string></array>
  <key>CFBundleIconFile</key><string>inkstand</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSBluetoothAlwaysUsageDescription</key><string>用于接收遥控器的语音。</string>
  <key>NSLocalNetworkUsageDescription</key><string>砚屏需要和局域网里的屏幕通信。</string>
</dict></plist>
PLIST
# Without any signature the program is refused on Apple processors.
if [ -s "${SIGNING:-}" ]; then
  # The key stays in a keychain of its own, which is gone at the end. Up to
  # macOS 26 codesign only finds it if it is on the list of keychains.
  secret=$(uuidgen); keychain="$work/signing.keychain-db"
  security create-keychain -p "$secret" "$keychain"
  security unlock-keychain -p "$secret" "$keychain"
  known=(); while IFS= read -r one; do known+=("$one"); done < <(security list-keychains -d user | sed -E 's/^ *"(.*)"$/\1/')
  security list-keychains -d user -s "$keychain" ${known[@]+"${known[@]}"}
  security import "$SIGNING" -k "$keychain" -P "$SIGNING_PASSWORD" -T /usr/bin/codesign >/dev/null
  security set-key-partition-list -S apple-tool:,apple: -s -k "$secret" "$keychain" >/dev/null 2>&1
  identity=$(security find-identity -p codesigning "$keychain" | grep -oE '[0-9A-F]{40}' | head -n 1)
  codesign --force --deep --keychain "$keychain" --sign "$identity" "$work/Inkstand.app"
else
  codesign --force --deep --sign - "$work/Inkstand.app"
fi
codesign --verify --deep --strict "$work/Inkstand.app"
codesign -d -r- "$work/Inkstand.app"
# Dragging the application onto the folder beside it installs it.
mkdir "$work/image"
ditto "$work/Inkstand.app" "$work/image/Inkstand.app"
ln -s /Applications "$work/image/Applications"
hdiutil create -quiet -volname "Inkstand $version" -srcfolder "$work/image" -fs HFS+ -format UDZO -imagekey zlib-level=9 \
  -ov "$out/inkstand-$version-macos-arm64.dmg"
ls -l "$out"
