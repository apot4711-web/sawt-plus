# Third-party notices for Sawt+

Sawt+ itself is licensed under the GNU General Public License v3.0; see
`LICENSE`.

## mbedTLS 3.6.8

The Rust daemon statically links **mbedTLS 3.6.8** (TLS/crypto/X.509) through
`src/mbedtls_shim.c` for the self-contained Linux x86_64 musl build.

- Project: Mbed TLS <https://github.com/Mbed-TLS/mbedtls>
- Source release: `mbedtls-3.6.8.tar.bz2` from
  <https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.8/mbedtls-3.6.8.tar.bz2>
- Verified SHA-256:
  `bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b`
  (matches the official GitHub release asset digest and the release's
  `mbedtls-3.6.8-sha256sum.txt`).
- License: **Apache-2.0 OR GPL-2.0-or-later** (dual licensed, at the user's
  choice). The full upstream license text is preserved in
  `docs/licenses/mbedTLS-LICENSE` and is also included in the Linux tarball.
- Maintenance: mbedTLS 3.6 is the 3.6 LTS branch, maintained until
  **2027-03** (<https://github.com/Mbed-TLS/mbedtls/blob/development/BRANCHES.md>).
- Upgrade path: before the 3.6 LTS end of life, upgrade the pinned source to
  the next supported LTS/stable release, verify the official release SHA-256,
  rebuild the static libraries with `scripts/build-linux-static.sh`, and rerun
  the TLS/ws/parity tests and measurements documented in
  `experiments/rust-daemon/README.md`.

## Rust std component (build-time only)

The static x86_64 musl build uses the official Rust 1.100.0
`rust-std-1.100.0-x86_64-unknown-linux-musl.tar.xz` component from
<https://static.rust-lang.org/dist/rust-std-1.100.0-x86_64-unknown-linux-musl.tar.xz>
(SHA-256 `9d5211bc7b40195f9700a6f9133831832a32f50d0e2a2c0ae8af801e7656de5c`,
verified against the official `.sha256` file). Rust is licensed under
MIT/Apache-2.0; it is linked into the build artifact as Rust std.
