#!/usr/bin/env bash
# Builds a universal (Apple Silicon + Intel) .dmg into dist/. Run on macOS.
set -euo pipefail
cd "$(dirname "$0")/.."

export MACOSX_DEPLOYMENT_TARGET=11.0
version=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[0].version')
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --locked --target aarch64-apple-darwin --target x86_64-apple-darwin

rm -rf dist
root=dist/dmg
app="$root/Any Browser.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
lipo -create -output "$app/MacOS/any-browser" \
  target/{aarch64,x86_64}-apple-darwin/release/any-browser
cp LICENSE assets/fonts/Inter-OFL.txt "$app/Resources/"

iconset=dist/icon.iconset
mkdir "$iconset"
for size in 32 128 256 512; do
  cp "assets/icons/icon-$size.png" "$iconset/icon_${size}x${size}.png"
done
cp assets/icons/icon-32.png "$iconset/icon_16x16@2x.png"
cp assets/icons/icon-64.png "$iconset/icon_32x32@2x.png"
cp assets/icons/icon-256.png "$iconset/icon_128x128@2x.png"
cp assets/icons/icon-512.png "$iconset/icon_256x256@2x.png"
iconutil -c icns -o "$app/Resources/any-browser.icns" "$iconset"

cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Any Browser</string>
  <key>CFBundleDisplayName</key><string>Any Browser</string>
  <key>CFBundleIdentifier</key><string>dev.anybrowser.any-browser</string>
  <key>CFBundleExecutable</key><string>any-browser</string>
  <key>CFBundleIconFile</key><string>any-browser</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleLocalizations</key><array><string>en</string><string>pt-BR</string></array>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Info.plist"

# Ad-hoc signature: Apple Silicon refuses to run unsigned code. Not notarized.
codesign --force --deep --sign - "$root/Any Browser.app"
codesign --verify --deep --strict "$root/Any Browser.app"

ln -s /Applications "$root/Applications"
hdiutil create -volname "Any Browser" -srcfolder "$root" -format UDZO \
  dist/any-browser-macos-universal.dmg
rm -rf "$root" "$iconset"
