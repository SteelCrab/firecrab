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
helper="$contents/Helpers/Firecrab App.app"
helper_plist="$helper/Contents/Info.plist"
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$helper_plist")" = io.github.steelcrab.firecrab.desktop.app ]
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$helper_plist")" = "$version" ]
codesign --verify --strict "$helper"
viewer="$helper/Contents/MacOS/firecrab-app"
check_signer() {
    flags=$(codesign -dv --verbose=4 "$1" 2>&1)
    if [ "$2" = starter ] && printf '%s\n' "$flags" | grep -q '^Signature=adhoc$'; then
        # ad hoc builds from local sources have no Apple team identifier
        [ "$signer" = "not set" ]
    else
        printf '%s\n' "$flags" | grep -Eq 'flags=.*[(,]runtime[,)]'
    fi
    [ "$(printf '%s\n' "$flags" | sed -n 's/^TeamIdentifier=//p')" = "$signer" ]
}
signer=$(codesign -dv --verbose=4 "$app" 2>&1 | sed -n 's/^TeamIdentifier=//p')
[ -n "$signer" ]
for file in "$viewer" "$contents/Frameworks/Firecrab.dylib"; do
    lipo "$file" -verify_arch arm64
done
check_signer "$viewer" starter
check_signer "$contents/Frameworks/Firecrab.dylib" library
[ "$(stat -f %z "$viewer")" -lt 1048576 ]
# Invalid arguments exercise the signed viewer and its rpath without opening a window.
[ "$("$viewer" --app-window invalid 2>&1)" = 'fc: {"event":"failed","why":"broken"}' ]
for name in firecrab-desktop firecrab-ui; do
    exe="$contents/MacOS/$name"
    lipo "$exe" -verify_arch arm64
    if [ "$name" = firecrab-desktop ]; then check_signer "$exe" starter; else check_signer "$exe" terminal; fi
    [ "$("$exe" --mock --version)" = "$name $version" ]
done
for name in LICENSE THIRD_PARTY_NOTICES; do
    test -s "$contents/Resources/$name"
    test -s "$contents/Resources/fc-screen/$name"
    test -s "$contents/Resources/fc-window/$name"
    test -s "$contents/Resources/fc-wire/$name"
done
for program in fc-screen fc-window; do
    guest="$contents/Resources/$program/THIRD_PARTY_NOTICES"
    grep -Fq 'Rich Felker' "$guest"
    grep -Fq 'The Rust Project Developers' "$guest"
done
echo "Checked Firecrab.app $version and the Applications link"
