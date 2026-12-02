#!/usr/bin/env bash
# Install the freshly bundled OpenPencil.app into /Applications and make macOS
# show its NEW app and .op file icons right away.
#
# Why this exists: Finder and the Dock take icons from the LaunchServices
# database and the icon-services cache, not from the .app on disk. Several
# registered copies of the app (a build-tree copy, an old backup) plus a stale
# cache is why an old icon kept showing until the app was opened.
#
# What it does (nothing is deleted except the previous /Applications copy,
# which is replaced):
#   1. refuses while OpenPencil is running (quit it first)
#   2. copies target/release/bundle/osx/OpenPencil.app to /Applications
#   3. un-registers every OTHER copy with the same bundle id (the files stay)
#   4. registers the installed copy, touches it, clears the icon / Quick Look caches
#
# Options:
#   --restart-ui   also restart the Dock and Finder (they redraw at once; open
#                  Finder windows close). Off by default.
#   --source DIR   bundle to install (default: the repo's release bundle)
#   --dest DIR     install location (default: /Applications)
set -euo pipefail

WS_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SOURCE="$WS_ROOT/target/release/bundle/osx/OpenPencil.app"
DEST_DIR="/Applications"
RESTART_UI=0
BUNDLE_ID="com.zseven-w.openpencil"
LSREG=/System/Library/Frameworks/CoreServices.framework/Versions/A/Frameworks/LaunchServices.framework/Versions/A/Support/lsregister

while [ $# -gt 0 ]; do
  case "$1" in
    --restart-ui) RESTART_UI=1 ;;
    --source) SOURCE="$2"; shift ;;
    --dest) DEST_DIR="$2"; shift ;;
    -h|--help) sed -n '2,24p' "$0"; exit 0 ;;
    *) echo "error: unknown option $1" >&2; exit 2 ;;
  esac
  shift
done

DEST="$DEST_DIR/OpenPencil.app"

[ -d "$SOURCE" ] || { echo "error: no bundle at $SOURCE (run scripts/bundle-macos.sh first)" >&2; exit 1; }
/usr/libexec/PlistBuddy -c "Print :UTExportedTypeDeclarations" "$SOURCE/Contents/Info.plist" >/dev/null 2>&1 ||
  { echo "error: $SOURCE has no UTExportedTypeDeclarations; rebuild it with the current scripts/bundle-macos.sh" >&2; exit 1; }

if pgrep -f "$DEST/Contents/MacOS/openpencil-desktop" >/dev/null 2>&1; then
  echo "error: OpenPencil is running. Save your work, quit it (Cmd+Q), then run this again." >&2
  exit 1
fi

echo "==> installing to $DEST"
STAGING="$DEST_DIR/.OpenPencil.app.installing"
rm -rf "$STAGING"
ditto "$SOURCE" "$STAGING"
rm -rf "$DEST"
mv "$STAGING" "$DEST"

echo "==> un-registering other copies of $BUNDLE_ID (files are kept)"
"$LSREG" -dump 2>/dev/null |
  awk -v id="$BUNDLE_ID" '
    /^path:/ { sub(/^path:[ \t]+/, ""); sub(/ \(0x[0-9a-f]+\)$/, ""); path=$0 }
    /^identifier:/ { if ($2 == id) print path }
  ' | sort -u | while IFS= read -r other; do
    case "$other" in
      "$DEST") ;;
      *.app) echo "    $other"; "$LSREG" -u "$other" 2>/dev/null || true ;;
    esac
  done

echo "==> registering the installed copy"
touch "$DEST"
"$LSREG" -f -R -trusted "$DEST"

echo "==> clearing icon and Quick Look caches"
qlmanage -r cache >/dev/null 2>&1 || true
# Per-user icon caches under DARWIN_USER_CACHE_DIR; macOS rebuilds them on demand.
USER_CACHE="$(getconf DARWIN_USER_CACHE_DIR 2>/dev/null || true)"
if [ -n "$USER_CACHE" ] && [ -d "$USER_CACHE" ]; then
  rm -rf "${USER_CACHE}com.apple.iconservices" \
         "${USER_CACHE}com.apple.iconservicesagent" \
         "${USER_CACHE}com.apple.dock.iconcache" 2>/dev/null || true
fi

if [ "$RESTART_UI" = "1" ]; then
  echo "==> restarting Dock and Finder"
  killall Dock 2>/dev/null || true
  killall Finder 2>/dev/null || true
else
  echo "    Dock/Finder keep their in-memory icons until they restart:"
  echo "    run again with --restart-ui, or log out and in."
fi

echo "Installed: $DEST"
