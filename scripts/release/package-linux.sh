#!/usr/bin/env bash
# Builds Tını for Linux and packs it in dist/ as:
#   tini-<v>-linux-x86_64.tar.gz      the program, its menu entry, icons and an install.sh for the user's own folders
#   tini-player_<v>_amd64.deb         Debian, Ubuntu and the like
#   tini-player-<v>-1.x86_64.rpm      Fedora, openSUSE and the like
#   tini-player-<v>-1-x86_64.pkg.tar.zst   Arch and the like
#   tini-<v>-x86_64.AppImage          any distribution, nothing installed, with its .zsync file (for updates)
#   tini-linux.tar.gz                 the tar.gz again, under a fixed name, for the Flatpak's manifest
#   package-linux.sh [--no-appimage]
# The packages are named tini-player and start as `tini-player`: Debian, Ubuntu and Fedora already have a `tini`
# package (a container init) with /usr/bin/tini. The program itself lives in /opt/tini-player.
# Built on Ubuntu 22.04 (the release workflow) it needs glibc 2.35 or newer.
# Needs dpkg-deb, rpmbuild, bsdtar, zstd and fakeroot; the AppImage needs linuxdeploy (downloaded to dist/.tools).
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
appimage=1
[[ "${1:-}" != --no-appimage ]] || appimage=""
version="$(cat "$root/VERSION")"
dist="$root/dist"
tools="$dist/.tools"
pkg=tini-player
summary="Tını: plyGround's music player"
homepage=https://github.com/kasimtmc/Tini
maintainer="Kasim <kasimtmc@users.noreply.github.com>"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$dist" "$tools"

(cd "$root" && cargo build --release --locked -p tini)
program="$stage/tini"
install -m755 "${CARGO_TARGET_DIR:-$root/target}/release/tini" "$program"
strip "$program"
need="$(objdump -T "$program" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"
echo "Needs $need"
if [[ -n "${CI:-}" ]] && ! printf '%s\n' "$need" GLIBC_2.35 | sort -VC; then
    echo "Needs a newer glibc than 2.35: $need" >&2; exit 1
fi

desktop_entry() {  # Exec
    cat <<DESKTOP
[Desktop Entry]
Type=Application
Name=Tını
GenericName=Music player
GenericName[tr]=Müzik çalar
Comment=Your music, played on the device
Comment[tr]=Müziğin, cihazında çalınır
Exec=$1
Icon=com.plyg.tini
Terminal=false
Categories=Audio;AudioVideo;Player;
Keywords=music;player;playlist;flac;mp3;
StartupWMClass=com.plyg.tini
DESKTOP
}

put_icons() {  # share dir
    for size in 16 32 48 64 128 256 512; do
        install -Dm644 "$root/app/icons/icon-$size.png" "$1/icons/hicolor/${size}x$size/apps/com.plyg.tini.png"
    done
    install -Dm644 "$root/app/icons/tini.svg" "$1/icons/hicolor/scalable/apps/com.plyg.tini.svg"
}

put_licenses() {  # dir
    install -Dm644 "$root/LICENSE" "$1/LICENSE"
    install -Dm644 "$root/LICENSES/coolicons.txt" "$1/LICENSES/coolicons.txt"
}

# ---- tar.gz: the program, its files and install.sh (for this user, in ~/.local) --------------
name="tini-$version-linux-x86_64"
out="$stage/$name"
install -Dm755 "$program" "$out/tini"
put_icons "$out"
desktop_entry tini > "$out/com.plyg.tini.desktop"
cat > "$out/install.sh" <<'INSTALL'
#!/usr/bin/env bash
# Installs Tını for this user: the program in ~/.local/bin, its menu entry and icons in ~/.local/share.
#   ./install.sh               install (again, to update)
#   ./install.sh --uninstall   remove them
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bin="$HOME/.local/bin"
share="${XDG_DATA_HOME:-$HOME/.local/share}"
icons=(16x16 32x32 48x48 64x64 128x128 256x256 512x512)
if [[ "${1:-}" == --uninstall ]]; then
    rm -f "$bin/tini" "$share/applications/com.plyg.tini.desktop" "$share/icons/hicolor/scalable/apps/com.plyg.tini.svg"
    for s in "${icons[@]}"; do rm -f "$share/icons/hicolor/$s/apps/com.plyg.tini.png"; done
    echo "Tını removed."
    exit 0
fi
install -Dm755 "$here/tini" "$bin/tini"
install -Dm644 "$here/com.plyg.tini.desktop" "$share/applications/com.plyg.tini.desktop"
sed -i "s|^Exec=.*|Exec=$bin/tini|" "$share/applications/com.plyg.tini.desktop"
install -Dm644 "$here/icons/hicolor/scalable/apps/com.plyg.tini.svg" "$share/icons/hicolor/scalable/apps/com.plyg.tini.svg"
for s in "${icons[@]}"; do
    install -Dm644 "$here/icons/hicolor/$s/apps/com.plyg.tini.png" "$share/icons/hicolor/$s/apps/com.plyg.tini.png"
done
command -v update-desktop-database >/dev/null && update-desktop-database -q "$share/applications" || true
echo "Tını installed: $bin/tini and its menu entry."
INSTALL
chmod 755 "$out/install.sh"
put_licenses "$out"
cp "$root/README.md" "$root/README.tr.md" "$out/"
tar -C "$stage" -czf "$dist/$name.tar.gz" "$name"
cp "$dist/$name.tar.gz" "$dist/tini-linux.tar.gz"
echo "$dist/$name.tar.gz"

# ---- The system packages' files: /opt/tini-player, a /usr/bin link, the menu entry and icons --
sys="$stage/sys"
install -Dm755 "$program" "$sys/opt/$pkg/tini"
mkdir -p "$sys/usr/bin"
ln -s "/opt/$pkg/tini" "$sys/usr/bin/$pkg"
mkdir -p "$sys/usr/share/applications"
desktop_entry "/usr/bin/$pkg" > "$sys/usr/share/applications/com.plyg.tini.desktop"
put_icons "$sys/usr/share"
put_licenses "$sys/usr/share/licenses/$pkg"
size_kb="$(du -sk "$sys" | cut -f1)"

# ---- .deb --------------------------------------------------------------------------------
deb="$stage/deb"
cp -a "$sys" "$deb"
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<CONTROL
Package: $pkg
Version: $version
Architecture: amd64
Maintainer: $maintainer
Installed-Size: $size_kb
Depends: libc6 (>= 2.35), libfontconfig1, libxkbcommon0, libwayland-client0 | libx11-6
Recommends: libvulkan1
Section: sound
Priority: optional
Homepage: $homepage
Description: $summary
 Plays your music by artists, albums, tracks and folders, with playlists, tag
 editing and, with Konrul, your other devices' music.
CONTROL
fakeroot dpkg-deb --build -Zxz "$deb" "$dist/${pkg}_${version}_amd64.deb" >/dev/null
echo "$dist/${pkg}_${version}_amd64.deb"

# ---- .rpm (rpm's version takes no "-": 0.4.0-beta.1 becomes 0.4.0~beta.1) --------------------
rpmver="${version//-/\~}"
rpmtop="$stage/rpm"
mkdir -p "$rpmtop/SPECS"
cat > "$rpmtop/SPECS/$pkg.spec" <<SPEC
Name: $pkg
Version: $rpmver
Release: 1
Summary: $summary
License: GPL-3.0-or-later
URL: $homepage
BuildArch: x86_64
Requires: fontconfig, libxkbcommon
Recommends: vulkan-loader
AutoReqProv: no
%global debug_package %{nil}
%global __strip /bin/true

%description
Plays your music by artists, albums, tracks and folders, with playlists, tag
editing and, with Konrul, your other devices' music.

%install
cp -a "$sys/." "%{buildroot}/"

%files
/opt/$pkg
/usr/bin/$pkg
/usr/share/applications/com.plyg.tini.desktop
/usr/share/icons/hicolor/*/apps/com.plyg.tini.*
%license /usr/share/licenses/$pkg
SPEC
rpmbuild -bb --quiet --define "_topdir $rpmtop" "$rpmtop/SPECS/$pkg.spec"
cp "$rpmtop"/RPMS/x86_64/*.rpm "$dist/$pkg-$rpmver-1.x86_64.rpm"
echo "$dist/$pkg-$rpmver-1.x86_64.rpm"

# ---- .pkg.tar.zst (pacman's version takes no "-": 0.4.0-beta.1 becomes 0.4.0_beta.1) ---------
pacver="${version//-/_}"
arch="$stage/arch"
cp -a "$sys" "$arch"
cat > "$arch/.PKGINFO" <<PKGINFO
pkgname = $pkg
pkgbase = $pkg
pkgver = $pacver-1
pkgdesc = $summary
url = $homepage
builddate = $(date +%s)
packager = $maintainer
size = $((size_kb * 1024))
arch = x86_64
license = GPL-3.0-or-later
depend = glibc
depend = fontconfig
depend = libxkbcommon
depend = wayland
optdepend = vulkan-icd-loader: drawing with Vulkan
PKGINFO
pacfile="$dist/$pkg-$pacver-1-x86_64.pkg.tar.zst"
(
    cd "$arch"
    owner=(--uid 0 --gid 0 --uname root --gname root)
    LANG=C bsdtar "${owner[@]}" -czf .MTREE --format=mtree \
        --options='!all,use-set,type,uid,gid,mode,time,size,md5,sha256,link' .PKGINFO opt usr
    LANG=C bsdtar "${owner[@]}" -cf - .MTREE .PKGINFO opt usr | zstd -q -19 -T0 -o "$pacfile" -f
)
echo "$pacfile"

# ---- AppImage: one file that runs anywhere (the program needs nothing beyond glibc to link) ---
[[ -n "$appimage" ]] || exit 0
linuxdeploy="$tools/linuxdeploy-x86_64.AppImage"
if [[ ! -x "$linuxdeploy" ]]; then
    curl -fL --retry 3 -o "$linuxdeploy" \
        https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage
    chmod +x "$linuxdeploy"
fi
appdir="$stage/AppDir"
install -Dm755 "$program" "$appdir/usr/bin/tini"
# (PNG icons only: the AppImage's .DirIcon, which file managers show, has to be a PNG)
for size in 16 32 48 64 128 256 512; do
    install -Dm644 "$root/app/icons/icon-$size.png" "$appdir/usr/share/icons/hicolor/${size}x$size/apps/com.plyg.tini.png"
done
put_licenses "$appdir/usr/share/licenses/tini"
desktop_entry tini > "$stage/com.plyg.tini.desktop"
# (linuxdeploy wants the icon named as the menu entry's Icon)
cp "$root/app/icons/icon-256.png" "$stage/com.plyg.tini.png"
export APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 LINUXDEPLOY_OUTPUT_VERSION="$version" NO_STRIP=1
# Update information: AppImageUpdate and the like fetch the latest GitHub release's AppImage, only the changed parts,
# with the .zsync file published next to it.
export LDAI_UPDATE_INFORMATION="gh-releases-zsync|kasimtmc|Tini|latest|tini-*-x86_64.AppImage.zsync"
export OUTPUT="tini-$version-x86_64.AppImage"
(cd "$dist" && "$linuxdeploy" --appdir "$appdir" \
    --executable "$appdir/usr/bin/tini" \
    --desktop-file "$stage/com.plyg.tini.desktop" \
    --icon-file "$stage/com.plyg.tini.png" \
    --output appimage >/dev/null)
[[ -x "$dist/$OUTPUT" ]] || { echo "No AppImage made" >&2; exit 1; }
(cd "$stage" && "$dist/$OUTPUT" --appimage-extract >/dev/null && file -L squashfs-root/.DirIcon | grep -q 'PNG image data') \
    || { echo "The AppImage's .DirIcon is missing or not a PNG" >&2; exit 1; }
# (read from the runtime's .upd_info section: running the AppImage here would start Tını)
update="$(objcopy --dump-section .upd_info=/dev/stdout "$dist/$OUTPUT" /dev/null 2>&1 | tr -d '\0')"
[[ "$update" == "$LDAI_UPDATE_INFORMATION" && -s "$dist/$OUTPUT.zsync" ]] || {
    echo "The AppImage's update information or its .zsync file is missing: '$update'" >&2; ls "$dist" >&2; exit 1
}
echo "$dist/$OUTPUT"
