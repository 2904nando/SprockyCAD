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

# Not a Developer ID: signed only so that Apple Silicon will run it at all.
codesign --force --deep --sign - "$app"
ln -s /Applications "$work/dmg/Applications"
mkdir -p "$out"
hdiutil create -volname SprockyCAD -srcfolder "$work/dmg" -ov -format UDZO "$out/$name.dmg" >/dev/null
echo "made $out/$name.dmg"
