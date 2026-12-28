#!/usr/bin/env bash
# Baut dist/thisismade-cla-1_<version>_<arch>.deb (VST3 + CLAP für Ubuntu/Debian).
# Voraussetzung: cargo xtask bundle thisismade_cla1 --release wurde ausgeführt.
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
PKG=thisismade-cla-1
NAME="thisismade CLA-1"
ARCH="$(dpkg --print-architecture)"
VST3="target/bundled/$NAME.vst3"
CLAP="target/bundled/$NAME.clap"

[[ -d "$VST3" ]] || cargo xtask bundle thisismade_cla1 --release

ROOT="$(mktemp -d)"
trap 'rm -rf "$ROOT"' EXIT
chmod 755 "$ROOT"
install -d "$ROOT/DEBIAN" "$ROOT/usr/lib/vst3" "$ROOT/usr/lib/clap" "$ROOT/usr/share/doc/$PKG"
cp -r "$VST3" "$ROOT/usr/lib/vst3/"
[[ -f "$CLAP" ]] && install -m644 "$CLAP" "$ROOT/usr/lib/clap/"
find "$ROOT/usr" -type d -exec chmod 755 {} +
find "$ROOT/usr" -type f -exec chmod 644 {} +
install -m644 LICENSE "$ROOT/usr/share/doc/$PKG/copyright"
install -m644 README.md "$ROOT/usr/share/doc/$PKG/README.md"

SIZE=$(du -sk "$ROOT/usr" | cut -f1)
cat > "$ROOT/DEBIAN/control" <<EOF
Package: $PKG
Version: $VERSION
Section: sound
Priority: optional
Architecture: $ARCH
Installed-Size: $SIZE
Maintainer: Thisismade <359810367+zc7ryr6ms4-eng@users.noreply.github.com>
Homepage: https://github.com/zc7ryr6ms4-eng/thisismade-CLA-1
Depends: libc6, libgl1, libx11-6, libx11-xcb1, libxcb1, libxcursor1
Description: Optischer Leveling-Verstärker als VST3/CLAP-Plugin
 thisismade CLA-1 ist ein röhrenartiger optischer Leveling-Verstärker
 (Opto-Kompressor) im Design des thisismade CDP-2: Peak Reduction, Gain,
 Compress/Limit, HF-Emphasis in der Sidechain, Mix und VU-/GR-Anzeige.
 Die Plugins werden nach /usr/lib/vst3 und /usr/lib/clap installiert.
EOF

mkdir -p dist
dpkg-deb --root-owner-group -Zxz --build "$ROOT" "dist/${PKG}_${VERSION}_${ARCH}.deb"
echo "Gebaut: dist/${PKG}_${VERSION}_${ARCH}.deb"
