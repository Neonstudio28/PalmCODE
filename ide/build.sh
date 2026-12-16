#!/bin/bash
# Build Palm IDE: a fork of VS Code made into Palm's own editor, the way
# Cursor is: Palm's name, icons and logo throughout, Palm's agent in the
# right-hand side bar, and no VS Code or VSCodium branding left in the app.
#
# It starts from VSCodium, the MIT-licensed build of the VS Code sources
# (https://github.com/VSCodium/vscodium). Microsoft's own VS Code build is
# not used: its licence does not allow rebranding it.
#
#   ide/build.sh --download                 fetch the latest VSCodium release
#   ide/build.sh --zip <VSCodium-….zip>     use a release zip you downloaded
#   ide/build.sh --from <VSCodium.app>      use a VSCodium you have
#   ide/build.sh … --out <path>.app         somewhere other than ~/Applications
#
# The result is ~/Applications/Palm IDE.app, which Palm's "IDE ↗" button opens.

set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/.." && pwd)"
# Installed like any Mac app. (Not inside this repo: an editor treats code
# inside the folder it has open as part of the project, and would hold its
# own built-in agent back until the folder is trusted.)
out="$HOME/Applications/Palm IDE.app"
NAME="Palm IDE"
base=""
zip=""
download=0

while [ $# -gt 0 ]; do
  case "$1" in
    --from) base="$2"; shift 2 ;;
    --zip) zip="$2"; shift 2 ;;
    --download) download=1; shift ;;
    --out) out="$2"; shift 2 ;;
    -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

work="$(mktemp -d -t palm-ide)"
trap 'rm -rf "$work"' EXIT

if [ -z "$base" ] && [ -z "$zip" ] && [ "$download" = 1 ]; then
  arch="$(uname -m)"
  [ "$arch" = "x86_64" ] && arch="x64"
  echo "Looking up the latest VSCodium release…"
  read -r url digest < <(curl -fsSL https://api.github.com/repos/VSCodium/vscodium/releases/latest \
    | /usr/bin/python3 -I -c "import json,sys; a=json.load(sys.stdin)['assets']; x=next(x for x in a if x['name'].startswith('VSCodium-darwin-$arch-') and x['name'].endswith('.zip')); print(x['browser_download_url'], (x.get('digest') or '').removeprefix('sha256:'))")
  case "$url" in
    https://github.com/VSCodium/vscodium/releases/download/*) ;;
    *) echo "Unexpected download address: $url" >&2; exit 1 ;;
  esac
  echo "Downloading $url"
  zip="$work/vscodium.zip"
  curl -fL --progress-bar -o "$zip" "$url"
  if [ -n "$digest" ]; then
    got="$(shasum -a 256 "$zip" | cut -d' ' -f1)"
    [ "$got" = "$digest" ] || { echo "The download's checksum doesn't match GitHub's." >&2; exit 1; }
  fi
fi

if [ -n "$zip" ]; then
  mkdir -p "$work/unzip"
  ditto -x -k "$zip" "$work/unzip"
  base="$(find "$work/unzip" -maxdepth 1 -name '*.app' | head -n 1)"
fi

if [ -z "$base" ]; then
  for candidate in /Applications/VSCodium.app "$HOME/Applications/VSCodium.app"; do
    [ -d "$candidate" ] && base="$candidate" && break
  done
fi
if [ -z "$base" ] || [ ! -f "$base/Contents/Resources/app/product.json" ]; then
  echo "No VSCodium to build from. Pass --download, --zip <file> or --from <VSCodium.app>." >&2
  exit 1
fi

echo "Forking $base"
rm -rf "$out"
mkdir -p "$(dirname "$out")"
ditto "$base" "$out"
contents="$out/Contents"
app="$contents/Resources/app"
plist="$contents/Info.plist"
cp "$repo/LICENSE" "$repo/NOTICE" "$repo/THIRD_PARTY_NOTICES.md" "$contents/Resources/"
pb=/usr/libexec/PlistBuddy

# ---- the bundle: executable, helpers, Info.plist

old_exe="$($pb -c "Print :CFBundleExecutable" "$plist")"
old_name="$($pb -c "Print :CFBundleName" "$plist")"
mv "$contents/MacOS/$old_exe" "$contents/MacOS/$NAME"

for helper in "$contents/Frameworks/$old_name Helper"*.app; do
  [ -d "$helper" ] || continue
  suffix="${helper##*/$old_name Helper}"   # "", " (GPU).app", …
  suffix="${suffix%.app}"
  hplist="$helper/Contents/Info.plist"
  hexe="$(ls "$helper/Contents/MacOS" | head -n 1)"
  mv "$helper/Contents/MacOS/$hexe" "$helper/Contents/MacOS/$NAME Helper$suffix"
  $pb -c "Set :CFBundleExecutable $NAME Helper$suffix" "$hplist" 2>/dev/null || $pb -c "Add :CFBundleExecutable string $NAME Helper$suffix" "$hplist"
  $pb -c "Set :CFBundleName $NAME Helper$suffix" "$hplist"
  $pb -c "Set :CFBundleDisplayName $NAME Helper$suffix" "$hplist" 2>/dev/null || true
  hid="$($pb -c "Print :CFBundleIdentifier" "$hplist")"
  $pb -c "Set :CFBundleIdentifier app.palm.ide.helper${hid##*.helper}" "$hplist"
  mv "$helper" "$contents/Frameworks/$NAME Helper$suffix.app"
done

# Every string in Info.plist: names, usage prompts, the URL scheme.
/usr/bin/python3 -I - "$plist" <<'PY'
import plistlib, sys
path = sys.argv[1]
info = plistlib.load(open(path, "rb"))
NAME = "Palm IDE"
def fix(v):
    if isinstance(v, str):
        for old in ("Visual Studio Code", "VSCodium", "VS Code"):
            v = v.replace(old, NAME)
        return v
    if isinstance(v, list):
        return [fix(x) for x in v]
    if isinstance(v, dict):
        return {k: fix(x) for k, x in v.items()}
    return v
info = fix(info)
info["CFBundleExecutable"] = NAME
info["CFBundleName"] = NAME
info["CFBundleDisplayName"] = NAME
info["CFBundleIdentifier"] = "app.palm.ide"
info["CFBundleIconFile"] = "Palm IDE.icns"
for url in info.get("CFBundleURLTypes", []):
    url["CFBundleURLName"] = NAME
    url["CFBundleURLSchemes"] = ["palm-ide"]
for doc in info.get("CFBundleDocumentTypes", []):
    doc["CFBundleTypeIconFile"] = "document.icns"
plistlib.dump(info, open(path, "wb"))
PY

# ---- artwork: app icon, document icon, the logos inside the window

art="$work/art"
python3 "$here/brand.py" "$art" >/dev/null || { echo "The artwork needs Python with Pillow (pip3 install pillow)." >&2; exit 1; }
for icns in "$contents/Resources/"*.icns; do rm -f "$icns"; done
cp "$repo/assets/brand/Palm.icns" "$contents/Resources/$NAME.icns"
cp "$art/document.icns" "$contents/Resources/document.icns"
media="$app/out/media"
for f in letterpress-light.svg letterpress-dark.svg letterpress-hcLight.svg letterpress-hcDark.svg code-icon.svg; do
  cp "$art/$f" "$media/$f"
done
for f in vscode-icon.svg sessions-icon.svg; do
  [ -f "$media/$f" ] && cp "$art/code-icon.svg" "$media/$f"
done
for f in sessions-logo-dark.svg sessions-logo-light.svg; do
  [ -f "$media/$f" ] && cp "$art/${f/sessions-logo/letterpress}" "$media/$f"
done

# Palm's signature light streak behind the empty editor, drawn by the same
# code as Palm's home screen, in Palm Light and Palm Dark.
echo "Drawing Palm's light streak…"
(cd "$repo" && cargo run --quiet --release --example palm_ide_wallpaper -- "$art") >/dev/null
cp "$art/palm-wallpaper-light.png" "$art/palm-wallpaper-dark.png" "$media/"
cat "$here/workbench.css" >> "$app/out/vs/workbench/workbench.desktop.main.css"

# ---- Palm's agent, themes and defaults, built in

rm -rf "$app/extensions/palm-agent"
ditto "$here/extension" "$app/extensions/palm-agent"

# ---- the product layer and every visible string

/usr/bin/python3 -I "$here/rebrand.py" "$out" "$here/product.json"

# ---- the command-line launchers

if [ -f "$app/bin/codium" ]; then
  # The app is four folders up from bin/, wherever it sits: VSCodium's own
  # test (the first ".app" in the path) would find Palm.app when Palm IDE
  # ships inside it.
  sed -e "s#/MacOS/$old_exe\"#/MacOS/$NAME\"#" -e "s#'codium'#'palm-ide'#g" \
    -e 's#echo "${SOURCE_DIR%%${SOURCE_DIR\#\*.app}}"#echo "$(cd "$SOURCE_DIR/../../../.." \&\& pwd)"#' \
    "$app/bin/codium" > "$app/bin/palm-ide"
  grep -q 'SOURCE_DIR/../../../..' "$app/bin/palm-ide" || { echo "Couldn't adapt the palm-ide launcher." >&2; exit 1; }
  chmod +x "$app/bin/palm-ide"
  rm "$app/bin/codium"
fi
if [ -f "$app/bin/codium-tunnel" ]; then
  mv "$app/bin/codium-tunnel" "$app/bin/palm-ide-tunnel"
fi

# ---- sign it for this Mac (changing the bundle breaks VSCodium's signature)

xattr -cr "$out" 2>/dev/null || true
codesign --force --deep --sign - "$out" >/dev/null 2>&1 || echo "Note: codesign failed; Palm IDE may need to be opened once from Finder." >&2
touch "$out"

echo "Built $out"
