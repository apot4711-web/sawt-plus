# Third-party notices for Sawt+

Sawt+ itself is licensed under the GNU General Public License v3.0; see
`LICENSE`.

## mbedTLS 3.6.8

The Rust daemon statically links **mbedTLS 3.6.8** (TLS/crypto/X.509) through
`daemon/src/mbedtls_shim.c` for the self-contained Linux x86_64 musl build and
for the Windows x86_64 (mingw) cross-build. The Linux build uses the static
mbedTLS built with `musl-gcc`; the Windows build uses the static mbedTLS built
for mingw with `x86_64-w64-mingw32-gcc` from the same verified source tarball.

- Project: Mbed TLS <https://github.com/Mbed-TLS/mbedtls>
- Source release: `mbedtls-3.6.8.tar.bz2` from
  <https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.8/mbedtls-3.6.8.tar.bz2>
- Verified SHA-256:
  `bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b`
  (matches the official GitHub release asset digest and the release's
  `mbedtls-3.6.8-sha256sum.txt`).
- License: **Apache-2.0 OR GPL-2.0-or-later** (dual licensed, at the user's
  choice). The full upstream license text is preserved in
  `docs/licenses/mbedTLS-LICENSE` and is also included in the Linux tarball
  and the Windows installer/portable packages.
- Maintenance: mbedTLS 3.6 is the 3.6 LTS branch, maintained until
  **2027-03** (<https://github.com/Mbed-TLS/mbedtls/blob/development/BRANCHES.md>).
- Upgrade path: before the 3.6 LTS end of life, upgrade the pinned source to
  the next supported LTS/stable release, verify the official release SHA-256,
  rebuild the static libraries with `scripts/build-linux-static.sh` and
  `scripts/build-windows.sh`, and rerun the TLS/ws/parity tests and
  measurements documented in `daemon/README.md`.

## Rust std component

The static x86_64 Linux musl build uses the official Rust 1.100.0
`rust-std-1.100.0-x86_64-unknown-linux-musl.tar.xz` component from
<https://static.rust-lang.org/dist/rust-std-1.100.0-x86_64-unknown-linux-musl.tar.xz>
(SHA-256 `9d5211bc7b40195f9700a6f9133831832a32f50d0e2a2c0ae8af801e7656de5c`,
verified against the official `.sha256` file). Rust is licensed under
MIT/Apache-2.0; it is linked into the build artifact as Rust std.

The Windows x86_64 build uses the `x86_64-pc-windows-gnu` rust-std component
(Rust 1.100.0; Fedora `rust-std-static-x86_64-pc-windows-gnu` 1.100.0 or the
equivalent official rustup target). **Linked in the Windows binaries**: Rust
std is statically linked into `sawt.exe` and `sawt-launch.exe`. Rust is
licensed under **MIT OR Apache-2.0**; the Fedora package metadata also notes
the bundled component licenses `(Apache-2.0 OR MIT) AND (Artistic-2.0 AND
BSD-3-Clause AND ISC AND MIT AND MPL-2.0 AND Unicode-3.0)` (see the package's
`/usr/share/licenses/rust-std-static-x86_64-pc-windows-gnu/` and upstream
`LICENSE-APACHE`/`LICENSE-MIT`/`COPYRIGHT` files).

## NSIS 3.12 (installer/uninstaller runtime)

The Windows setup `sawt-plus-windows-x86_64-setup.exe` and its uninstaller are
generated with **NSIS 3.12** (Fedora package `mingw-nsis-base`, `makensis`
3.12; upstream <https://nsis.sourceforge.io/>). The NSIS runtime/stub is
included in the generated installer/uninstaller executables.

- License: Fedora package metadata lists `Zlib AND CPL-1.0`; the NSIS COPYING
  file states that NSIS source, plug-ins, documentation, examples, header
  files and graphics (and the zlib compression module) are under the
  **zlib/libpng license**, the bzip2 module under the bzip2 license, and the
  LZMA compression module under the Common Public License 1.0. The upstream
  license reference is <https://nsis.sourceforge.io/License>.
- The full local COPYING file (from `mingw-nsis-base` 3.12
  `/usr/share/licenses/mingw-nsis-base/COPYING`) is preserved in this source
  repository at `docs/licenses/NSIS-LICENSE.txt`; the upstream license
  reference is <https://nsis.sourceforge.io/License>.

## mingw-w64 toolchain (Windows build)

The Windows x86_64 binaries are cross-built on Fedora Linux with the
**mingw-w64** toolchain packages `mingw64-gcc` 16.2.1, `mingw64-crt` 14.0.0 and
`mingw64-winpthreads` 14.0.0 (compiler `x86_64-w64-mingw32-gcc`, `ar`,
`ranlib`, `objdump`). These are build tools; no mingw DLLs are shipped beside
Sawt+.

- **Build-time only / statically linked runtime:** the C shims
  (`mbedtls_shim.c`, `win_shim.c`, `win_setup.c`) and static mbedTLS are
  compiled and archived with mingw; Rust std and runtime pieces are statically
  linked. `x86_64-w64-mingw32-objdump -p` on the resulting binaries shows
  imports of **Windows system DLLs only** — for `sawt.exe`: `ADVAPI32.dll`,
  `bcrypt.dll`, `bcryptprimitives.dll`, `CRYPT32.dll`, `IPHLPAPI.DLL`,
  `KERNEL32.dll`, `msvcrt.dll`, `ntdll.dll`, `ole32.dll`, `OLEAUT32.dll`,
  `SHELL32.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `WINHTTP.dll`,
  `WINTRUST.dll`, `WS2_32.dll`; for `sawt-launch.exe`: `KERNEL32.dll`,
  `msvcrt.dll`, `ntdll.dll`, `api-ms-win-core-synch-l1-2-0.dll`,
  `USER32.dll`. No third-party DLLs are imported and no mingw runtime DLL is
  bundled.
- **License references (local Fedora package files):** `mingw64-crt` metadata
  lists `LicenseRef-Fedora-Public-Domain AND ZPL-2.1` (installed COPYING:
  Zope Public License 2.1 with Public Domain/BSD/LGPL exceptions noted);
  `mingw64-winpthreads` metadata lists `BSD-3-Clause AND MIT AND
  LicenseRef-Fedora-Public-Domain` (installed COPYING: Zope Public License
  2.1 with exceptions noted); `mingw64-gcc` metadata lists GPL/LGPL variants
  with GCC exceptions including `GPL-3.0-or-later WITH GCC-exception-3.1`
  (installed `COPYING.RUNTIME` is the GCC Runtime Library Exception 3.1;
  `COPYING`, `COPYING3`, `COPYING3.LIB`, `COPYING.LIB` are present).

## VB-CABLE and Android Platform-Tools (not bundled)

- **VB-CABLE** is a product from VB-Audio (<https://www.vb-cable.com>,
  <https://vb-audio.com/Cable/>) provided as donationware (optional donations:
  <https://shop.vb-audio.com/en/win-apps/11-vb-cable.html>). Sawt+ is **not
  affiliated with VB-Audio**. Sawt+ does **not** bundle or redistribute
  VB-CABLE files; users download/install it manually, or the Sawt+ Windows
  installer's Requirements page downloads it from the official VB-Audio host
  only after explicit user consent (and verifies its signature before running
  the vendor's visible installer).
- **Android Platform-Tools (`adb.exe`, `AdbWinApi.dll`, `AdbWinUsbApi.dll`)**
  are provided by Google (<https://developer.android.com/tools/releases/platform-tools>,
  fixed Windows ZIP
  <https://dl.google.com/android/repository/platform-tools-latest-windows.zip>)
  and subject to the Android SDK Terms
  <https://developer.android.com/studio/terms>. Sawt+ does **not** bundle or
  redistribute Platform-Tools; users install them manually, or the Sawt+
  Windows installer downloads them from the official Google host only after
  explicit user consent and accepts terms (and verifies the official archive
  metadata/signature before use).
- Both optional downloads disclose the user's IP address to those third-party
  hosts; no download occurs without explicit consent. The Sawt+ installer
  never silently elevates privileges: VB-CABLE's own installer shows the
  visible Windows UAC prompt.
