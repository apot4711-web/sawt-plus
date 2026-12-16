#!/bin/sh
# User-level installer for Sawt+ (Linux x86_64 static tarball).
# No root/sudo, no package manager, and autostart is NOT enabled.
set -eu

PKG_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
if [ -z "${HOME:-}" ]; then
  echo "error: HOME is not set" >&2
  exit 1
fi
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS_DIR="$DATA_HOME/applications"
ICONS_DIR="$DATA_HOME/icons/hicolor"
DESKTOP="$APPS_DIR/sawt-plus.desktop"
TARGET="$BIN_DIR/sawt"

mkdir -p "$BIN_DIR" "$APPS_DIR"
cp "$PKG_DIR/sawt" "$TARGET.tmp.$$"
chmod 0755 "$TARGET.tmp.$$"
mv "$TARGET.tmp.$$" "$TARGET"

for size in 48 64 128 256 512; do
  dir="$ICONS_DIR/${size}x${size}/apps"
  mkdir -p "$dir"
  cp "$PKG_DIR/icons/sawt-plus-${size}.png" "$dir/sawt-plus.png"
done

sed_escape() {
  printf '%s' "$1" | sed 's/[\\&|]/\\&/g'
}
BIN_SED=$(sed_escape "$TARGET")
sed "s|@BIN@|$BIN_SED|g" "$PKG_DIR/sawt-plus.desktop.in" > "$DESKTOP.tmp.$$"
chmod 0644 "$DESKTOP.tmp.$$"
mv "$DESKTOP.tmp.$$" "$DESKTOP"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$DESKTOP" || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$ICONS_DIR" >/dev/null 2>&1 || true
fi

echo "Installed:"
echo "  $TARGET"
echo "  $DESKTOP"
echo "  5 icons under $ICONS_DIR/<size>x<size>/apps/sawt-plus.png"
echo "Autostart is NOT enabled. Opt in explicitly with: sawt autostart on"
echo "Run 'sawt doctor' to check runtime requirements (adb, PipeWire/PulseAudio, browser)."
