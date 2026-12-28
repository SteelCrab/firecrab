#!/bin/sh
# Stage both formats from the same files. The smoke tests use the resulting packages.
set -eu
[ "$#" = 1 ] || { echo "usage: linux.sh OUT" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
target=${CARGO_TARGET_DIR:-$here/../target}
mkdir -p "$1"
out=$(cd "$1" && pwd)
work=$(mktemp -d "$target/package.XXXXXX")
root=$work/root
name=firecrab-desktop
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../Cargo.toml" | head -1)
case "${PACKAGE_ARCH:-$(uname -m)}" in
    aarch64|arm64) deb=arm64; rpm=aarch64 ;;
    x86_64|amd64) deb=amd64; rpm=x86_64 ;;
    *) echo "Unsupported architecture" >&2; exit 1 ;;
esac
licenses="$root/usr/share/licenses/$name"
images=$root/usr/share/icons/hicolor/256x256/apps
entries=$root/usr/share/applications
mkdir -p "$licenses" "$images" "$entries" "$root/usr/bin"
cp "$target/release/firecrab-desktop" "$target/release/firecrab-ui" "$root/usr/bin/"
chmod 755 "$root/usr/bin/"*
cp "$here/$name.desktop" "$entries/"
cp "$here/../assets/icon.png" "$images/$name.png"
cp -R "$target/notices/." "$licenses/"
for file in LICENSE THIRD_PARTY_NOTICES; do
    test -s "$licenses/$file"
    test -s "$licenses/fc-screen/$file"
    test -s "$licenses/fc-window/$file"
    test -s "$licenses/fc-wire/$file"
done
cat > "$work/control" <<EOF
Package: $name
Version: $version
Architecture: $deb
Section: utils
Priority: optional
Maintainer: SteelCrab <SteelCrab@users.noreply.github.com>
Homepage: https://firecrab.dev
Depends: libc6 (>= 2.36), libgcc-s1, libgtk-3-0t64 | libgtk-3-0, libayatana-appindicator3-1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libwayland-client0, libwayland-egl1, libegl1, fontconfig, xdg-utils
Recommends: libegl-mesa0, libvulkan1, libnotify-bin, xdg-desktop-portal
Description: Run Linux sandboxes from a window, a browser or a terminal
EOF
cat > "$work/$name.spec" <<EOF
Name: $name
Version: $version
Release: 1
Summary: Run Linux sandboxes from a window, a browser or a terminal
License: Apache-2.0
URL: https://firecrab.dev
Requires: glibc >= 2.36, libgcc, fontconfig, xdg-utils, gtk3, libayatana-appindicator-gtk3
Requires: libxkbcommon.so.0()(64bit), libxkbcommon-x11.so.0()(64bit)
Requires: libX11.so.6()(64bit), libX11-xcb.so.1()(64bit), libxcb.so.1()(64bit)
Requires: libXcursor.so.1()(64bit), libXi.so.6()(64bit)
Requires: libwayland-client.so.0()(64bit), libwayland-egl.so.1()(64bit), libEGL.so.1()(64bit)
Recommends: mesa-libEGL, vulkan-loader, libnotify, xdg-desktop-portal

%description
Firecrab Desktop includes the window, browser and terminal interfaces.

%install
mkdir -p "%{buildroot}"
cp -a "%{_topdir}/root/." "%{buildroot}/"

%files
/usr/bin/firecrab-desktop
/usr/bin/firecrab-ui
/usr/share/applications/firecrab-desktop.desktop
/usr/share/icons/hicolor/256x256/apps/firecrab-desktop.png
%license /usr/share/licenses/firecrab-desktop
EOF
if [ "${STAGE_ONLY:-}" != 1 ]; then
    rpmbuild --define "_topdir $work" --define '_build_id_links none' -bb "$work/$name.spec"
    cp "$work/RPMS/$rpm/$name-$version-1.$rpm.rpm" "$out/"
fi
mkdir -p "$root/usr/share/doc/$name"
cat "$licenses/LICENSE" "$licenses/THIRD_PARTY_NOTICES" \
    "$licenses/fc-screen/LICENSE" "$licenses/fc-screen/THIRD_PARTY_NOTICES" \
    "$licenses/fc-window/LICENSE" "$licenses/fc-window/THIRD_PARTY_NOTICES" \
    "$licenses/fc-wire/LICENSE" "$licenses/fc-wire/THIRD_PARTY_NOTICES" \
    > "$root/usr/share/doc/$name/copyright"
if [ "${STAGE_ONLY:-}" = 1 ]; then
    echo "$work"
    exit 0
fi
mkdir "$root/DEBIAN"
cp "$work/control" "$root/DEBIAN/"
dpkg-deb --build --root-owner-group "$root" "$out/${name}_${version}_$deb.deb"
