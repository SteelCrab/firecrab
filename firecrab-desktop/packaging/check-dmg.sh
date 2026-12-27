#!/bin/sh
# Check the mounted bundle without installing it or opening Finder.
set -eu
[ "$#" = 1 ] || { echo "usage: check-dmg.sh DMG" >&2; exit 2; }
mnt=$(mktemp -d)
mounted=no
cleanup() {
    if [ "$mounted" = yes ]; then
        hdiutil detach -quiet "$mnt" || hdiutil detach -quiet -force "$mnt"
    fi
    rmdir "$mnt"
}
trap cleanup EXIT
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mnt" "$1"
mounted=yes
[ "$(readlink "$mnt/Applications")" = /Applications ]
app="$mnt/Firecrab.app"
codesign --verify --deep --strict "$app"
contents="$app/Contents"
plist=$contents/Info.plist
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist")" = io.github.steelcrab.firecrab.desktop ]
[ "$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$plist")" = 15.0 ]
version=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$contents/Info.plist")
[ ! -e "$contents/MacOS/firecrab" ]
for name in firecrab-desktop firecrab-ui; do
    exe="$contents/MacOS/$name"
    lipo -verify_arch arm64 "$exe"
    codesign -dv --verbose=4 "$exe" 2>&1 | grep -Eq 'flags=.*[(,]runtime[,)]'
    [ "$("$exe" --mock --version)" = "$name $version" ]
done
for name in LICENSE THIRD_PARTY_NOTICES; do
    test -s "$contents/Resources/$name"
    test -s "$contents/Resources/fc-screen/$name"
done
guest="$contents/Resources/fc-screen/THIRD_PARTY_NOTICES"
grep -Fq 'Rich Felker' "$guest"
grep -Fq 'The Rust Project Developers' "$guest"
echo "Checked Firecrab.app $version and the Applications link"
