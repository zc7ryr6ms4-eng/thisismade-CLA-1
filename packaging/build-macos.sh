#!/usr/bin/env bash
# Baut auf macOS: Universal-VST3 (+CLAP), dist/thisismade-CLA-1-<version>-macOS.pkg und .dmg
# Voraussetzung: rustup target add x86_64-apple-darwin aarch64-apple-darwin
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
NAME="thisismade CLA-1"
FILE="thisismade-CLA-1-$VERSION-macOS"
ID=io.github.thisismade.cla1
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-10.13}"

cargo xtask bundle-universal thisismade_cla1 --release
VST3="target/bundled/$NAME.vst3"
CLAP="target/bundled/$NAME.clap"

# Ad-hoc-Signatur (ohne Apple-Entwicklerkonto). Mit Konto: SIGN_ID="Developer ID Application: …"
SIGN_ID="${SIGN_ID:--}"
codesign --force --deep --timestamp=none -s "$SIGN_ID" "$VST3"
[[ -d "$CLAP" ]] && codesign --force --deep --timestamp=none -s "$SIGN_ID" "$CLAP"
codesign --verify --deep --strict "$VST3"

mkdir -p dist
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# ---- .pkg: installiert nach /Library/Audio/Plug-Ins/{VST3,CLAP}
mkdir -p "$WORK/root/Library/Audio/Plug-Ins/VST3" "$WORK/root/Library/Audio/Plug-Ins/CLAP"
cp -R "$VST3" "$WORK/root/Library/Audio/Plug-Ins/VST3/"
[[ -d "$CLAP" ]] && cp -R "$CLAP" "$WORK/root/Library/Audio/Plug-Ins/CLAP/"
pkgbuild --root "$WORK/root" --identifier "$ID" --version "$VERSION" \
  --install-location / "$WORK/component.pkg"
cat > "$WORK/distribution.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
  <title>$NAME $VERSION</title>
  <options customize="never" require-scripts="false" hostArchitectures="x86_64,arm64"/>
  <domains enable_localSystem="true"/>
  <choices-outline><line choice="default"><line choice="$ID"/></line></choices-outline>
  <choice id="default"/>
  <choice id="$ID" visible="false"><pkg-ref id="$ID"/></choice>
  <pkg-ref id="$ID" version="$VERSION" onConclusion="none">component.pkg</pkg-ref>
</installer-gui-script>
EOF
productbuild --distribution "$WORK/distribution.xml" --package-path "$WORK" "dist/$FILE.pkg"

# ---- .dmg: Plugins zum Hineinziehen + Installer + Anleitung
DMG="$WORK/dmg/$NAME"
mkdir -p "$DMG"
cp -R "$VST3" "$DMG/"
[[ -d "$CLAP" ]] && cp -R "$CLAP" "$DMG/"
cp "dist/$FILE.pkg" "$DMG/$NAME Installer.pkg"
ln -s /Library/Audio/Plug-Ins/VST3 "$DMG/VST3-Ordner"
[[ -d "$CLAP" ]] && ln -s /Library/Audio/Plug-Ins/CLAP "$DMG/CLAP-Ordner"
cat > "$DMG/LIESMICH.txt" <<EOF
$NAME $VERSION

Installieren:
  • Doppelklick auf "$NAME Installer.pkg"  – oder –
  • "$NAME.vst3" auf "VST3-Ordner" ziehen (und ggf. ".clap" auf "CLAP-Ordner").

Das Plugin ist nicht von Apple notarisiert. Falls macOS es blockiert:
  Rechtsklick auf den Installer → Öffnen, oder im Terminal:
  xattr -dr com.apple.quarantine "/Library/Audio/Plug-Ins/VST3/$NAME.vst3"
EOF
hdiutil create -volname "$NAME" -srcfolder "$DMG" -ov -format UDZO "dist/$FILE.dmg"

echo "Gebaut: dist/$FILE.pkg, dist/$FILE.dmg"
