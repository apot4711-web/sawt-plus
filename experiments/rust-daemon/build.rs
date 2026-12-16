use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn target_c_compiler(target: &str) -> String {
    let key = format!("CC_{}", target.replace('-', "_"));
    if let Ok(cc) = env::var(&key) {
        if !cc.trim().is_empty() {
            return cc;
        }
    }
    if let Ok(cc) = env::var("CC") {
        if !cc.trim().is_empty() {
            return cc;
        }
    }
    if target.contains("musl") {
        "musl-gcc".to_string()
    } else {
        "cc".to_string()
    }
}

fn target_ar(target: &str) -> String {
    let key = format!("AR_{}", target.replace('-', "_"));
    if let Ok(ar) = env::var(&key) {
        if !ar.trim().is_empty() {
            return ar;
        }
    }
    if let Ok(ar) = env::var("AR") {
        if !ar.trim().is_empty() {
            return ar;
        }
    }
    "ar".to_string()
}

fn main() {
    println!("cargo:rerun-if-changed=src/mbedtls_shim.c");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../../internal/web/dist/index.html");
    println!("cargo:rerun-if-changed=../../../internal/web/dist/favicon.svg");
    println!("cargo:rerun-if-env-changed=SAWT_MBEDTLS_STATIC_DIR");
    println!("cargo:rerun-if-env-changed=CC");
    println!("cargo:rerun-if-env-changed=AR");

    let target = env::var("TARGET").unwrap_or_default();
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    let obj = format!("{out_dir}/mbedtls_shim.o");
    let lib = format!("{out_dir}/libsawt_mbed_shim.a");
    let cc = target_c_compiler(&target);
    let ar = target_ar(&target);

    // Optional static mbedTLS install directory (contains include/ and
    // lib/ or lib64/) for self-contained musl builds. When unset, keep the
    // host dynamic system mbedTLS (3.6.8 from the distro) used by dev/tests.
    let static_dir = env::var("SAWT_MBEDTLS_STATIC_DIR")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let static_lib_dir = static_dir.as_ref().map(|dir| {
        let root = PathBuf::from(dir);
        let lib64 = root.join("lib64");
        if lib64.is_dir() {
            lib64
        } else {
            root.join("lib")
        }
    });

    let mut cmd = Command::new(&cc);
    cmd.args([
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
    ]);
    if let Some(dir) = &static_dir {
        cmd.arg(format!("-I{}/include", Path::new(dir).display()));
    }
    let status = cmd.status().expect("spawn C compiler for mbedtls_shim.c");
    assert!(status.success(), "C shim compile failed");
    let status = Command::new(&ar)
        .args(["rcs", &lib, &obj])
        .status()
        .expect("spawn ar for mbedtls shim");
    assert!(status.success(), "C shim archive failed");

    println!("cargo:rustc-link-search=native={out_dir}");
    println!("cargo:rustc-link-lib=static=sawt_mbed_shim");
    if let Some(lib_dir) = static_lib_dir {
        println!(
            "cargo:rustc-link-search=native={}",
            lib_dir.to_string_lossy()
        );
        // mbedTLS 3.6.8 (Apache-2.0 OR GPL-2.0-or-later), built with musl-gcc.
        println!("cargo:rustc-link-lib=static=mbedtls");
        println!("cargo:rustc-link-lib=static=mbedx509");
        println!("cargo:rustc-link-lib=static=mbedcrypto");
        println!("cargo:rustc-link-lib=static=everest");
        println!("cargo:rustc-link-lib=static=p256m");
    } else {
        // System mbedTLS 3.6.8 (Apache-2.0 OR GPL-2.0-or-later).
        println!("cargo:rustc-link-lib=mbedtls");
        println!("cargo:rustc-link-lib=mbedx509");
        println!("cargo:rustc-link-lib=mbedcrypto");
    }
}
