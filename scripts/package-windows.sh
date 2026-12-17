#!/usr/bin/env bash
# Package the locally built Windows x86_64 binaries: NSIS setup.exe and a
# portable ZIP with an internal SHA256SUMS. No downloads or uploads.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

die() { echo "error: $*" >&2; exit 1; }

for tool in makensis python3 sha256sum; do
  command -v "$tool" >/dev/null 2>&1 || die "required tool '$tool' not found in PATH"
done

for file in \
  "$ROOT/dist/windows/sawt.exe" \
  "$ROOT/dist/windows/sawt-launch.exe" \
  "$ROOT/packaging/windows/installer.nsi" \
  "$ROOT/packaging/windows/README-install-ar.txt" \
  "$ROOT/packaging/windows/README-install-en.txt" \
  "$ROOT/assets/icons/sawt-plus-256.png" \
  "$ROOT/LICENSE" \
  "$ROOT/THIRD_PARTY_NOTICES.md" \
  "$ROOT/docs/licenses/mbedTLS-LICENSE"; do
  [ -f "$file" ] || die "missing required file: $file"
done

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/daemon/Cargo.toml" | head -n1)"
[ -n "$VERSION" ] || die "could not read version from daemon/Cargo.toml"

NAME="sawt-plus-windows-x86_64"
STAGE="$ROOT/dist/windows/.stage"
PSTAGE_ROOT="$ROOT/dist/windows/.portable-stage"
rm -rf "$STAGE" "$PSTAGE_ROOT"

# 1. Generate a 256x256 PNG-in-ICO icon using only Python's stdlib.
echo "Generating dist/windows/sawt-plus.ico from assets/icons/sawt-plus-256.png..."
python3 - "$ROOT/assets/icons/sawt-plus-256.png" "$ROOT/dist/windows/sawt-plus.ico" <<'PY'
import struct
import sys

src, dst = sys.argv[1], sys.argv[2]
png = open(src, "rb").read()
if not png.startswith(b"\x89PNG\r\n\x1a\n"):
    raise SystemExit(f"not a PNG file: {src}")
w = int.from_bytes(png[16:20], "big")
h = int.from_bytes(png[20:24], "big")
if w != h or w <= 0 or w > 256:
    raise SystemExit(f"unexpected icon dimensions {w}x{h}; expected a square <= 256")
bw = 0 if w >= 256 else w
bh = 0 if h >= 256 else h
header = struct.pack("<HHH", 0, 1, 1)
entry = struct.pack("<BBBBHHII", bw, bh, 0, 0, 1, 32, len(png), 22)
open(dst, "wb").write(header + entry + png)
print(f"icon: {dst} ({w}x{h} PNG payload, {22 + len(png)} bytes)")
PY

# 2. Stage installer payload and build setup.exe with makensis.
mkdir -p "$STAGE/LICENSES"
cp "$ROOT/dist/windows/sawt.exe" "$STAGE/sawt.exe"
cp "$ROOT/dist/windows/sawt-launch.exe" "$STAGE/sawt-launch.exe"
cp "$ROOT/dist/windows/sawt-plus.ico" "$STAGE/sawt-plus.ico"
cp "$ROOT/packaging/windows/README-install-ar.txt" "$STAGE/README-install-ar.txt"
cp "$ROOT/packaging/windows/README-install-en.txt" "$STAGE/README-install-en.txt"
cp "$ROOT/LICENSE" "$STAGE/LICENSE"
cp "$ROOT/THIRD_PARTY_NOTICES.md" "$STAGE/THIRD_PARTY_NOTICES.md"
cp "$ROOT/docs/licenses/mbedTLS-LICENSE" "$STAGE/LICENSES/mbedTLS-LICENSE"

SETUP="$ROOT/dist/windows/${NAME}-setup.exe"
rm -f "$SETUP"
echo "Building NSIS installer ($VERSION)..."
makensis -DVERSION="$VERSION" -DPAYLOAD_DIR="$STAGE" -DOUTFILE="$SETUP" \
  "$ROOT/packaging/windows/installer.nsi"
[ -f "$SETUP" ] || die "makensis did not produce $SETUP"

# 3. Portable ZIP with folder sawt-plus-windows-x86_64/ and internal SHA256SUMS.
PORTABLE_DIR="$PSTAGE_ROOT/$NAME"
mkdir -p "$PORTABLE_DIR/LICENSES"
cp "$ROOT/dist/windows/sawt.exe" "$PORTABLE_DIR/sawt.exe"
cp "$ROOT/dist/windows/sawt-launch.exe" "$PORTABLE_DIR/sawt-launch.exe"
cp "$ROOT/packaging/windows/README-install-ar.txt" "$PORTABLE_DIR/README-install-ar.txt"
cp "$ROOT/packaging/windows/README-install-en.txt" "$PORTABLE_DIR/README-install-en.txt"
cp "$ROOT/LICENSE" "$PORTABLE_DIR/LICENSE"
cp "$ROOT/THIRD_PARTY_NOTICES.md" "$PORTABLE_DIR/THIRD_PARTY_NOTICES.md"
cp "$ROOT/docs/licenses/mbedTLS-LICENSE" "$PORTABLE_DIR/LICENSES/mbedTLS-LICENSE"
(
  cd "$PORTABLE_DIR"
  find . -type f ! -name SHA256SUMS -printf '%P\n' | LC_ALL=C sort | while IFS= read -r f; do
    sha256sum -- "$f"
  done > SHA256SUMS
)

PORTABLE_ZIP="$ROOT/dist/windows/${NAME}-portable.zip"
python3 - "$PSTAGE_ROOT" "$NAME" "$PORTABLE_ZIP" <<'PY'
import os
import sys
import zipfile

root, name, out = sys.argv[1], sys.argv[2], sys.argv[3]
if os.path.exists(out):
    os.remove(out)
base = os.path.join(root, name)
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zf:
    for dirpath, dirnames, filenames in os.walk(base):
        dirnames.sort()
        filenames.sort()
        for fn in filenames:
            full = os.path.join(dirpath, fn)
            rel = os.path.relpath(full, base).replace(os.sep, "/")
            info = zipfile.ZipInfo(f"{name}/{rel}", date_time=(2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o100644 << 16
            with open(full, "rb") as f:
                zf.writestr(info, f.read())
PY
[ -f "$PORTABLE_ZIP" ] || die "portable ZIP was not produced"

# 4. Top-level dist/windows/SHA256SUMS (setup + portable + raw exes).
(
  cd "$ROOT/dist/windows"
  sha256sum "${NAME}-setup.exe" "${NAME}-portable.zip" sawt.exe sawt-launch.exe > SHA256SUMS
)

rm -rf "$STAGE" "$PSTAGE_ROOT"

echo
echo "Setup:      $SETUP"
stat -c '  size: %s bytes' "$SETUP"
sha256sum "$SETUP" | sed 's/^/  sha256: /'
echo
echo "Portable:   $PORTABLE_ZIP"
stat -c '  size: %s bytes' "$PORTABLE_ZIP"
sha256sum "$PORTABLE_ZIP" | sed 's/^/  sha256: /'
echo
echo "Icon:       $ROOT/dist/windows/sawt-plus.ico"
stat -c '  size: %s bytes' "$ROOT/dist/windows/sawt-plus.ico"
echo
echo "SHA256SUMS ($ROOT/dist/windows/SHA256SUMS):"
cat "$ROOT/dist/windows/SHA256SUMS"
