"""Rename a VSCodium app bundle's product layer to Palm IDE, the way Cursor
and other forks do: no "VSCodium", "VS Code" or "Visual Studio Code" left
where people can see it.

    python3 -I ide/rebrand.py "<Palm IDE.app>" ide/product.json

It changes text only: product.json, the window's UI strings (out/nls.*),
the workbench bundles and the built-in extensions' display strings. Code
identifiers (lowercase `vscode`, the `vscode` API, theme ids) are left alone,
and web addresses are not rewritten. VS Code checks its own files against
product.json's checksums, so those are recomputed for every file changed.
"""

import base64
import hashlib
import json
import os
import re
import sys

bundle, overrides_path = sys.argv[1], sys.argv[2]
app = os.path.join(bundle, "Contents", "Resources", "app")
NAME = "Palm IDE"

# ---- product.json

product_path = os.path.join(app, "product.json")
product = json.load(open(product_path, encoding="utf-8"))
product.update(json.load(open(overrides_path, encoding="utf-8")))

# Links that would send people to VSCodium or Microsoft about Palm IDE:
# without them the Help menu leaves the entries out, and nothing updates
# Palm IDE to a VSCodium release.
for key in (
    "reportIssueUrl", "requestFeatureUrl", "documentationUrl", "releaseNotesUrl",
    "updateUrl", "downloadUrl", "tipsAndTricksUrl", "twitterUrl", "youTubeUrl",
    "newsletterSignupUrl", "introductoryVideosUrl", "keyboardShortcutsUrlLinux",
    "keyboardShortcutsUrlMac", "keyboardShortcutsUrlWin", "licenseUrl",
    "serverLicenseUrl", "checksumFailMoreInfoUrl", "voiceWsUrl",
):
    product.pop(key, None)
for key, value in list(product.items()):
    if key.startswith("win32") and isinstance(value, str) and ("VSCodium" in value or "vscodium" in value):
        product[key] = value.replace("VSCodium", NAME).replace("vscodium", "palm-ide")
product["linuxDesktopName"] = "palm-ide"
product["linuxIconName"] = "palm-ide"
for keymap in product.get("onboardingKeymaps", []):
    if keymap.get("label") in ("VS Code", "VSCodium"):
        keymap["label"] = NAME

# ---- display text

# `\\n` before a name is an escaped newline in JSON or JS text, not a word.
VSCODIUM = re.compile(r"(?:(?<=\\n)|(?<![\w/.\-@]))VSCodium(?![\w/])")
# These two have a space, so they are never part of a web address.
VISUAL_STUDIO_CODE = re.compile(r"(?:(?<=\\n)|(?<![\w.\-]))Visual Studio Code(?!\w)")
# "VS Code Dark" and "VS Code Light" are theme ids, not words people read.
VS_CODE = re.compile(r"(?:(?<=\\n)|(?<![\w.\-]))VS Code(?! Dark\"| Light\")(?!\w)")
APP_USER_MODEL = re.compile(r"VSCodium\.VSCodium")
SOURCE_MAP = re.compile(r"\n?(?://|/\*)# sourceMappingURL=https://github\.com/VSCodium/[^\n]*")


def rebrand_text(text):
    text = SOURCE_MAP.sub("", text)
    text = APP_USER_MODEL.sub("PalmIDE.PalmIDE", text)
    text = VSCODIUM.sub(NAME, text)
    text = VISUAL_STUDIO_CODE.sub(NAME, text)
    text = VS_CODE.sub(NAME, text)
    return text


TEXT = (".js", ".mjs", ".cjs", ".json", ".css", ".html", ".md", ".sh", ".zsh", ".fish", ".ps1", ".plist")
changed = []


def visit(path):
    try:
        with open(path, encoding="utf-8") as f:
            text = f.read()
    except (UnicodeDecodeError, OSError):
        return
    new = rebrand_text(text)
    if new != text:
        with open(path, "w", encoding="utf-8") as f:
            f.write(new)
        changed.append(path)


# The workbench and everything it shows. Its HTML pages are left exactly as
# they are: their content security policies pin the inline scripts by hash,
# and a page whose script no longer matches stays blank (webviews included).
for root, dirs, files in os.walk(os.path.join(app, "out")):
    if os.path.join("webview", "browser", "pre") in root:
        continue
    for name in files:
        if name.endswith(TEXT) and not name.endswith(".html"):
            visit(os.path.join(root, name))

# Built-in extensions: their pages (README), names, messages and the
# strings their code shows. Their own dependencies are left alone.
extensions = os.path.join(app, "extensions")
for ext in sorted(os.listdir(extensions)):
    if ext == "palm-agent":
        continue
    for root, dirs, files in os.walk(os.path.join(extensions, ext)):
        dirs[:] = [d for d in dirs if d != "node_modules"]
        for name in files:
            if name.endswith(TEXT):
                visit(os.path.join(root, name))

# The managed-settings template admins use.
policies = os.path.join(app, "policies")
for root, dirs, files in os.walk(policies):
    for name in files:
        path = os.path.join(root, name)
        visit(path)
        if "com.vscodium" in name:
            os.rename(path, os.path.join(root, name.replace("com.vscodium", "app.palm.ide")))

# The app's package.json names the Electron app.
package_path = os.path.join(app, "package.json")
package = json.load(open(package_path, encoding="utf-8"))
package["name"] = NAME
if isinstance(package.get("author"), dict):
    package["author"]["name"] = NAME
with open(package_path, "w", encoding="utf-8") as f:
    json.dump(package, f, indent=2, ensure_ascii=False)

# ---- checksums

out_dir = os.path.join(app, "out")
for rel in list(product.get("checksums", {})):
    path = os.path.join(out_dir, rel)
    if os.path.isfile(path):
        digest = hashlib.sha256(open(path, "rb").read()).digest()
        product["checksums"][rel] = base64.b64encode(digest).decode().rstrip("=")

with open(product_path, "w", encoding="utf-8") as f:
    json.dump(product, f, indent="\t", ensure_ascii=False)

print(f"Rebranded {len(changed)} files.")
