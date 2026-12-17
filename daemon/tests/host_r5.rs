#![cfg(unix)]
mod common;

use common::TempDir;
use sawt_rust::adb;
use sawt_rust::api::{Server, ServerHandle};
use sawt_rust::config::Config;
use sawt_rust::daemon::{Daemon, DaemonOptions};
use sawt_rust::host;
use sawt_rust::json::{self, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn free_local_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

fn write_fake(dir: &Path, name: &str, body: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

struct Resp {
    status: u16,
    body: Vec<u8>,
}

impl Resp {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}

fn http_request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Resp {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(8)))
        .unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if let Some(b) = body {
        stream.write_all(b).unwrap();
    }
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let pos = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header end");
    let head = String::from_utf8_lossy(&raw[..pos]).to_string();
    let status: u16 = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    Resp {
        status,
        body: raw[pos + 4..].to_vec(),
    }
}

fn start_server() -> (Daemon, ServerHandle, u16) {
    let mut cfg = Config::new_default();
    cfg.daemon.auto_connect = false;
    cfg.daemon.reconnect = false;
    cfg.daemon.launch_app = false;
    cfg.daemon.web_addr = "127.0.0.1:1".to_string();
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: false,
            source: None,
            mdns_hint: Some(String::new()),
        },
    );
    let server = Server::new(d.clone(), "host-r5-secret-token-0123456789");
    for _ in 0..8 {
        let port = free_local_port();
        if let Ok(handle) = server.start(&format!("127.0.0.1:{port}")) {
            return (d, handle, port);
        }
    }
    panic!("could not start API server");
}

fn set_env(home: &Path, path: &Path, os_release: &Path) {
    std::env::set_var("HOME", home);
    std::env::set_var("XDG_CONFIG_HOME", home.join("cfg"));
    std::env::set_var("XDG_RUNTIME_DIR", home.join("rt"));
    std::env::set_var("PATH", path);
    std::env::set_var("SAWT_OS_RELEASE_PATH", os_release);
    std::env::set_var("BROWSER", "");
    std::env::set_var("DISPLAY", "");
    std::env::set_var("WAYLAND_DISPLAY", "");
}

#[test]
fn api_host_endpoint_auth_distro_and_phone_states() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("host-r5-api");
    let home = tmp.path.join("home");
    let bin = tmp.path.join("bin");
    let empty_bin = tmp.path.join("empty-bin");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&empty_bin).unwrap();
    let os_release = tmp.path.join("os-release");
    fs::write(
        &os_release,
        "ID=fedora\nPRETTY_NAME=\"Fedora Linux 45 (Workstation)\"\n",
    )
    .unwrap();
    // Fake adb reports an unauthorized phone.
    write_fake(
        &bin,
        "adb",
        "#!/bin/sh\ncase \" $* \" in\n  *\" devices -l \"*) printf 'List of devices attached\\nSER1\\tunauthorized usb:1-1 transport_id:1\\n'; exit 0;;\nesac\nexit 0\n",
    );
    set_env(&home, &bin, &os_release);
    let (d, handle, port) = start_server();
    let token = "host-r5-secret-token-0123456789";
    let auth = format!("Bearer {token}");

    // Unauthenticated is rejected; no token is leaked.
    let unauth = http_request(port, "GET", "/api/host", &[], None);
    assert_eq!(unauth.status, 401);
    assert!(!unauth.text().contains(token));

    let r = http_request(port, "GET", "/api/host", &[("Authorization", &auth)], None);
    assert_eq!(r.status, 200);
    let text = r.text();
    assert!(!text.contains(token), "host payload must not leak token");
    let v = json::parse(text.trim()).unwrap();
    let distro = v.get("distro").unwrap();
    assert_eq!(distro.get("id").unwrap().as_str(), Some("fedora"));
    assert_eq!(distro.get("known").unwrap().as_bool(), Some(true));
    assert_eq!(
        v.get("install_command").unwrap().as_str(),
        Some(host::INSTALL_FEDORA)
    );
    let adb = v.get("adb").unwrap();
    assert_eq!(adb.get("state").unwrap().as_str(), Some("unauthorized"));
    assert_eq!(adb.get("unauthorized").unwrap().as_bool(), Some(true));
    assert_eq!(adb.get("missing").unwrap().as_bool(), Some(false));
    assert_eq!(adb.get("available").unwrap().as_bool(), Some(true));
    let audio = v.get("audio").unwrap();
    assert_eq!(audio.get("pactl").unwrap().as_bool(), Some(false));
    assert!(audio
        .get("detail")
        .unwrap()
        .as_str()
        .unwrap()
        .contains("pactl not found"));
    let docs = v.get("docs_url").unwrap().as_str().unwrap();
    assert!(docs.starts_with("https://"));
    let note = v.get("closing_page_note").unwrap();
    assert!(note
        .get("ar")
        .unwrap()
        .as_str()
        .unwrap()
        .contains("لاقط الصوت"));
    assert!(note
        .get("en")
        .unwrap()
        .as_str()
        .unwrap()
        .contains("does not stop"));

    // POST is not allowed.
    let post = http_request(
        port,
        "POST",
        "/api/host",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(b"{}"),
    );
    assert_eq!(post.status, 405);

    // Missing adb -> actionable distro command.
    std::env::set_var("PATH", &empty_bin);
    let r = http_request(port, "GET", "/api/host", &[("Authorization", &auth)], None);
    assert_eq!(r.status, 200);
    let v = json::parse(r.text().trim()).unwrap();
    let adb = v.get("adb").unwrap();
    assert_eq!(adb.get("state").unwrap().as_str(), Some("missing"));
    assert_eq!(adb.get("missing").unwrap().as_bool(), Some(true));
    assert_eq!(adb.get("available").unwrap().as_bool(), Some(false));
    assert!(adb
        .get("detail")
        .unwrap()
        .as_str()
        .unwrap()
        .contains(host::INSTALL_FEDORA));

    // Unknown distro -> common commands + docs URL, no guessed command.
    fs::write(&os_release, "ID=gentoo\nPRETTY_NAME=\"Gentoo\"\n").unwrap();
    let r = http_request(port, "GET", "/api/host", &[("Authorization", &auth)], None);
    assert_eq!(r.status, 200);
    let v = json::parse(r.text().trim()).unwrap();
    assert_eq!(
        v.get("distro").unwrap().get("known").unwrap().as_bool(),
        Some(false)
    );
    assert_eq!(v.get("install_command").unwrap().as_str(), Some(""));
    let commands = match v.get("install_commands").unwrap() {
        Value::Object(map) => map,
        _ => panic!("install_commands object"),
    };
    for key in ["fedora", "debian", "arch", "opensuse", "alpine"] {
        assert!(commands.get(key).is_some(), "missing {key}");
    }
    assert!(!v.get("docs_url").unwrap().as_str().unwrap().is_empty());

    handle.stop();
    d.shutdown();
    for k in [
        "HOME",
        "XDG_CONFIG_HOME",
        "XDG_RUNTIME_DIR",
        "PATH",
        "SAWT_OS_RELEASE_PATH",
        "BROWSER",
        "DISPLAY",
        "WAYLAND_DISPLAY",
    ] {
        std::env::remove_var(k);
    }
}

#[test]
fn adb_calls_are_serialized_env_preserved_and_unauthorized_parsed() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("host-r5-adb");
    let bin = tmp.path.join("bin");
    let log = tmp.path.join("adb.log");
    let lock = tmp.path.join("adb.lock");
    let script = format!(
        r#"#!/bin/sh
if [ -d "{lock}" ]; then
  printf 'CONCURRENT %s\n' "$*" >> "{log}"
else
  mkdir "{lock}" 2>/dev/null && sleep 0.15 && rmdir "{lock}"
fi
printf 'ARGV %s\n' "$*" >> "{log}"
printf 'ENV HOME=%s ADB_VENDOR_KEYS=%s\n' "$HOME" "$ADB_VENDOR_KEYS" >> "{log}"
case " $* " in
  *" devices -l "*)
    printf 'List of devices attached\nSER1\tunauthorized usb:1-1 transport_id:1\n'
    ;;
esac
exit 0
"#,
        lock = lock.display(),
        log = log.display()
    );
    write_fake(&bin, "adb", &script);
    std::env::set_var("PATH", &bin);
    std::env::set_var("HOME", tmp.path.join("home"));
    std::env::set_var(
        "ADB_VENDOR_KEYS",
        tmp.path.join("vendor-keys").to_string_lossy().as_ref(),
    );

    let threads: Vec<_> = (0..4)
        .map(|_| {
            thread::spawn(|| {
                adb::Manager::new("")
                    .devices(Duration::from_secs(5), None)
                    .unwrap()
            })
        })
        .collect();
    for t in threads {
        let devices = t.join().unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].state, "unauthorized");
        assert_eq!(devices[0].serial, "SER1");
    }
    let log_text = fs::read_to_string(&log).unwrap();
    assert!(
        !log_text.contains("CONCURRENT"),
        "adb calls overlapped: {log_text}"
    );
    assert!(log_text.contains("ARGV devices -l"), "{log_text}");
    assert_eq!(log_text.matches("ARGV devices -l").count(), 4, "{log_text}");
    assert!(
        log_text.contains(&format!(
            "ENV HOME={} ADB_VENDOR_KEYS={}",
            tmp.path.join("home").display(),
            tmp.path.join("vendor-keys").display()
        )),
        "adb environment was not preserved: {log_text}"
    );

    // Stale-server recovery order is kill-server then start-server.
    let _ = fs::remove_file(&log);
    adb::restart_server().unwrap();
    let log_text = fs::read_to_string(&log).unwrap();
    let kill = log_text.find("ARGV kill-server").unwrap();
    let start = log_text.find("ARGV start-server").unwrap();
    assert!(kill < start, "{log_text}");

    // Unauthorized maps to an understandable state via host classification.
    let distro = host::distro_from_content("ID=fedora\n");
    let devices = adb::Manager::new("")
        .devices(Duration::from_secs(5), None)
        .unwrap();
    let phone = host::classify_phone(true, "/fake/adb", Ok(devices), true, &distro);
    assert_eq!(phone.state, "unauthorized");
    assert!(phone.unauthorized);
    assert!(phone.detail.contains("Always allow"));

    for k in ["PATH", "HOME", "ADB_VENDOR_KEYS"] {
        std::env::remove_var(k);
    }
    let _ = Arc::new(());
}
