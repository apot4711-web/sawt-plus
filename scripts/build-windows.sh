#!/usr/bin/env bash
# Build the Windows x86_64 (mingw) release binaries offline using the
# repository-local mingw static mbedTLS. No downloads are performed here.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MBEDTLS_VERSION="3.6.8"
MBEDTLS_SRC="$ROOT/.toolchain/src/mbedtls-${MBEDTLS_VERSION}"
MBEDTLS_PREFIX="$ROOT/.toolchain/mbedtls-mingw/install"
MBEDTLS_BUILD="$ROOT/.toolchain/mbedtls-mingw/build"

die() { echo "error: $*" >&2; exit 1; }

for tool in x86_64-w64-mingw32-gcc x86_64-w64-mingw32-ar x86_64-w64-mingw32-ranlib \
            x86_64-w64-mingw32-objdump cargo sha256sum; do
  command -v "$tool" >/dev/null 2>&1 || die "required tool '$tool' not found in PATH"
done

[ -d "$MBEDTLS_SRC" ] || die "missing local mbedTLS source directory: $MBEDTLS_SRC (no auto-download; extract the approved mbedtls-${MBEDTLS_VERSION} source there)"

find_mbedtls_lib_dir() {
  if [ -f "$MBEDTLS_PREFIX/lib64/libmbedtls.a" ] && [ -f "$MBEDTLS_PREFIX/lib64/libmbedx509.a" ] \
     && [ -f "$MBEDTLS_PREFIX/lib64/libmbedcrypto.a" ] && [ -f "$MBEDTLS_PREFIX/lib64/libeverest.a" ] \
     && [ -f "$MBEDTLS_PREFIX/lib64/libp256m.a" ]; then
    echo "$MBEDTLS_PREFIX/lib64"
  elif [ -f "$MBEDTLS_PREFIX/lib/libmbedtls.a" ] && [ -f "$MBEDTLS_PREFIX/lib/libmbedx509.a" ] \
     && [ -f "$MBEDTLS_PREFIX/lib/libmbedcrypto.a" ] && [ -f "$MBEDTLS_PREFIX/lib/libeverest.a" ] \
     && [ -f "$MBEDTLS_PREFIX/lib/libp256m.a" ]; then
    echo "$MBEDTLS_PREFIX/lib"
  else
    echo ""
  fi
}

LIB_DIR="$(find_mbedtls_lib_dir)"
if [ -z "$LIB_DIR" ] || [ ! -d "$MBEDTLS_PREFIX/include" ]; then
  for tool in cmake make; do
    command -v "$tool" >/dev/null 2>&1 || die "required tool '$tool' not found in PATH (needed to build static mbedTLS)"
  done
  echo "Building static mbedTLS ${MBEDTLS_VERSION} for Windows x86_64 (mingw)..."
  mkdir -p "$MBEDTLS_BUILD" "$MBEDTLS_PREFIX"
  (
    cd "$MBEDTLS_BUILD"
    cmake "$MBEDTLS_SRC" \
      -DCMAKE_SYSTEM_NAME=Windows \
      -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_C_COMPILER=/usr/bin/x86_64-w64-mingw32-gcc \
      -DCMAKE_C_COMPILER_AR=/usr/bin/x86_64-w64-mingw32-ar \
      -DCMAKE_C_COMPILER_RANLIB=/usr/bin/x86_64-w64-mingw32-ranlib \
      -DUSE_SHARED_MBEDTLS_LIBRARY=OFF \
      -DUSE_STATIC_MBEDTLS_LIBRARY=ON \
      -DENABLE_TESTING=OFF \
      -DENABLE_PROGRAMS=OFF \
      -DMBEDTLS_FATAL_WARNINGS=OFF \
      -DCMAKE_INSTALL_PREFIX="$MBEDTLS_PREFIX" >/dev/null
    make -j"${CARGO_BUILD_JOBS:-2}" >/dev/null
    make install >/dev/null
  )
  LIB_DIR="$(find_mbedtls_lib_dir)"
  [ -n "$LIB_DIR" ] || die "static mbedTLS build did not produce the expected libraries under $MBEDTLS_PREFIX"
fi

echo "Using static mbedTLS at $MBEDTLS_PREFIX ($LIB_DIR)"

echo "Building Windows x86_64 release binaries (offline, cargo target x86_64-pc-windows-gnu)..."
(
  cd "$ROOT/daemon"
  CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" \
  SAWT_MBEDTLS_STATIC_DIR="$MBEDTLS_PREFIX" \
  CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
  AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
    cargo build --offline --release --target x86_64-pc-windows-gnu --bins
)

REL="$ROOT/daemon/target/x86_64-pc-windows-gnu/release"
mkdir -p "$ROOT/dist/windows"
for exe in sawt.exe sawt-launch.exe; do
  [ -f "$REL/$exe" ] || die "build did not produce $REL/$exe"
  cp "$REL/$exe" "$ROOT/dist/windows/$exe"
done

echo
for exe in sawt.exe sawt-launch.exe; do
  OUT="$ROOT/dist/windows/$exe"
  echo "Binary: $OUT"
  stat -c '  size: %s bytes' "$OUT"
  sha256sum "$OUT" | sed 's/^/  sha256: /'
  echo "  imports:"
  x86_64-w64-mingw32-objdump -p "$OUT" | awk '/DLL Name/ {print "    " $0}'
done
