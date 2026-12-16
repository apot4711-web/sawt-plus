#!/usr/bin/env bash
# Build a fully static x86_64 Linux Sawt+ binary (musl libc + static mbedTLS
# 3.6.8) using only the repository-local .toolchain/ directory and the
# system-installed musl-gcc. No downloads are performed here.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MBEDTLS_VERSION="3.6.8"
MBEDTLS_TARBALL="$ROOT/.toolchain/src/mbedtls-${MBEDTLS_VERSION}.tar.bz2"
MBEDTLS_SHA256="bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b"
RUST_VERSION="1.100.0"
RUST_STD_TARBALL="$ROOT/.toolchain/src/rust-std-${RUST_VERSION}-x86_64-unknown-linux-musl.tar.xz"
RUST_STD_SHA256="9d5211bc7b40195f9700a6f9133831832a32f50d0e2a2c0ae8af801e7656de5c"
RUST_STD_EXTRACTED="$ROOT/.toolchain/rust-std-musl/rust-std-${RUST_VERSION}-x86_64-unknown-linux-musl/rust-std-x86_64-unknown-linux-musl"
SYSROOT="$ROOT/.toolchain/rust-sysroot"
MBEDTLS_PREFIX="$ROOT/.toolchain/mbedtls-musl/install"

die() { echo "error: $*" >&2; exit 1; }

for tool in musl-gcc cmake make ar tar sha256sum python3 rustc cargo; do
  command -v "$tool" >/dev/null 2>&1 || die "required tool '$tool' not found in PATH"
done

# The user-approved downloads must already exist and match the recorded
# official SHA-256 values. Print exact instructions instead of downloading.
if [ ! -f "$MBEDTLS_TARBALL" ]; then
  cat >&2 <<EOF
error: missing approved mbedTLS source tarball: $MBEDTLS_TARBALL
Run these commands (user-approved downloads into ignored .toolchain/):
  mkdir -p .toolchain/src
  curl -fL -o .toolchain/src/mbedtls-${MBEDTLS_VERSION}.tar.bz2 \\
    https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-${MBEDTLS_VERSION}/mbedtls-${MBEDTLS_VERSION}.tar.bz2
  echo "${MBEDTLS_SHA256}  .toolchain/src/mbedtls-${MBEDTLS_VERSION}.tar.bz2" | sha256sum -c -
EOF
  exit 1
fi
if [ ! -f "$RUST_STD_TARBALL" ]; then
  cat >&2 <<EOF
error: missing approved Rust std component: $RUST_STD_TARBALL
Run these commands (user-approved downloads into ignored .toolchain/):
  mkdir -p .toolchain/src
  curl -fL -o .toolchain/src/rust-std-${RUST_VERSION}-x86_64-unknown-linux-musl.tar.xz \\
    https://static.rust-lang.org/dist/rust-std-${RUST_VERSION}-x86_64-unknown-linux-musl.tar.xz
  curl -fL -o .toolchain/src/rust-std-${RUST_VERSION}-x86_64-unknown-linux-musl.tar.xz.sha256 \\
    https://static.rust-lang.org/dist/rust-std-${RUST_VERSION}-x86_64-unknown-linux-musl.tar.xz.sha256
  echo "${RUST_STD_SHA256}  .toolchain/src/rust-std-${RUST_VERSION}-x86_64-unknown-linux-musl.tar.xz" | sha256sum -c -
EOF
  exit 1
fi

echo "${MBEDTLS_SHA256}  ${MBEDTLS_TARBALL}" | sha256sum -c - >/dev/null \
  || die "mbedTLS tarball SHA-256 mismatch (expected $MBEDTLS_SHA256)"
echo "${RUST_STD_SHA256}  ${RUST_STD_TARBALL}" | sha256sum -c - >/dev/null \
  || die "Rust std component SHA-256 mismatch (expected $RUST_STD_SHA256)"

# 1. Static mbedTLS 3.6.8 (Apache-2.0 OR GPL-2.0-or-later) with musl-gcc.
if [ ! -f "$MBEDTLS_PREFIX/lib64/libmbedtls.a" ] || \
   [ ! -f "$MBEDTLS_PREFIX/lib64/libmbedx509.a" ] || \
   [ ! -f "$MBEDTLS_PREFIX/lib64/libmbedcrypto.a" ]; then
  echo "Building static mbedTLS ${MBEDTLS_VERSION} with musl-gcc..."
  mkdir -p "$ROOT/.toolchain/src" "$ROOT/.toolchain/mbedtls-musl/build" "$MBEDTLS_PREFIX"
  if [ ! -d "$ROOT/.toolchain/src/mbedtls-${MBEDTLS_VERSION}" ]; then
    tar xjf "$MBEDTLS_TARBALL" -C "$ROOT/.toolchain/src"
  fi
  (
    cd "$ROOT/.toolchain/mbedtls-musl/build"
    cmake "$ROOT/.toolchain/src/mbedtls-${MBEDTLS_VERSION}" \
      -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_C_COMPILER=/usr/bin/musl-gcc \
      -DCMAKE_C_FLAGS="-fPIC" \
      -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
      -DUSE_SHARED_MBEDTLS_LIBRARY=OFF \
      -DUSE_STATIC_MBEDTLS_LIBRARY=ON \
      -DENABLE_TESTING=OFF \
      -DENABLE_PROGRAMS=OFF \
      -DMBEDTLS_FATAL_WARNINGS=OFF \
      -DCMAKE_INSTALL_PREFIX="$MBEDTLS_PREFIX" >/dev/null
    make -j"${CARGO_BUILD_JOBS:-2}" >/dev/null
    make install >/dev/null
  )
fi
[ -f "$MBEDTLS_PREFIX/lib64/libmbedtls.a" ] || die "static mbedTLS build did not produce $MBEDTLS_PREFIX/lib64/libmbedtls.a"
echo "Using static mbedTLS at $MBEDTLS_PREFIX"

# 2. Local Rust sysroot: host target symlink + official musl target std.
if [ ! -d "$RUST_STD_EXTRACTED" ]; then
  echo "Extracting approved Rust std component..."
  mkdir -p "$ROOT/.toolchain/rust-std-musl"
  tar xJf "$RUST_STD_TARBALL" -C "$ROOT/.toolchain/rust-std-musl"
fi
HOST_TRIPLE="$(rustc -vV | awk '/^host:/ {print $2}')"
HOST_RUSTLIB="$(rustc --print sysroot)/lib/rustlib/$HOST_TRIPLE"
[ -d "$HOST_RUSTLIB" ] || die "host Rust std not found at $HOST_RUSTLIB"
mkdir -p "$SYSROOT/lib/rustlib"
ln -sfn "$HOST_RUSTLIB" "$SYSROOT/lib/rustlib/$HOST_TRIPLE"
MUSL_LIB="$SYSROOT/lib/rustlib/x86_64-unknown-linux-musl"
rm -rf "$MUSL_LIB"
cp -a "$RUST_STD_EXTRACTED/lib/rustlib/x86_64-unknown-linux-musl" "$SYSROOT/lib/rustlib/"

# 3. Fedora's rustc carries a vendor suffix in its version string
# ("(Fedora 1.100.0-1.fc45)"), while the official rust-std component was
# compiled by the unpatched upstream rustc of the same commit. rustc's
# metadata check compares the exact version string, so the official target
# std is rejected with E0514 even though the compiler commit is identical.
# When that mismatch is present, build a repo-local patched copy of the
# system librustc_driver (never touching /usr) that reports the upstream
# version string, and use it ONLY for --target x86_64-unknown-linux-musl via
# a wrapper; host builds keep the unmodified system rustc/std.
COMPAT_DIR="$ROOT/.toolchain/rustc-compat"
mkdir -p "$COMPAT_DIR"
WRAPPER="$COMPAT_DIR/rustc-musl"
HOST_VERSION="$(rustc --version)"
HOST_CFG_VERSION="${HOST_VERSION#rustc }"
OFFICIAL_CFG_VERSION="$(python3 - "$MUSL_LIB/lib/libstd-"*.rmeta <<'PY'
import sys
p = sys.argv[1]
d = open(p, 'rb').read(256)
assert d[:8] == b'rust\x00\x00\x00\x0b', 'unexpected rmeta header'
ln = d[40]
print(d[41:41+ln].decode().removeprefix('rustc '))
PY
)"
if [ "$HOST_CFG_VERSION" = "$OFFICIAL_CFG_VERSION" ]; then
  cat > "$WRAPPER" <<EOF
#!/bin/sh
exec /usr/bin/rustc "\$@"
EOF
else
  DRIVER="$(ldd /usr/bin/rustc | awk '/librustc_driver/ {print $3; exit}')"
  [ -f "$DRIVER" ] || die "cannot locate librustc_driver used by /usr/bin/rustc"
  DRIVER_SHA="$(sha256sum "$DRIVER" | awk '{print $1}')"
  PATCHED="$COMPAT_DIR/$(basename "$DRIVER")"
  EXPECTED_FEDORA_SHA="a08df6f23d653621e7241b75ddc954ca5987d7269f737cb92fd1f0da539d815d"
  if [ "$DRIVER_SHA" != "$EXPECTED_FEDORA_SHA" ]; then
    die "rustc version mismatch (host '$HOST_CFG_VERSION' vs official std '$OFFICIAL_CFG_VERSION') and unsupported librustc_driver build ($DRIVER_SHA). Install an unpatched official rustc $RUST_VERSION or extend scripts/build-linux-static.sh for this distro build."
  fi
  echo "Host rustc has a vendor version suffix; preparing repo-local musl-compatible rustc wrapper..."
  python3 - "$DRIVER" "$PATCHED" "$HOST_CFG_VERSION" "$OFFICIAL_CFG_VERSION" <<'PY'
import sys
src, dst, host_ver, official = sys.argv[1:5]
host_b = host_ver.encode()
off_b = official.encode()
data = bytearray(open(src, 'rb').read())
if not (len(off_b) < len(host_b) < 255):
    raise SystemExit('unexpected version lengths')
offs = []
i = 0
while True:
    i = data.find(host_b, i)
    if i < 0:
        break
    offs.append(i)
    i += 1
if len(offs) != 3:
    raise SystemExit(f'expected 3 version strings in librustc_driver, found {len(offs)}')
for o in offs:
    data[o:o + len(host_b)] = off_b + b'\x00' * (len(host_b) - len(off_b))
# Fedora rustc 1.100.0-1.fc45 length immediates (0x36 -> official length) at the
# four glibc-binary sites that pass CFG_VERSION: create_module, ICE hook,
# build_session, handle_options. Verified by driver SHA-256 above.
old_len = len(host_b).to_bytes(4, 'little')
new_len = len(off_b).to_bytes(4, 'little')
if old_len != b'\x36\x00\x00\x00' or new_len != b'\x1e\x00\x00\x00':
    raise SystemExit('unexpected immediate lengths')
sites = [0x4b7b69b, 0x1a71db2, 0x4c83081, 0x4c8f1c1]
for pos in sites:
    if data[pos:pos + 4] != old_len:
        raise SystemExit(f'unexpected bytes at patch site {hex(pos)}')
    data[pos:pos + 4] = new_len
open(dst, 'wb').write(data)
PY
  cat > "$WRAPPER" <<EOF
#!/bin/sh
# Repo-local convenience wrapper: only musl-target invocations use the
# patched driver copy; host builds use the unmodified system rustc.
case " \$* " in
  *" --target x86_64-unknown-linux-musl "*|*" --target=x86_64-unknown-linux-musl "*)
    exec env LD_LIBRARY_PATH="$COMPAT_DIR\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}" /usr/bin/rustc "\$@"
    ;;
esac
exec /usr/bin/rustc "\$@"
EOF
fi
chmod +x "$WRAPPER"

# 4. Build the static release binary (musl + static mbedTLS).
echo "Building static release binary (x86_64-unknown-linux-musl)..."
(
  cd "$ROOT/experiments/rust-daemon"
  CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" \
  RUSTC="$WRAPPER" \
  SAWT_MBEDTLS_STATIC_DIR="$MBEDTLS_PREFIX" \
  CC_x86_64_unknown_linux_musl=musl-gcc \
  AR_x86_64_unknown_linux_musl=ar \
  CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=musl-gcc \
  CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="--sysroot=$SYSROOT -C target-feature=+crt-static" \
    cargo build --release --offline --target x86_64-unknown-linux-musl
)

BIN="$ROOT/experiments/rust-daemon/target/x86_64-unknown-linux-musl/release/sawt"
[ -x "$BIN" ] || die "build did not produce $BIN"
mkdir -p "$ROOT/dist/linux"
OUT="$ROOT/dist/linux/sawt-plus-linux-x86_64"
cp "$BIN" "$OUT"

echo
echo "Static binary: $OUT"
file "$OUT"
if readelf -d "$OUT" 2>/dev/null | grep -q 'NEEDED'; then
  die "static binary unexpectedly has NEEDED shared libraries"
fi
if readelf -l "$OUT" 2>/dev/null | grep -q 'INTERP'; then
  die "static binary unexpectedly has a dynamic interpreter"
fi
echo "Static link verified: no PT_INTERP and no NEEDED entries (static-pie)."
ls -l "$OUT"
sha256sum "$OUT"
