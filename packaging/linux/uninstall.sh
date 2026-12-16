#!/bin/sh
# Removes only the files installed by the Sawt+ user-level tarball installer.
set -eu

if [ -z "${HOME:-}" ]; then
  echo "error: HOME is not set" >&2
  exit 1
fi
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS_DIR="$DATA_HOME/applications"
ICONS_DIR="$DATA_HOME/icons/hicolor"

removed=0
for path in "$BIN_DIR/sawt" "$APPS_DIR/sawt-plus.desktop"; do
  if [ -e "$path" ] || [ -L "$path" ]; then
    rm -f "$path"
    echo "Removed: $path"
    removed=$((removed + 1))
  fi
done
for size in 48 64 128 256 512; do
  path="$ICONS_DIR/${size}x${size}/apps/sawt-plus.png"
  if [ -e "$path" ] || [ -L "$path" ]; then
    rm -f "$path"
    echo "Removed: $path"
    removed=$((removed + 1))
  fi
done

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$ICONS_DIR" >/dev/null 2>&1 || true
fi
if [ "$removed" -eq 0 ]; then
  echo "Nothing to remove."
fi
echo "User configuration and saved devices were not touched."
