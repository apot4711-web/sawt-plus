#!/usr/bin/env bash
# Package the local x86_64 static Linux tarball under dist/linux/.
# Does not download, upload, publish, or include any ARM64 placeholder.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BIN="$ROOT/dist/linux/sawt-plus-linux-x86_64"
[ -x "$BIN" ] || { echo "error: $BIN missing; run scripts/build-linux-static.sh first" >&2; exit 1; }
[ -f "$ROOT/docs/licenses/mbedTLS-LICENSE" ] || { echo "error: missing docs/licenses/mbedTLS-LICENSE" >&2; exit 1; }
[ -f "$ROOT/THIRD_PARTY_NOTICES.md" ] || { echo "error: missing THIRD_PARTY_NOTICES.md" >&2; exit 1; }
[ -f "$ROOT/LICENSE" ] || { echo "error: missing LICENSE" >&2; exit 1; }

NAME="sawt-plus-linux-x86_64"
STAGE_ROOT="$ROOT/dist/linux/.stage"
STAGE="$STAGE_ROOT/$NAME"
rm -rf "$STAGE_ROOT"
mkdir -p "$STAGE/icons" "$STAGE/LICENSES"

install -m 0755 "$BIN" "$STAGE/sawt"
for size in 48 64 128 256 512; do
  install -m 0644 "$ROOT/internal/desktop/icons/sawt-plus-${size}.png" "$STAGE/icons/sawt-plus-${size}.png"
done
install -m 0644 "$ROOT/packaging/linux/sawt-plus.desktop.in" "$STAGE/sawt-plus.desktop.in"
install -m 0755 "$ROOT/packaging/linux/install.sh" "$STAGE/install.sh"
install -m 0755 "$ROOT/packaging/linux/uninstall.sh" "$STAGE/uninstall.sh"
install -m 0644 "$ROOT/packaging/linux/README-install.txt" "$STAGE/README-install.txt"
install -m 0644 "$ROOT/LICENSE" "$STAGE/LICENSE"
install -m 0644 "$ROOT/THIRD_PARTY_NOTICES.md" "$STAGE/THIRD_PARTY_NOTICES.md"
install -m 0644 "$ROOT/docs/licenses/mbedTLS-LICENSE" "$STAGE/LICENSES/mbedTLS-LICENSE"

(
  cd "$STAGE"
  find . -type f ! -name SHA256SUMS -printf '%P\n' | LC_ALL=C sort | while IFS= read -r f; do
    sha256sum -- "$f"
  done > SHA256SUMS
)

OUT="$ROOT/dist/linux/${NAME}.tar.gz"
rm -f "$OUT"
tar --sort=name --mtime='UTC 2026-01-01' --owner=0 --group=0 --numeric-owner \
  -C "$STAGE_ROOT" -cf - "$NAME" | gzip -n > "$OUT"
rm -rf "$STAGE_ROOT"

echo "Tarball: $OUT"
ls -l "$OUT"
sha256sum "$OUT"
echo "Contents:"
tar tzf "$OUT"
