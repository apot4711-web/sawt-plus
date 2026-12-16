mod common;

use common::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::time::Duration;

#[test]
fn version_and_unknown_command() {
    let bin = env!("CARGO_BIN_EXE_sawt");
    let out = Command::new(bin).arg("version").output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "sawt 2.3.2\n");
    let out2 = Command::new(bin).arg("--version").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out2.stdout), "sawt 2.3.2\n");
    let bad = Command::new(bin).arg("pair").output().unwrap();
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn daemon_lock_log_token_and_sigterm_shutdown() {
    let tmp = TempDir::new("cli");
    let config_home = tmp.path.join("xdg-config");
    let config_dir = config_home.join("sawt-plus");
    fs::create_dir_all(&config_dir).unwrap();
    let runtime_home = tmp.path.join("xdg-runtime");
    fs::create_dir_all(&runtime_home).unwrap();
    let empty_bin = tmp.path.join("empty-bin");
    fs::create_dir_all(&empty_bin).unwrap();
    fs::write(
        config_dir.join("config.toml"),
        format!(
            "[audio]\n  source_name = \"sawt-plus-rust-test-cli\"\n[daemon]\n  web_addr = \"127.0.0.1:{}\"\n  auto_connect = false\n  auto_transport = \"auto\"\n  launch_app = false\n  reconnect = false\n",
            free_local_port()
        ),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_sawt");

    let mut child = Command::new(bin)
        .arg("daemon")
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_RUNTIME_DIR", &runtime_home)
        .env("PATH", &empty_bin)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let token_path = config_dir.join("api.token");
    let log_path = config_dir.join("daemon.log");
    assert!(
        wait_until(Duration::from_secs(4), || {
            token_path.exists() && log_path.exists()
        }),
        "daemon did not initialize files"
    );
    assert!(wait_until(Duration::from_secs(4), || {
        fs::read_to_string(&log_path)
            .map(|s| s.contains("sawt 2.3.2 started"))
            .unwrap_or(false)
    }));
    let token = fs::read_to_string(&token_path).unwrap();
    assert!(token.trim().len() >= 32);
    let token_mode = fs::metadata(&token_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(token_mode, 0o600);
    let log_mode = fs::metadata(&log_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(log_mode, 0o600);
    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains("INFO  sawt 2.3.2 started"), "log: {log:?}");
    let lock_path = config_dir.join("daemon.lock");
    assert!(lock_path.exists());
    assert_eq!(
        fs::read_to_string(&lock_path).unwrap().trim(),
        child.id().to_string()
    );

    // Second daemon on the same config dir must fail with Go's exact message.
    let second = Command::new(bin)
        .arg("daemon")
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_RUNTIME_DIR", &runtime_home)
        .env("PATH", &empty_bin)
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&second.stderr).contains("another sawt daemon is already running"),
        "stderr: {:?}",
        String::from_utf8_lossy(&second.stderr)
    );

    // SIGTERM triggers graceful shutdown with exit code 0 and lock release.
    signal_term(child.id());
    let status = wait_until(Duration::from_secs(4), || {
        child.try_wait().ok().flatten().is_some()
    });
    assert!(status, "daemon did not exit after SIGTERM");
    let exit = child.wait().unwrap();
    assert_eq!(exit.code(), Some(0));

    // Config remains loaded with our source name (saved defaults preserved
    // auto_connect=false).
    std::env::set_var("XDG_CONFIG_HOME", &config_home);
    let cfg = sawt_rust::config::load().unwrap();
    assert_eq!(cfg.audio.source_name, "sawt-plus-rust-test-cli");
    assert!(!cfg.daemon.auto_connect);
    let lock = sawt_rust::config::acquire_daemon_lock().unwrap();
    lock.close().unwrap();
    std::env::remove_var("XDG_CONFIG_HOME");
    let _ = tmp;
}
