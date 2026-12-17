//! Sawt+ Rust daemon (R1 foundation): feature-parity transport/audio core
//! with the Go daemon, zero external crates, system mbedTLS via FFI.

pub mod adb;
pub mod api;
pub mod audio;
#[cfg(windows)]
#[path = "audio_win.rs"]
pub mod audio_win;
#[cfg(unix)]
pub mod autostart;
#[cfg(windows)]
#[path = "autostart_windows.rs"]
pub mod autostart;
pub mod browser;
pub mod cancel;
pub mod client;
pub mod config;
pub mod crypto;
pub mod daemon;
#[cfg(unix)]
pub mod desktop;
#[cfg(windows)]
#[path = "desktop_windows.rs"]
pub mod desktop;
pub mod discovery;
pub mod dsp;
pub mod host;
pub mod json;
pub mod powersave;
pub mod proc;
pub mod protocol;
pub mod queue;
pub mod requirements;
pub mod setup;
pub mod sys;
pub mod timefmt;
pub mod tls;
pub mod win_autostart;
pub mod ws;

pub const VERSION: &str = "3.0.0";
pub const APP: &str = "sawt";
pub const USER_AGENT: &str = "sawt/3.0.0";

#[cfg(test)]
pub mod testutil {
    use std::sync::Mutex;

    /// Serializes tests that mutate process environment (XDG_CONFIG_HOME)
    /// or rely on isolated configuration directories.
    pub static ENV_LOCK: Mutex<()> = Mutex::new(());
}
