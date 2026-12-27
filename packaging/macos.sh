#!/bin/sh
# Wraps the binary as SprockyCAD.app inside a disk image.
#   packaging/macos.sh <binary> <target> <version> <output folder>
set -eu
bin=$1; target=$2; version=$3; out=$4
here=$(cd "$(dirname "$0")" && pwd)
case "$target" in aarch64*) name=SprockyCAD-macos-apple-silicon ;; *) name=SprockyCAD-macos-intel ;; esac
work=$(mktemp -d)
app="$work/dmg/SprockyCAD.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/sprocky"
chmod +x "$app/Contents/MacOS/sprocky"

set_icon="$work/SprockyCAD.iconset"
mkdir "$set_icon"
for size in 16 32 128 256 512; do
  sips -z $size $size "$here/icon.png" --out "$set_icon/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) "$here/icon.png" --out "$set_icon/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$set_icon" -o "$app/Contents/Resources/SprockyCAD.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>SprockyCAD</string>
  <key>CFBundleDisplayName</key><string>SprockyCAD</string>
  <key>CFBundleIdentifier</key><string>io.github.sprockycad</string>
  <key>CFBundleExecutable</key><string>sprocky</string>
  <key>CFBundleIconFile</key><string>SprockyCAD</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.graphics-design</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

# With a Developer ID certificate in the environment (see docs/SIGNING.md) the app is signed with it, so macOS
# opens it without a warning. Without one it is signed only so that Apple Silicon will run it at all.
identity=""
if [ -n "${MACOS_CERT_P12:-}" ]; then
  keychain="$work/sign.keychain-db"
  secret=$(uuidgen)
  security create-keychain -p "$secret" "$keychain"
  security set-keychain-settings -lut 3600 "$keychain"
  security unlock-keychain -p "$secret" "$keychain"
  echo "$MACOS_CERT_P12" | base64 --decode > "$work/cert.p12"
  security import "$work/cert.p12" -k "$keychain" -P "${MACOS_CERT_PASSWORD:-}" -T /usr/bin/codesign >/dev/null
  security set-key-partition-list -S apple-tool:,apple: -s -k "$secret" "$keychain" >/dev/null
  security list-keychains -d user -s "$keychain" $(security list-keychains -d user | tr -d '"')
  identity=$(security find-identity -v -p codesigning "$keychain" | awk -F'"' '/Developer ID Application/ {print $2; exit}')
  rm -f "$work/cert.p12"
fi
if [ -n "$identity" ]; then
  codesign --force --options runtime --timestamp --sign "$identity" "$app"
  echo "signed as $identity"
else
  codesign --force --deep --sign - "$app"
  echo "no Developer ID certificate: signed ad hoc"
fi
ln -s /Applications "$work/dmg/Applications"
mkdir -p "$out"
hdiutil create -volname SprockyCAD -srcfolder "$work/dmg" -ov -format UDZO "$out/$name.dmg" >/dev/null
if [ -n "$identity" ]; then
  codesign --force --timestamp --sign "$identity" "$out/$name.dmg"
  # Apple checks the signed image and issues a ticket, which is attached so it opens offline too.
  if [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ] && [ -n "${APPLE_APP_PASSWORD:-}" ]; then
    xcrun notarytool submit "$out/$name.dmg" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD" --wait
    xcrun stapler staple "$out/$name.dmg"
    echo "notarized"
  else
    echo "signed but not notarized: APPLE_ID, APPLE_TEAM_ID and APPLE_APP_PASSWORD are not all set"
  fi
fi
echo "made $out/$name.dmg"
