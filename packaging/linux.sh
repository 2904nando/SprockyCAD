#!/bin/sh
# Wraps the binary as an AppImage: one file that runs on most Linux desktops.
#   packaging/linux.sh <binary> <output folder>
set -eu
bin=$1; out=$2
here=$(cd "$(dirname "$0")" && pwd)
arch=$(uname -m)
work=$(mktemp -d)
dir="$work/SprockyCAD.AppDir"
mkdir -p "$dir/usr/bin"
cp "$bin" "$dir/usr/bin/sprocky"
cp "$here/icon-256.png" "$dir/sprockycad.png"
cat > "$dir/sprockycad.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=SprockyCAD
Comment=Parametric 3D CAD with an assistant built in
Exec=sprocky
Icon=sprockycad
Categories=Graphics;3DGraphics;Engineering;
Terminal=false
DESKTOP
cat > "$dir/AppRun" <<'RUN'
#!/bin/sh
exec "$(dirname "$(readlink -f "$0")")/usr/bin/sprocky" "$@"
RUN
chmod +x "$dir/AppRun" "$dir/usr/bin/sprocky"
curl -fsSL -o "$work/appimagetool" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$arch.AppImage"
chmod +x "$work/appimagetool"
mkdir -p "$out"
ARCH=$arch "$work/appimagetool" --appimage-extract-and-run "$dir" "$out/SprockyCAD-linux-$arch.AppImage"
echo "made $out/SprockyCAD-linux-$arch.AppImage"
