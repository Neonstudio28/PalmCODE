#!/bin/bash
# Build Palm's macOS installer: dist/Palm-<version>.dmg.
#
# The disk image holds Palm.app and a shortcut to Applications; drag Palm in
# to install. Palm IDE ships inside Palm.app (Contents/Applications), so the
# "IDE ↗" button works from the first launch.
#
#   scripts/package-macos.sh                     Palm IDE from ~/Applications, or built if missing
#   scripts/package-macos.sh --ide <Palm IDE.app> a Palm IDE you built elsewhere
#   scripts/package-macos.sh --fresh-ide         rebuild Palm IDE from the latest VSCodium first
#
# Signing: ad hoc by default, which runs on this Mac. To ship to other Macs,
# set SIGN_IDENTITY to your "Developer ID Application: …" certificate and
# NOTARY_PROFILE to a `xcrun notarytool store-credentials` profile; the app
# is then signed with the hardened runtime, notarized and stapled.

set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
dist="$repo/dist"
ide=""
fresh_ide=0

while [ $# -gt 0 ]; do
  case "$1" in
    --ide) ide="$2"; shift 2 ;;
    --fresh-ide) fresh_ide=1; shift ;;
    -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -n 1)"
build="$(date +%Y%m%d%H%M)"
identity="${SIGN_IDENTITY:--}"
work="$dist/work"
rm -rf "$work"
mkdir -p "$work"

# ---- Palm IDE

if [ "$fresh_ide" = 1 ]; then
  ide="$work/Palm IDE.app"
  "$repo/ide/build.sh" --download --out "$ide"
elif [ -z "$ide" ]; then
  ide="$HOME/Applications/Palm IDE.app"
  if [ ! -d "$ide" ]; then
    ide="$work/Palm IDE.app"
    "$repo/ide/build.sh" --download --out "$ide"
  fi
fi
[ -f "$ide/Contents/Info.plist" ] || { echo "No Palm IDE at $ide" >&2; exit 1; }

# ---- Palm

echo "Building Palm ${version}…"
(cd "$repo" && cargo build --release --quiet)

app="$work/Palm.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Applications"
cp "$repo/target/release/palm" "$app/Contents/MacOS/palm"
cp "$repo/assets/brand/Palm.icns" "$app/Contents/Resources/Palm.icns"
cp "$repo/assets/macos/Info.plist" "$app/Contents/Info.plist"
legal="$app/Contents/Resources/Legal"
mkdir -p "$legal"
cp "$repo/LICENSE" "$repo/NOTICE" "$repo/THIRD_PARTY_NOTICES.md" "$repo/TRADEMARK.md" "$legal/"
cp "$repo/assets/icons/LICENSE" "$legal/Lucide-ISC.txt"
cp "$repo/assets/catalog/LICENSE-models-dev" "$legal/models-dev-MIT.txt"
cp "$repo/assets/providers/LICENSE" "$legal/LobeHub-MIT.txt"
cp "$repo/assets/fonts/Redaction-OFL.txt" "$legal/Redaction-OFL.txt"
cp "$repo/assets/fonts/FunnelDisplay-OFL.txt" "$legal/FunnelDisplay-OFL.txt"
cp "$repo/assets/fonts/Geist-OFL.txt" "$legal/Geist-OFL.txt"
cp "$repo/assets/fonts/OpenSans-OFL.txt" "$legal/OpenSans-OFL.txt"
cp "$repo/assets/fonts/FONTS.md" "$legal/FONTS.md"
pb=/usr/libexec/PlistBuddy
plist="$app/Contents/Info.plist"
$pb -c "Set :CFBundleShortVersionString $version" "$plist"
$pb -c "Add :CFBundleVersion string $build" "$plist"
$pb -c "Add :CFBundleDisplayName string Palm" "$plist"
$pb -c "Add :LSApplicationCategoryType string public.app-category.developer-tools" "$plist"
$pb -c "Add :NSHumanReadableCopyright string Copyright © 2026 Neonstudio28" "$plist"

echo "Adding Palm IDE…"
ditto "$ide" "$app/Contents/Applications/Palm IDE.app"

# ---- sign

echo "Signing ($( [ "$identity" = "-" ] && echo "ad hoc" || echo "$identity"))…"
xattr -cr "$app"
if [ "$identity" = "-" ]; then
  codesign --force --deep --sign - "$app/Contents/Applications/Palm IDE.app"
  codesign --force --sign - "$app"
else
  # Inside out: Palm IDE's frameworks and helpers, Palm IDE, then Palm.
  ide_in="$app/Contents/Applications/Palm IDE.app"
  find "$ide_in/Contents/Frameworks" -depth \( -name "*.dylib" -o -name "*.node" -o -name "*.framework" -o -name "*.app" \) -print0 |
    while IFS= read -r -d '' item; do
      codesign --force --options runtime --timestamp --sign "$identity" "$item"
    done
  find "$ide_in/Contents/Resources/app" -type f \( -name "*.node" -o -perm -111 \) -print0 |
    while IFS= read -r -d '' item; do
      if file "$item" | grep -q "Mach-O"; then
        codesign --force --options runtime --timestamp --sign "$identity" "$item"
      fi
    done
  codesign --force --options runtime --timestamp --sign "$identity" "$ide_in"
  codesign --force --options runtime --timestamp --sign "$identity" "$app"
fi
codesign --verify --deep --strict "$app"

# ---- disk image

# Palm on top, an arrow down to Applications: the window is laid out on a
# writable copy of the image, mounted out of Finder's sight, then compressed.
dmg="$dist/Palm-$version.dmg"
stage="$work/dmg"
mkdir -p "$stage/.background"
ditto "$app" "$stage/Palm.app"
ln -s /Applications "$stage/Applications"
cp "$repo/assets/macos/dmg/background.tiff" "$stage/.background/background.tiff"
cp "$repo/assets/brand/Palm.icns" "$stage/.VolumeIcon.icns"
# Eject any copy of the old image first. Left mounted, it keeps the name
# "Palm", the new one mounts as "Palm 1", and Finder draws the new window with
# the old volume's background.
hdiutil info | awk -v img="$dmg" '$1 == "image-path" { on = (substr($0, index($0, ":") + 2) == img) } on && $1 ~ /^\/dev\/disk[0-9]+$/ { print $1 }' |
  while read -r dev; do hdiutil detach -quiet "$dev" || true; done
rm -f "$dmg"
echo "Making $(basename "$dmg")…"
rw="$work/Palm-rw.dmg"
mnt="$work/mnt"
size_mb=$(( $(du -sm "$stage" | cut -f1) + 32 ))
hdiutil create -quiet -volname "Palm" -srcfolder "$stage" -fs HFS+ -format UDRW -size "${size_mb}m" -ov "$rw"
mkdir -p "$mnt"
hdiutil attach -quiet -nobrowse -noverify -noautoopen -mountpoint "$mnt" "$rw"
trap 'hdiutil detach -quiet -force "$mnt" 2>/dev/null || true' EXIT
python3 -I "$repo/scripts/dmg_layout.py" "$mnt" "Palm"
# The volume wears Palm's icon (kHasCustomIcon in the root's Finder info).
xattr -wx com.apple.FinderInfo "0000000000000000040000000000000000000000000000000000000000000000" "$mnt"
hdiutil detach -quiet "$mnt"
trap - EXIT
hdiutil convert -quiet "$rw" -format ULFO -o "$dmg"
rm -f "$rw"
if [ "$identity" != "-" ]; then
  codesign --force --timestamp --sign "$identity" "$dmg"
fi

if [ -n "${NOTARY_PROFILE:-}" ] && [ "$identity" != "-" ]; then
  echo "Notarizing…"
  xcrun notarytool submit "$dmg" --keychain-profile "$NOTARY_PROFILE" --wait
  xcrun stapler staple "$dmg"
fi

rm -rf "$work"
echo "Built $dmg ($(du -h "$dmg" | cut -f1))"
