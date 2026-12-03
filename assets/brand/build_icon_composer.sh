#!/bin/sh
# Compile the Icon Composer source (Palm.icon) into Assets.car so macOS 26 can
# draw Palm's icon in its Default, Dark, Clear and Tinted styles automatically.
# Needs Xcode 26 (actool); the Command Line Tools alone don't ship it.
# Usage: assets/brand/build_icon_composer.sh path/to/Palm.app
set -e
here="$(cd "$(dirname "$0")" && pwd)"
app="${1:?usage: $0 path/to/Palm.app}"
xcrun actool "$here/Palm.icon" --compile "$app/Contents/Resources" \
  --app-icon Palm --platform macosx --minimum-deployment-target 26.0 \
  --output-partial-info-plist /tmp/palm-icon-partial.plist
/usr/libexec/PlistBuddy -c "Add :CFBundleIconName string Palm" "$app/Contents/Info.plist" 2>/dev/null \
  || /usr/libexec/PlistBuddy -c "Set :CFBundleIconName Palm" "$app/Contents/Info.plist"
echo "Assets.car written; macOS will now offer Clear and Tinted styles for Palm."
