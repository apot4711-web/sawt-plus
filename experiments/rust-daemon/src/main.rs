//! Minimal R1 CLI: `sawt daemon` (lock + config + log + auto-connect +
//! SIGINT/SIGTERM graceful shutdown) and `sawt version`. Other commands are
//! placeholders (exit 2); R2 replaces the CLI.

use sawt_rust::config;
use sawt_rust::daemon::{open_daemon_log, Daemon};
use sawt_rust::{APP, VERSION};
use std::env;
use std::os::raw::c_int;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_signal: c_int) {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

fn run_daemon() -> i32 {
    let lock = match config::acquire_daemon_lock() {
        Ok(lock) => lock,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let cfg = match config::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("load config: {err}");
            return 1;
        }
    };
    let d = Daemon::new(cfg);
    if let Some(file) = open_daemon_log() {
        d.set_log_output(Some(Box::new(file)));
    }
    if let Err(err) = config::load_api_token() {
        eprintln!("load API token: {err}");
        d.shutdown();
        drop(lock);
        return 1;
    }
    // Safe: handler only stores to an atomic (async-signal-safe).
    sawt_rust::sys::install_signal(sawt_rust::sys::SIGINT, on_signal as *const () as usize);
    sawt_rust::sys::install_signal(sawt_rust::sys::SIGTERM, on_signal as *const () as usize);
    d.log("info", format!("sawt {VERSION} started"));
    d.start_auto_connect();
    while !SHUTDOWN.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(50));
    }
    d.shutdown();
    // `lock` releases via Drop at function exit.
    drop(lock);
    0
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: sawt <daemon|version>");
        std::process::exit(2);
    }
    match args[0].as_str() {
        "daemon" | "serve" => std::process::exit(run_daemon()),
        "version" | "--version" | "-v" => {
            println!("{APP} {VERSION}");
        }
        other => {
            eprintln!("unknown command {other:?}");
            std::process::exit(2);
        }
    }
}
