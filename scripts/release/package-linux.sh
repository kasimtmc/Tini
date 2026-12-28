#!/usr/bin/env bash
# Builds Tını for Linux and packs it as dist/tini-<version>-linux-x86_64.tar.gz: the program, its menu entry and
# icons, an install.sh that puts them in the user's own folders, and the licenses.
# Built on Ubuntu 22.04 (the release workflow) it needs glibc 2.35 or newer.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
version="$(cat "$root/VERSION")"
name="tini-$version-linux-x86_64"
dist="$root/dist"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

(cd "$root" && cargo build --release --locked -p tini)
out="$stage/$name"
install -Dm755 "${CARGO_TARGET_DIR:-$root/target}/release/tini" "$out/tini"
strip "$out/tini"
need="$(objdump -T "$out/tini" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"
echo "Needs $need"
if [[ -n "${CI:-}" ]] && ! printf '%s\n' "$need" GLIBC_2.35 | sort -VC; then
    echo "Needs a newer glibc than 2.35: $need" >&2; exit 1
fi

for size in 16 32 48 64 128 256 512; do
    install -Dm644 "$root/app/icons/icon-$size.png" "$out/icons/hicolor/${size}x$size/apps/com.plyg.tini.png"
done
install -Dm644 "$root/app/icons/tini.svg" "$out/icons/hicolor/scalable/apps/com.plyg.tini.svg"
cat > "$out/com.plyg.tini.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Tını
GenericName=Music player
GenericName[tr]=Müzik çalar
Comment=Your music, played on the device
Comment[tr]=Müziğin, cihazında çalınır
Exec=tini
Icon=com.plyg.tini
Terminal=false
Categories=Audio;AudioVideo;Player;
Keywords=music;player;playlist;flac;mp3;
StartupWMClass=com.plyg.tini
DESKTOP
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
install -Dm644 "$root/LICENSE" "$out/LICENSE"
cp -r "$root/LICENSES" "$out/"
cp "$root/README.md" "$root/README.tr.md" "$out/"

mkdir -p "$dist"
tar -C "$stage" -czf "$dist/$name.tar.gz" "$name"
echo "$dist/$name.tar.gz"
