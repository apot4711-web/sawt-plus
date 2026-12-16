//! Sawt+ Rust daemon (R1 foundation): feature-parity transport/audio core
//! with the Go daemon, zero external crates, system mbedTLS via FFI.

pub mod adb;
pub mod api;
pub mod audio;
pub mod autostart;
pub mod browser;
pub mod cancel;
pub mod client;
pub mod config;
pub mod crypto;
pub mod daemon;
pub mod desktop;
pub mod discovery;
pub mod dsp;
pub mod host;
pub mod json;
pub mod powersave;
pub mod proc;
pub mod protocol;
pub mod queue;
pub mod sys;
pub mod timefmt;
pub mod tls;
pub mod ws;

pub const VERSION: &str = "2.3.2";
pub const APP: &str = "sawt";
pub const USER_AGENT: &str = "sawt/2.3.2";

#[cfg(test)]
pub mod testutil {
    use std::sync::Mutex;

    /// Serializes tests that mutate process environment (XDG_CONFIG_HOME)
    /// or rely on isolated configuration directories.
    pub static ENV_LOCK: Mutex<()> = Mutex::new(());
}
