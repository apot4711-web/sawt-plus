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
    } else if target.contains("windows-gnu") {
        if target.starts_with("aarch64") {
            "aarch64-w64-mingw32-gcc".to_string()
        } else {
            "x86_64-w64-mingw32-gcc".to_string()
        }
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
    if target.contains("windows-gnu") {
        if target.starts_with("aarch64") {
            "aarch64-w64-mingw32-ar".to_string()
        } else {
            "x86_64-w64-mingw32-ar".to_string()
        }
    } else {
        "ar".to_string()
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/mbedtls_shim.c");
    println!("cargo:rerun-if-changed=src/win_shim.c");
    println!("cargo:rerun-if-changed=src/win_setup.c");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../web/index.html");
    println!("cargo:rerun-if-changed=../web/favicon.svg");
    println!("cargo:rerun-if-env-changed=SAWT_MBEDTLS_STATIC_DIR");
    println!("cargo:rerun-if-env-changed=CC");
    println!("cargo:rerun-if-env-changed=AR");

    let target = env::var("TARGET").unwrap_or_default();
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    let obj = format!("{out_dir}/mbedtls_shim.o");
    let lib = format!("{out_dir}/libsawt_mbed_shim.a");
    let cc = target_c_compiler(&target);
    let ar = target_ar(&target);

    let windows_gnu = target.contains("windows-gnu");
    // Optional static mbedTLS install directory (contains include/ and
    // lib/ or lib64/) for self-contained musl/Windows builds. For Windows the
    // repo-local mingw build is used when the variable is unset; Linux keeps
    // the host dynamic system mbedTLS (3.6.8 from the distro) used by dev/tests.
    let mut static_dir = env::var("SAWT_MBEDTLS_STATIC_DIR")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    if static_dir.is_none() && windows_gnu {
        let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
        let local = manifest
            .join("..")
            .join(".toolchain")
            .join("mbedtls-mingw")
            .join("install");
        if local.join("include").is_dir()
            && (local.join("lib").is_dir() || local.join("lib64").is_dir())
        {
            static_dir = Some(local.to_string_lossy().into_owned());
        } else {
            panic!(
                "Windows build needs static mbedTLS: set SAWT_MBEDTLS_STATIC_DIR to a directory containing include/ and lib/ (for example {}/.toolchain/mbedtls-mingw/install) or build it with scripts/ (see .toolchain/mbedtls-mingw)",
                manifest.parent().map(|p| p.display().to_string()).unwrap_or_default()
            );
        }
    }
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

    if windows_gnu {
        let win_obj = format!("{out_dir}/win_shim.o");
        let win_lib = format!("{out_dir}/libsawt_win_shim.a");
        let mut win_cmd = Command::new(&cc);
        win_cmd.args([
            "-std=c11",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-fPIC",
            "-c",
            "src/win_shim.c",
            "-o",
            &win_obj,
        ]);
        let status = win_cmd.status().expect("spawn C compiler for win_shim.c");
        assert!(status.success(), "Windows WASAPI shim compile failed");
        let status = Command::new(&ar)
            .args(["rcs", &win_lib, &win_obj])
            .status()
            .expect("spawn ar for Windows WASAPI shim");
        assert!(status.success(), "Windows WASAPI shim archive failed");

        let setup_obj = format!("{out_dir}/win_setup.o");
        let setup_lib = format!("{out_dir}/libsawt_win_setup.a");
        let mut setup_cmd = Command::new(&cc);
        setup_cmd.args([
            "-std=c11",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-fPIC",
            "-c",
            "src/win_setup.c",
            "-o",
            &setup_obj,
        ]);
        let status = setup_cmd
            .status()
            .expect("spawn C compiler for win_setup.c");
        assert!(status.success(), "Windows setup shim compile failed");
        let status = Command::new(&ar)
            .args(["rcs", &setup_lib, &setup_obj])
            .status()
            .expect("spawn ar for Windows setup shim");
        assert!(status.success(), "Windows setup shim archive failed");
    }

    println!("cargo:rustc-link-search=native={out_dir}");
    println!("cargo:rustc-link-lib=static=sawt_mbed_shim");
    if windows_gnu {
        println!("cargo:rustc-link-lib=static=sawt_win_shim");
        println!("cargo:rustc-link-lib=static=sawt_win_setup");
    }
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
    if windows_gnu {
        for lib in [
            "ws2_32", "bcrypt", "shell32", "iphlpapi", "user32", "advapi32", "ole32", "oleaut32",
            "uuid", "winhttp", "urlmon", "wintrust", "crypt32",
        ] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}
