//! Sawt+ terminal-first CLI:
//! daemon lifecycle, HTTP API control, discovery/pairing/streaming, audio
//! tools, doctor, autostart/desktop/browser helpers, ADB commands and
//! dev build/install helpers.

use sawt_rust::adb;
use sawt_rust::api;
use sawt_rust::audio;
use sawt_rust::autostart;
use sawt_rust::browser;
use sawt_rust::client::Client;
use sawt_rust::config::{self, Config};
use sawt_rust::daemon::{self, Daemon, State, Status};
use sawt_rust::desktop;
use sawt_rust::dsp;
use sawt_rust::host;
use sawt_rust::json::J;
use sawt_rust::powersave;
use sawt_rust::proc;
use sawt_rust::{timefmt, APP, VERSION};
use std::env;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::raw::c_int;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_signal: c_int) {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
extern "C" {
    fn setsid() -> c_int;
}

const DAEMON_LOG_MAX_BYTES: u64 = 4 << 20;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    std::process::exit(run(&args));
}

fn run(args: &[String]) -> i32 {
    if args.is_empty() {
        print_help();
        return 0;
    }
    let cmd = args[0].as_str();
    let rest = &args[1..];
    match cmd {
        "daemon" | "serve" => run_daemon(),
        "shutdown" | "quit" => run_shutdown(),
        "web" => run_web(rest),
        "discover" | "scan" | "ls" => run_discover(rest),
        "pair" => run_pair(rest),
        "unpair" | "forget" => run_unpair(rest),
        "connect" | "run" => run_connect(rest),
        "disconnect" | "stop" => run_disconnect(),
        "status" => run_status(rest),
        "logs" | "log" => run_logs(rest),
        "gain" => run_gain(rest),
        "mute" => run_mute(rest),
        "audio" => run_audio(rest),
        "doctor" => run_doctor(rest),
        // Migration: the old per-transport preference command was removed.
        // Sawt+ now always prefers USB/ADB and falls back to saved Wi-Fi.
        "autotransport" | "auto-transport" => {
            eprintln!(
                "the autotransport command was removed; Sawt+ now always prefers USB/ADB and falls back to saved Wi-Fi automatically"
            );
            2
        }
        // Hidden internal helper for the Windows installer; not listed in help.
        "setup" => sawt_rust::setup::cli(rest),
        "autostart" => run_autostart(rest),
        "autolaunch" | "auto-launch" => run_auto_launch(rest),
        "adb" => run_adb(rest),
        "desktop" => run_desktop(rest),
        "build" => run_build(),
        "install" => run_install(rest),
        "version" | "--version" | "-v" => {
            println!("{APP} {VERSION}");
            0
        }
        "help" | "--help" | "-h" => {
            print_help();
            0
        }
        other => {
            eprintln!("unknown command {other:?}\n");
            print_help();
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Logging (charmbracelet/log style lines on stderr)
// ---------------------------------------------------------------------------

fn quote_log_value(value: &str) -> String {
    if value.is_empty()
        || value
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c == '\\' || c == '=' || c.is_control())
    {
        format!("\"{}\"", sawt_rust::json::escape_string(value))
    } else {
        value.to_string()
    }
}

fn log_at(level: &str, msg: &str, attrs: &[(&str, String)]) {
    let stamp = format!(
        "{} {:<4} {}",
        timefmt::format_clock(SystemTime::now()),
        level,
        msg
    );
    if attrs.iter().any(|(_, v)| v.contains('\n')) {
        eprintln!("{stamp}");
        for (k, v) in attrs {
            if v.contains('\n') {
                eprintln!("  {k}=");
                for line in v.lines() {
                    eprintln!("  │ {line}");
                }
            } else {
                eprintln!("  {k}={}", quote_log_value(v));
            }
        }
        return;
    }
    let mut line = stamp;
    for (k, v) in attrs {
        line.push(' ');
        line.push_str(k);
        line.push('=');
        line.push_str(&quote_log_value(v));
    }
    eprintln!("{line}");
}

fn log_error(msg: &str, attrs: &[(&str, String)]) {
    log_at("ERRO", msg, attrs);
}

fn log_warn(msg: &str, attrs: &[(&str, String)]) {
    log_at("WARN", msg, attrs);
}

fn log_info(msg: &str, attrs: &[(&str, String)]) {
    log_at("INFO", msg, attrs);
}

fn err_attr(err: impl ToString) -> Vec<(&'static str, String)> {
    vec![("err", err.to_string())]
}

fn remaining_client(c: &Client, deadline: Instant) -> Client {
    let rem = deadline.saturating_duration_since(Instant::now());
    c.clone().with_timeout(if rem.is_zero() {
        Duration::from_millis(1)
    } else {
        rem
    })
}

// ---------------------------------------------------------------------------
// Daemon lifecycle
// ---------------------------------------------------------------------------

fn daemon_log_path() -> PathBuf {
    config::dir().join("daemon.log")
}

fn open_append_private(path: &Path) -> io::Result<fs::File> {
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

fn open_daemon_log_rotated() -> Option<fs::File> {
    if config::ensure_private_dir(&config::dir()).is_err() {
        return None;
    }
    let path = daemon_log_path();
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > DAEMON_LOG_MAX_BYTES {
            let _ = fs::remove_file(format!("{}.1", path.display()));
            let _ = fs::rename(&path, format!("{}.1", path.display()));
        }
    }
    open_append_private(&path).ok()
}

fn run_daemon() -> i32 {
    let lock = match config::acquire_daemon_lock() {
        Ok(lock) => lock,
        Err(err) => {
            if err == config::ERR_DAEMON_RUNNING {
                log_error(
                    "daemon",
                    &err_attr("another sawt daemon is already running"),
                );
            } else {
                log_error("lock", &err_attr(err));
            }
            return 1;
        }
    };
    let cfg = match config::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            log_error("load config", &err_attr(err));
            drop(lock);
            return 1;
        }
    };
    let d = Daemon::new(cfg.clone());
    if let Some(file) = open_daemon_log_rotated() {
        d.set_log_output(Some(Box::new(file)));
    }
    let token = match config::load_api_token() {
        Ok(token) => token,
        Err(err) => {
            log_error("load API token", &err_attr(err));
            d.shutdown();
            drop(lock);
            return 1;
        }
    };
    SHUTDOWN.store(false, Ordering::SeqCst);
    // Safe: handler only stores to an atomic (async-signal-safe).
    sawt_rust::sys::install_signal(sawt_rust::sys::SIGINT, on_signal as *const () as usize);
    sawt_rust::sys::install_signal(sawt_rust::sys::SIGTERM, on_signal as *const () as usize);

    let server = api::Server::new(d.clone(), token);
    server.set_shutdown(|| {
        SHUTDOWN.store(true, Ordering::SeqCst);
    });
    let handle = match server.start(&cfg.daemon.web_addr) {
        Ok(handle) => handle,
        Err(err) => {
            log_error("http interface", &err_attr(err));
            d.shutdown();
            drop(lock);
            return 0;
        }
    };
    d.log("info", format!("sawt {VERSION} started"));
    log_info(
        "daemon running",
        &[
            ("web", format!("http://{}", cfg.daemon.web_addr)),
            ("log", daemon_log_path().to_string_lossy().into_owned()),
        ],
    );
    d.start_auto_connect();

    while !SHUTDOWN.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(50));
    }
    d.shutdown();
    handle.stop();
    0
}

fn run_shutdown() -> i32 {
    let cfg = match config::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            log_error("load config", &err_attr(err));
            return 1;
        }
    };
    let token = match config::load_api_token() {
        Ok(token) => token,
        Err(err) => {
            log_error("load API token", &err_attr(err));
            return 1;
        }
    };
    let c = Client::new(&cfg.daemon.web_addr, &token);
    if !c.alive() {
        println!("daemon is not running");
        return 0;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    match remaining_client(&c, deadline).shutdown() {
        Ok(()) => {
            println!("daemon stopped");
            0
        }
        Err(err) => {
            log_error("shutdown", &err_attr(err));
            1
        }
    }
}

fn ensure_daemon_force(force: bool) -> Result<(Client, Config), String> {
    let cfg = config::load()?;
    let token = config::load_api_token()?;
    let c = Client::new(&cfg.daemon.web_addr, &token);
    if c.alive() {
        return Ok((c, cfg));
    }
    if !force && env::var("SAWT_NO_AUTOSTART").unwrap_or_default() == "1" {
        return Err("daemon is not running; start it with: sawt daemon".to_string());
    }
    start_daemon_background().map_err(|e| format!("start daemon: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        if c.alive() {
            return Ok((c, cfg));
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!(
        "daemon did not start; see {}",
        daemon_log_path().display()
    ))
}

fn ensure_daemon() -> Result<(Client, Config), String> {
    ensure_daemon_force(false)
}

fn start_daemon_background() -> Result<(), String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    config::ensure_private_dir(&config::dir()).map_err(|e| e.to_string())?;
    let file = open_append_private(&daemon_log_path()).map_err(|e| e.to_string())?;
    let err_file = file.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::from(file))
        .stderr(Stdio::from(err_file));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Safe: setsid is async-signal-safe in the forked child before exec.
        unsafe {
            cmd.pre_exec(|| {
                setsid();
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    let child = cmd.spawn().map_err(|e| e.to_string())?;
    let _ = child.id();
    // Detach: do not wait for the daemon child.
    drop(child);
    Ok(())
}

// ---------------------------------------------------------------------------
// Web and discovery
// ---------------------------------------------------------------------------

fn run_web(args: &[String]) -> i32 {
    let open = !has_flag(args, &["--no-open", "-n"]);
    let (c, _cfg) = match ensure_daemon() {
        Ok(v) => v,
        Err(err) => {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    };
    let target = format!(
        "http://{}/?token={}",
        c.addr(),
        sawt_rust::api::query_escape(c.token())
    );
    if open {
        if let Err(err) = browser::open_browser(&target) {
            eprintln!("could not open a browser: {err}");
            println!("{target}");
        }
    } else {
        println!("{target}");
    }
    0
}

fn run_discover(args: &[String]) -> i32 {
    let cfg = match config::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            log_error("load config", &err_attr(err));
            return 1;
        }
    };
    let d = Daemon::new(cfg);
    let mut timeout = Duration::from_secs(3);
    if let Some(v) = flag_value(args, &["--timeout", "-t"]) {
        if let Some(parsed) = timefmt::parse_go_duration(&v) {
            timeout = parsed;
        }
    }
    let result = d.discover(timeout);
    match result {
        Err(err) => {
            log_error("discover", &err_attr(err));
            d.shutdown();
            1
        }
        Ok(devices) => {
            if devices.is_empty() {
                println!("no devices found");
            } else {
                println!(
                    "{:<24} {:<24} {:<8} {:<12} PAIRING",
                    "NAME", "ADDRESS", "TRANSPORT", "VERSION"
                );
                for dev in &devices {
                    let pairing = if dev.pairing { "required" } else { "" };
                    let transport = if dev.transport.is_empty() {
                        "wifi"
                    } else {
                        dev.transport.as_str()
                    };
                    println!(
                        "{:<24} {:<24} {:<8} {:<12} {}",
                        truncate(dev.label(), 24),
                        dev.address,
                        transport,
                        dev.version,
                        pairing
                    );
                }
            }
            let has_adb = devices
                .iter()
                .any(|dev| dev.transport == "adb" || dev.address.starts_with("adb:"));
            if adb::available() && !has_adb && adb::usb_adb_interface_present() {
                eprintln!(
                    "USB: an ADB interface is attached but adb lists no device; check \"Allow USB debugging\" on the phone (or run: adb kill-server && adb start-server)"
                );
            }
            let warning = powersave::wifi_power_save_warning();
            if !warning.is_empty() {
                eprintln!("{warning}");
            }
            d.shutdown();
            0
        }
    }
}

// ---------------------------------------------------------------------------
// Pairing and connection
// ---------------------------------------------------------------------------

fn run_pair(args: &[String]) -> i32 {
    let no_connect = has_flag(args, &["--no-connect"]);
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
    let (target, code) = if positional.len() == 1 && positional[0].starts_with("sawtplus://") {
        match parse_pair_uri(positional[0]) {
            Ok(v) => v,
            Err(err) => {
                log_error("pair", &err_attr(err));
                return 2;
            }
        }
    } else if positional.len() >= 2 {
        (positional[0].clone(), positional[1].clone())
    } else {
        eprintln!("usage: sawt pair HOST:PORT CODE");
        eprintln!("   or: sawt pair 'sawtplus://pair?host=...&port=...&code=...'");
        return 2;
    };

    let (c, _cfg) = match ensure_daemon() {
        Ok(v) => v,
        Err(err) => {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    };
    let ctx_deadline = Instant::now() + Duration::from_secs(40);
    let entry = match remaining_client(&c, ctx_deadline).pair(&target, &code) {
        Ok(entry) => entry,
        Err(err) => {
            log_error("pair", &err_attr(err));
            return 1;
        }
    };
    let name_or_addr = if !entry.name.is_empty() {
        &entry.name
    } else {
        &entry.address
    };
    println!("paired with {} ({})", name_or_addr, entry.address);
    if no_connect {
        return 0;
    }
    if let Err(err) = remaining_client(&c, ctx_deadline).connect(&entry.address) {
        log_warn("paired, but could not start streaming", &err_attr(err));
        return 0;
    }
    let (st, err) = wait_streaming(&c, Duration::from_secs(15), ctx_deadline);
    if let Some(err) = err {
        log_warn("paired, but streaming did not start", &err_attr(err));
        print_status_opt(st.as_ref(), false);
        return 0;
    }
    println!("streaming started");
    print_status_opt(st.as_ref(), false);
    0
}

fn parse_pair_uri(raw: &str) -> Result<(String, String), String> {
    let rest = raw
        .strip_prefix("sawtplus://")
        .ok_or_else(|| format!("unsupported pairing URI {raw:?}"))?;
    let (authority_path, query) = match rest.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (rest, None),
    };
    let authority = authority_path.split('/').next().unwrap_or("");
    if authority != "pair" {
        return Err(format!("unsupported pairing URI {raw:?}"));
    }
    let mut host = String::new();
    let mut port = String::new();
    let mut code = String::new();
    if let Some(q) = query {
        for pair in q.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            let key = uri_unescape(k, true);
            let value = uri_unescape(v, true);
            match key.as_str() {
                "host" => host = value,
                "port" => port = value,
                "code" => code = value,
                _ => {}
            }
        }
    }
    if host.is_empty() || code.is_empty() {
        return Err("pairing URI is missing host or code".to_string());
    }
    if port.is_empty() {
        port = "8765".to_string();
    }
    let target = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    Ok((target, code))
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn uri_unescape(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        if plus_as_space && bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn run_connect(args: &[String]) -> i32 {
    let mut target = String::new();
    let mut i = 0usize;
    while i < args.len() {
        let a = &args[i];
        if a == "--timeout" || a == "-t" {
            i += 1;
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        target = a.clone();
        break;
    }
    let mut timeout = Duration::from_secs(15);
    if let Some(v) = flag_value(args, &["--timeout", "-t"]) {
        if let Some(parsed) = timefmt::parse_go_duration(&v) {
            timeout = parsed;
        }
    }

    let (c, _cfg) = match ensure_daemon() {
        Ok(v) => v,
        Err(err) => {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    };
    let warning = powersave::wifi_power_save_warning();
    if !warning.is_empty() {
        eprintln!("{warning}");
    }
    let ctx_deadline = Instant::now() + timeout + Duration::from_secs(15);
    if let Err(err) = remaining_client(&c, ctx_deadline).connect(&target) {
        log_error("connect", &err_attr(err));
        return 1;
    }
    let (st, err) = wait_streaming(&c, timeout, ctx_deadline);
    if let Some(err) = err {
        if let Some(state) = st.as_ref() {
            if state.state == State::Pairing {
                let addr = if !state.address.is_empty() {
                    state.address.clone()
                } else {
                    target.clone()
                };
                eprintln!("pairing required; run: sawt pair {addr} CODE");
                return 1;
            }
        }
        log_error("connect", &err_attr(err));
        print_status_opt(st.as_ref(), false);
        return 1;
    }
    println!("streaming started");
    print_status_opt(st.as_ref(), false);
    0
}

fn wait_streaming(
    c: &Client,
    timeout: Duration,
    ctx_deadline: Instant,
) -> (Option<Status>, Option<String>) {
    let deadline = Instant::now() + timeout;
    let mut last: Option<Status> = None;
    loop {
        let now = Instant::now();
        if now >= ctx_deadline {
            return (last, Some("context deadline exceeded".to_string()));
        }
        let request_budget = deadline
            .saturating_duration_since(now)
            .max(Duration::from_millis(250))
            .min(ctx_deadline.saturating_duration_since(now));
        let c2 = c.clone().with_timeout(request_budget);
        if let Ok(st) = c2.status() {
            match st.state {
                State::Streaming => return (Some(st), None),
                State::Pairing => return (Some(st), Some("pairing required".to_string())),
                _ => {}
            }
            last = Some(st);
        }
        if Instant::now() > deadline {
            let state_name = last
                .as_ref()
                .map(|st| st.state.as_str())
                .unwrap_or("unknown");
            let mut msg = format!("timed out waiting for stream (state={state_name})");
            if let Some(st) = &last {
                if !st.error.is_empty() {
                    msg.push_str(": ");
                    msg.push_str(&st.error);
                }
            }
            return (last, Some(msg));
        }
        let now = Instant::now();
        if now >= ctx_deadline {
            return (last, Some("context deadline exceeded".to_string()));
        }
        let sleep = Duration::from_millis(150)
            .min(deadline.saturating_duration_since(now))
            .min(ctx_deadline.saturating_duration_since(now));
        if !sleep.is_zero() {
            thread::sleep(sleep);
        }
    }
}

fn run_disconnect() -> i32 {
    let (c, _cfg) = match ensure_daemon() {
        Ok(v) => v,
        Err(err) => {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    match remaining_client(&c, deadline).disconnect() {
        Ok(()) => {
            println!("disconnected");
            0
        }
        Err(err) => {
            log_error("disconnect", &err_attr(err));
            1
        }
    }
}

fn run_unpair(args: &[String]) -> i32 {
    let (c, _cfg) = match ensure_daemon() {
        Ok(v) => v,
        Err(err) => {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut target = String::new();
    for a in args {
        if !a.starts_with('-') {
            target = a.clone();
            break;
        }
    }
    if target.is_empty() {
        match remaining_client(&c, deadline).status() {
            Ok(st) => target = st.address,
            Err(err) => {
                log_error("status", &err_attr(err));
                return 1;
            }
        }
    }
    if target.trim().is_empty() {
        eprintln!("usage: sawt unpair [TARGET]");
        return 2;
    }
    match remaining_client(&c, deadline).unpair(&target) {
        Ok(()) => {
            println!("unpaired {target}");
            0
        }
        Err(err) => {
            log_error("unpair", &err_attr(err));
            1
        }
    }
}

// ---------------------------------------------------------------------------
// Status and controls
// ---------------------------------------------------------------------------

fn run_status(args: &[String]) -> i32 {
    let cfg = match config::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            log_error("config", &err_attr(err));
            return 1;
        }
    };
    let token = match config::load_api_token() {
        Ok(token) => token,
        Err(err) => {
            log_error("config", &err_attr(err));
            return 1;
        }
    };
    let c = Client::new(&cfg.daemon.web_addr, &token);
    let as_json = has_flag(args, &["--json", "-j"]);
    if !c.alive() {
        if !has_flag(args, &["--start"]) {
            print_stopped_status(&cfg, as_json);
            return 1;
        }
        if let Err(err) = ensure_daemon_force(true) {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    }
    let c = Client::new(&cfg.daemon.web_addr, &token);
    let c = c.with_timeout(Duration::from_secs(5));
    match c.status() {
        Ok(st) => {
            print_status(&st, as_json);
            0
        }
        Err(err) => {
            log_error("status", &err_attr(err));
            1
        }
    }
}

fn print_stopped_status(cfg: &Config, as_json: bool) {
    if as_json {
        println!("{{\"state\":\"stopped\",\"daemon\":false}}");
        return;
    }
    println!("{:<11} stopped", "state:");
    println!("{:<11} not running", "daemon:");
    println!("{:<11} {}", "web:", cfg.daemon.web_addr);
    println!("{:<11} sawt daemon   (or: sawt status --start)", "hint:");
}

fn print_zero_status() {
    println!("{:<11} ", "state:");
    println!("{:<11} -", "device:");
    println!("{:<11} -", "address:");
    println!("{:<11} -", "transport:");
    println!("{:<11} -", "source:");
    println!("{:<11} 0 Hz, 0 ch, 0 ms", "audio:");
    println!(
        "{:<11} 0 connected, 0 frames, 0 dropped, rtt 0 ms",
        "traffic:"
    );
    println!(
        "{:<11} depth 0/0, max 0, dropped 0, oldest -, newest -",
        "queue:"
    );
    println!("{:<11} gain 0.00x, mute off", "input:");
}

fn print_status_opt(st: Option<&Status>, as_json: bool) {
    match st {
        Some(st) => print_status(st, as_json),
        None => print_zero_status(),
    }
}

fn print_status(st: &Status, as_json: bool) {
    if as_json {
        println!("{}", st.to_pretty_json());
        return;
    }
    let device = if st.device.is_empty() {
        "-"
    } else {
        st.device.as_str()
    };
    let mute = if st.mute { "on" } else { "off" };
    let dash = |s: &str| {
        if s.is_empty() {
            "-".to_string()
        } else {
            s.to_string()
        }
    };
    println!("{:<11} {}", "state:", st.state.as_str());
    println!("{:<11} {}", "device:", device);
    println!("{:<11} {}", "address:", dash(&st.address));
    println!("{:<11} {}", "transport:", dash(&st.transport));
    println!("{:<11} {}", "source:", dash(&st.source));
    println!(
        "{:<11} {} Hz, {} ch, {} ms",
        "audio:", st.rate, st.channels, st.frame_ms
    );
    println!(
        "{:<11} {} connected, {} frames, {} dropped, rtt {} ms",
        "traffic:", st.clients, st.frames, st.dropped, st.rtt_ms
    );
    println!("{:<11} {}", "queue:", format_queue_status(st));
    println!("{:<11} gain {:.2}x, mute {}", "input:", st.gain, mute);
    if let Some(diag) = &st.audio_engine {
        let engine_device = if diag.device.is_empty() {
            "-"
        } else {
            diag.device.as_str()
        };
        println!(
            "{:<11} {} · {} ms buffer · {:.1} ms latency · {} underruns · {} reopens · {}",
            "audio engine:",
            diag.engine,
            diag.buffer_ms,
            diag.stream_latency_ms,
            diag.underrun_frames,
            diag.reopen_count,
            engine_device
        );
        if !diag.last_error.is_empty() {
            println!("{:<11} {}", "engine error:", diag.last_error);
        }
    }
    if !st.error.is_empty() {
        println!("{:<11} {}", "error:", st.error);
    }
}

fn format_queue_status(st: &Status) -> String {
    let age = |ms: Option<i64>| match ms {
        None => "-".to_string(),
        Some(ms) => format!("{ms}ms"),
    };
    format!(
        "depth {}/{}, max {}, dropped {}, oldest {}, newest {}",
        st.queue_depth,
        st.queue_capacity,
        st.queue_max_depth,
        st.queue_dropped,
        age(st.queue_oldest_age_ms),
        age(st.queue_newest_age_ms)
    )
}

fn run_logs(args: &[String]) -> i32 {
    let mut limit = 20usize;
    if let Some(v) = flag_value(args, &["-n", "--lines"]) {
        if let Ok(n) = v.parse::<i64>() {
            if n > 0 {
                limit = n as usize;
            }
        }
    }
    let (c, _cfg) = match ensure_daemon() {
        Ok(v) => v,
        Err(err) => {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    };
    let c = c.with_timeout(Duration::from_secs(5));
    let logs = match c.logs() {
        Ok(logs) => logs,
        Err(err) => {
            log_error("logs", &err_attr(err));
            return 1;
        }
    };
    if has_flag(args, &["--json", "-j"]) {
        println!("{}", daemon::logs_to_j(&logs).pretty());
        return 0;
    }
    let logs = if logs.len() > limit {
        &logs[logs.len() - limit..]
    } else {
        &logs[..]
    };
    for entry in logs {
        let time = timefmt::format_log_time(entry.time);
        let time = time.get(11..).unwrap_or(&time);
        println!(
            "{} {:<5} {}",
            time,
            entry.level.to_uppercase(),
            entry.message
        );
    }
    0
}

fn run_gain(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("usage: sawt gain 1.5x");
        return 2;
    }
    let gain = match config::parse_gain(&args[0]) {
        Ok(gain) => gain,
        Err(err) => {
            log_error("gain", &err_attr(err));
            return 2;
        }
    };
    let (c, _cfg) = match ensure_daemon() {
        Ok(v) => v,
        Err(err) => {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    match remaining_client(&c, deadline).gain(gain) {
        Ok(()) => {
            println!("gain set to {gain:.2}x");
            0
        }
        Err(err) => {
            log_error("gain", &err_attr(err));
            1
        }
    }
}

fn run_mute(args: &[String]) -> i32 {
    let (c, _cfg) = match ensure_daemon() {
        Ok(v) => v,
        Err(err) => {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mode = args
        .iter()
        .find(|a| !a.is_empty())
        .map(|a| a.to_lowercase())
        .unwrap_or_default();
    let mute = match mode.as_str() {
        "" | "toggle" => match remaining_client(&c, deadline).status() {
            Ok(st) => !st.mute,
            Err(err) => {
                log_error("status", &err_attr(err));
                return 1;
            }
        },
        "on" | "true" | "1" | "mute" => true,
        "off" | "false" | "0" | "unmute" => false,
        _ => {
            eprintln!("usage: sawt mute [on|off|toggle]");
            return 2;
        }
    };
    match remaining_client(&c, deadline).mute(mute) {
        Ok(()) => {
            if mute {
                println!("muted");
            } else {
                println!("unmuted");
            }
            0
        }
        Err(err) => {
            log_error("mute", &err_attr(err));
            1
        }
    }
}

// ---------------------------------------------------------------------------
// Host audio devices and diagnostics
// ---------------------------------------------------------------------------

fn run_audio(args: &[String]) -> i32 {
    let cfg = match config::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            log_error("config", &err_attr(err));
            return 1;
        }
    };
    let sub = args
        .first()
        .map(|s| s.to_lowercase())
        .unwrap_or_else(|| "list".to_string());
    match sub.as_str() {
        "list" | "ls" => {
            let as_json = has_flag(args, &["--json", "-j"]);
            list_audio_devices(&cfg, as_json)
        }
        "device" | "set" => {
            if args.len() < 2 {
                eprintln!("usage: sawt audio device \"CABLE Input\"");
                return 2;
            }
            set_audio_device(&cfg, &args[1..].join(" "))
        }
        "test" | "selftest" => run_audio_test(&cfg, args),
        _ => {
            eprintln!("unknown audio subcommand {sub:?}\n");
            eprintln!("usage: sawt audio [list | device NAME]");
            2
        }
    }
}

fn list_audio_devices(cfg: &Config, as_json: bool) -> i32 {
    let devices = match audio::list_devices() {
        Ok(devices) => devices,
        Err(err) => {
            log_error("audio", &err_attr(err));
            return 1;
        }
    };
    #[cfg(windows)]
    let pattern = &cfg.audio.device_match;
    #[cfg(not(windows))]
    let pattern = &cfg.audio.source_name;
    let (matched, have_match) = audio::match_device(&devices, pattern);
    if as_json {
        let mut fields = vec![
            ("device_match".to_string(), J::str(&cfg.audio.device_match)),
            ("source".to_string(), J::str(&cfg.audio.source_name)),
        ];
        let matched_name = if have_match {
            matched.display_name()
        } else {
            String::new()
        };
        if !matched_name.is_empty() {
            fields.push(("matched".to_string(), J::str(matched_name)));
        }
        let devices_j = if devices.is_empty() {
            J::Null
        } else {
            J::Arr(devices.iter().map(|d| d.to_j()).collect())
        };
        fields.push(("devices".to_string(), devices_j));
        println!("{}", J::Obj(fields).pretty());
        return 0;
    }
    #[cfg(windows)]
    println!(
        "{:<11} {} (WASAPI render endpoint)",
        "device match:", cfg.audio.device_match
    );
    #[cfg(not(windows))]
    println!(
        "{:<11} {} (created on demand)",
        "source:", cfg.audio.source_name
    );
    if devices.is_empty() {
        println!("  no audio devices found");
        return 0;
    }
    for d in &devices {
        let marker = if have_match && d.id == matched.id {
            "*"
        } else {
            " "
        };
        println!("  {} {:<46} {}", marker, d.display_name(), d.state);
    }
    0
}

fn set_audio_device(cfg: &Config, name: &str) -> i32 {
    let name = name.trim();
    if name.is_empty() {
        eprintln!("usage: sawt audio device \"CABLE Input\"");
        return 2;
    }
    let mut saved = false;
    if let Ok(token) = config::load_api_token() {
        let c = Client::new(&cfg.daemon.web_addr, &token);
        if c.alive() {
            let deadline = Instant::now() + Duration::from_secs(5);
            if let Ok(mut cur) = remaining_client(&c, deadline).config() {
                cur.audio.device_match = name.to_string();
                if let Ok(updated) = remaining_client(&c, deadline).set_config(&cur) {
                    if updated.audio.device_match == name {
                        saved = true;
                    }
                }
            }
        }
    }
    if !saved {
        let mut cfg = cfg.clone();
        cfg.audio.device_match = name.to_string();
        if let Err(err) = cfg.save() {
            log_error("config", &err_attr(err));
            return 1;
        }
    }
    println!("device match: {name}");
    #[cfg(windows)]
    println!("device_match selects the WASAPI render endpoint on Windows (default: CABLE Input).");
    #[cfg(not(windows))]
    println!(
        "device_match is only used on Windows; Linux creates its own PipeWire/PulseAudio source."
    );
    0
}

fn run_audio_test(cfg: &Config, args: &[String]) -> i32 {
    if let Ok(token) = config::load_api_token() {
        let c = Client::new(&cfg.daemon.web_addr, &token);
        if c.alive() {
            eprintln!("the daemon is running; stop it first (sawt shutdown) so the test does not disturb a live stream");
            return 1;
        }
    }
    let mut seconds: i64 = 3;
    if let Some(v) = flag_value(args, &["-d", "--seconds"]) {
        if let Ok(n) = v.parse::<i64>() {
            if n > 0 && n <= 30 {
                seconds = n;
            }
        }
    }
    let src = match audio::create_source(&cfg.audio) {
        Ok(src) => src,
        Err(err) => {
            log_error("audio", &err_attr(err));
            return 1;
        }
    };
    if let Err(err) = src.start() {
        log_error("audio", &err_attr(err));
        return 1;
    }
    let mut rate = cfg.audio.rate;
    let mut channels = cfg.audio.channels;
    let mut frame_ms = cfg.audio.frame_ms;
    if rate <= 0 {
        rate = 48000;
    }
    if channels <= 0 {
        channels = 1;
    }
    if frame_ms <= 0 {
        frame_ms = 20;
    }
    let frame_bytes = rate * frame_ms / 1000 * channels * 2;
    let mut frame = vec![0u8; frame_bytes.max(0) as usize];
    let interval = Duration::from_millis(frame_ms as u64);
    let frames = seconds * 1000 / frame_ms as i64;
    println!("writing {seconds} s of 440 Hz to {}", src.name());
    println!("select this device as the microphone in a recording app to verify it");
    let start = Instant::now();
    let mut phase = 0.0f64;
    for i in 0..frames {
        dsp::tone(&mut frame, rate, channels, 440.0, &mut phase);
        src.write(&frame);
        let due = start + interval * (i as u32 + 1);
        let now = Instant::now();
        if due > now {
            thread::sleep(due - now);
        }
    }
    thread::sleep(Duration::from_millis(200));
    let stats = src.stats();
    println!(
        "wrote {} bytes, {} frames dropped",
        stats.written, stats.dropped
    );
    let _ = src.close();
    0
}

struct DoctorCheck {
    name: String,
    status: String,
    detail: String,
}

fn go_arch_from(arch: &str, big_endian: bool) -> String {
    match arch {
        "x86_64" | "amd64" => "amd64".to_string(),
        "aarch64" | "arm64" => "arm64".to_string(),
        "x86" | "i386" | "i686" | "386" => "386".to_string(),
        "arm" => "arm".to_string(),
        "powerpc64" | "powerpc" => {
            if big_endian {
                "ppc64".to_string()
            } else {
                "ppc64le".to_string()
            }
        }
        "mips" => {
            if big_endian {
                "mips".to_string()
            } else {
                "mipsle".to_string()
            }
        }
        "mips64" => {
            if big_endian {
                "mips64".to_string()
            } else {
                "mips64le".to_string()
            }
        }
        "riscv64" => "riscv64".to_string(),
        "s390x" => "s390x".to_string(),
        "loongarch64" | "loong64" => "loong64".to_string(),
        "sparc64" => "sparc64".to_string(),
        "m68k" => "m68k".to_string(),
        "sh4" | "sh" => "sh4".to_string(),
        other => other.to_string(),
    }
}

fn go_arch() -> String {
    go_arch_from(env::consts::ARCH, cfg!(target_endian = "big"))
}

#[cfg(not(windows))]
fn run_doctor(args: &[String]) -> i32 {
    let as_json = has_flag(args, &["--json", "-j"]);
    let cfg_res = config::load();
    let cfg_err = cfg_res.as_ref().err().cloned();
    let cfg = cfg_res.unwrap_or_else(|_| Config::new_default());
    let distro = host::detect_distro();
    let mut checks: Vec<DoctorCheck> = Vec::new();
    let mut add = |name: &str, status: &str, detail: String| {
        checks.push(DoctorCheck {
            name: name.to_string(),
            status: status.to_string(),
            detail,
        });
    };

    if let Some(err) = &cfg_err {
        add("config", "fail", err.clone());
    } else if let Err(err) = config::ensure_private_dir(&config::dir()) {
        add("config", "fail", err.to_string());
    } else {
        add("config", "ok", config::dir().to_string_lossy().into_owned());
    }

    match audio::available() {
        Err(err) => {
            let detail = if proc::look_path("pactl").is_none() {
                let hint = if distro.known() {
                    format!("install with: {}", distro.install_command)
                } else {
                    format!("common commands: {}", host::common_commands_text())
                };
                format!(
                    "pactl not found; virtual microphone needs PipeWire or PulseAudio + pulseaudio-utils ({hint}); the daemon creates {} when it starts",
                    cfg.audio.source_name
                )
            } else {
                format!(
                    "PulseAudio/PipeWire not reachable ({err}); the daemon creates {} when it starts",
                    cfg.audio.source_name
                )
            };
            add("audio", "warn", detail);
        }
        Ok(()) => add(
            "audio",
            "ok",
            format!(
                "PipeWire/PulseAudio ready; source {}",
                cfg.audio.source_name
            ),
        ),
    }

    let mut daemon_running = false;
    if let Ok(token) = config::load_api_token() {
        let c = Client::new(&cfg.daemon.web_addr, &token);
        daemon_running = c.alive();
    }
    if daemon_running {
        add(
            "daemon",
            "ok",
            format!("running on {}", cfg.daemon.web_addr),
        );
    } else {
        add(
            "daemon",
            "warn",
            "not running (sawt daemon, or: sawt status --start)".to_string(),
        );
    }

    if let Some(path) = proc::look_path(&proc::adb_program()) {
        add("adb", "ok", path.to_string_lossy().into_owned());
    } else {
        add(
            "adb",
            "warn",
            format!(
                "not found; USB/ADB needs Android platform-tools. {} (Wi-Fi still works)",
                host::adb_install_hint(&distro)
            ),
        );
    }

    let mut session_type = env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if session_type.is_empty() {
        session_type = "unknown".to_string();
    }
    let mut session_detail = session_type;
    if !desktop.is_empty() {
        session_detail.push_str(" · ");
        session_detail.push_str(&desktop);
    }
    let has_display = browser::has_display();
    if has_display {
        add("session", "ok", session_detail);
    } else {
        add(
            "session",
            "warn",
            format!(
                "{session_detail} · no DISPLAY/WAYLAND_DISPLAY; `sawt web` will print the URL instead of opening a browser"
            ),
        );
    }

    if let Some(bin) = browser::first_browser() {
        add("browser", "ok", bin);
    } else {
        add(
            "browser",
            "warn",
            "no browser opener found; install xdg-utils or set $BROWSER (sawt web prints the URL)"
                .to_string(),
        );
    }

    match autostart::status() {
        Err(err) => add("autostart", "warn", err),
        Ok(st) => {
            if st.enabled {
                let mut status = "ok".to_string();
                let mut detail = format!("{} · {}", st.layer, st.path);
                if st.detected != autostart::LAYER_NONE && st.layer != st.detected {
                    status = "warn".to_string();
                    detail.push_str(&format!(
                        " · detected {}; run `sawt autostart on` to switch",
                        st.detected
                    ));
                }
                if !st.up_to_date {
                    status = "warn".to_string();
                    detail.push_str(" · outdated; run `sawt autostart on`");
                }
                for l in &st.layers {
                    if l.enabled && l.layer != st.layer {
                        status = "warn".to_string();
                        detail.push_str(&format!(" · duplicate {}", l.layer));
                    }
                }
                add("autostart", &status, detail);
            } else {
                let mut detail = "disabled".to_string();
                if st.detected != autostart::LAYER_NONE {
                    detail.push_str(&format!(" · detected {}", st.detected));
                }
                if !st.manual.is_empty() {
                    detail.push_str(&format!(" · manual: {}", st.manual));
                }
                add("autostart", "warn", detail);
            }
        }
    }

    if proc::look_path("systemctl").is_some() {
        let out = proc::run_command(
            "systemctl",
            &["--user".to_string(), "show-environment".to_string()],
            Duration::from_secs(2),
            None,
        );
        let ok = matches!(out, Ok(ref o) if o.success);
        if ok {
            add("systemd", "ok", "user manager reachable".to_string());
        } else {
            add(
                "systemd",
                "warn",
                "user manager not reachable; systemd autostart will not work".to_string(),
            );
        }
    } else {
        add(
            "systemd",
            "warn",
            "systemctl not found; systemd autostart is unavailable (sawt autostart also supports OpenRC/pam_openrc, dinit and an XDG fallback)".to_string(),
        );
    }

    let runtime_dir = config::runtime_dir();
    if !runtime_dir.as_os_str().is_empty() {
        match config::ensure_private_dir(&runtime_dir) {
            Ok(()) => add("runtime", "ok", runtime_dir.to_string_lossy().into_owned()),
            Err(err) => add("runtime", "fail", err.to_string()),
        }
    }

    let failed = checks.iter().any(|c| c.status == "fail");
    if as_json {
        let checks_j = J::Arr(
            checks
                .iter()
                .map(|c| {
                    J::Obj(vec![
                        ("name".to_string(), J::str(&c.name)),
                        ("status".to_string(), J::str(&c.status)),
                        ("detail".to_string(), J::str(&c.detail)),
                    ])
                })
                .collect(),
        );
        let root = J::Obj(vec![
            ("version".to_string(), J::str(VERSION)),
            ("os".to_string(), J::str("linux")),
            ("arch".to_string(), J::str(go_arch())),
            ("ok".to_string(), J::Bool(!failed)),
            ("checks".to_string(), checks_j),
        ]);
        println!("{}", root.pretty());
        return if failed { 1 } else { 0 };
    }

    println!("{APP} {VERSION} (linux/{})\n", go_arch());
    for c in &checks {
        println!("  [{:<4}] {:<7} {}", c.status, c.name, c.detail);
    }
    let distro_info = if distro.known() {
        format!(
            "distro {} ({}) · install: {}",
            distro.pretty_name, distro.id, distro.install_command
        )
    } else {
        format!(
            "distro {} ({}) · unknown package manager; {}",
            distro.pretty_name,
            distro.id,
            host::common_commands_text()
        )
    };
    println!("\n  [info] {distro_info}");
    let avahi = if proc::look_path("avahi-browse").is_some() {
        "avahi-browse present"
    } else {
        "avahi-browse not found (optional mDNS discovery fallback)"
    };
    println!("  [info] optional discovery: {avahi}");
    let phone = host::phone_status(Duration::from_secs(2));
    println!("  [info] phone: {}", phone.state);
    println!("  [info] {}", phone.detail);
    println!("  [info] {}", host::CLOSING_PAGE_EN);
    println!("  [info] {}", host::CLOSING_PAGE_AR);
    println!();
    if failed {
        println!("some checks failed");
        1
    } else {
        println!("no blocking problems");
        0
    }
}

#[cfg(windows)]
fn run_doctor(args: &[String]) -> i32 {
    let as_json = has_flag(args, &["--json", "-j"]);
    let cfg_res = config::load();
    let cfg_err = cfg_res.as_ref().err().cloned();
    let cfg = cfg_res.unwrap_or_else(|_| Config::new_default());
    let mut checks: Vec<DoctorCheck> = Vec::new();
    let mut add = |name: &str, status: &str, detail: String| {
        checks.push(DoctorCheck {
            name: name.to_string(),
            status: status.to_string(),
            detail,
        });
    };

    if let Some(err) = &cfg_err {
        add("config", "fail", err.clone());
    } else if let Err(err) = config::ensure_private_dir(&config::dir()) {
        add("config", "fail", err.to_string());
    } else {
        add("config", "ok", config::dir().to_string_lossy().into_owned());
    }

    let audio_pattern = if cfg.audio.device_match.trim().is_empty() {
        audio::DEFAULT_DEVICE_MATCH.to_string()
    } else {
        cfg.audio.device_match.trim().to_string()
    };
    let req = sawt_rust::requirements::requirements_report(&audio_pattern);

    let audio_status = if req.vbcable.state == "active" {
        "ok"
    } else {
        "warn"
    };
    add(
        "audio",
        audio_status,
        format!("{} · {}", req.vbcable.detail_en, req.vbcable.detail_ar),
    );

    let mut daemon_running = false;
    if let Ok(token) = config::load_api_token() {
        let c = Client::new(&cfg.daemon.web_addr, &token);
        daemon_running = c.alive();
    }
    if daemon_running {
        add(
            "daemon",
            "ok",
            format!("running on {}", cfg.daemon.web_addr),
        );
    } else {
        add(
            "daemon",
            "warn",
            "not running (sawt daemon, or: sawt status --start)".to_string(),
        );
    }

    let phone = host::phone_status(Duration::from_secs(2));
    let pt = &req.platform_tools;
    if pt.present {
        let mut detail = pt.path.clone();
        if !pt.method.is_empty() {
            detail.push_str(&format!(" ({})", pt.method));
        }
        detail.push_str(&format!(" · {} · {}", pt.detail_en, pt.detail_ar));
        let phone_problem = matches!(
            phone.state,
            "unauthorized" | "offline" | "usb_debugging_off" | "no_permissions" | "error"
        );
        if phone_problem {
            detail.push_str(&format!(" · {} · {}", phone.detail, phone.detail_ar));
            add("adb", "warn", detail);
        } else {
            if !phone.detail_ar.is_empty() {
                detail.push_str(&format!(" · {}", phone.detail_ar));
            }
            add("adb", "ok", detail);
        }
    } else {
        add(
            "adb",
            "warn",
            format!(
                "{} · {} · {}",
                pt.detail_en,
                pt.detail_ar,
                host::windows_adb_hint()
            ),
        );
    }

    match autostart::status() {
        Err(err) => add("autostart", "warn", err),
        Ok(st) => {
            if st.enabled {
                let mut status = "ok".to_string();
                let mut detail = format!("{} · {}", st.layer, st.path);
                if !st.up_to_date {
                    status = "warn".to_string();
                    detail.push_str(" · outdated; run `sawt autostart on`");
                }
                add("autostart", &status, detail);
            } else {
                add(
                    "autostart",
                    "warn",
                    format!(
                        "disabled (opt-in) · detected {} · run `sawt autostart on` to add the HKCU Run value",
                        st.detected
                    ),
                );
            }
        }
    }

    if browser::first_browser().is_some() {
        add(
            "browser",
            "ok",
            "Windows shell (ShellExecuteW) available".to_string(),
        );
    } else {
        add(
            "browser",
            "warn",
            "ShellExecuteW browser launcher unavailable; $BROWSER is invalid (sawt web prints the URL)"
                .to_string(),
        );
    }

    let runtime_dir = config::runtime_dir();
    if !runtime_dir.as_os_str().is_empty() {
        match config::ensure_private_dir(&runtime_dir) {
            Ok(()) => add("runtime", "ok", runtime_dir.to_string_lossy().into_owned()),
            Err(err) => add("runtime", "fail", err.to_string()),
        }
    }

    let firewall_status = if req.firewall.needs_attention {
        "warn"
    } else if req.firewall.supported {
        "ok"
    } else {
        "info"
    };
    add(
        "firewall",
        firewall_status,
        format!("{} · {}", req.firewall.detail_en, req.firewall.detail_ar),
    );

    let failed = checks.iter().any(|c| c.status == "fail");
    if as_json {
        let checks_j = J::Arr(
            checks
                .iter()
                .map(|c| {
                    J::Obj(vec![
                        ("name".to_string(), J::str(&c.name)),
                        ("status".to_string(), J::str(&c.status)),
                        ("detail".to_string(), J::str(&c.detail)),
                    ])
                })
                .collect(),
        );
        let root = J::Obj(vec![
            ("version".to_string(), J::str(VERSION)),
            ("platform".to_string(), J::str("windows")),
            ("os".to_string(), J::str("windows")),
            ("arch".to_string(), J::str(go_arch())),
            ("ok".to_string(), J::Bool(!failed)),
            ("checks".to_string(), checks_j),
            ("requirements".to_string(), req.to_j()),
        ]);
        println!("{}", root.pretty());
        return if failed { 1 } else { 0 };
    }

    println!("{APP} {VERSION} (windows/{})\n", go_arch());
    for c in &checks {
        println!("  [{:<4}] {:<7} {}", c.status, c.name, c.detail);
    }
    println!(
        "\n  [info] platform Windows · config {} · log {}",
        config::path().display(),
        daemon_log_path().display()
    );
    println!(
        "  [info] requirements all ok: {} · platform_tools present={} · VB-CABLE state={} present={} active={} · firewall needs_attention={}",
        req.all_ok,
        req.platform_tools.present,
        req.vbcable.state,
        req.vbcable.present,
        req.vbcable.active,
        req.firewall.needs_attention
    );
    if req.platform_tools.present {
        println!(
            "  [info] platform tools: present at {} ({})",
            req.platform_tools.path, req.platform_tools.method
        );
    } else {
        println!(
            "  [info] platform tools: missing (USB/ADB needs Android Platform-Tools; Wi-Fi works without it)"
        );
    }
    println!("  [info] platform tools: {}", req.platform_tools.detail_ar);
    println!(
        "  [info] VB-CABLE: {} · {}",
        req.vbcable.detail_en, req.vbcable.detail_ar
    );
    println!(
        "  [info] links: Platform-Tools {} · download {} · terms {}",
        sawt_rust::requirements::PLATFORM_TOOLS_PAGE_URL,
        sawt_rust::requirements::PLATFORM_TOOLS_DOWNLOAD_URL,
        sawt_rust::requirements::ANDROID_SDK_TERMS_URL
    );
    println!(
        "  [info] VB-CABLE page {} · donation {} · origin {} (Sawt+ is not affiliated with VB-Audio)",
        sawt_rust::requirements::VBCABLE_PAGE_URL,
        sawt_rust::requirements::VBCABLE_DONATION_URL,
        sawt_rust::requirements::VB_AUDIO_ORIGIN_URL
    );
    println!(
        "  [info] optional discovery: mDNS multicast + local /24 scan; avahi-browse is not used on Windows (if blocked use sawt pair IP:8765 CODE)"
    );
    println!("  [info] phone: {}", phone.state);
    println!("  [info] {}", phone.detail);
    if !phone.detail_ar.is_empty() {
        println!("  [info] {}", phone.detail_ar);
    }
    println!("  [info] {}", host::CLOSING_PAGE_EN);
    println!("  [info] {}", host::CLOSING_PAGE_AR);
    println!();
    if failed {
        println!("some checks failed");
        1
    } else {
        println!("no blocking problems");
        0
    }
}

fn run_auto_launch(args: &[String]) -> i32 {
    let (c, _cfg) = match ensure_daemon() {
        Ok(v) => v,
        Err(err) => {
            log_error("daemon", &err_attr(err));
            return 1;
        }
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut cfg = match remaining_client(&c, deadline).config() {
        Ok(cfg) => cfg,
        Err(err) => {
            log_error("config", &err_attr(err));
            return 1;
        }
    };
    if args.is_empty() {
        println!("{}", if cfg.daemon.launch_app { "on" } else { "off" });
        return 0;
    }
    let next = match args[0].to_lowercase().as_str() {
        "on" | "true" | "1" => true,
        "off" | "false" | "0" => false,
        _ => {
            eprintln!("usage: sawt autolaunch [on|off]");
            return 2;
        }
    };
    cfg.daemon.launch_app = next;
    if let Err(err) = remaining_client(&c, deadline).set_config(&cfg) {
        log_error("autolaunch", &err_attr(err));
        return 1;
    }
    if next {
        println!("USB auto-launch enabled");
    } else {
        println!("USB auto-launch disabled");
    }
    0
}

fn run_autostart(args: &[String]) -> i32 {
    let action = args
        .iter()
        .find(|a| !a.is_empty())
        .map(|a| a.to_lowercase())
        .unwrap_or_else(|| "status".to_string());
    match action.as_str() {
        "status" => {
            let st = match autostart::status() {
                Ok(st) => st,
                Err(err) => {
                    log_error("autostart", &err_attr(err));
                    return 1;
                }
            };
            if st.enabled {
                println!("enabled ({})", st.layer);
            } else {
                println!("disabled");
            }
            print!("detected: {}", st.detected);
            if !st.reason.is_empty() {
                print!(" — {}", st.reason);
            }
            println!();
            if !st.path.is_empty() {
                println!("path: {}", st.path);
            }
            if st.enabled && !st.up_to_date {
                println!("note: the entry points at an older binary; run `sawt autostart on` to refresh it");
            }
            if st.enabled && st.detected != autostart::LAYER_NONE && st.layer != st.detected {
                println!(
                    "note: detected {} but {} is enabled; run `sawt autostart on` to switch",
                    st.detected, st.layer
                );
            }
            for l in &st.layers {
                if l.enabled && l.layer != st.layer {
                    println!(
                        "warning: {} is also enabled ({}); run `sawt autostart off` then `on`",
                        l.layer, l.path
                    );
                }
            }
            if !st.enabled && !st.manual.is_empty() {
                println!("manual: add this line to your window manager startup:");
                println!("  {}", st.manual);
            }
            0
        }
        "on" | "enable" => {
            let st = match autostart::enable() {
                Ok(st) => st,
                Err(err) => {
                    log_error("autostart", &err_attr(err));
                    return 1;
                }
            };
            if st.enabled {
                println!("autostart enabled ({}): {}", st.layer, st.path);
                return 0;
            }
            println!("no supported autostart mechanism detected: {}", st.reason);
            if !st.manual.is_empty() {
                println!("add this line to your window manager startup:");
                println!("  {}", st.manual);
            }
            0
        }
        "off" | "disable" => {
            if let Err(err) = autostart::disable() {
                log_error("autostart", &err_attr(err));
                return 1;
            }
            println!("autostart disabled");
            0
        }
        _ => {
            eprintln!("usage: sawt autostart [on|off|status]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// ADB, desktop, build, install
// ---------------------------------------------------------------------------

fn run_adb(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("usage: sawt adb [devices|pair|connect|disconnect|run|install]");
        return 2;
    }
    if !adb::available() {
        let hint = host::adb_install_hint(&host::detect_distro());
        log_error(&format!("adb not found; {hint}"), &[]);
        return 1;
    }
    let ctx_deadline = Instant::now() + Duration::from_secs(90);
    match args[0].as_str() {
        "devices" | "ls" => {
            let (devices, restarted, err) = adb::devices_fresh(Duration::from_secs(10), None);
            if let Some(err) = err {
                log_error("adb devices", &err_attr(err));
                return 1;
            }
            if restarted {
                eprintln!("adb server was stale; restarted it");
            }
            for d in &devices {
                println!("{:<24} {:<12} {}", d.serial, d.state, d.model);
            }
            let usb = adb::usb_adb_interface_present();
            let distro = host::detect_distro();
            let path = proc::look_path(&proc::adb_program())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let phone = host::classify_phone(true, &path, Ok(devices.clone()), usb, &distro);
            if phone.state != "ok" {
                eprintln!("{}", phone.detail);
            }
            0
        }
        "pair" => {
            if args.len() < 3 {
                eprintln!("usage: sawt adb pair HOST:PORT CODE");
                return 2;
            }
            let m = adb::Manager::new("");
            if let Err(err) = m.pair(&args[1], &args[2]) {
                log_error("adb pair", &err_attr(err));
                return 1;
            }
            println!("paired successfully");
            0
        }
        "connect" => {
            if args.len() < 2 {
                eprintln!("usage: sawt adb connect HOST:PORT");
                return 2;
            }
            let m = adb::Manager::new("");
            if let Err(err) = m.connect(&args[1]) {
                log_error("adb connect", &err_attr(err));
                return 1;
            }
            println!("connected");
            0
        }
        "disconnect" => {
            let addr = args.get(1).cloned().unwrap_or_default();
            let m = adb::Manager::new("");
            if let Err(err) = m.disconnect(&addr) {
                log_error("adb disconnect", &err_attr(err));
                return 1;
            }
            0
        }
        "run" => {
            let serial = serial_flag(&args[1..]);
            let (c, _cfg) = match ensure_daemon() {
                Ok(v) => v,
                Err(err) => {
                    log_error("daemon", &err_attr(err));
                    return 1;
                }
            };
            if let Err(err) = remaining_client(&c, ctx_deadline).connect(&format!("adb:{serial}")) {
                log_error("adb run", &err_attr(err));
                return 1;
            }
            let (st, err) = wait_streaming(&c, Duration::from_secs(60), ctx_deadline);
            if let Some(err) = err {
                log_error("adb run", &err_attr(err));
                print_status_opt(st.as_ref(), false);
                return 1;
            }
            println!("streaming started over ADB");
            print_status_opt(st.as_ref(), false);
            0
        }
        "install" => {
            if args.len() < 2 {
                eprintln!("usage: sawt adb install path/to/app.apk");
                return 2;
            }
            let serial = serial_flag(&args[2..]);
            let remaining = ctx_deadline.saturating_duration_since(Instant::now());
            let timeout = if remaining.is_zero() {
                Duration::from_millis(1)
            } else {
                remaining
            };
            if let Err(err) = adb::install_with_timeout(&args[1], &serial, timeout) {
                log_error("adb install", &err_attr(err));
                return 1;
            }
            println!("installed");
            0
        }
        other => {
            eprintln!("unknown adb command {other:?}");
            2
        }
    }
}

#[cfg(not(windows))]
fn self_binary() -> Result<String, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    Ok(exe.to_string_lossy().into_owned())
}

#[cfg(not(windows))]
fn print_warnings(warnings: &[String]) {
    for w in warnings {
        eprintln!("warning: {w}");
    }
}

#[cfg(windows)]
fn run_desktop(_args: &[String]) -> i32 {
    eprintln!(
        "sawt desktop: desktop shortcuts are managed by the Windows installer on Windows (this command is Linux-only)"
    );
    2
}

#[cfg(not(windows))]
fn run_desktop(args: &[String]) -> i32 {
    let action = if !args.is_empty() && !args[0].starts_with('-') {
        args[0].clone()
    } else {
        "status".to_string()
    };
    let with_desktop = has_flag(args, &["--desktop", "-d"]);
    let binary = match self_binary() {
        Ok(b) => b,
        Err(err) => {
            eprintln!("sawt: {err}");
            return 1;
        }
    };
    match action.as_str() {
        "install" | "add" => match desktop::install(&binary, with_desktop) {
            Err(err) => {
                eprintln!("desktop install: {err}");
                1
            }
            Ok(res) => {
                println!(
                    "Installed {} desktop entry and {} icon(s):",
                    res.written.len(),
                    res.icons.len()
                );
                for path in &res.written {
                    println!("  {path}");
                }
                for path in &res.removed {
                    println!("Removed legacy entry: {path}");
                }
                if !with_desktop {
                    println!("\nTip: add --desktop to also place a launcher copy on the desktop.");
                }
                print_warnings(&res.warnings);
                println!("\nThe entry calls {binary}");
                println!("Re-run this command after moving or replacing the binary.");
                0
            }
        },
        "remove" | "uninstall" | "rm" => match desktop::remove() {
            Err(err) => {
                eprintln!("desktop remove: {err}");
                1
            }
            Ok(res) => {
                if res.removed.is_empty() {
                    println!("Nothing to remove.");
                } else {
                    println!("Removed {} file(s):", res.removed.len());
                    for path in &res.removed {
                        println!("  {path}");
                    }
                }
                print_warnings(&res.warnings);
                0
            }
        },
        "status" | "check" => match desktop::check(&binary) {
            Err(err) => {
                eprintln!("desktop status: {err}");
                1
            }
            Ok(rep) => {
                println!("binary   {binary}");
                println!("menu     {}", rep.paths.apps);
                println!("desktop  {}", rep.paths.desktop);
                println!();
                for item in &rep.items {
                    let state = if !item.present && item.optional {
                        "optional"
                    } else if !item.present {
                        "missing"
                    } else if !item.up_to_date {
                        "outdated"
                    } else {
                        "ok"
                    };
                    let label = if item.optional {
                        let base = Path::new(&item.path)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| item.path.clone());
                        format!("{base}  (desktop copy)")
                    } else {
                        item.path.clone()
                    };
                    println!("  {state:<9} {label}");
                }
                if !rep.ok {
                    println!(
                        "\nRun `sawt desktop install` to fix this (add --desktop for the desktop copy)."
                    );
                    1
                } else {
                    0
                }
            }
        },
        other => {
            eprintln!("unknown desktop action {other:?} (use install, remove, or status)");
            2
        }
    }
}

fn run_build() -> i32 {
    let task = if env::var("SAWT_PROFILE").unwrap_or_default() == "release" {
        ":app:assembleRelease"
    } else {
        ":app:assembleDebug"
    };
    run_gradle(task)
}

fn run_install(args: &[String]) -> i32 {
    let mut apk = if env::var("SAWT_PROFILE").unwrap_or_default() == "release" {
        "app/build/outputs/apk/release/app-release.apk".to_string()
    } else {
        "app/build/outputs/apk/debug/app-debug.apk".to_string()
    };
    if let Some(a) = args.first() {
        apk = a.clone();
    }
    let abs = match desktop::abs_path(&apk) {
        Ok(abs) => abs,
        Err(err) => {
            log_error("resolve apk", &err_attr(err));
            return 1;
        }
    };
    if let Err(err) = adb::install(&abs, "") {
        log_error("install", &err_attr(err));
        return 1;
    }
    0
}

fn run_gradle(task: &str) -> i32 {
    let gradlew = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    if fs::metadata(gradlew).is_err() {
        log_error(
            if cfg!(windows) {
                "gradlew.bat not found; run from the project root"
            } else {
                "gradlew not found; run from the project root"
            },
            &[],
        );
        return 1;
    }
    let status = Command::new(gradlew)
        .arg(task)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();
    match status {
        Ok(s) if s.success() => 0,
        Ok(s) => {
            let msg = match s.code() {
                Some(code) => format!("exit status {code}"),
                None => "signal: killed".to_string(),
            };
            log_error("gradle", &[("task", task.to_string()), ("err", msg)]);
            1
        }
        Err(err) => {
            log_error(
                "gradle",
                &[("task", task.to_string()), ("err", err.to_string())],
            );
            1
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

#[cfg(not(windows))]
fn print_help() {
    print!(
        r#"Sawt+ - use an Android device as a wireless microphone

Usage:
  sawt [command]

Commands:
  daemon              Run the headless daemon and local web API in this terminal
  shutdown            Stop a daemon running in the background
  web [--no-open]     Open the browser interface (starts the daemon if needed)
  status [--json] [--start]  Show state; --start launches the daemon
  logs [-n N]         Show recent daemon log lines
  discover            Scan for Wi-Fi and USB/ADB devices
  pair TARGET CODE    Pair by host:port and code (also accepts a sawtplus:// URI)
  pair --no-connect   Pair only, do not start streaming
  unpair [TARGET]     Forget a saved pairing (default: current device)
  connect [TARGET]    Connect and stream (target: host:port, name, or adb:SERIAL)
  disconnect, stop    Stop streaming
  gain 1.5x           Set input level (0..8, or 0%..800%)
  mute [on|off]       Mute or unmute the microphone (default: toggle)
  audio [list]        List host audio devices (Windows: VB-CABLE "CABLE Input")
  audio device NAME   Choose the Windows playback endpoint to write into
  audio test [-d N]   Play a short tone to verify the audio path (daemon stopped)
  doctor [--json]     Check the host: audio, daemon, adb, browser, session, autostart
  autostart [on|off]  Start the daemon with the desktop session (XDG autostart)
  autolaunch [on|off] Launch the phone app over USB when it is not running
  adb <cmd>           USB/ADB: devices, pair, connect, disconnect, run, install
  desktop [action]    Linux shortcuts: install, remove, status [--desktop]
  version             Print the version
  help                Show this help

Most commands start the headless daemon automatically if it is not running;
status stays read-only unless you pass --start.
The daemon log is at ~/.config/sawt-plus/daemon.log.

Environment:
  SAWT_NO_AUTOSTART         set to 1 to require an explicit daemon
  ANDROID_SERIAL            ADB serial for the USB/ADB transport
"#
    );
}

#[cfg(windows)]
fn print_help() {
    print!(
        r#"Sawt+ - use an Android device as a wireless microphone

Usage:
  sawt [command]

Commands:
  daemon              Run the headless daemon and local web API in this terminal
  shutdown            Stop a daemon running in the background
  web [--no-open]     Open the browser interface (starts the daemon if needed)
  status [--json] [--start]  Show state; --start launches the daemon
  logs [-n N]         Show recent daemon log lines
  discover            Scan for Wi-Fi and USB/ADB devices
  pair TARGET CODE    Pair by host:port and code (also accepts a sawtplus:// URI)
  pair --no-connect   Pair only, do not start streaming
  unpair [TARGET]     Forget a saved pairing (default: current device)
  connect [TARGET]    Connect and stream (target: host:port, name, or adb:SERIAL)
  disconnect, stop    Stop streaming
  gain 1.5x           Set input level (0..8, or 0%..800%)
  mute [on|off]       Mute or unmute the microphone (default: toggle)
  audio [list]        List host audio devices (Windows: VB-CABLE "CABLE Input")
  audio device NAME   Choose the Windows playback endpoint to write into
  audio test [-d N]   Play a short tone to verify the audio path (daemon stopped)
  doctor [--json]     Check the host: audio, daemon, adb, browser, autostart
  autostart [on|off]  Start with Windows (Run registry, opt-in)
  autolaunch [on|off] Launch the phone app over USB when it is not running
  adb <cmd>           USB/ADB: devices, pair, connect, disconnect, run, install
  desktop [action]    Linux-only desktop shortcuts (unavailable on Windows)
  version             Print the version
  help                Show this help

Most commands start the headless daemon automatically if it is not running;
status stays read-only unless you pass --start.
The daemon log is at %LOCALAPPDATA%\sawt-plus\daemon.log.

Environment:
  SAWT_NO_AUTOSTART         set to 1 to require an explicit daemon
  ANDROID_SERIAL            ADB serial for the USB/ADB transport
"#
    );
}

fn has_flag(args: &[String], names: &[&str]) -> bool {
    args.iter().any(|a| names.iter().any(|name| a == name))
}

fn flag_value(args: &[String], names: &[&str]) -> Option<String> {
    for (i, a) in args.iter().enumerate() {
        for name in names {
            if a == name && i + 1 < args.len() {
                return Some(args[i + 1].clone());
            }
            if let Some(rest) = a.strip_prefix(&format!("{name}=")) {
                return Some(rest.to_string());
            }
        }
    }
    None
}

fn serial_flag(args: &[String]) -> String {
    for (i, a) in args.iter().enumerate() {
        if (a == "-s" || a == "--serial") && i + 1 < args.len() {
            return args[i + 1].clone();
        }
    }
    env::var("ANDROID_SERIAL").unwrap_or_default()
}

fn truncate(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.len() <= n {
        return s.to_string();
    }
    if n <= 1 {
        return s.chars().take(n).collect();
    }
    let mut out: String = s.chars().take(n - 1).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_arch_mapping_table() {
        let cases = [
            ("x86_64", false, "amd64"),
            ("aarch64", false, "arm64"),
            ("x86", false, "386"),
            ("i686", false, "386"),
            ("arm", false, "arm"),
            ("powerpc64", false, "ppc64le"),
            ("powerpc64", true, "ppc64"),
            ("powerpc", false, "ppc64le"),
            ("mips", false, "mipsle"),
            ("mips", true, "mips"),
            ("mips64", false, "mips64le"),
            ("mips64", true, "mips64"),
            ("riscv64", false, "riscv64"),
            ("s390x", true, "s390x"),
            ("loongarch64", false, "loong64"),
            ("sparc64", true, "sparc64"),
            ("m68k", true, "m68k"),
            ("sh4", false, "sh4"),
            ("unknown_arch", false, "unknown_arch"),
        ];
        for (arch, big, want) in cases {
            assert_eq!(go_arch_from(arch, big), want, "{arch} big={big}");
        }
    }

    #[test]
    fn uri_unescape_and_pair_uri_malformed_inputs_do_not_panic() {
        assert_eq!(uri_unescape("%", true), "%");
        assert_eq!(uri_unescape("%2", true), "%2");
        assert_eq!(uri_unescape("%zz", true), "%zz");
        assert_eq!(uri_unescape("%é", true), "%é");
        assert_eq!(uri_unescape("%€", true), "%€");
        assert_eq!(uri_unescape("a+b%2B", true), "a b+");
        assert_eq!(uri_unescape("a+b%2B", false), "a+b+");
        // Malformed/non-ASCII percent escapes must not panic and still yield
        // a clean error or replacement host.
        for raw in [
            "sawtplus://pair?host=%E9&code=%",
            "sawtplus://pair?host=é&code=%é",
            "sawtplus://pair?host=%zz&code=%2",
            "sawtplus://pair?host=%€&code=x",
            "sawtplus://pair/host?host=x&code=1",
            "sawtplus://other?host=x&code=1",
        ] {
            let _ = parse_pair_uri(raw);
        }
        let (target, code) =
            parse_pair_uri("sawtplus://pair?host=phone.local&code=000001").unwrap();
        assert_eq!(target, "phone.local:8765");
        assert_eq!(code, "000001");
        let (target, code) =
            parse_pair_uri("sawtplus://pair?host=192.168.1.5&port=9000&code=123456").unwrap();
        assert_eq!(target, "192.168.1.5:9000");
        assert_eq!(code, "123456");
        let (target, _) = parse_pair_uri("sawtplus://pair?host=fe80::1&code=1").unwrap();
        assert_eq!(target, "[fe80::1]:8765");
    }

    #[test]
    fn truncate_is_unicode_safe() {
        assert_eq!(truncate("  hello  ", 24), "hello");
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("صوت+", 24), "صوت+");
        let _ = truncate("صوت+صوت+", 4);
    }
}
