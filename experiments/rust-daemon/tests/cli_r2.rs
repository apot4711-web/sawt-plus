mod common;

use common::*;
use sawt_rust::api::Server;
use sawt_rust::client::Client;
use sawt_rust::config::Config;
use sawt_rust::daemon::{Daemon, DaemonOptions};
use sawt_rust::json::parse;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_sawt")
}

struct TestEnv {
    tmp: TempDir,
    cfg_home: PathBuf,
    home: PathBuf,
    rt: PathBuf,
    bin_dir: PathBuf,
}

impl TestEnv {
    fn new(tag: &str) -> Self {
        let tmp = TempDir::new(tag);
        let cfg_home = tmp.path.join("cfg");
        let home = tmp.path.join("home");
        let rt = tmp.path.join("rt");
        let bin_dir = tmp.path.join("bin");
        for d in [&cfg_home, &home, &rt, &bin_dir] {
            fs::create_dir_all(d).unwrap();
        }
        Self {
            tmp,
            cfg_home,
            home,
            rt,
            bin_dir,
        }
    }

    fn config_dir(&self) -> PathBuf {
        self.cfg_home.join("sawt-plus")
    }

    fn write_config(&self, web_addr: &str, source_name: &str, token: Option<&str>) {
        let dir = self.config_dir();
        fs::create_dir_all(&dir).unwrap();
        let body = format!(
            "[audio]\n  source_name = \"{source_name}\"\n  description = \"Sawt+ Test\"\n[daemon]\n  web_addr = \"{web_addr}\"\n  auto_connect = false\n  auto_transport = \"auto\"\n  launch_app = false\n  reconnect = false\n[ui]\n  theme = \"auto\"\n"
        );
        fs::write(dir.join("config.toml"), body).unwrap();
        if let Some(token) = token {
            fs::write(dir.join("api.token"), format!("{token}\n")).unwrap();
        }
    }

    fn write_fake(&self, name: &str, body: &str) -> PathBuf {
        let path = self.bin_dir.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn cli(&self, args: &[&str], extra: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(bin());
        cmd.args(args)
            .env_clear()
            .env("PATH", &self.bin_dir)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.cfg_home)
            .env("XDG_RUNTIME_DIR", &self.rt)
            .env("TZ", "UTC")
            .env("SAWT_NO_AUTOSTART", "1");
        for (k, v) in extra {
            cmd.env(k, v);
        }
        cmd.output().expect("run sawt")
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

struct FakeApi {
    port: u16,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    requests: Arc<Mutex<Vec<(String, String, String)>>>,
}

type Responder = dyn Fn(&str, &str, &str) -> (u16, String) + Send + Sync;

impl FakeApi {
    fn start<F>(responder: F) -> Self
    where
        F: Fn(&str, &str, &str) -> (u16, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = Arc::clone(&stop);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let requests2 = Arc::clone(&requests);
        let responder: Arc<Responder> = Arc::new(responder);
        let join = thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 2048];
                        // Read headers.
                        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            match stream.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                                Err(_) => break,
                            }
                        }
                        let pos = match buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            Some(p) => p + 4,
                            None => continue,
                        };
                        let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                        let mut lines = head.split("\r\n");
                        let first = lines.next().unwrap_or("");
                        let mut parts = first.split_whitespace();
                        let method = parts.next().unwrap_or("").to_string();
                        let path = parts.next().unwrap_or("").to_string();
                        let mut content_len = 0usize;
                        for line in lines {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.eq_ignore_ascii_case("content-length") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                        let mut body = buf[pos..].to_vec();
                        while body.len() < content_len {
                            match stream.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) => body.extend_from_slice(&tmp[..n]),
                                Err(_) => break,
                            }
                        }
                        let body_text = String::from_utf8_lossy(&body).to_string();
                        let (status, resp_body) = responder(&method, &path, &body_text);
                        requests2
                            .lock()
                            .unwrap()
                            .push((method.clone(), path.clone(), body_text));
                        let reason = match status {
                            200 => "OK",
                            202 => "Accepted",
                            400 => "Bad Request",
                            401 => "Unauthorized",
                            _ => "Status",
                        };
                        let resp = format!(
                            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                            resp_body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            stop,
            join: Some(join),
            requests,
        }
    }

    fn addr(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }
}

impl Drop for FakeApi {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

#[test]
fn cli_help_version_exit_codes_and_stopped_status() {
    let env = TestEnv::new("cli-basic");
    let noargs = env.cli(&[], &[]);
    assert_eq!(code(&noargs), 0);
    let help_text = stdout(&noargs);
    assert!(
        help_text.starts_with("Sawt+ - use an Android device as a wireless microphone\n\nUsage:\n")
    );
    assert!(help_text.contains(
        "  audio [list]        List host audio devices (Windows: VB-CABLE \"CABLE Input\")\n"
    ));
    assert!(
        help_text.contains("  SAWT_NO_AUTOSTART         set to 1 to require an explicit daemon\n")
    );
    let help = env.cli(&["help"], &[]);
    assert_eq!(code(&help), 0);
    assert_eq!(stdout(&help), help_text);
    let h = env.cli(&["-h"], &[]);
    assert_eq!(stdout(&h), help_text);

    for flag in ["version", "--version", "-v"] {
        let o = env.cli(&[flag], &[]);
        assert_eq!(code(&o), 0);
        assert_eq!(stdout(&o), "sawt 2.3.2\n");
    }

    let unknown = env.cli(&["nope"], &[]);
    assert_eq!(code(&unknown), 2);
    assert!(stderr(&unknown).starts_with("unknown command \"nope\"\n\n"));
    assert_eq!(stdout(&unknown), help_text);

    let pair = env.cli(&["pair"], &[]);
    assert_eq!(code(&pair), 2);
    assert_eq!(
        stderr(&pair),
        "usage: sawt pair HOST:PORT CODE\n   or: sawt pair 'sawtplus://pair?host=...&port=...&code=...'\n"
    );
    let bad_uri = env.cli(&["pair", "https://example.com/pair?host=x&code=1"], &[]);
    assert_eq!(code(&bad_uri), 2);
    assert!(stderr(&bad_uri).contains("usage: sawt pair HOST:PORT CODE"));
    let bad_scheme_uri = env.cli(&["pair", "sawtplus://other?host=x&code=1"], &[]);
    assert_eq!(code(&bad_scheme_uri), 2);
    assert!(stderr(&bad_scheme_uri).contains("unsupported pairing URI"));
    let missing = env.cli(&["pair", "sawtplus://pair?host=x"], &[]);
    assert_eq!(code(&missing), 2);
    assert!(stderr(&missing).contains("pairing URI is missing host or code"));
    let malformed_uri = env.cli(&["pair", "sawtplus://pair?host=%E9&code=%"], &[]);
    assert_eq!(code(&malformed_uri), 1);
    assert!(stderr(&malformed_uri).contains("daemon is not running"));

    let gain = env.cli(&["gain"], &[]);
    assert_eq!(code(&gain), 2);
    assert_eq!(stderr(&gain), "usage: sawt gain 1.5x\n");
    let bad_gain = env.cli(&["gain", "nope"], &[]);
    assert_eq!(code(&bad_gain), 2);
    assert!(stderr(&bad_gain).contains("invalid gain"));
    let autostart = env.cli(&["autostart", "wat"], &[]);
    assert_eq!(code(&autostart), 2);
    assert_eq!(
        stderr(&autostart),
        "usage: sawt autostart [on|off|status]\n"
    );
    let desktop = env.cli(&["desktop", "wat"], &[]);
    assert_eq!(code(&desktop), 2);
    assert!(stderr(&desktop).contains("unknown desktop action \"wat\""));
    let adb = env.cli(&["adb"], &[]);
    assert_eq!(code(&adb), 2);
    assert_eq!(
        stderr(&adb),
        "usage: sawt adb [devices|pair|connect|disconnect|run|install]\n"
    );
    let audio = env.cli(&["audio", "wat"], &[]);
    assert_eq!(code(&audio), 2);
    assert!(stderr(&audio).contains("unknown audio subcommand \"wat\""));
    assert!(stderr(&audio).contains("usage: sawt audio [list | device NAME]"));

    // status stopped: read-only, exit 1, exact human/JSON.
    let stopped = env.cli(&["status"], &[]);
    assert_eq!(code(&stopped), 1);
    assert_eq!(
        stdout(&stopped),
        "state:      stopped\ndaemon:     not running\nweb:        127.0.0.1:8787\nhint:       sawt daemon   (or: sawt status --start)\n"
    );
    let stopped_json = env.cli(&["status", "--json"], &[]);
    assert_eq!(code(&stopped_json), 1);
    assert_eq!(
        stdout(&stopped_json),
        "{\"state\":\"stopped\",\"daemon\":false}\n"
    );
    assert!(!env.config_dir().join("daemon.lock").exists());

    // Guard error when daemon absent and SAWT_NO_AUTOSTART=1.
    let logs = env.cli(&["logs"], &[]);
    assert_eq!(code(&logs), 1);
    assert!(stderr(&logs).contains("daemon is not running; start it with: sawt daemon"));

    // Invalid config error path.
    fs::create_dir_all(env.config_dir()).unwrap();
    fs::write(env.config_dir().join("config.toml"), "[audio\n bad").unwrap();
    let bad_cfg = env.cli(&["status"], &[]);
    assert_eq!(code(&bad_cfg), 1);
    assert!(stderr(&bad_cfg).contains("config"));
    fs::remove_file(env.config_dir().join("config.toml")).unwrap();
}

struct DaemonGuard {
    child: Option<Child>,
    pid: u32,
}

impl DaemonGuard {
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            signal_term(child.id());
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(20))
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
        }
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        self.stop();
        let _ = self.pid;
    }
}

fn spawn_daemon(env: &TestEnv, config_extra: &[(&str, &str)]) -> DaemonGuard {
    let mut cmd = Command::new(bin());
    cmd.arg("daemon")
        .env_clear()
        .env("PATH", &env.bin_dir)
        .env("HOME", &env.home)
        .env("XDG_CONFIG_HOME", &env.cfg_home)
        .env("XDG_RUNTIME_DIR", &env.rt)
        .env("TZ", "UTC")
        .env("SAWT_NO_AUTOSTART", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in config_extra {
        cmd.env(k, v);
    }
    let child = cmd.spawn().expect("spawn sawt daemon");
    let pid = child.id();
    DaemonGuard {
        child: Some(child),
        pid,
    }
}

fn wait_daemon_ready(
    env: &TestEnv,
    port: u16,
    token: &str,
    guard: &mut DaemonGuard,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    let client = Client::new(&format!("127.0.0.1:{port}"), token);
    while Instant::now() < deadline {
        if let Some(child) = guard.child.as_mut() {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return false;
            }
        }
        if env.config_dir().join("api.token").exists() && client.alive() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

fn pid_alive(pid: u32) -> bool {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    // Safe: signal 0 only probes for existence/permission.
    unsafe { kill(pid as i32, 0) == 0 }
}

struct PidGuard {
    pid: Option<u32>,
}

impl PidGuard {
    fn from_lock(env: &TestEnv) -> Self {
        let pid = fs::read_to_string(env.config_dir().join("daemon.lock"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        Self { pid }
    }
}

impl Drop for PidGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.pid.take() {
            if pid_alive(pid) {
                signal_term(pid);
                for _ in 0..40 {
                    if !pid_alive(pid) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                if pid_alive(pid) {
                    extern "C" {
                        fn kill(pid: i32, sig: i32) -> i32;
                    }
                    // Safe: SIGKILL cleanup for a test-spawned daemon.
                    unsafe {
                        kill(pid as i32, 9);
                    }
                }
            }
        }
    }
}

#[test]
fn auto_start_shutdown_status_gain_mute_logs_transport_launch() {
    let env = TestEnv::new("cli-daemon");
    let token = "cli-token-0123456789abcdef01234567";
    // Auto-start via logs (SAWT_NO_AUTOSTART unset). Retry with a new port if
    // another process grabbed the chosen port between allocation and bind.
    let mut port = 0u16;
    let mut logs = None;
    for attempt in 0..4 {
        let candidate = free_local_port();
        env.write_config(
            &format!("127.0.0.1:{candidate}"),
            "sawt-plus-cli-test",
            Some(token),
        );
        let _ = fs::remove_file(env.config_dir().join("daemon.log"));
        let out = env.cli(&["logs"], &[("SAWT_NO_AUTOSTART", "")]);
        if code(&out) == 0 {
            port = candidate;
            logs = Some(out);
            break;
        }
        let log = fs::read_to_string(env.config_dir().join("daemon.log")).unwrap_or_default();
        if attempt == 3 || !log.contains("http interface") {
            port = candidate;
            logs = Some(out);
            break;
        }
    }
    let port = port;
    let logs = logs.unwrap();
    // Empty SAWT_NO_AUTOSTART is not "1", so ensureDaemon auto-starts.
    assert_eq!(code(&logs), 0, "stderr={}", stderr(&logs));
    assert!(
        stdout(&logs).contains("INFO  sawt 2.3.2 started"),
        "{}",
        stdout(&logs)
    );
    let _ = port;
    let mut daemon_guard = PidGuard::from_lock(&env);
    assert!(
        daemon_guard.pid.is_some(),
        "auto-started daemon lock missing pid"
    );
    let token_mode = fs::metadata(env.config_dir().join("api.token"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(token_mode, 0o600);
    let log_mode = fs::metadata(env.config_dir().join("daemon.log"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(log_mode, 0o600);
    let log_text = fs::read_to_string(env.config_dir().join("daemon.log")).unwrap();
    assert!(log_text.contains("sawt 2.3.2 started"), "{log_text}");

    // Read-only status live + JSON pretty.
    let st = env.cli(&["status", "--json"], &[]);
    assert_eq!(code(&st), 0, "{}", stderr(&st));
    let parsed = parse(stdout(&st).trim()).unwrap();
    assert_eq!(parsed.get("state").unwrap().as_str(), Some("idle"));
    assert_eq!(
        parsed.get("source").unwrap().as_str(),
        Some("sawt-plus-cli-test")
    );
    assert!(
        stdout(&st).starts_with("{\n  \"state\": \"idle\","),
        "{}",
        stdout(&st)
    );
    let st_h = env.cli(&["status"], &[]);
    assert_eq!(code(&st_h), 0);
    assert!(stdout(&st_h).contains("source:     sawt-plus-cli-test"));
    assert!(stdout(&st_h).contains("queue:      depth 0/0, max 0, dropped 0, oldest -, newest -"));

    let gain = env.cli(&["gain", "1.5x"], &[]);
    assert_eq!(code(&gain), 0);
    assert_eq!(stdout(&gain), "gain set to 1.50x\n");
    let st = env.cli(&["status"], &[]);
    assert!(stdout(&st).contains("input:      gain 1.50x, mute off"));

    let mute = env.cli(&["mute"], &[]);
    assert_eq!(code(&mute), 0);
    assert_eq!(stdout(&mute), "muted\n");
    let st = env.cli(&["status"], &[]);
    assert!(stdout(&st).contains("input:      gain 1.50x, mute on"));
    let mute = env.cli(&["mute", "off"], &[]);
    assert_eq!(stdout(&mute), "unmuted\n");
    let mute_bad = env.cli(&["mute", "wat"], &[]);
    assert_eq!(code(&mute_bad), 2);
    assert_eq!(stderr(&mute_bad), "usage: sawt mute [on|off|toggle]\n");

    let auto = env.cli(&["autotransport", "usb"], &[]);
    assert_eq!(code(&auto), 0, "{}", stderr(&auto));
    assert_eq!(stdout(&auto), "auto transport set to usb\n");
    let auto = env.cli(&["autotransport"], &[]);
    assert_eq!(stdout(&auto), "usb\n");
    let auto_bad = env.cli(&["autotransport", "bogus"], &[]);
    assert_eq!(code(&auto_bad), 2);
    assert_eq!(
        stderr(&auto_bad),
        "usage: sawt autotransport [auto|usb|wifi]\n"
    );

    let launch = env.cli(&["autolaunch", "off"], &[]);
    assert_eq!(code(&launch), 0);
    assert_eq!(stdout(&launch), "USB auto-launch disabled\n");
    let launch = env.cli(&["autolaunch"], &[]);
    assert_eq!(stdout(&launch), "off\n");
    let launch_bad = env.cli(&["autolaunch", "wat"], &[]);
    assert_eq!(code(&launch_bad), 2);
    assert_eq!(stderr(&launch_bad), "usage: sawt autolaunch [on|off]\n");

    let logs_json = env.cli(&["logs", "--json"], &[]);
    assert_eq!(code(&logs_json), 0);
    let parsed_logs = parse(stdout(&logs_json).trim()).unwrap();
    match parsed_logs {
        sawt_rust::json::Value::Array(items) => assert!(!items.is_empty()),
        _ => panic!("logs json not array"),
    }
    let logs_limited = env.cli(&["logs", "-n", "2"], &[]);
    let logs_limited_text = stdout(&logs_limited);
    let lines: Vec<&str> = logs_limited_text.lines().collect();
    assert!(lines.len() <= 2 && !lines.is_empty());

    // Shutdown stops daemon with exit 0.
    let shut = env.cli(&["shutdown"], &[]);
    assert_eq!(code(&shut), 0, "{}", stderr(&shut));
    assert_eq!(stdout(&shut), "daemon stopped\n");
    let pid = daemon_guard.pid.unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        code(&env.cli(&["status", "--json"], &[])) == 1
    }));
    assert!(
        wait_until(Duration::from_secs(3), || !pid_alive(pid)),
        "auto-started daemon pid {pid} did not exit after shutdown"
    );
    daemon_guard.pid = None;
    let again = env.cli(&["shutdown"], &[]);
    assert_eq!(code(&again), 0);
    assert_eq!(stdout(&again), "daemon is not running\n");
}

#[test]
fn browser_cli_override_quotes_fallback_and_display_errors() {
    let env = TestEnv::new("cli-browser");
    let token = "browser-token-0123456789abcdef012";
    let api = FakeApi::start(|_, _, _| (200, "{}\n".to_string()));
    env.write_config(&api.addr(), "sawt-plus-browser", Some(token));
    let url = format!("http://{}/?token={}", api.addr(), token);

    let log_file = env.tmp.path.join("open.log");
    let opener_dir = env.tmp.path.join("my tools");
    fs::create_dir_all(&opener_dir).unwrap();
    let opener = opener_dir.join("fake opener");
    fs::write(
        &opener,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$OPEN_LOG\"\n",
    )
    .unwrap();
    fs::set_permissions(&opener, fs::Permissions::from_mode(0o755)).unwrap();
    let broker = format!("\"{}\" --flag %s", opener.to_string_lossy());
    let log_s = log_file.to_string_lossy().into_owned();
    let out = env.cli(
        &["web"],
        &[
            ("DISPLAY", ":0"),
            ("BROWSER", broker.as_str()),
            ("OPEN_LOG", log_s.as_str()),
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(stdout(&out), "");
    assert_eq!(stderr(&out), "");
    let logged = fs::read_to_string(&log_file).unwrap();
    assert_eq!(logged.trim(), format!("--flag {url}"));

    // $BROWSER missing entry is a hard override failure and prints URL.
    let out = env.cli(
        &["web"],
        &[("DISPLAY", ":0"), ("BROWSER", "definitely-missing-browser")],
    );
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), format!("{url}\n"));
    assert!(stderr(&out)
        .contains("could not open a browser: $BROWSER is set but none of its entries were found"));

    // Existing but failing $BROWSER entry.
    env.write_fake("false", "#!/bin/sh\nexit 1\n");
    let out = env.cli(&["web"], &[("DISPLAY", ":0"), ("BROWSER", "false")]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), format!("{url}\n"));
    assert!(stderr(&out).contains(
        "could not open a browser: $BROWSER is set but none of its entries opened the URL (tried false)"
    ));

    // No display environment.
    let out = env.cli(
        &["web"],
        &[
            ("DISPLAY", ""),
            ("WAYLAND_DISPLAY", ""),
            ("BROWSER", "false"),
        ],
    );
    assert_eq!(code(&out), 0);
    assert!(stderr(&out).contains("no graphical session: DISPLAY and WAYLAND_DISPLAY are unset"));

    // Fallback chain: xdg-open fails, kde-open5 succeeds.
    env.write_fake("xdg-open", "#!/bin/sh\nexit 1\n");
    let kde_log = env.tmp.path.join("kde.log");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\n",
        kde_log.display()
    );
    env.write_fake("kde-open5", &script);
    let out = env.cli(&["web"], &[("DISPLAY", ":0"), ("OPEN_LOG", log_s.as_str())]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(stdout(&out), "");
    assert!(fs::read_to_string(&kde_log).unwrap().contains(&url));

    // All fallbacks fail.
    let env2 = TestEnv::new("cli-browser-fail");
    let token2 = "browser-token2-0123456789abcdef01";
    let api2 = FakeApi::start(|_, _, _| (200, "{}\n".to_string()));
    env2.write_config(&api2.addr(), "sawt-plus-browser", Some(token2));
    env2.write_fake("xdg-open", "#!/bin/sh\nexit 1\n");
    env2.write_fake("gio", "#!/bin/sh\nexit 1\n");
    let out = env2.cli(&["web"], &[("DISPLAY", ":0")]);
    assert_eq!(code(&out), 0);
    assert!(stderr(&out).contains(
        "could not open a browser: tried xdg-open, gio, but none of them opened the URL"
    ));
    assert!(stdout(&out).starts_with(&format!("http://{}/?token=", api2.addr())));

    // --no-open prints the URL without display/browser and does not open.
    let out = env.cli(
        &["web", "--no-open"],
        &[("DISPLAY", ""), ("WAYLAND_DISPLAY", "")],
    );
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), format!("{url}\n"));
    let _ = api;
    let _ = api2;
}

#[test]
fn doctor_json_and_human_checks_with_fake_tools_and_config_failure() {
    let env = TestEnv::new("cli-doctor");
    env.write_fake(
        "pactl",
        "#!/bin/sh\nif [ \"$1\" = \"info\" ]; then printf 'Server Name: PulseAudio (on PipeWire)\\n'; exit 0; fi\nexit 1\n",
    );
    env.write_fake("adb", "#!/bin/sh\nexit 0\n");
    env.write_fake("xdg-open", "#!/bin/sh\nexit 0\n");
    env.write_fake("systemctl", "#!/bin/sh\nexit 1\n");
    // Fake PATH has only our tools for deterministic detection.
    let extra = [
        ("XDG_SESSION_TYPE", "wayland"),
        ("XDG_CURRENT_DESKTOP", "KDE"),
        ("DISPLAY", ":0"),
    ];
    let out = env.cli(&["doctor", "--json"], &extra);
    assert_eq!(
        code(&out),
        0,
        "stderr={} stdout={}",
        stderr(&out),
        stdout(&out)
    );
    let v = parse(stdout(&out).trim()).unwrap();
    assert_eq!(v.get("version").unwrap().as_str(), Some("2.3.2"));
    assert_eq!(v.get("os").unwrap().as_str(), Some("linux"));
    assert!(matches!(
        v.get("arch").unwrap().as_str(),
        Some("amd64") | Some("arm64")
    ));
    assert_eq!(v.get("ok").unwrap().as_bool(), Some(true));
    let checks = match v.get("checks").unwrap() {
        sawt_rust::json::Value::Array(items) => items,
        _ => panic!("checks not array"),
    };
    let names: Vec<&str> = checks
        .iter()
        .map(|c| c.get("name").unwrap().as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "config",
            "audio",
            "daemon",
            "adb",
            "session",
            "browser",
            "autostart",
            "systemd",
            "runtime"
        ]
    );
    let by_name: HashMap<&str, &sawt_rust::json::Value> = checks
        .iter()
        .map(|c| (c.get("name").unwrap().as_str().unwrap(), c))
        .collect();
    assert_eq!(
        by_name["config"].get("status").unwrap().as_str(),
        Some("ok")
    );
    assert_eq!(
        by_name["config"].get("detail").unwrap().as_str(),
        Some(env.config_dir().to_string_lossy().as_ref())
    );
    assert_eq!(by_name["audio"].get("status").unwrap().as_str(), Some("ok"));
    assert_eq!(
        by_name["audio"].get("detail").unwrap().as_str(),
        Some("PipeWire/PulseAudio ready; source sawt-plus")
    );
    assert_eq!(
        by_name["daemon"].get("status").unwrap().as_str(),
        Some("warn")
    );
    assert_eq!(by_name["adb"].get("status").unwrap().as_str(), Some("ok"));
    assert!(by_name["adb"]
        .get("detail")
        .unwrap()
        .as_str()
        .unwrap()
        .ends_with("/adb"));
    assert_eq!(
        by_name["session"].get("status").unwrap().as_str(),
        Some("ok")
    );
    assert_eq!(
        by_name["session"].get("detail").unwrap().as_str(),
        Some("wayland · KDE")
    );
    assert_eq!(
        by_name["browser"].get("status").unwrap().as_str(),
        Some("ok")
    );
    assert_eq!(
        by_name["browser"].get("detail").unwrap().as_str(),
        Some("xdg-open")
    );
    assert_eq!(
        by_name["autostart"].get("status").unwrap().as_str(),
        Some("warn")
    );
    assert_eq!(
        by_name["autostart"].get("detail").unwrap().as_str(),
        Some("disabled · detected xdg")
    );
    assert_eq!(
        by_name["systemd"].get("status").unwrap().as_str(),
        Some("warn")
    );
    assert_eq!(
        by_name["runtime"].get("status").unwrap().as_str(),
        Some("ok")
    );
    assert_eq!(
        by_name["runtime"].get("detail").unwrap().as_str(),
        Some(env.rt.join("sawt-plus").to_string_lossy().as_ref())
    );
    // Doctor never starts daemon or writes a lock.
    assert!(!env.config_dir().join("daemon.lock").exists());

    let human = env.cli(&["doctor"], &extra);
    assert_eq!(code(&human), 0);
    let text = stdout(&human);
    assert!(text.starts_with(&format!(
        "sawt 2.3.2 (linux/{})\n\n",
        v.get("arch").unwrap().as_str().unwrap()
    )));
    assert!(text.contains("  [ok  ] audio   PipeWire/PulseAudio ready; source sawt-plus\n"));
    assert!(text.contains(
        "  [warn] systemd user manager not reachable; systemd autostart will not work\n"
    ));
    assert!(text.ends_with("\nno blocking problems\n"));

    // Invalid config -> fail check and exit 1.
    fs::create_dir_all(env.config_dir()).unwrap();
    fs::write(env.config_dir().join("config.toml"), "[audio\nbad").unwrap();
    let bad = env.cli(&["doctor", "--json"], &extra);
    assert_eq!(code(&bad), 1);
    let v = parse(stdout(&bad).trim()).unwrap();
    assert_eq!(v.get("ok").unwrap().as_bool(), Some(false));
    let checks = match v.get("checks").unwrap() {
        sawt_rust::json::Value::Array(items) => items,
        _ => panic!(),
    };
    assert_eq!(checks[0].get("name").unwrap().as_str(), Some("config"));
    assert_eq!(checks[0].get("status").unwrap().as_str(), Some("fail"));
    let bad_h = env.cli(&["doctor"], &extra);
    assert_eq!(code(&bad_h), 1);
    assert!(stdout(&bad_h).ends_with("\nsome checks failed\n"));
}

#[test]
fn autostart_cli_xdg_manual_mismatch_duplicate_and_layers() {
    let env = TestEnv::new("cli-autostart");
    let kde = [("XDG_CURRENT_DESKTOP", "KDE")];
    let out = env.cli(&["autostart", "status"], &kde);
    assert_eq!(code(&out), 0);
    assert_eq!(
        stdout(&out),
        format!(
            "disabled\ndetected: xdg — XDG autostart for KDE\npath: {}\n",
            env.cfg_home.join("autostart/sawt-plus.desktop").display()
        )
    );
    let out = env.cli(&["autostart", "on"], &kde);
    assert_eq!(code(&out), 0);
    let desktop_path = env.cfg_home.join("autostart/sawt-plus.desktop");
    assert_eq!(
        stdout(&out),
        format!("autostart enabled (xdg): {}\n", desktop_path.display())
    );
    let content = fs::read_to_string(&desktop_path).unwrap();
    let real_bin = fs::canonicalize(bin()).unwrap();
    assert!(content.contains("Name[ar]=صوت+"));
    assert!(content.contains("Comment[ar]=تشغيل خادم صوت+ عند بدء جلسة سطح المكتب"));
    assert!(content.contains(&format!("Exec=\"{}\" daemon", real_bin.to_string_lossy())));
    assert!(!content.contains("X-GNOME-Autostart-enabled"));
    let out = env.cli(&["autostart", "status"], &kde);
    assert!(stdout(&out).starts_with("enabled (xdg)\n"));
    // Outdated note.
    fs::write(&desktop_path, b"old").unwrap();
    let out = env.cli(&["autostart", "status"], &kde);
    assert!(stdout(&out).contains(
        "note: the entry points at an older binary; run `sawt autostart on` to refresh it"
    ));
    let out = env.cli(&["autostart", "on"], &kde);
    assert_eq!(code(&out), 0);
    let out = env.cli(&["autostart", "off"], &kde);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "autostart disabled\n");
    assert!(!desktop_path.exists());

    // Manual-only compositor.
    let hypr = [("XDG_CURRENT_DESKTOP", "Hyprland")];
    let out = env.cli(&["autostart", "status"], &hypr);
    assert_eq!(code(&out), 0);
    let text = stdout(&out);
    assert!(text.starts_with("disabled\ndetected: none — Hyprland does not read XDG autostart without a session manager\n"));
    assert!(text.contains("manual: add this line to your window manager startup:\n  exec-once = "));
    assert!(text.contains(" daemon\n"));
    let out = env.cli(&["autostart", "on"], &hypr);
    assert_eq!(code(&out), 0);
    assert!(stdout(&out).contains("no supported autostart mechanism detected: Hyprland does not read XDG autostart without a session manager\n"));
    assert!(stdout(&out).contains("add this line to your window manager startup:\n  exec-once = "));

    // Duplicate warning: xdg + systemd unit+wants with detected xdg.
    env.cli(&["autostart", "on"], &kde);
    let unit = env.cfg_home.join("systemd/user/sawt-plus.service");
    let wants = env
        .cfg_home
        .join("systemd/user/default.target.wants/sawt-plus.service");
    fs::create_dir_all(wants.parent().unwrap()).unwrap();
    fs::write(&unit, b"x").unwrap();
    std::os::unix::fs::symlink(&unit, &wants).unwrap();
    let out = env.cli(&["autostart", "status"], &kde);
    assert!(stdout(&out).contains(&format!(
        "warning: systemd is also enabled ({}); run `sawt autostart off` then `on`",
        unit.display()
    )));

    // Mismatch note: fake systemctl makes detected=systemd while xdg is enabled.
    let fake_bin = env.tmp.path.join("fake-systemd");
    fs::create_dir_all(&fake_bin).unwrap();
    let systemctl = fake_bin.join("systemctl");
    fs::write(
        &systemctl,
        r#"#!/bin/sh
if [ "$1" = "--user" ] && [ "$2" = "show-environment" ]; then exit 0; fi
if [ "$1" = "--user" ] && [ "$2" = "enable" ]; then
  unit="$XDG_CONFIG_HOME/systemd/user/sawt-plus.service"
  wants="$XDG_CONFIG_HOME/systemd/user/default.target.wants/sawt-plus.service"
  mkdir -p "$(dirname "$wants")"
  ln -sf "$unit" "$wants"
fi
exit 0
"#,
    )
    .unwrap();
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o755)).unwrap();
    let path_with_tools = format!("{}:/usr/bin:/bin", fake_bin.display());
    let sys_env = [
        ("XDG_CURRENT_DESKTOP", "KDE"),
        ("PATH", path_with_tools.as_str()),
    ];
    // xdg enabled from above plus fake systemd unit exists -> systemd preferred but xdg orphan;
    // remove systemd files first to get mismatch note with detected=systemd and layer=xdg.
    fs::remove_file(&unit).unwrap();
    fs::remove_file(&wants).unwrap();
    let out = env.cli(&["autostart", "status"], &sys_env);
    let text = stdout(&out);
    assert!(text.starts_with("enabled (xdg)\n"), "{text}");
    assert!(
        text.contains(
            "note: detected systemd but xdg is enabled; run `sawt autostart on` to switch"
        ),
        "{text}"
    );
    let out = env.cli(&["autostart", "on"], &sys_env);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).starts_with("autostart enabled (systemd): "));
    assert!(unit.exists() && wants.exists());
    assert!(!desktop_path.exists(), "switching layers removes xdg entry");
    let unit_text = fs::read_to_string(&unit).unwrap();
    assert!(unit_text.contains("ExecStart="));
    assert!(unit_text.contains("WantedBy=default.target"));
    let out = env.cli(&["autostart", "off"], &sys_env);
    assert_eq!(code(&out), 0);
    assert!(!unit.exists() && !wants.exists());

    // Dinit CLI layer with fake dinitctl and failing systemctl/rc-update shadows.
    let dinit_bin = env.tmp.path.join("fake-dinit");
    fs::create_dir_all(&dinit_bin).unwrap();
    env.write_fake("systemctl", "#!/bin/sh\nexit 1\n");
    let rc = dinit_bin.join("rc-update");
    let dc = dinit_bin.join("dinitctl");
    fs::write(&rc, "#!/bin/sh\nexit 1\n").unwrap();
    fs::write(
        &dc,
        r#"#!/bin/sh
if [ "$1" = "list" ]; then exit 0; fi
if [ "$1" = "enable" ]; then
  svc="$XDG_CONFIG_HOME/dinit.d/sawt-plus"
  boot="$XDG_CONFIG_HOME/dinit.d/boot.d/sawt-plus"
  mkdir -p "$(dirname "$boot")"
  ln -sf "$svc" "$boot"
fi
exit 0
"#,
    )
    .unwrap();
    fs::set_permissions(&rc, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&dc, fs::Permissions::from_mode(0o755)).unwrap();
    let dinit_bin_script = "#!/bin/sh\nexit 1\n";
    fs::write(dinit_bin.join("systemctl"), dinit_bin_script).unwrap();
    fs::set_permissions(
        dinit_bin.join("systemctl"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    fs::write(dinit_bin.join("rc-update"), "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(
        dinit_bin.join("rc-update"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    fs::write(dinit_bin.join("dinitctl"), fs::read(&dc).unwrap()).unwrap();
    fs::set_permissions(
        dinit_bin.join("dinitctl"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let dinit_path = format!("{}:/usr/bin:/bin", dinit_bin.display());
    let dinit_env = [
        ("XDG_CURRENT_DESKTOP", "KDE"),
        ("PATH", dinit_path.as_str()),
    ];
    let out = env.cli(&["autostart", "on"], &dinit_env);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).starts_with("autostart enabled (dinit): "),
        "{}",
        stdout(&out)
    );
    let svc = env.cfg_home.join("dinit.d/sawt-plus");
    let boot = env.cfg_home.join("dinit.d/boot.d/sawt-plus");
    assert!(svc.exists() && boot.exists());
    let svc_text = fs::read_to_string(&svc).unwrap();
    assert!(svc_text.contains("type = process"));
    assert!(svc_text.contains("restart = on-failure"));
    let out = env.cli(&["autostart", "off"], &dinit_env);
    assert_eq!(code(&out), 0);
    assert!(!svc.exists() && !boot.exists());
}

#[test]
fn desktop_cli_install_status_remove_and_arabic_render() {
    let env = TestEnv::new("cli-desktop");
    let extra = [
        (
            "XDG_DATA_HOME",
            env.tmp.path.join("data").to_string_lossy().into_owned(),
        ),
        (
            "SAWT_DESKTOP_DIR",
            env.tmp.path.join("Desktop").to_string_lossy().into_owned(),
        ),
        ("SAWT_NO_CACHE_REFRESH", "1".to_string()),
        ("XDG_CURRENT_DESKTOP", "KDE".to_string()),
    ];
    let extra_ref: Vec<(&str, &str)> = extra.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let out = env.cli(&["desktop", "status"], &extra_ref);
    assert_eq!(code(&out), 1);
    let text = stdout(&out);
    assert!(text.contains(&format!(
        "binary   {}",
        fs::canonicalize(bin()).unwrap().display()
    )));
    assert!(text.contains(&format!(
        "menu     {}",
        env.tmp.path.join("data/applications").display()
    )));
    assert!(text.contains(&format!(
        "desktop  {}",
        env.tmp.path.join("Desktop").display()
    )));
    assert!(text.contains("  missing   "));
    assert!(text.contains("  optional  sawt-plus.desktop  (desktop copy)\n"));
    assert!(text.ends_with(
        "Run `sawt desktop install` to fix this (add --desktop for the desktop copy).\n"
    ));

    let out = env.cli(&["desktop", "install"], &extra_ref);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.starts_with("Installed 1 desktop entry and 5 icon(s):\n"));
    assert!(text.contains("Tip: add --desktop to also place a launcher copy on the desktop."));
    assert!(text.contains("\nThe entry calls "));
    assert!(text.contains("\nRe-run this command after moving or replacing the binary.\n"));
    let app_entry = env.tmp.path.join("data/applications/sawt-plus.desktop");
    let content = fs::read_to_string(&app_entry).unwrap();
    assert!(content.contains("Name=Sawt+\n"));
    assert!(content.contains("Name[ar]=صوت+\n"));
    assert!(content.contains("Comment[ar]=فتح واجهة صوت+ (يشغّل الخادم إذا لم يكن يعمل)\n"));
    assert!(content.contains("Exec="));
    assert!(content.contains("\" web\n"));
    assert!(content.contains("Keywords[ar]=صوت+;هاتف;لاقط الصوت;\n"));
    assert!(!content.contains("ميكروفون"));
    assert!(content.contains("Actions=open;stop;doctor;\n"));
    assert!(content.contains("[Desktop Action open]\n"));
    assert!(content.contains("[Desktop Action stop]\n"));
    assert!(content.contains("[Desktop Action doctor]\n"));
    assert_eq!(
        fs::metadata(&app_entry).unwrap().permissions().mode() & 0o777,
        0o644
    );
    assert!(!env.tmp.path.join("Desktop/sawt-plus.desktop").exists());
    assert!(!env
        .tmp
        .path
        .join("data/applications/sawt-plus-start.desktop")
        .exists());
    assert!(!env
        .tmp
        .path
        .join("data/applications/sawt-plus-ui.desktop")
        .exists());
    for sz in [48, 64, 128, 256, 512] {
        let icon = env
            .tmp
            .path
            .join(format!("data/icons/hicolor/{sz}x{sz}/apps/sawt-plus.png"));
        assert!(icon.exists(), "missing {icon:?}");
        assert!(fs::metadata(&icon).unwrap().len() > 0);
    }
    let out = env.cli(&["desktop", "status"], &extra_ref);
    assert_eq!(code(&out), 0);
    assert!(stdout(&out).contains("  ok        "));
    assert!(stdout(&out).contains("  optional  sawt-plus.desktop  (desktop copy)\n"));
    assert!(!stdout(&out).contains("Run `sawt desktop install`"));

    let out = env.cli(&["desktop", "install", "--desktop"], &extra_ref);
    assert_eq!(code(&out), 0);
    assert!(stdout(&out).starts_with("Installed 2 desktop entry and 5 icon(s):\n"));
    assert!(!stdout(&out).contains("Tip:"));
    let desk_copy = env.tmp.path.join("Desktop/sawt-plus.desktop");
    assert_eq!(
        fs::metadata(&desk_copy).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(
        fs::read_to_string(&desk_copy).unwrap(),
        fs::read_to_string(&app_entry).unwrap()
    );

    let out = env.cli(&["desktop", "remove"], &extra_ref);
    assert_eq!(code(&out), 0);
    assert!(stdout(&out).starts_with("Removed 7 file(s):\n"));
    assert!(!app_entry.exists() && !desk_copy.exists());
    let out = env.cli(&["desktop", "remove"], &extra_ref);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "Nothing to remove.\n");

    // Unknown action returns 2 and prints exact message.
    let out = env.cli(&["desktop", "wat"], &extra_ref);
    assert_eq!(code(&out), 2);
    assert_eq!(
        stderr(&out),
        "unknown desktop action \"wat\" (use install, remove, or status)\n"
    );
}

#[test]
fn audio_cli_list_json_device_and_tone_test_with_fake_pactl() {
    let env = TestEnv::new("cli-audio");
    let pactl_log = env.tmp.path.join("pactl.log");
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = "info" ]; then printf 'Server Name: PulseAudio (on PipeWire 1.0)\n'; exit 0; fi
if [ "$1" = "list" ] && [ "$2" = "short" ] && [ "$3" = "sources" ]; then
  printf '0\tsawt-plus-audio\tsawtplus.ts\ts16le 1ch 48000Hz\trunning\n'
  printf '1\talsa_output.pci.analog-stereo\tPipeWire\ts32le 2ch 48000Hz\tsuspended\n'
  exit 0
fi
if [ "$1" = "list" ] && [ "$2" = "modules" ] && [ "$3" = "short" ]; then exit 0; fi
if [ "$1" = "list" ] && [ "$2" = "short" ] && [ "$3" = "modules" ]; then exit 0; fi
if [ "$1" = "load-module" ]; then printf '%s\n' "$*" >> "{}"; printf '4242\n'; exit 0; fi
if [ "$1" = "unload-module" ]; then printf 'unload %s\n' "$2" >> "{}"; exit 0; fi
exit 1
"#,
        pactl_log.display(),
        pactl_log.display()
    );
    env.write_fake("pactl", &script);
    env.write_config(
        &format!("127.0.0.1:{}", free_local_port()),
        "sawt-plus-audio",
        Some("audio-token-0123456789abcdef01234"),
    );

    let out = env.cli(&["audio", "list"], &[]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let expected = format!(
        "source:     sawt-plus-audio (created on demand)\n  * {:<46} running\n    {:<46} suspended\n",
        "sawt-plus-audio", "alsa_output.pci.analog-stereo"
    );
    assert_eq!(stdout(&out), expected);

    let out = env.cli(&["audio", "list", "--json"], &[]);
    assert_eq!(code(&out), 0);
    let v = parse(stdout(&out).trim()).unwrap();
    assert_eq!(v.get("device_match").unwrap().as_str(), Some("CABLE Input"));
    assert_eq!(v.get("source").unwrap().as_str(), Some("sawt-plus-audio"));
    assert_eq!(v.get("matched").unwrap().as_str(), Some("sawt-plus-audio"));
    let devices = match v.get("devices").unwrap() {
        sawt_rust::json::Value::Array(items) => items,
        _ => panic!("devices not array"),
    };
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0].get("id").unwrap().as_str(), Some("0"));
    assert_eq!(devices[0].get("active").unwrap().as_bool(), Some(true));
    assert!(devices[0].get("adapter").is_none());
    assert_eq!(devices[1].get("state").unwrap().as_str(), Some("suspended"));
    assert_eq!(devices[1].get("active").unwrap().as_bool(), Some(false));

    // Device match is saved when no daemon runs.
    let out = env.cli(&["audio", "device", "CABLE Input"], &[]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(
        stdout(&out),
        "device match: CABLE Input\ndevice_match is only used on Windows; Linux creates its own PipeWire/PulseAudio source.\n"
    );
    let saved = fs::read_to_string(env.config_dir().join("config.toml")).unwrap();
    assert!(saved.contains("device_match = \"CABLE Input\""), "{saved}");
    assert!(
        saved.contains("source_name = \"sawt-plus-audio\""),
        "{saved}"
    );
    let out = env.cli(&["audio", "device", "Custom \"Match\" Pal"], &[]);
    assert_eq!(code(&out), 0);
    let saved = fs::read_to_string(env.config_dir().join("config.toml")).unwrap();
    assert!(
        saved.contains("device_match = \"Custom \\\"Match\\\" Pal\""),
        "{saved}"
    );

    // Tone self-test with fake pactl creates FIFO, writes frames, cleans up.
    let out = env.cli(&["audio", "test", "-d", "1"], &[("FAKE_PACTL_LOG", "")]);
    assert_eq!(
        code(&out),
        0,
        "stderr={} stdout={}",
        stderr(&out),
        stdout(&out)
    );
    let text = stdout(&out);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "writing 1 s of 440 Hz to sawt-plus-audio");
    assert_eq!(
        lines[1],
        "select this device as the microphone in a recording app to verify it"
    );
    assert!(lines[2].starts_with("wrote "), "{text}");
    assert!(lines[2].contains(" bytes, "), "{text}");
    assert!(lines[2].ends_with(" frames dropped"), "{text}");
    let log = fs::read_to_string(&pactl_log).unwrap();
    assert!(
        log.contains("load-module module-pipe-source source_name=sawt-plus-audio"),
        "{log}"
    );
    assert!(log.contains("channels=1 format=s16le rate=48000"), "{log}");
    assert!(log.contains("unload 4242"), "{log}");
    assert!(!env.rt.join("sawt-plus/sawt-plus-audio.fifo").exists());

    // Refuses to run while daemon is alive.
    let api = FakeApi::start(|_, path, _| {
        if path == "/api/status" {
            (200, "{}\n".to_string())
        } else {
            (404, "{}\n".to_string())
        }
    });
    env.write_config(
        &api.addr(),
        "sawt-plus-audio",
        Some("audio-token-0123456789abcdef01234"),
    );
    let out = env.cli(&["audio", "test", "-d", "1"], &[]);
    assert_eq!(code(&out), 1);
    assert_eq!(
        stderr(&out),
        "the daemon is running; stop it first (sawt shutdown) so the test does not disturb a live stream\n"
    );
    let _ = api;
}

#[test]
fn adb_cli_devices_pair_connect_disconnect_install_and_run_with_fake_adb() {
    let env = TestEnv::new("cli-adb");
    let adb_log = env.tmp.path.join("adb.log");
    let script = format!(
        r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case " $* " in
  *" pair "*) if [ "$FAKE_PAIR_FAIL" = "1" ]; then printf 'Failed: wrong code\n'; exit 0; fi; printf 'Successfully paired to host:5555\n'; exit 0;;
  *" devices -l "*) printf 'List of devices attached\nSER1\tdevice model:Pixel product:x device:y transport_id:3\n'; exit 0;;
  *" connect "*) printf 'connected to host:5555\n'; exit 0;;
  *" disconnect "*) printf 'disconnected\n'; exit 0;;
  *" install "*) printf 'Success\n'; exit 0;;
  *" kill-server "*) exit 0;;
  *" start-server "*) exit 0;;
esac
exit 0
"#,
        adb_log.display()
    );
    env.write_fake("adb", &script);

    // No adb on PATH.
    let empty_env = TestEnv::new("cli-adb-none");
    empty_env.write_config("127.0.0.1:1", "sawt-plus-adb", None);
    let out = empty_env.cli(&["adb", "devices"], &[]);
    assert_eq!(code(&out), 1);
    assert!(stderr(&out).contains("adb not found;"));
    assert!(stderr(&out).contains("install adb"));

    env.write_config(
        &format!("127.0.0.1:{}", free_local_port()),
        "sawt-plus-adb",
        None,
    );
    let out = env.cli(&["adb", "devices"], &[]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(
        stdout(&out),
        format!("{:<24} {:<12} {}\n", "SER1", "device", "Pixel")
    );
    let out = env.cli(&["adb", "pair", "host:5555", "123456"], &[]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "paired successfully\n");
    let out = env.cli(
        &["adb", "pair", "host:5555", "000000"],
        &[("FAKE_PAIR_FAIL", "1")],
    );
    assert_eq!(code(&out), 1);
    assert!(stderr(&out).contains("Failed: wrong code"));
    let out = env.cli(&["adb", "pair", "host:5555"], &[]);
    assert_eq!(code(&out), 2);
    assert_eq!(stderr(&out), "usage: sawt adb pair HOST:PORT CODE\n");
    let out = env.cli(&["adb", "connect", "host:5555"], &[]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "connected\n");
    let out = env.cli(&["adb", "connect"], &[]);
    assert_eq!(code(&out), 2);
    assert_eq!(stderr(&out), "usage: sawt adb connect HOST:PORT\n");
    let out = env.cli(&["adb", "disconnect", "host:5555"], &[]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "");
    let out = env.cli(&["adb", "install", "/tmp/app.apk", "-s", "SER1"], &[]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "installed\n");
    let out = env.cli(&["adb", "install"], &[]);
    assert_eq!(code(&out), 2);
    assert_eq!(stderr(&out), "usage: sawt adb install path/to/app.apk\n");
    let out = env.cli(&["adb", "wat"], &[]);
    assert_eq!(code(&out), 2);
    assert_eq!(stderr(&out), "unknown adb command \"wat\"\n");
    let log = fs::read_to_string(&adb_log).unwrap();
    assert!(log.contains("devices -l"));
    assert!(log.contains("pair host:5555 123456"));
    assert!(log.contains("connect host:5555"));
    assert!(log.contains("disconnect host:5555"));
    assert!(log.contains("-s SER1 install -r -t -g /tmp/app.apk"));

    // adb run against fake API status streaming.
    let api = FakeApi::start(|method, path, _body| {
        match (method, path) {
        ("GET", "/api/status") => (
            200,
            "{\"state\":\"streaming\",\"device\":\"ADB SER1\",\"address\":\"adb:SER1\",\"transport\":\"adb\",\"source\":\"sawt-plus\",\"rate\":48000,\"channels\":1,\"frame_ms\":20,\"gain\":1,\"mute\":false}\n".to_string(),
        ),
        ("POST", "/api/connect") => (202, "{\"ok\":true}\n".to_string()),
        _ => (404, "{\"error\":\"not found\"}\n".to_string()),
    }
    });
    env.write_config(
        &api.addr(),
        "sawt-plus-adb",
        Some("adb-token-0123456789abcdef01234"),
    );
    let out = env.cli(&["adb", "run", "-s", "SER1"], &[]);
    assert_eq!(
        code(&out),
        0,
        "stderr={} stdout={}",
        stderr(&out),
        stdout(&out)
    );
    assert!(stdout(&out).contains("streaming started over ADB\n"));
    assert!(stdout(&out).contains("state:      streaming\n"));
    let requests = api.requests.lock().unwrap().clone();
    let connect = requests
        .iter()
        .find(|(m, p, _)| m == "POST" && p == "/api/connect")
        .expect("connect request");
    assert!(
        connect.2.contains("\"target\":\"adb:SER1\""),
        "{:?}",
        connect
    );
    // ANDROID_SERIAL fallback.
    let out = env.cli(&["adb", "run"], &[("ANDROID_SERIAL", "SER2")]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let requests = api.requests.lock().unwrap().clone();
    assert!(requests
        .iter()
        .any(|(m, p, b)| m == "POST" && p == "/api/connect" && b.contains("adb:SER2")));
    let _ = api;
}

#[test]
fn e2e_mock_phone_cli_flow_and_web_token_exchange() {
    let env = TestEnv::new("cli-e2e");
    let source_name = format!("sawt-plus-e2e-{}", std::process::id());
    let token = "e2e-token-0123456789abcdef0123456";
    env.write_config("127.0.0.1:1", &source_name, Some(token));
    let mock_cfg_dir = env.tmp.path.join("mockcfg");
    fs::create_dir_all(&mock_cfg_dir).unwrap();
    // Fake pactl in PATH (isolated from the host PipeWire session).
    let pactl_log = env.tmp.path.join("pactl.log");
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = "info" ]; then printf 'Server Name: PulseAudio (on PipeWire 1.0)\n'; exit 0; fi
if [ "$1" = "list" ] && [ "$2" = "short" ] && [ "$3" = "sources" ]; then
  printf '0\t{source_name}\tsawtplus.ts\ts16le 1ch 48000Hz\trunning\n'
  exit 0
fi
if [ "$1" = "list" ] && [ "$2" = "modules" ] && [ "$3" = "short" ]; then exit 0; fi
if [ "$1" = "load-module" ]; then printf '%s\n' "$*" >> "{}"; printf '5252\n'; exit 0; fi
if [ "$1" = "unload-module" ]; then printf 'unload %s\n' "$2" >> "{}"; exit 0; fi
exit 1
"#,
        pactl_log.display(),
        pactl_log.display()
    );
    env.write_fake("pactl", &script);

    let (cert, key, fp) = generate_cert(&env.tmp.path);
    let phone = start_mock_phone(
        &env.tmp.path,
        &cert,
        &key,
        "pair_then_stream",
        &[
            "--expected-code",
            "123456",
            "--expected-token",
            "tok-from-phone",
            "--name",
            "E2E Phone",
            "--id",
            "e2e",
            "--advertised-fp",
            &fp,
            "--start-delay-ms",
            "50",
        ],
    );
    let phone_addr = phone.addr();
    let mut web_port: u16 = 0;
    let mut guard_opt: Option<DaemonGuard> = None;
    for _ in 0..6 {
        web_port = free_local_port();
        let web_addr = format!("127.0.0.1:{web_port}");
        env.write_config(&web_addr, &source_name, Some(token));
        let _ = fs::remove_file(env.config_dir().join("daemon.log"));
        let mut candidate = spawn_daemon(&env, &[]);
        if wait_daemon_ready(
            &env,
            web_port,
            token,
            &mut candidate,
            Duration::from_millis(900),
        ) {
            guard_opt = Some(candidate);
            break;
        }
        drop(candidate);
        let _ = fs::remove_file(env.config_dir().join("daemon.log"));
    }
    let mut guard = guard_opt.unwrap_or_else(|| {
        panic!(
            "daemon did not start after retries: log={:?}",
            fs::read_to_string(env.config_dir().join("daemon.log")).unwrap_or_default()
        )
    });
    let web_addr = format!("127.0.0.1:{web_port}");

    // Pair auto-connects and waits for streaming.
    let out = env.cli(&["pair", &phone_addr, "123456"], &[]);
    assert_eq!(
        code(&out),
        0,
        "stderr={} stdout={}",
        stderr(&out),
        stdout(&out)
    );
    let pair_text = stdout(&out);
    assert!(
        pair_text.contains(&format!("paired with E2E Phone ({phone_addr})\n")),
        "{pair_text}"
    );
    assert!(pair_text.contains("streaming started\n"), "{pair_text}");
    assert!(pair_text.contains("state:      streaming\n"), "{pair_text}");
    assert!(pair_text.contains("device:     E2E Phone\n"), "{pair_text}");
    assert!(pair_text.contains("transport:  wifi\n"), "{pair_text}");
    assert!(phone.has_event("paired_sent"));
    let pair_ev = phone.event("pair").unwrap();
    assert_eq!(pair_ev.get("code_ok").unwrap().as_bool(), Some(true));

    // Live status JSON.
    let out = env.cli(&["status", "--json"], &[]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let st = parse(stdout(&out).trim()).unwrap();
    assert_eq!(st.get("state").unwrap().as_str(), Some("streaming"));
    assert_eq!(st.get("device").unwrap().as_str(), Some("E2E Phone"));
    assert_eq!(st.get("transport").unwrap().as_str(), Some("wifi"));
    assert_eq!(st.get("rate").unwrap().as_i64(), Some(48000));
    assert_eq!(
        st.get("source").unwrap().as_str(),
        Some(source_name.as_str())
    );
    assert_eq!(st.get("queue_capacity").unwrap().as_i64(), Some(8));

    // Gain / mute.
    let out = env.cli(&["gain", "1.25x"], &[]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "gain set to 1.25x\n");
    let out = env.cli(&["status"], &[]);
    assert!(stdout(&out).contains("input:      gain 1.25x, mute off\n"));
    let out = env.cli(&["mute"], &[]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "muted\n");
    let out = env.cli(&["status"], &[]);
    assert!(stdout(&out).contains("input:      gain 1.25x, mute on\n"));
    let out = env.cli(&["mute", "off"], &[]);
    assert_eq!(stdout(&out), "unmuted\n");

    // Logs human and JSON.
    let out = env.cli(&["logs", "-n", "5"], &[]);
    assert_eq!(code(&out), 0);
    assert!(!stdout(&out).trim().is_empty());
    let out = env.cli(&["logs", "--json"], &[]);
    assert_eq!(code(&out), 0);
    assert!(matches!(
        parse(stdout(&out).trim()).unwrap(),
        sawt_rust::json::Value::Array(_)
    ));

    // Audio list JSON with fake pactl.
    let out = env.cli(&["audio", "list", "--json"], &[]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let audio = parse(stdout(&out).trim()).unwrap();
    assert_eq!(
        audio.get("matched").unwrap().as_str(),
        Some(source_name.as_str())
    );

    // Doctor JSON while daemon is running.
    let out = env.cli(&["doctor", "--json"], &[]);
    assert_eq!(
        code(&out),
        0,
        "stderr={} stdout={}",
        stderr(&out),
        stdout(&out)
    );
    let doc = parse(stdout(&out).trim()).unwrap();
    assert_eq!(doc.get("ok").unwrap().as_bool(), Some(true));
    let checks = match doc.get("checks").unwrap() {
        sawt_rust::json::Value::Array(items) => items,
        _ => panic!(),
    };
    let daemon_check = checks
        .iter()
        .find(|c| c.get("name").unwrap().as_str() == Some("daemon"))
        .unwrap();
    assert_eq!(daemon_check.get("status").unwrap().as_str(), Some("ok"));
    let expected_daemon_detail = format!("running on {web_addr}");
    assert_eq!(
        daemon_check.get("detail").unwrap().as_str(),
        Some(expected_daemon_detail.as_str())
    );
    let audio_check = checks
        .iter()
        .find(|c| c.get("name").unwrap().as_str() == Some("audio"))
        .unwrap();
    assert_eq!(audio_check.get("status").unwrap().as_str(), Some("ok"));

    // Auto transport / auto launch roundtrip.
    let out = env.cli(&["autotransport", "usb"], &[]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "auto transport set to usb\n");
    let out = env.cli(&["autotransport"], &[]);
    assert_eq!(stdout(&out), "usb\n");
    let out = env.cli(&["autolaunch", "off"], &[]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "USB auto-launch disabled\n");
    let out = env.cli(&["autolaunch"], &[]);
    assert_eq!(stdout(&out), "off\n");

    // Disconnect -> idle; reconnect via saved address.
    let out = env.cli(&["disconnect"], &[]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out), "disconnected\n");
    let out = env.cli(&["status", "--json"], &[]);
    let st = parse(stdout(&out).trim()).unwrap();
    assert_eq!(st.get("state").unwrap().as_str(), Some("idle"));
    let out = env.cli(&["connect", &phone_addr], &[]);
    assert_eq!(
        code(&out),
        0,
        "stderr={} stdout={}",
        stderr(&out),
        stdout(&out)
    );
    assert!(stdout(&out).contains("streaming started\n"));
    assert!(stdout(&out).contains("state:      streaming\n"));

    // Unpair disconnects and forgets the saved device.
    let out = env.cli(&["unpair", &phone_addr], &[]);
    assert_eq!(
        code(&out),
        0,
        "stderr={} stdout={}",
        stderr(&out),
        stdout(&out)
    );
    assert_eq!(stdout(&out), format!("unpaired {phone_addr}\n"));
    let cfg_text = fs::read_to_string(env.config_dir().join("config.toml")).unwrap();
    assert!(!cfg_text.contains("[[devices]]"), "{cfg_text}");

    // web --no-open prints URL; token exchange yields HttpOnly cookie.
    let out = env.cli(&["web", "--no-open"], &[]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let url = stdout(&out).trim().to_string();
    assert_eq!(url, format!("http://{web_addr}/?token={token}"));
    let path_and_query = url.trim_start_matches(&format!("http://{web_addr}"));
    {
        let mut s = TcpStream::connect(("127.0.0.1", web_port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(
            format!(
                "GET {path_and_query} HTTP/1.1\r\nHost: {web_addr}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 303"), "{resp}");
        assert!(
            resp.contains(&format!(
                "Set-Cookie: sawt_api={token}; Path=/; HttpOnly; SameSite=Strict"
            )),
            "{resp}"
        );
        assert!(resp.contains("Location: /\r\n"), "{resp}");
    }
    {
        let mut s = TcpStream::connect(("127.0.0.1", web_port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(
            format!(
                "GET /api/status HTTP/1.1\r\nHost: {web_addr}\r\nCookie: sawt_api={token}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200"), "{resp}");
        let body = resp.split("\r\n\r\n").nth(1).unwrap();
        let st = parse(body.trim()).unwrap();
        assert_eq!(st.get("state").unwrap().as_str(), Some("idle"));
    }

    // Shutdown exits daemon cleanly (exit 0) and leaves no FIFO/module.
    let out = env.cli(&["shutdown"], &[]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(stdout(&out), "daemon stopped\n");
    let exit_ok = wait_until(Duration::from_secs(4), || {
        if let Some(child) = guard.child.as_mut() {
            matches!(child.try_wait(), Ok(Some(_)))
        } else {
            true
        }
    });
    assert!(exit_ok, "daemon did not exit after shutdown");
    let status = guard.child.take().unwrap().wait().unwrap();
    assert_eq!(status.code(), Some(0));
    assert!(!env
        .rt
        .join(format!("sawt-plus/{source_name}.fifo"))
        .exists());
    let pactl = fs::read_to_string(&pactl_log).unwrap();
    assert!(
        pactl.contains("unload-module") || pactl.contains("load-module"),
        "{pactl}"
    );
    let daemon_log = fs::read_to_string(env.config_dir().join("daemon.log")).unwrap();
    assert!(!daemon_log.contains("ERROR"), "{daemon_log}");
    let _ = mock_cfg_dir;
    // Re-write config path sanity for temp cleanup.
    let _ = &env.tmp.path;
    drop(phone);
}

fn start_inproc_server(token: &str) -> (sawt_rust::api::ServerHandle, u16) {
    let cfg = Config::new_default();
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: false,
            source: None,
            mdns_hint: Some(String::new()),
        },
    );
    let server = Server::new(d, token);
    let mut last = String::new();
    for _ in 0..8 {
        let port = free_local_port();
        match server.start(&format!("127.0.0.1:{port}")) {
            Ok(handle) => return (handle, port),
            Err(e) => last = e,
        }
    }
    panic!("start in-process server: {last}");
}

#[test]
fn wait_streaming_timeout_and_unknown_state_messages() {
    let env = TestEnv::new("cli-connect-timeout");
    let token = "timeout-token-0123456789abcdef012";
    let api = FakeApi::start(|method, path, _| match (method, path) {
        ("GET", "/api/status") => (200, "{\"state\":\"idle\"}\n".to_string()),
        ("POST", "/api/connect") => (202, "{\"ok\":true}\n".to_string()),
        _ => (404, "{\"error\":\"not found\"}\n".to_string()),
    });
    env.write_config(&api.addr(), "sawt-plus-timeout", Some(token));
    let start = Instant::now();
    let out = env.cli(&["connect", "192.168.1.5:8765", "--timeout", "500ms"], &[]);
    let elapsed = start.elapsed();
    assert_eq!(
        code(&out),
        1,
        "stderr={} stdout={}",
        stderr(&out),
        stdout(&out)
    );
    assert!(elapsed < Duration::from_secs(3), "elapsed={elapsed:?}");
    assert!(
        stderr(&out).contains("timed out waiting for stream (state=idle)"),
        "stderr={}",
        stderr(&out)
    );
    assert!(stdout(&out).contains("state:      idle\n"));
    assert!(stdout(&out).contains("input:      gain 0.00x, mute off\n"));
    drop(api);

    // No successful status response: timeout state is "unknown" and printed
    // status is the Go zero Status (empty state label), not synthetic idle.
    let env2 = TestEnv::new("cli-connect-unknown");
    let calls = Arc::new(AtomicUsize::new(0));
    let calls2 = Arc::clone(&calls);
    let api2 = FakeApi::start(move |method, path, _| match (method, path) {
        ("GET", "/api/status") => {
            if calls2.fetch_add(1, Ordering::SeqCst) == 0 {
                (200, "{\"state\":\"idle\"}\n".to_string())
            } else {
                (500, "{\"error\":\"boom\"}\n".to_string())
            }
        }
        ("POST", "/api/connect") => (202, "{\"ok\":true}\n".to_string()),
        _ => (404, "{\"error\":\"not found\"}\n".to_string()),
    });
    env2.write_config(&api2.addr(), "sawt-plus-timeout", Some(token));
    let start = Instant::now();
    let out = env2.cli(&["connect", "192.168.1.5:8765", "--timeout", "400ms"], &[]);
    assert_eq!(
        code(&out),
        1,
        "stderr={} stdout={}",
        stderr(&out),
        stdout(&out)
    );
    assert!(start.elapsed() < Duration::from_secs(3));
    assert!(
        stderr(&out).contains("timed out waiting for stream (state=unknown)"),
        "stderr={}",
        stderr(&out)
    );
    assert_eq!(stdout(&out).lines().next(), Some("state:      "));
    assert!(stdout(&out).contains("device:     -\n"));
    drop(api2);
}

#[test]
fn web_no_open_escapes_special_token_and_server_exchanges_it() {
    let env = TestEnv::new("cli-token-escape");
    let token = "tok+& = space-0123456789abcdefghijklmnop";
    assert!(token.len() >= 32);
    let (handle, port) = start_inproc_server(token);
    env.write_config(&format!("127.0.0.1:{port}"), "sawt-plus-token", Some(token));
    let out = env.cli(&["web", "--no-open"], &[]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let encoded = "tok%2B%26+%3D+space-0123456789abcdefghijklmnop";
    let expected = format!("http://127.0.0.1:{port}/?token={encoded}");
    assert_eq!(stdout(&out).trim(), expected);
    // Raw token exchange with the QueryEscape-compatible URL token works.
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream
        .write_all(
            format!(
                "GET /?token={encoded} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.starts_with("HTTP/1.1 303"), "{resp}");
    assert!(
        resp.contains(&format!(
            "Set-Cookie: sawt_api={token}; Path=/; HttpOnly; SameSite=Strict"
        )),
        "{resp}"
    );
    assert!(resp.contains("Location: /\r\n"), "{resp}");
    handle.stop();
}

#[test]
fn desktop_single_entry_actions_and_double_launch_keep_one_daemon() {
    let env = TestEnv::new("cli-desktop-actions");
    let token = "desk-token-0123456789abcdef012345";
    let port = free_local_port();
    env.write_config(&format!("127.0.0.1:{port}"), "sawt-plus-desk", Some(token));
    let extra = [
        (
            "XDG_DATA_HOME",
            env.tmp.path.join("data").to_string_lossy().into_owned(),
        ),
        (
            "SAWT_DESKTOP_DIR",
            env.tmp.path.join("Desktop").to_string_lossy().into_owned(),
        ),
        ("SAWT_NO_CACHE_REFRESH", "1".to_string()),
    ];
    let extra_ref: Vec<(&str, &str)> = extra.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let out = env.cli(&["desktop", "install"], &extra_ref);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let entry_path = env.tmp.path.join("data/applications/sawt-plus.desktop");
    let content = fs::read_to_string(&entry_path).unwrap();
    assert_eq!(content.matches("[Desktop Entry]").count(), 1);
    let exec_lines: Vec<&str> = content
        .lines()
        .filter_map(|l| l.strip_prefix("Exec="))
        .collect();
    assert_eq!(exec_lines.len(), 4, "{content}"); // main + 3 actions
    assert!(exec_lines[0].ends_with("\" web"));
    assert!(exec_lines[1].ends_with("\" web"));
    assert!(exec_lines[2].ends_with("\" shutdown"));
    assert!(exec_lines[3].ends_with("\" doctor"));

    let run_exec = |line: &str, extra_env: &[(&str, &str)]| -> Output {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", line])
            .env_clear()
            .env("PATH", &env.bin_dir)
            .env("HOME", &env.home)
            .env("XDG_CONFIG_HOME", &env.cfg_home)
            .env("XDG_RUNTIME_DIR", &env.rt)
            .env("XDG_DATA_HOME", env.tmp.path.join("data"))
            .env("TZ", "UTC")
            .env("SAWT_NO_AUTOSTART", "1")
            .env("DISPLAY", "")
            .env("WAYLAND_DISPLAY", "");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.output().expect("run desktop Exec")
    };

    // Doctor action is read-only and never starts a daemon.
    let doc_out = run_exec(exec_lines[3], &[]);
    assert_eq!(code(&doc_out), 0, "{}", stderr(&doc_out));
    assert!(stdout(&doc_out).contains("no blocking problems"));
    assert!(!env.config_dir().join("daemon.lock").exists());

    // Stop action before start reports not running.
    let stop_idle = run_exec(exec_lines[2], &[]);
    assert_eq!(code(&stop_idle), 0);
    assert_eq!(stdout(&stop_idle), "daemon is not running\n");

    // Exec main action (`web`) starts the daemon; without a display it prints URL.
    let marker = format!("desk-marker-{}", std::process::id());
    let open_out = run_exec(
        exec_lines[0],
        &[("SAWT_NO_AUTOSTART", ""), ("SAWT_TEST_MARKER", &marker)],
    );
    assert_eq!(code(&open_out), 0, "{}", stderr(&open_out));
    assert!(stdout(&open_out).starts_with(&format!("http://127.0.0.1:{port}/?token=")));
    let url = stdout(&open_out).trim().to_string();
    let mut daemon_guard = PidGuard::from_lock(&env);
    let pid = daemon_guard.pid.expect("daemon pid");
    let count_daemons = || -> usize {
        let mut count = 0;
        if let Ok(entries) = fs::read_dir("/proc") {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                if let Ok(raw) = fs::read(e.path().join("environ")) {
                    let needle = format!("SAWT_TEST_MARKER={marker}");
                    if raw.split(|b| *b == 0).any(|part| part == needle.as_bytes()) {
                        count += 1;
                    }
                }
            }
        }
        count
    };
    assert_eq!(count_daemons(), 1, "expected exactly one daemon");

    // Second launch keeps the same single daemon (lock + `web` open-only).
    let second = env.cli(
        &["web", "--no-open"],
        &[("SAWT_NO_AUTOSTART", ""), ("SAWT_TEST_MARKER", &marker)],
    );
    assert_eq!(code(&second), 0, "{}", stderr(&second));
    assert_eq!(stdout(&second).trim(), url);
    assert_eq!(count_daemons(), 1, "second launch must not spawn a daemon");
    assert_eq!(
        fs::read_to_string(env.config_dir().join("daemon.lock"))
            .unwrap()
            .trim(),
        pid.to_string()
    );
    let st = env.cli(&["status", "--json"], &[]);
    assert_eq!(
        code(&st),
        0,
        "stderr={} stdout={} alive={} log={}",
        stderr(&st),
        stdout(&st),
        pid_alive(pid),
        fs::read_to_string(env.config_dir().join("daemon.log")).unwrap_or_default()
    );

    // Stop action stops the service.
    let stop_out = run_exec(exec_lines[2], &[]);
    assert_eq!(code(&stop_out), 0, "{}", stderr(&stop_out));
    assert_eq!(stdout(&stop_out), "daemon stopped\n");
    assert!(wait_until(Duration::from_secs(3), || !pid_alive(pid)));
    daemon_guard.pid = None;
}

#[test]
fn web_double_launch_lock_is_single_instance() {
    let env = TestEnv::new("cli-web-double");
    let token = "double-token-0123456789abcdef012";
    let port = free_local_port();
    env.write_config(
        &format!("127.0.0.1:{port}"),
        "sawt-plus-double",
        Some(token),
    );
    let make_spawn = || {
        let bin_dir = env.bin_dir.clone();
        let home = env.home.clone();
        let cfg_home = env.cfg_home.clone();
        let rt = env.rt.clone();
        move || {
            let mut cmd = Command::new(bin());
            cmd.args(["web", "--no-open"])
                .env_clear()
                .env("PATH", &bin_dir)
                .env("HOME", &home)
                .env("XDG_CONFIG_HOME", &cfg_home)
                .env("XDG_RUNTIME_DIR", &rt)
                .env("TZ", "UTC")
                .env("DISPLAY", "")
                .env("WAYLAND_DISPLAY", "");
            cmd.output().expect("run web")
        }
    };
    let t1 = thread::spawn(make_spawn());
    let t2 = thread::spawn(make_spawn());
    let o1 = t1.join().unwrap();
    let o2 = t2.join().unwrap();
    assert_eq!(code(&o1), 0, "{}", stderr(&o1));
    assert_eq!(code(&o2), 0, "{}", stderr(&o2));
    assert_eq!(stdout(&o1), stdout(&o2));
    assert!(stdout(&o1).starts_with(&format!("http://127.0.0.1:{port}/?token=")));
    let mut guard = PidGuard::from_lock(&env);
    let pid = guard.pid.expect("lock pid");
    let st = env.cli(&["status", "--json"], &[]);
    assert_eq!(
        code(&st),
        0,
        "stderr={} stdout={} alive={} log={}",
        stderr(&st),
        stdout(&st),
        pid_alive(pid),
        fs::read_to_string(env.config_dir().join("daemon.log")).unwrap_or_default()
    );
    let shut = env.cli(&["shutdown"], &[]);
    assert_eq!(code(&shut), 0, "{}", stderr(&shut));
    assert!(wait_until(Duration::from_secs(3), || !pid_alive(pid)));
    guard.pid = None;
}

#[test]
fn doctor_missing_deps_unknown_distro_and_closing_page_note() {
    let env = TestEnv::new("cli-doctor-missing");
    let os_release = env.tmp.path.join("os-release");
    fs::write(&os_release, "ID=gentoo\nPRETTY_NAME=\"Gentoo Linux\"\n").unwrap();
    let os_s = os_release.to_string_lossy().into_owned();
    // Fake PATH has no pactl, adb or browser opener.
    let out = env.cli(
        &["doctor", "--json"],
        &[
            ("SAWT_OS_RELEASE_PATH", os_s.as_str()),
            ("DISPLAY", ""),
            ("WAYLAND_DISPLAY", ""),
            ("BROWSER", ""),
        ],
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let v = parse(stdout(&out).trim()).unwrap();
    let checks = match v.get("checks").unwrap() {
        sawt_rust::json::Value::Array(items) => items,
        _ => panic!("checks not array"),
    };
    assert_eq!(checks.len(), 9);
    let by_name: HashMap<&str, &sawt_rust::json::Value> = checks
        .iter()
        .map(|c| (c.get("name").unwrap().as_str().unwrap(), c))
        .collect();
    let audio = by_name["audio"].get("detail").unwrap().as_str().unwrap();
    assert!(audio.contains("pactl not found"), "{audio}");
    assert!(
        audio.contains("dnf install") && audio.contains("apt install"),
        "{audio}"
    );
    let adb = by_name["adb"].get("detail").unwrap().as_str().unwrap();
    assert!(adb.contains("not found"), "{adb}");
    assert!(
        adb.contains("apt install") && adb.contains("README.en.md#requirements"),
        "{adb}"
    );
    for (name, c) in &by_name {
        if *name == "audio" || *name == "adb" {
            assert_eq!(c.get("status").unwrap().as_str(), Some("warn"));
        }
    }
    let human = env.cli(
        &["doctor"],
        &[
            ("SAWT_OS_RELEASE_PATH", os_s.as_str()),
            ("DISPLAY", ""),
            ("WAYLAND_DISPLAY", ""),
            ("BROWSER", ""),
        ],
    );
    assert_eq!(code(&human), 0, "{}", stderr(&human));
    let text = stdout(&human);
    assert!(text.contains("unknown package manager"), "{text}");
    assert!(text.contains("phone: missing"), "{text}");
    assert!(
        text.contains("إغلاق الصفحة لا يوقف لاقط الصوت؛ للإيقاف استخدم زر الإيقاف هنا"),
        "{text}"
    );
    assert!(
        text.contains("Closing the page does not stop the audio capture"),
        "{text}"
    );
    assert!(text.ends_with("\nno blocking problems\n"));
    assert!(!env.config_dir().join("daemon.lock").exists());
}
