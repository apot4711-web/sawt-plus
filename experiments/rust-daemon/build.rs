use std::env;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/mbedtls_shim.c");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../../internal/web/dist/index.html");
    println!("cargo:rerun-if-changed=../../../internal/web/dist/favicon.svg");

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    let obj = format!("{out_dir}/mbedtls_shim.o");
    let lib = format!("{out_dir}/libsawt_mbed_shim.a");
    let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let status = Command::new(&cc)
        .args([
            "-std=c11",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-fPIC",
            "-c",
            "src/mbedtls_shim.c",
            "-o",
            &obj,
        ])
        .status()
        .expect("spawn C compiler for mbedtls_shim.c");
    assert!(status.success(), "C shim compile failed");
    let ar = env::var("AR").unwrap_or_else(|_| "ar".to_string());
    let status = Command::new(&ar)
        .args(["rcs", &lib, &obj])
        .status()
        .expect("spawn ar for mbedtls shim");
    assert!(status.success(), "C shim archive failed");

    println!("cargo:rustc-link-search=native={out_dir}");
    println!("cargo:rustc-link-lib=static=sawt_mbed_shim");
    // System mbedTLS 3.6.8 (Apache-2.0 OR GPL-2.0-or-later).
    println!("cargo:rustc-link-lib=mbedtls");
    println!("cargo:rustc-link-lib=mbedx509");
    println!("cargo:rustc-link-lib=mbedcrypto");
}
