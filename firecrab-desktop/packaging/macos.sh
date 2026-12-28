#!/bin/sh
# Assemble a bundle in a fresh staging folder for dmg.py.
set -eu
[ "$#" -ge 1 ] || { echo "usage: macos.sh OUT_FOLDER [debug|release]" >&2; exit 2; }
out=$1
profile=${2:-release}
here=$(cd "$(dirname "$0")/.." && pwd)
target=${CARGO_TARGET_DIR:-$here/target}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/Cargo.toml" | head -n 1)
stage=$out
app=$stage/Firecrab.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$stage/icon.iconset"
cp -R "$target/notices/." "$app/Contents/Resources/"
cp "$target/$profile/firecrab-ui" "$app/Contents/MacOS/"
helper="$app/Contents/Helpers/Firecrab App.app"
library="$app/Contents/Frameworks/Firecrab.dylib"
mkdir -p "$helper/Contents/MacOS" "$app/Contents/Frameworks"
cp "$target/$profile/examples/libfirecrab_macos.dylib" "$library"
install_name_tool -id @rpath/Firecrab.dylib "$library"
starter() {
    xcrun clang -arch arm64 -mmacosx-version-min=15.0 -Os "-DENTRY=$1" \
        "$here/packaging/macos-main.c" "$library" "-Wl,-rpath,@executable_path/$2" -o "$3"
}
starter firecrab_main ../Frameworks "$app/Contents/MacOS/firecrab-desktop"
starter firecrab_app ../../../../Frameworks "$helper/Contents/MacOS/firecrab-app"
cat > "$helper/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Firecrab App</string>
  <key>CFBundleExecutable</key><string>firecrab-app</string>
  <key>CFBundleIdentifier</key><string>io.github.steelcrab.firecrab.desktop.app</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>15.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$here/assets/icon-1024.png" \
    --out "$stage/icon.iconset/icon_${size}x${size}.png" >/dev/null
  sips -z "$((size * 2))" "$((size * 2))" "$here/assets/icon-1024.png" \
    --out "$stage/icon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$stage/icon.iconset" -o "$app/Contents/Resources/icon.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleLocalizations</key><array>
    <string>en</string>
    <string>ko</string>
    <string>ja</string>
    <string>zh-Hans</string>
    <string>zh-Hant</string>
    <string>es</string>
    <string>fr</string>
    <string>de</string>
    <string>it</string>
    <string>pt-BR</string>
    <string>ru</string>
    <string>pl</string>
    <string>tr</string>
    <string>ar</string>
    <string>hi</string>
    <string>id</string>
    <string>vi</string>
    <string>th</string>
  </array>
  <key>CFBundleName</key><string>Firecrab</string>
  <key>CFBundleDisplayName</key><string>Firecrab</string>
  <key>CFBundleExecutable</key><string>firecrab-desktop</string>
  <key>CFBundleIdentifier</key><string>io.github.steelcrab.firecrab.desktop</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>15.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
