//! Browser opener chain mirroring `cmd/sawt/browser.go`:
//! `$BROWSER` is a hard explicit override (colon-separated entries, shell-like
//! quotes/backslash, `%s` placeholder or appended URL), otherwise the Linux
//! fallback openers are tried in order with an 800 ms grace period.

use crate::proc;
use std::env;
use std::fs;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub const OPENER_GRACE: Duration = Duration::from_millis(800);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserCommand {
    pub name: String,
    pub args: Vec<String>,
}

pub fn browser_candidates() -> Vec<Vec<&'static str>> {
    vec![
        vec!["xdg-open"],
        vec!["gio", "open"],
        vec!["kde-open5"],
        vec!["kde-open"],
        vec!["gnome-open"],
        vec!["sensible-browser"],
        vec!["x-www-browser"],
        vec!["wslview"],
    ]
}

pub fn split_browser_list(raw: &str) -> Vec<String> {
    raw.split(':')
        .map(|entry| entry.trim())
        .filter(|entry| !entry.is_empty())
        .map(|entry| entry.to_string())
        .collect()
}

pub fn split_args(s: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut started = false;
    for r in s.chars() {
        if escaped {
            cur.push(r);
            escaped = false;
            started = true;
        } else if r == '\\' && !in_single {
            escaped = true;
        } else if r == '\'' && !in_double {
            in_single = !in_single;
            started = true;
        } else if r == '"' && !in_single {
            in_double = !in_double;
            started = true;
        } else if (r == ' ' || r == '\t') && !in_single && !in_double {
            if started {
                args.push(std::mem::take(&mut cur));
                started = false;
            }
        } else {
            cur.push(r);
            started = true;
        }
    }
    if escaped {
        cur.push('\\');
    }
    if in_single || in_double {
        return Err("unterminated quote".to_string());
    }
    if started {
        args.push(cur);
    }
    Ok(args)
}

pub fn browser_commands(url: &str) -> (Vec<BrowserCommand>, Vec<BrowserCommand>) {
    let mut explicit = Vec::new();
    let raw = env::var("BROWSER").unwrap_or_default();
    let raw = raw.trim();
    if !raw.is_empty() {
        for entry in split_browser_list(raw) {
            let mut args = match split_args(&entry) {
                Ok(args) => args,
                Err(_) => continue,
            };
            if args.is_empty() {
                continue;
            }
            let mut placeholder = false;
            for arg in args.iter_mut() {
                if arg.contains("%s") {
                    *arg = arg.replace("%s", url);
                    placeholder = true;
                }
            }
            if !placeholder {
                args.push(url.to_string());
            }
            let name = args.remove(0);
            explicit.push(BrowserCommand { name, args });
        }
    }
    let mut fallback = Vec::new();
    for base in browser_candidates() {
        let mut args: Vec<String> = base[1..].iter().map(|s| s.to_string()).collect();
        args.push(url.to_string());
        fallback.push(BrowserCommand {
            name: base[0].to_string(),
            args,
        });
    }
    (explicit, fallback)
}

pub fn has_display() -> bool {
    env::var("DISPLAY").map(|v| !v.is_empty()).unwrap_or(false)
        || env::var("WAYLAND_DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
}

pub fn command_available(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    if name.contains('/') {
        return fs::metadata(name).is_ok();
    }
    proc::look_path(name).is_some()
}

pub fn run_opener(cmd: &BrowserCommand) -> bool {
    let child = Command::new(&cmd.name)
        .args(&cmd.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(_) => return false,
    };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let ok = child.wait().map(|s| s.success()).unwrap_or(false);
        let _ = tx.send(ok);
    });
    rx.recv_timeout(OPENER_GRACE).unwrap_or(true)
}

pub fn open_browser(url: &str) -> Result<(), String> {
    if !has_display() {
        return Err("no graphical session: DISPLAY and WAYLAND_DISPLAY are unset".to_string());
    }
    let (explicit, fallback) = browser_commands(url);
    if !explicit.is_empty() {
        let mut tried = Vec::new();
        for c in &explicit {
            if !command_available(&c.name) {
                continue;
            }
            tried.push(c.name.clone());
            if run_opener(c) {
                return Ok(());
            }
        }
        if tried.is_empty() {
            return Err("$BROWSER is set but none of its entries were found".to_string());
        }
        return Err(format!(
            "$BROWSER is set but none of its entries opened the URL (tried {})",
            tried.join(", ")
        ));
    }
    let mut tried = Vec::new();
    for c in &fallback {
        if !command_available(&c.name) {
            continue;
        }
        tried.push(c.name.clone());
        if run_opener(c) {
            return Ok(());
        }
    }
    if tried.is_empty() {
        return Err("no browser opener found (install xdg-utils or set $BROWSER)".to_string());
    }
    Err(format!(
        "tried {}, but none of them opened the URL",
        tried.join(", ")
    ))
}

pub fn first_browser() -> Option<String> {
    let (explicit, fallback) = browser_commands("");
    for list in [&explicit, &fallback] {
        for c in list {
            if command_available(&c.name) {
                return Some(c.name.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::ENV_LOCK;

    #[test]
    fn split_args_cases() {
        let cases = [
            ("firefox", vec!["firefox"]),
            ("firefox --new-tab %s", vec!["firefox", "--new-tab", "%s"]),
            ("\"my browser\" --flag", vec!["my browser", "--flag"]),
            ("firefox \"two words\"", vec!["firefox", "two words"]),
            ("path\\ with\\ spaces", vec!["path with spaces"]),
            ("", vec![]),
        ];
        for (input, want) in cases {
            assert_eq!(split_args(input).unwrap(), want, "input {input:?}");
        }
        assert!(split_args("\"unterminated").is_err());
    }

    #[test]
    fn browser_commands_prefers_explicit_browser_and_placeholders() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        env::set_var("BROWSER", "firefox --new-tab %s");
        let (explicit, _) = browser_commands("https://example.com/x?a=1");
        assert_eq!(explicit.len(), 1);
        assert_eq!(explicit[0].name, "firefox");
        assert_eq!(
            explicit[0].args.join(" "),
            "--new-tab https://example.com/x?a=1"
        );

        env::set_var("BROWSER", "firefox");
        let (explicit, _) = browser_commands("https://example.com");
        assert_eq!(explicit[0].args, vec!["https://example.com"]);

        env::set_var("BROWSER", "\"my browser\" %s:other %s");
        let (explicit, _) = browser_commands("u");
        assert_eq!(explicit.len(), 2);
        assert_eq!(explicit[0].name, "my browser");
        assert_eq!(explicit[1].name, "other");
        assert_eq!(explicit[0].args, vec!["u"]);
        assert_eq!(explicit[1].args, vec!["u"]);

        env::remove_var("BROWSER");
        let (_, fallback) = browser_commands("u");
        assert!(!fallback.is_empty());
        assert_eq!(fallback[0].name, "xdg-open");
        assert_eq!(fallback.last().unwrap().name, "wslview");
    }

    #[test]
    fn browser_is_explicit_override_and_display_required() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        env::set_var("DISPLAY", ":0");
        env::set_var("BROWSER", "false");
        let err = open_browser("https://example.com").unwrap_err();
        assert!(err.contains("$BROWSER"), "err={err}");

        env::set_var("BROWSER", "definitely-missing-browser-xyz");
        let err = open_browser("https://example.com").unwrap_err();
        assert!(err.contains("none of its entries were found"), "err={err}");

        env::set_var("DISPLAY", "");
        env::set_var("WAYLAND_DISPLAY", "");
        let err = open_browser("https://example.com").unwrap_err();
        assert!(err.contains("no graphical session"), "err={err}");

        env::remove_var("BROWSER");
        env::set_var("WAYLAND_DISPLAY", "wayland-0");
        assert!(has_display());
        env::remove_var("WAYLAND_DISPLAY");
        env::remove_var("DISPLAY");
    }
}
