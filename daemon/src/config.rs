//! Configuration, paths, API token, single-instance lock and device helpers,
//! matching the legacy Go implementation (hand-written TOML reader/writer,
//! atomic save, 0600 files and 0700 directory).

use crate::crypto::base64url_no_pad;
use crate::sys;
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ERR_DAEMON_RUNNING: &str = "another sawt daemon is already running";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioConfig {
    pub rate: i32,
    pub channels: i32,
    pub frame_ms: i32,
    pub gain: f64,
    pub mute: bool,
    pub keep_source: bool,
    pub source_name: String,
    pub device_match: String,
    pub description: String,
    pub pipe_size: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DaemonConfig {
    pub web_addr: String,
    pub auto_connect: bool,
    pub launch_app: bool,
    pub reconnect: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiConfig {
    pub theme: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceEntry {
    pub id: String,
    pub name: String,
    pub address: String,
    pub token: String,
    pub cert_sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub audio: AudioConfig,
    pub daemon: DaemonConfig,
    pub ui: UiConfig,
    pub devices: Vec<DeviceEntry>,
}

impl Default for Config {
    fn default() -> Self {
        Self::new_default()
    }
}

impl Config {
    pub fn new_default() -> Self {
        Self {
            audio: AudioConfig {
                rate: 48_000,
                channels: 1,
                frame_ms: 20,
                gain: 1.0,
                mute: false,
                keep_source: true,
                source_name: "sawt-plus".to_string(),
                device_match: "CABLE Input".to_string(),
                description: "Android Microphone".to_string(),
                pipe_size: 8192,
            },
            daemon: DaemonConfig {
                web_addr: "127.0.0.1:8787".to_string(),
                auto_connect: true,
                launch_app: true,
                reconnect: true,
            },
            ui: UiConfig {
                theme: "auto".to_string(),
            },
            devices: Vec::new(),
        }
    }

    pub fn normalize(&mut self) {
        let def = Self::new_default();
        if self.audio.rate <= 0 {
            self.audio.rate = def.audio.rate;
        }
        if self.audio.channels <= 0 {
            self.audio.channels = def.audio.channels;
        }
        if self.audio.frame_ms <= 0 {
            self.audio.frame_ms = def.audio.frame_ms;
        }
        if self.audio.gain < 0.0 {
            self.audio.gain = def.audio.gain;
        }
        if self.audio.source_name.is_empty() {
            self.audio.source_name = def.audio.source_name;
        }
        if self.audio.device_match.is_empty() {
            self.audio.device_match = def.audio.device_match;
        }
        if self.audio.description.is_empty() {
            self.audio.description = def.audio.description;
        }
        if self.audio.pipe_size <= 0 {
            self.audio.pipe_size = def.audio.pipe_size;
        }
        if self.daemon.web_addr.is_empty() {
            self.daemon.web_addr = def.daemon.web_addr;
        }
        if self.ui.theme.is_empty() {
            self.ui.theme = def.ui.theme;
        }
    }

    pub fn frame_bytes(&self) -> i32 {
        self.audio.rate * self.audio.frame_ms / 1000 * self.audio.channels * 2
    }

    pub fn find_device(&self, key: &str) -> Option<&DeviceEntry> {
        self.devices
            .iter()
            .find(|d| d.id == key || d.name == key || d.address == key)
    }

    pub fn upsert_device(&mut self, d: DeviceEntry) {
        for existing in self.devices.iter_mut() {
            if (!d.id.is_empty() && existing.id == d.id)
                || (!d.address.is_empty() && existing.address == d.address)
            {
                if !d.name.is_empty() {
                    existing.name = d.name;
                }
                if !d.address.is_empty() {
                    existing.address = d.address;
                }
                if !d.token.is_empty() {
                    existing.token = d.token;
                }
                if !d.cert_sha256.is_empty() {
                    existing.cert_sha256 = d.cert_sha256;
                }
                return;
            }
        }
        self.devices.push(d);
    }

    pub fn remove_device(&mut self, key: &str) -> bool {
        let before = self.devices.len();
        self.devices
            .retain(|d| !(d.id == key || d.name == key || d.address == key));
        self.devices.len() != before
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = dir();
        ensure_private_dir(&dir).map_err(|e| format!("create config directory: {e}"))?;
        let body = encode_toml(self);
        static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tmp_name = format!(
            ".config-{}-{}-{}.tmp",
            std::process::id(),
            crate::timefmt::now_unix_millis(),
            TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let tmp = dir.join(tmp_name);
        let res = (|| -> Result<(), String> {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                // 0600 on Unix; Windows inherits the user-profile ACL.
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts.open(&tmp).map_err(|e| e.to_string())?;
            if let Err(e) = f.write_all(body.as_bytes()) {
                let _ = fs::remove_file(&tmp);
                return Err(e.to_string());
            }
            if let Err(e) = f.sync_all() {
                let _ = fs::remove_file(&tmp);
                return Err(e.to_string());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Err(e) = f.set_permissions(fs::Permissions::from_mode(0o600)) {
                    let _ = fs::remove_file(&tmp);
                    return Err(e.to_string());
                }
            }
            drop(f);
            fs::rename(&tmp, path()).map_err(|e| e.to_string())
        })();
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        res
    }
}

#[cfg(unix)]
pub fn dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("sawt-plus");
        }
    }
    if let Some(home) = env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config").join("sawt-plus");
        }
    }
    PathBuf::from(".sawt")
}

#[cfg(windows)]
pub fn dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("sawt-plus");
        }
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        if !local.is_empty() {
            return PathBuf::from(local).join("sawt-plus");
        }
    }
    if let Some(roaming) = env::var_os("APPDATA") {
        if !roaming.is_empty() {
            return PathBuf::from(roaming).join("sawt-plus");
        }
    }
    PathBuf::from(".sawt")
}

pub fn path() -> PathBuf {
    dir().join("config.toml")
}

pub fn api_token_path() -> PathBuf {
    dir().join("api.token")
}

#[cfg(unix)]
pub fn runtime_dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_RUNTIME_DIR") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("sawt-plus");
        }
    }
    std::env::temp_dir().join(format!("sawt-plus-{}", sys::uid()))
}

#[cfg(windows)]
pub fn runtime_dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_RUNTIME_DIR") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("sawt-plus");
        }
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        if !local.is_empty() {
            return PathBuf::from(local).join("sawt-plus").join("runtime");
        }
    }
    std::env::temp_dir().join("sawt-plus")
}

/// Creates `path` (recursively) with mode 0700 on newly created directories
/// on Unix; pre-existing directories are left untouched (never chmodded).
/// On Windows permissions are inherited from the user profile ACL.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if path.is_dir() {
                Ok(())
            } else {
                Err(e)
            }
        }
        Err(e) => Err(e),
    }
}

pub fn load() -> Result<Config, String> {
    load_from_path(&path())
}

pub fn load_from_path(path: &Path) -> Result<Config, String> {
    let mut cfg = Config::new_default();
    match fs::metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(cfg),
        _ => {}
    }
    let mut text = String::new();
    match File::open(path).and_then(|mut f| f.read_to_string(&mut text)) {
        Ok(_) => {}
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    }
    decode_toml(&text, &mut cfg).map_err(|e| format!("read {}: {e}", path.display()))?;
    cfg.normalize();
    Ok(cfg)
}

// ---------------------------------------------------------------------------
// Hand-written TOML subset (BurntSushi-compatible for this schema)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    None,
    Audio,
    Daemon,
    Ui,
    Device,
    Unknown,
}

fn decode_toml(text: &str, cfg: &mut Config) -> Result<(), String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut section = Section::None;
    let mut idx = 0usize;
    while idx < lines.len() {
        let line_no = idx + 1;
        let raw = lines[idx];
        idx += 1;
        let stripped = strip_comment(raw);
        let line = stripped.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") {
            if !line.ends_with("]]") {
                return Err(format!("line {line_no}: invalid array table header"));
            }
            let name = line[2..line.len() - 2].trim();
            if name == "devices" {
                if section == Section::Device {
                    // already pushed when header seen below
                }
                cfg.devices.push(DeviceEntry::default());
                section = Section::Device;
            } else {
                section = Section::Unknown;
            }
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(format!("line {line_no}: invalid table header"));
            }
            let name = line[1..line.len() - 1].trim();
            section = match name {
                "audio" => Section::Audio,
                "daemon" => Section::Daemon,
                "ui" => Section::Ui,
                _ => Section::Unknown,
            };
            continue;
        }
        let Some((key_raw, value_raw)) = split_key_value(line) else {
            return Err(format!("line {line_no}: expected key = value"));
        };
        let key = key_raw.trim().trim_matches('"');
        let mut value = value_raw.trim().to_string();
        // Collect bracketed/inline-table values spanning lines (ignored fields
        // currently, but must parse to keep going).
        while !value.is_empty()
            && (value.starts_with('[') || value.starts_with('{'))
            && !brackets_balanced(&value)
        {
            if idx >= lines.len() {
                return Err(format!("line {line_no}: unterminated value"));
            }
            let cont = strip_comment(lines[idx]);
            idx += 1;
            value.push('\n');
            value.push_str(cont.trim());
        }
        if section == Section::Unknown {
            continue;
        }
        if section == Section::Device {
            let entry = cfg
                .devices
                .last_mut()
                .ok_or_else(|| format!("line {line_no}: device key outside table"))?;
            match key {
                "id" => entry.id = parse_string(&value, line_no)?,
                "name" => entry.name = parse_string(&value, line_no)?,
                "address" => entry.address = parse_string(&value, line_no)?,
                "token" => entry.token = parse_string(&value, line_no)?,
                "cert_sha256" => entry.cert_sha256 = parse_string(&value, line_no)?,
                _ => {}
            }
            continue;
        }
        let parse_bool = |v: &str| -> Result<bool, String> {
            match v.trim() {
                "true" => Ok(true),
                "false" => Ok(false),
                other => Err(format!("line {line_no}: invalid boolean {other:?}")),
            }
        };
        let parse_int = |v: &str| -> Result<i32, String> {
            let n = parse_integer(v.trim())
                .ok_or_else(|| format!("line {line_no}: invalid integer {v:?}"))?;
            i32::try_from(n).map_err(|_| format!("line {line_no}: integer out of range {v:?}"))
        };
        let parse_float = |v: &str| -> Result<f64, String> {
            parse_number(v.trim()).ok_or_else(|| format!("line {line_no}: invalid number {v:?}"))
        };
        match section {
            Section::Audio => match key {
                "rate" => cfg.audio.rate = parse_int(&value)?,
                "channels" => cfg.audio.channels = parse_int(&value)?,
                "frame_ms" => cfg.audio.frame_ms = parse_int(&value)?,
                "gain" => cfg.audio.gain = parse_float(&value)?,
                "mute" => cfg.audio.mute = parse_bool(&value)?,
                "keep_source" => cfg.audio.keep_source = parse_bool(&value)?,
                "source_name" => cfg.audio.source_name = parse_string(&value, line_no)?,
                "device_match" => cfg.audio.device_match = parse_string(&value, line_no)?,
                "description" => cfg.audio.description = parse_string(&value, line_no)?,
                "pipe_size" => cfg.audio.pipe_size = parse_int(&value)?,
                _ => {}
            },
            Section::Daemon => match key {
                "web_addr" => cfg.daemon.web_addr = parse_string(&value, line_no)?,
                "auto_connect" => cfg.daemon.auto_connect = parse_bool(&value)?,
                // Legacy migration: old configs may still contain
                // auto_transport = "auto"|"usb"|"wifi"|...; the preference
                // was removed and the daemon now always uses the single
                // USB-first + saved Wi-Fi fallback policy. Ignore the key.
                "auto_transport" => {}
                "launch_app" => cfg.daemon.launch_app = parse_bool(&value)?,
                "reconnect" => cfg.daemon.reconnect = parse_bool(&value)?,
                _ => {}
            },
            Section::Ui if key == "theme" => {
                cfg.ui.theme = parse_string(&value, line_no)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_basic = false;
    let mut in_literal = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_basic {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_basic = false;
            }
        } else if in_literal {
            if b == b'\'' {
                in_literal = false;
            }
        } else {
            match b {
                b'"' => in_basic = true,
                b'\'' => in_literal = true,
                b'#' => return &line[..i],
                _ => {}
            }
        }
    }
    line
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let mut in_basic = false;
    let mut in_literal = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if in_basic {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_basic = false;
            }
        } else if in_literal {
            if c == '\'' {
                in_literal = false;
            }
        } else {
            match c {
                '"' => in_basic = true,
                '\'' => in_literal = true,
                '=' => return Some((&line[..i], &line[i + 1..])),
                _ => {}
            }
        }
    }
    None
}

fn brackets_balanced(s: &str) -> bool {
    let mut depth = 0i32;
    let mut in_basic = false;
    let mut in_literal = false;
    let mut escaped = false;
    for c in s.chars() {
        if in_basic {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_basic = false;
            }
        } else if in_literal {
            if c == '\'' {
                in_literal = false;
            }
        } else {
            match c {
                '"' => in_basic = true,
                '\'' => in_literal = true,
                '[' | '{' => depth += 1,
                ']' | '}' => depth -= 1,
                _ => {}
            }
        }
    }
    depth <= 0 && !in_basic && !in_literal
}

fn parse_string(value: &str, line_no: usize) -> Result<String, String> {
    let v = value.trim();
    if let Some(rest) = v.strip_prefix('\'') {
        let end = rest
            .find('\'')
            .ok_or_else(|| format!("line {line_no}: unterminated literal string"))?;
        if !rest[end + 1..].trim().is_empty() {
            return Err(format!("line {line_no}: trailing characters after string"));
        }
        return Ok(rest[..end].to_string());
    }
    if !v.starts_with('"') {
        return Err(format!("line {line_no}: expected string"));
    }
    let mut chars = v[1..].chars().peekable();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if chars.peek().is_some() {
                    // Only whitespace is allowed after the closing quote.
                    let rest: String = chars.collect();
                    if !rest.trim().is_empty() {
                        return Err(format!("line {line_no}: trailing characters after string"));
                    }
                }
                return Ok(out);
            }
            '\\' => {
                let esc = chars
                    .next()
                    .ok_or_else(|| format!("line {line_no}: unterminated escape"))?;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'b' => out.push('\u{0008}'),
                    't' => out.push('\t'),
                    'n' => out.push('\n'),
                    'f' => out.push('\u{000c}'),
                    'r' => out.push('\r'),
                    'u' => {
                        let code = take_hex(&mut chars, 4, line_no)?;
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                    'U' => {
                        let code = take_hex(&mut chars, 8, line_no)?;
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                    other => {
                        return Err(format!("line {line_no}: invalid escape \\{other}"));
                    }
                }
            }
            c if (c as u32) < 0x20 => {
                return Err(format!("line {line_no}: control character in string"));
            }
            c => out.push(c),
        }
    }
    Err(format!("line {line_no}: unterminated string"))
}

fn take_hex<I: Iterator<Item = char>>(
    chars: &mut I,
    n: usize,
    line_no: usize,
) -> Result<u32, String> {
    let mut s = String::new();
    for _ in 0..n {
        s.push(
            chars
                .next()
                .ok_or_else(|| format!("line {line_no}: short unicode escape"))?,
        );
    }
    u32::from_str_radix(&s, 16).map_err(|_| format!("line {line_no}: invalid unicode escape"))
}

fn parse_integer(v: &str) -> Option<i64> {
    let cleaned: String = v.chars().filter(|&c| c != '_').collect();
    if let Some(hex) = cleaned.strip_prefix("0x") {
        i64::from_str_radix(hex, 16).ok()
    } else if let Some(oct) = cleaned.strip_prefix("0o") {
        i64::from_str_radix(oct, 8).ok()
    } else if let Some(bin) = cleaned.strip_prefix("0b") {
        i64::from_str_radix(bin, 2).ok()
    } else {
        cleaned.parse::<i64>().ok()
    }
}

fn parse_number(v: &str) -> Option<f64> {
    let cleaned: String = v.chars().filter(|&c| c != '_').collect();
    if cleaned == "nan" || cleaned == "+nan" || cleaned == "-nan" {
        return Some(f64::NAN);
    }
    if cleaned == "inf" || cleaned == "+inf" {
        return Some(f64::INFINITY);
    }
    if cleaned == "-inf" {
        return Some(f64::NEG_INFINITY);
    }
    cleaned.parse::<f64>().ok()
}

fn encode_toml(cfg: &Config) -> String {
    let mut out = String::new();
    out.push_str("[audio]\n");
    out.push_str(&format!("  rate = {}\n", cfg.audio.rate));
    out.push_str(&format!("  channels = {}\n", cfg.audio.channels));
    out.push_str(&format!("  frame_ms = {}\n", cfg.audio.frame_ms));
    out.push_str(&format!("  gain = {}\n", format_toml_float(cfg.audio.gain)));
    out.push_str(&format!("  mute = {}\n", cfg.audio.mute));
    out.push_str(&format!("  keep_source = {}\n", cfg.audio.keep_source));
    out.push_str(&format!(
        "  source_name = {}\n",
        toml_quote(&cfg.audio.source_name)
    ));
    out.push_str(&format!(
        "  device_match = {}\n",
        toml_quote(&cfg.audio.device_match)
    ));
    out.push_str(&format!(
        "  description = {}\n",
        toml_quote(&cfg.audio.description)
    ));
    out.push_str(&format!("  pipe_size = {}\n", cfg.audio.pipe_size));
    out.push('\n');
    out.push_str("[daemon]\n");
    out.push_str(&format!(
        "  web_addr = {}\n",
        toml_quote(&cfg.daemon.web_addr)
    ));
    out.push_str(&format!("  auto_connect = {}\n", cfg.daemon.auto_connect));
    out.push_str(&format!("  launch_app = {}\n", cfg.daemon.launch_app));
    out.push_str(&format!("  reconnect = {}\n", cfg.daemon.reconnect));
    out.push('\n');
    out.push_str("[ui]\n");
    out.push_str(&format!("  theme = {}\n", toml_quote(&cfg.ui.theme)));
    for dev in &cfg.devices {
        out.push('\n');
        out.push_str("[[devices]]\n");
        if !dev.id.is_empty() {
            out.push_str(&format!("  id = {}\n", toml_quote(&dev.id)));
        }
        if !dev.name.is_empty() {
            out.push_str(&format!("  name = {}\n", toml_quote(&dev.name)));
        }
        out.push_str(&format!("  address = {}\n", toml_quote(&dev.address)));
        if !dev.token.is_empty() {
            out.push_str(&format!("  token = {}\n", toml_quote(&dev.token)));
        }
        if !dev.cert_sha256.is_empty() {
            out.push_str(&format!(
                "  cert_sha256 = {}\n",
                toml_quote(&dev.cert_sha256)
            ));
        }
    }
    out
}

fn format_toml_float(v: f64) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    let mut s = format!("{v}");
    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
        s.push_str(".0");
    }
    s
}

fn toml_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{000c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------------------
// API token
// ---------------------------------------------------------------------------

pub fn load_api_token() -> Result<String, String> {
    let dir = dir();
    ensure_private_dir(&dir).map_err(|e| format!("create config directory: {e}"))?;
    let path = api_token_path();
    for attempt in 0..6 {
        match fs::read_to_string(&path) {
            Ok(data) => {
                let token = data.trim().to_string();
                if token.len() >= 32 {
                    // 0600 on Unix; Windows inherits the user-profile ACL.
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
                    }
                    return Ok(token);
                }
                if attempt >= 4 {
                    if let Err(e) = fs::remove_file(&path) {
                        if e.kind() != io::ErrorKind::NotFound {
                            return Err(format!("remove invalid {}: {e}", path.display()));
                        }
                    }
                    continue;
                }
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("read {}: {e}", path.display())),
        }

        let token = new_api_token()?;
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(format!("{token}\n").as_bytes()) {
                    let _ = fs::remove_file(&path);
                    return Err(format!("write {}: {e}", path.display()));
                }
                if let Err(e) = f.sync_all() {
                    return Err(format!("sync {}: {e}", path.display()));
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Err(e) = f.set_permissions(fs::Permissions::from_mode(0o600)) {
                        return Err(format!("chmod {}: {e}", path.display()));
                    }
                }
                drop(f);
                return Ok(token);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("create {}: {e}", path.display())),
        }
    }
    Err(format!(
        "could not initialize {} (delete it and retry)",
        path.display()
    ))
}

fn new_api_token() -> Result<String, String> {
    let mut raw = [0u8; 32];
    sys::random_bytes(&mut raw).map_err(|e| format!("generate API token: {e}"))?;
    Ok(base64url_no_pad(&raw))
}

// ---------------------------------------------------------------------------
// Single-instance daemon lock
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub struct DaemonLock {
    file: Option<File>,
}

impl DaemonLock {
    pub fn close(mut self) -> Result<(), String> {
        self.release();
        Ok(())
    }

    fn release(&mut self) {
        if let Some(file) = self.file.take() {
            #[cfg(unix)]
            {
                use std::os::unix::io::AsRawFd;
                let _ = sys::file_lock(file.as_raw_fd(), sys::LOCK_UN);
            }
            #[cfg(windows)]
            sys::unlock_file(&file);
            drop(file);
        }
    }
}

impl Drop for DaemonLock {
    fn drop(&mut self) {
        self.release();
    }
}

pub fn acquire_daemon_lock() -> Result<DaemonLock, String> {
    let dir = dir();
    ensure_private_dir(&dir).map_err(|e| format!("create config directory: {e}"))?;
    let path = dir.join("daemon.lock");
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        match sys::file_lock(f.as_raw_fd(), sys::LOCK_EX | sys::LOCK_NB) {
            Ok(()) => {}
            Err(e) => {
                if e.raw_os_error() == Some(sys::EWOULDBLOCK)
                    || e.raw_os_error() == Some(sys::EAGAIN)
                {
                    return Err(ERR_DAEMON_RUNNING.to_string());
                }
                return Err(format!("lock {}: {e}", path.display()));
            }
        }
    }
    #[cfg(windows)]
    match sys::lock_file_exclusive_nonblocking(&f) {
        Ok(()) => {}
        Err(e) => {
            if e.raw_os_error() == Some(sys::ERROR_LOCK_VIOLATION) {
                return Err(ERR_DAEMON_RUNNING.to_string());
            }
            return Err(format!("lock {}: {e}", path.display()));
        }
    }
    let _ = f.set_len(0);
    use std::io::{Seek, SeekFrom};
    let _ = f.seek(SeekFrom::Start(0));
    let _ = f.write_all(format!("{}\n", std::process::id()).as_bytes());
    Ok(DaemonLock { file: Some(f) })
}

// ---------------------------------------------------------------------------
// Address / gain helpers
// ---------------------------------------------------------------------------

pub fn normalize_address(addr: &str) -> String {
    let mut addr = addr.trim();
    addr = addr.strip_prefix("ws://").unwrap_or(addr);
    addr = addr.strip_prefix("wss://").unwrap_or(addr);
    let mut cleaned: String = addr.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(stripped) = cleaned.strip_suffix('/') {
        cleaned = stripped.to_string();
    }
    if cleaned.is_empty() {
        return cleaned;
    }
    if !split_host_port_valid(&cleaned) && !cleaned.contains(':') {
        cleaned = format!("{cleaned}:8765");
    }
    cleaned
}

fn split_host_port_valid(addr: &str) -> bool {
    if let Some(rest) = addr.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return false;
        };
        let after = &rest[end + 1..];
        let Some(port) = after.strip_prefix(':') else {
            return false;
        };
        return !port.is_empty() && !port.contains(':') && !rest[..end].is_empty();
    }
    let colons = addr.matches(':').count();
    if colons != 1 {
        return false;
    }
    let (host, port) = addr.split_once(':').unwrap();
    !host.is_empty() && !port.is_empty()
}

pub fn parse_gain(value: &str) -> Result<f64, String> {
    let mut value = value.trim().to_lowercase();
    if value.is_empty() {
        return Err("gain is empty".to_string());
    }
    let percent = value.ends_with('%');
    if value.ends_with('%') {
        value.pop();
    }
    if value.ends_with('x') {
        value.pop();
    }
    let mut n = value
        .parse::<f64>()
        .map_err(|_| format!("invalid gain {value:?}"))?;
    if percent {
        n /= 100.0;
    }
    if n < 0.0 || n > 8.0 {
        return Err("gain must be between 0 and 8 (0%..800%)".to_string());
    }
    Ok(n)
}

/// Unused import guard for BTreeMap-free build; kept for API compatibility
/// helpers in tests if needed.
#[allow(dead_code)]
fn _typecheck(_: Option<BTreeMap<String, String>>) {}

// ---------------------------------------------------------------------------
// Go encoding/json parity for Config / DeviceEntry (no json tags in Go, so
// JSON keys are the exported Go field names).
// ---------------------------------------------------------------------------

fn get_ci<'a>(value: &'a crate::json::Value, key: &str) -> Option<&'a crate::json::Value> {
    let crate::json::Value::Object(map) = value else {
        return None;
    };
    if let Some(v) = map.get(key) {
        return Some(v);
    }
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

fn json_str(value: &crate::json::Value, field: &str) -> Result<String, String> {
    match value {
        crate::json::Value::Null => Ok(String::new()),
        crate::json::Value::String(s) => Ok(s.clone()),
        _ => Err(format!(
            "json: cannot unmarshal value into string field {field}"
        )),
    }
}

fn json_bool(value: &crate::json::Value, field: &str) -> Result<bool, String> {
    match value {
        crate::json::Value::Null => Ok(false),
        crate::json::Value::Bool(b) => Ok(*b),
        _ => Err(format!(
            "json: cannot unmarshal value into bool field {field}"
        )),
    }
}

fn json_int(value: &crate::json::Value, field: &str) -> Result<i32, String> {
    match value {
        crate::json::Value::Null => Ok(0),
        crate::json::Value::Number(_) => {
            let n = value
                .as_i64()
                .ok_or_else(|| format!("json: cannot unmarshal number into int field {field}"))?;
            i32::try_from(n).map_err(|_| format!("json: number out of range for int field {field}"))
        }
        _ => Err(format!(
            "json: cannot unmarshal value into int field {field}"
        )),
    }
}

fn json_float(value: &crate::json::Value, field: &str) -> Result<f64, String> {
    match value {
        crate::json::Value::Null => Ok(0.0),
        crate::json::Value::Number(_) => value
            .as_f64()
            .ok_or_else(|| format!("json: cannot unmarshal number into float field {field}")),
        _ => Err(format!(
            "json: cannot unmarshal value into float field {field}"
        )),
    }
}

fn parse_object_for<'a>(
    value: &'a crate::json::Value,
    typ: &str,
) -> Result<Option<&'a crate::json::Value>, String> {
    match value {
        crate::json::Value::Null => Ok(None),
        crate::json::Value::Object(_) => Ok(Some(value)),
        _ => Err(format!(
            "json: cannot unmarshal value into Go value of type {typ}"
        )),
    }
}

impl DeviceEntry {
    pub fn to_j(&self, strip_token: bool) -> crate::json::J {
        use crate::json::J;
        J::Obj(vec![
            ("ID".to_string(), J::str(&self.id)),
            ("Name".to_string(), J::str(&self.name)),
            ("Address".to_string(), J::str(&self.address)),
            (
                "Token".to_string(),
                J::str(if strip_token { "" } else { &self.token }),
            ),
            ("CertSHA256".to_string(), J::str(&self.cert_sha256)),
        ])
    }

    pub fn to_json(&self, strip_token: bool) -> String {
        self.to_j(strip_token).compact()
    }

    pub fn from_json_value(value: &crate::json::Value) -> Result<DeviceEntry, String> {
        let Some(value) = parse_object_for(value, "config.DeviceEntry")? else {
            return Ok(DeviceEntry::default());
        };
        let mut entry = DeviceEntry::default();
        if let Some(v) = get_ci(value, "ID").filter(|v| !matches!(v, crate::json::Value::Null)) {
            entry.id = json_str(v, "ID")?;
        }
        if let Some(v) = get_ci(value, "Name").filter(|v| !matches!(v, crate::json::Value::Null)) {
            entry.name = json_str(v, "Name")?;
        }
        if let Some(v) = get_ci(value, "Address").filter(|v| !matches!(v, crate::json::Value::Null))
        {
            entry.address = json_str(v, "Address")?;
        }
        if let Some(v) = get_ci(value, "Token").filter(|v| !matches!(v, crate::json::Value::Null)) {
            entry.token = json_str(v, "Token")?;
        }
        if let Some(v) =
            get_ci(value, "CertSHA256").filter(|v| !matches!(v, crate::json::Value::Null))
        {
            entry.cert_sha256 = json_str(v, "CertSHA256")?;
        }
        Ok(entry)
    }

    pub fn from_json_str(text: &str) -> Result<DeviceEntry, String> {
        let value = crate::json::parse(text)?;
        DeviceEntry::from_json_value(&value)
    }
}

pub fn config_to_json(cfg: &Config, strip_tokens: bool) -> String {
    use crate::json::J;
    let audio = J::Obj(vec![
        ("Rate".to_string(), J::Int(cfg.audio.rate as i64)),
        ("Channels".to_string(), J::Int(cfg.audio.channels as i64)),
        ("FrameMS".to_string(), J::Int(cfg.audio.frame_ms as i64)),
        ("Gain".to_string(), J::Float(cfg.audio.gain)),
        ("Mute".to_string(), J::Bool(cfg.audio.mute)),
        ("KeepSource".to_string(), J::Bool(cfg.audio.keep_source)),
        ("SourceName".to_string(), J::str(&cfg.audio.source_name)),
        ("DeviceMatch".to_string(), J::str(&cfg.audio.device_match)),
        ("Description".to_string(), J::str(&cfg.audio.description)),
        ("PipeSize".to_string(), J::Int(cfg.audio.pipe_size as i64)),
    ]);
    let daemon = J::Obj(vec![
        ("WebAddr".to_string(), J::str(&cfg.daemon.web_addr)),
        ("AutoConnect".to_string(), J::Bool(cfg.daemon.auto_connect)),
        ("LaunchApp".to_string(), J::Bool(cfg.daemon.launch_app)),
        ("Reconnect".to_string(), J::Bool(cfg.daemon.reconnect)),
    ]);
    let ui = J::Obj(vec![("Theme".to_string(), J::str(&cfg.ui.theme))]);
    let devices = J::Arr(cfg.devices.iter().map(|d| d.to_j(strip_tokens)).collect());
    J::Obj(vec![
        ("Audio".to_string(), audio),
        ("Daemon".to_string(), daemon),
        ("UI".to_string(), ui),
        ("Devices".to_string(), devices),
    ])
    .compact()
}

pub fn config_from_json_value(value: &crate::json::Value) -> Result<Config, String> {
    // Start from Go's zero Config: missing fields stay zero; Normalize later
    // fills defaults (and UpdateConfig treats a zero Audio block as omitted).
    let mut cfg = Config {
        audio: AudioConfig::default(),
        daemon: DaemonConfig::default(),
        ui: UiConfig::default(),
        devices: Vec::new(),
    };
    let Some(obj) = parse_object_for(value, "config.Config")? else {
        return Ok(cfg);
    };
    if let Some(audio_val) = get_ci(obj, "Audio") {
        if let Some(a) = parse_object_for(audio_val, "config.AudioConfig")? {
            if let Some(v) = get_ci(a, "Rate") {
                cfg.audio.rate = json_int(v, "Audio.Rate")?;
            }
            if let Some(v) = get_ci(a, "Channels") {
                cfg.audio.channels = json_int(v, "Audio.Channels")?;
            }
            if let Some(v) = get_ci(a, "FrameMS") {
                cfg.audio.frame_ms = json_int(v, "Audio.FrameMS")?;
            }
            if let Some(v) = get_ci(a, "Gain") {
                cfg.audio.gain = json_float(v, "Audio.Gain")?;
            }
            if let Some(v) = get_ci(a, "Mute") {
                cfg.audio.mute = json_bool(v, "Audio.Mute")?;
            }
            if let Some(v) = get_ci(a, "KeepSource") {
                cfg.audio.keep_source = json_bool(v, "Audio.KeepSource")?;
            }
            if let Some(v) = get_ci(a, "SourceName") {
                cfg.audio.source_name = json_str(v, "Audio.SourceName")?;
            }
            if let Some(v) = get_ci(a, "DeviceMatch") {
                cfg.audio.device_match = json_str(v, "Audio.DeviceMatch")?;
            }
            if let Some(v) = get_ci(a, "Description") {
                cfg.audio.description = json_str(v, "Audio.Description")?;
            }
            if let Some(v) = get_ci(a, "PipeSize") {
                cfg.audio.pipe_size = json_int(v, "Audio.PipeSize")?;
            }
        }
    }
    if let Some(daemon_val) = get_ci(obj, "Daemon") {
        if let Some(d) = parse_object_for(daemon_val, "config.DaemonConfig")? {
            if let Some(v) = get_ci(d, "WebAddr") {
                cfg.daemon.web_addr = json_str(v, "Daemon.WebAddr")?;
            }
            if let Some(v) = get_ci(d, "AutoConnect") {
                cfg.daemon.auto_connect = json_bool(v, "Daemon.AutoConnect")?;
            }
            if let Some(v) = get_ci(d, "LaunchApp") {
                cfg.daemon.launch_app = json_bool(v, "Daemon.LaunchApp")?;
            }
            if let Some(v) = get_ci(d, "Reconnect") {
                cfg.daemon.reconnect = json_bool(v, "Daemon.Reconnect")?;
            }
        }
    }
    if let Some(ui_val) = get_ci(obj, "UI") {
        if let Some(u) = parse_object_for(ui_val, "config.UIConfig")? {
            if let Some(v) = get_ci(u, "Theme") {
                cfg.ui.theme = json_str(v, "UI.Theme")?;
            }
        }
    }
    if let Some(devs_val) = get_ci(obj, "Devices") {
        match devs_val {
            crate::json::Value::Null => {}
            crate::json::Value::Array(items) => {
                for item in items {
                    cfg.devices.push(DeviceEntry::from_json_value(item)?);
                }
            }
            _ => {
                return Err(
                    "json: cannot unmarshal value into Go struct field Config.Devices".to_string(),
                );
            }
        }
    }
    Ok(cfg)
}

pub fn config_from_json(text: &str) -> Result<Config, String> {
    let value = crate::json::parse(text)?;
    config_from_json_value(&value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::ENV_LOCK;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn normalize_address_cases() {
        let cases = [
            ("192.168.1.2", "192.168.1.2:8765"),
            ("192.168.1.2:9000", "192.168.1.2:9000"),
            ("ws://192.168.1.2:99/", "192.168.1.2:99"),
            ("192.168.1.2 : 8765", "192.168.1.2:8765"),
            (" 192.168.1.2:8765 ", "192.168.1.2:8765"),
            ("ws:// 192.168.1.2 : 99 /", "192.168.1.2:99"),
            ("wss://192.168.1.2", "192.168.1.2:8765"),
            ("  ", ""),
        ];
        for (input, want) in cases {
            assert_eq!(normalize_address(input), want, "input {input:?}");
        }
    }

    #[test]
    fn parse_gain_cases() {
        for (input, want) in [
            ("1.5x", 1.5),
            ("1.5", 1.5),
            ("150%", 1.5),
            ("0", 0.0),
            ("8x", 8.0),
        ] {
            assert_eq!(parse_gain(input).unwrap(), want, "input {input}");
        }
        for bad in ["", "loud", "-1", "900%"] {
            assert!(parse_gain(bad).is_err(), "should fail: {bad}");
        }
        assert!(parse_gain("loud").unwrap_err().contains("invalid gain"));
    }

    #[test]
    fn remove_device_removes_matches() {
        let mut cfg = Config::new_default();
        cfg.devices = vec![
            DeviceEntry {
                id: "a".into(),
                name: "Phone A".into(),
                address: "192.168.1.10:8765".into(),
                token: "t1".into(),
                ..Default::default()
            },
            DeviceEntry {
                id: "b".into(),
                name: "Phone B".into(),
                address: "192.168.1.11:8765".into(),
                token: "t2".into(),
                ..Default::default()
            },
        ];
        assert!(cfg.remove_device("192.168.1.10:8765"));
        assert_eq!(cfg.devices.len(), 1);
        assert_eq!(cfg.devices[0].id, "b");
        assert!(!cfg.remove_device("missing"));
    }

    #[test]
    fn upsert_matches_id_or_address_and_keeps_id() {
        let mut cfg = Config::new_default();
        cfg.upsert_device(DeviceEntry {
            id: "a".into(),
            name: "Old".into(),
            address: "192.168.1.10:8765".into(),
            ..Default::default()
        });
        cfg.upsert_device(DeviceEntry {
            id: "ignored".into(),
            name: "New".into(),
            address: "192.168.1.10:8765".into(),
            token: "tok".into(),
            cert_sha256: "aa".into(),
        });
        assert_eq!(cfg.devices.len(), 1);
        let d = &cfg.devices[0];
        assert_eq!(d.id, "a");
        assert_eq!(d.name, "New");
        assert_eq!(d.token, "tok");
        assert_eq!(d.cert_sha256, "aa");
    }

    #[test]
    fn normalize_rules() {
        let mut c = Config::new_default();
        c.audio.gain = 0.0;
        c.normalize();
        assert_eq!(c.audio.gain, 0.0);
        let mut c = Config::new_default();
        c.audio.gain = -1.0;
        c.normalize();
        assert_eq!(c.audio.gain, 1.0);
        let mut zero = Config {
            audio: AudioConfig::default(),
            daemon: DaemonConfig::default(),
            ui: UiConfig::default(),
            devices: Vec::new(),
        };
        zero.normalize();
        assert_eq!(zero.audio.rate, 48_000);
        assert_eq!(zero.audio.source_name, "sawt-plus");
        assert_eq!(zero.daemon.web_addr, "127.0.0.1:8787");
        assert_eq!(zero.ui.theme, "auto");
    }

    #[test]
    fn toml_roundtrip_matches_loader() {
        let mut cfg = Config::new_default();
        cfg.audio.gain = 1.75;
        cfg.audio.mute = true;
        cfg.audio.description = "Micro \"quoted\"\nline".into();
        cfg.daemon.auto_connect = false;
        cfg.ui.theme = "dark".into();
        cfg.devices.push(DeviceEntry {
            id: "dev-1".into(),
            name: "Phone A".into(),
            address: "192.168.1.10:8765".into(),
            token: "tok".into(),
            cert_sha256: "a".repeat(64),
        });
        let text = encode_toml(&cfg);
        let mut decoded = Config::new_default();
        decode_toml(&text, &mut decoded).unwrap();
        decoded.normalize();
        assert_eq!(cfg, decoded);
    }

    #[test]
    fn toml_accepts_burntsushi_style_and_comments() {
        let text = r#"
[audio]
  rate = 48000 # default
  gain = 0
  mute = true
  source_name = 'sawt-test'
[daemon]
  auto_connect = false
  auto_transport = "usb"
[ui]
  theme = "light"
[[devices]]
  id = "id1"
  name = "Phone"
  address = "192.168.1.5:8765"
  token = "tok"
"#;
        let mut cfg = Config::new_default();
        decode_toml(text, &mut cfg).unwrap();
        cfg.normalize();
        assert_eq!(cfg.audio.gain, 0.0);
        assert!(cfg.audio.mute);
        assert_eq!(cfg.audio.source_name, "sawt-test");
        assert!(!cfg.daemon.auto_connect);
        assert_eq!(cfg.ui.theme, "light");
        assert_eq!(cfg.devices.len(), 1);
        assert_eq!(cfg.devices[0].id, "id1");
        // Missing keys kept their defaults.
        assert_eq!(cfg.audio.rate, 48_000);
        assert!(cfg.daemon.launch_app);
    }

    #[test]
    fn load_missing_returns_defaults() {
        let path = std::env::temp_dir().join(format!(
            "sawt-missing-config-{}-{}.toml",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        let cfg = load_from_path(&path).unwrap();
        assert_eq!(cfg, Config::new_default());
    }

    #[test]
    fn token_and_lock_isolated() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "sawt-cfg-test-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        let _ = fs::remove_dir_all(&dir);
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        let token = load_api_token().unwrap();
        assert!(token.len() >= 32);
        assert_eq!(token.len(), 43);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let info = fs::metadata(api_token_path()).unwrap();
            assert_eq!(info.permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(load_api_token().unwrap(), token);
        // Truncated token regenerates eventually via retry.
        fs::write(api_token_path(), b"short").unwrap();
        let regenerated = load_api_token().unwrap();
        assert_ne!(regenerated, "short");

        let first = acquire_daemon_lock().unwrap();
        let err = acquire_daemon_lock().unwrap_err();
        assert_eq!(err, ERR_DAEMON_RUNNING);
        first.close().unwrap();
        let again = acquire_daemon_lock().unwrap();
        again.close().unwrap();
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_writes_atomic_private_file_and_roundtrips() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "sawt-save-test-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        let _ = fs::remove_dir_all(&dir);
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        let mut cfg = Config::new_default();
        cfg.audio.gain = 2.5;
        cfg.devices.push(DeviceEntry {
            id: "d1".into(),
            name: "Phone".into(),
            address: "192.168.1.9:8765".into(),
            token: "secret".into(),
            cert_sha256: "c".repeat(64),
        });
        cfg.save().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Ensure no temp files remain.
        let leftovers: Vec<_> = fs::read_dir(crate::config::dir())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let loaded = load().unwrap();
        assert_eq!(loaded, cfg);
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn token_tightens_permissions() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "sawt-token-perm-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        let _ = fs::remove_dir_all(&dir);
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        fs::create_dir_all(crate::config::dir()).unwrap();
        let token = "0123456789abcdef0123456789abcdef";
        fs::write(api_token_path(), format!("{token}\n")).unwrap();
        fs::set_permissions(api_token_path(), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(load_api_token().unwrap(), token);
        let mode = fs::metadata(api_token_path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn pre_existing_dirs_are_not_chmodded_and_new_dirs_are_private() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!(
            "sawt-dir-perm-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        let _ = fs::remove_dir_all(&base);
        let cfg_home = base.join("cfg");
        let existing = cfg_home.join("sawt-plus");
        fs::create_dir_all(&existing).unwrap();
        fs::set_permissions(&existing, fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("XDG_CONFIG_HOME", &cfg_home);
        let cfg = Config::new_default();
        cfg.save().unwrap();
        let _ = load_api_token().unwrap();
        let lock = acquire_daemon_lock().unwrap();
        lock.close().unwrap();
        let mode = fs::metadata(&existing).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "pre-existing config dir must not be chmodded");
        // New nested directory is created private.
        let fresh = base.join("fresh").join("nested");
        ensure_private_dir(&fresh).unwrap();
        let fresh_mode = fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
        assert_eq!(fresh_mode, 0o700);
        // Pre-existing fresh parent mode remains unchanged on reuse.
        fs::set_permissions(&fresh, fs::Permissions::from_mode(0o755)).unwrap();
        ensure_private_dir(&fresh).unwrap();
        let again = fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
        assert_eq!(again, 0o755);
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn runtime_dir_fallback_respects_tmpdir() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_rt = std::env::var_os("XDG_RUNTIME_DIR");
        let old_tmp = std::env::var_os("TMPDIR");
        std::env::remove_var("XDG_RUNTIME_DIR");
        let tmp = std::env::temp_dir().join(format!(
            "sawt-tmpdir-test-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        std::env::set_var("TMPDIR", &tmp);
        assert_eq!(runtime_dir(), tmp.join(format!("sawt-plus-{}", sys::uid())));
        match old_tmp {
            Some(v) => std::env::set_var("TMPDIR", v),
            None => std::env::remove_var("TMPDIR"),
        }
        match old_rt {
            Some(v) => std::env::set_var("XDG_RUNTIME_DIR", v),
            None => std::env::remove_var("XDG_RUNTIME_DIR"),
        }
    }

    #[test]
    fn legacy_auto_transport_values_are_migrated_and_pairing_preserved() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!(
            "sawt-legacy-transport-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let device = DeviceEntry {
            id: "legacy-dev".into(),
            name: "Legacy Phone".into(),
            address: "192.168.1.44:8765".into(),
            token: "legacy-token-0123456789abcdef".into(),
            cert_sha256: "ab".repeat(32),
        };
        for (i, legacy) in ["auto", "usb", "wifi", "auto ", "USB", "legacy-unknown", ""]
            .iter()
            .enumerate()
        {
            let text = format!(
                "[audio]\n  source_name = \"legacy-sink\"\n[daemon]\n  auto_connect = true\n  auto_transport = \"{legacy}\"\n  launch_app = false\n  reconnect = true\n[ui]\n  theme = \"dark\"\n[[devices]]\n  id = \"{}\"\n  name = \"{}\"\n  address = \"{}\"\n  token = \"{}\"\n  cert_sha256 = \"{}\"\n",
                device.id, device.name, device.address, device.token, device.cert_sha256
            );
            let path = base.join(format!("legacy-{i}.toml"));
            fs::write(&path, &text).unwrap();
            let loaded = load_from_path(&path).unwrap();
            assert_eq!(loaded.devices, vec![device.clone()], "value {legacy:?}");
            assert!(loaded.daemon.auto_connect);
            assert!(!loaded.daemon.launch_app);
            assert_eq!(loaded.audio.source_name, "legacy-sink");
            // The removed preference is omitted when saving again.
            let saved = encode_toml(&loaded);
            assert!(!saved.contains("auto_transport"), "{saved}");
            assert_eq!(saved.matches("[[devices]]").count(), 1);
            assert!(saved.contains(&device.token));
            assert!(saved.contains(&device.cert_sha256));
            // All legacy values normalize to the same in-memory config.
            let mut expected = Config::new_default();
            expected.audio.source_name = "legacy-sink".into();
            expected.daemon.launch_app = false;
            expected.ui.theme = "dark".into();
            expected.devices = vec![device.clone()];
            assert_eq!(loaded, expected, "value {legacy:?}");
        }
        // Legacy JSON configs (Go API shape) also drop AutoTransport while
        // preserving saved pairing entries exactly.
        let legacy_json = format!(
            r#"{{"Audio":{{"Rate":48000,"Channels":1,"FrameMS":20,"Gain":1.0,"Mute":false,"KeepSource":true,"SourceName":"sawt-plus","DeviceMatch":"CABLE Input","Description":"Android Microphone","PipeSize":8192}},"Daemon":{{"WebAddr":"127.0.0.1:8700","AutoConnect":true,"AutoTransport":"wifi","LaunchApp":true,"Reconnect":true}},"UI":{{"Theme":"auto"}},"Devices":[{{"ID":"{}","Name":"{}","Address":"{}","Token":"{}","CertSHA256":"{}"}}]}}"#,
            device.id, device.name, device.address, device.token, device.cert_sha256
        );
        for mode in ["auto", "usb", "wifi", "other"] {
            let val = crate::json::parse(&legacy_json.replace("\"wifi\"", &format!("\"{mode}\"")))
                .unwrap();
            let loaded = config_from_json_value(&val).unwrap();
            assert_eq!(loaded.devices, vec![device.clone()], "json mode {mode}");
            let out = config_to_json(&loaded, false);
            assert!(!out.contains("AutoTransport"), "{out}");
            assert!(out.contains(&device.token));
            assert!(out.contains(&device.cert_sha256));
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn invalid_toml_is_rejected_with_context() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!(
            "sawt-invalid-toml-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let cases = [
            "[audio\n  rate = 48000\n",
            "[audio]\n  rate = \"not an int\"\n",
            "[audio]\n  gain = true\n",
            "[audio]\n  mute = 1\n",
            "[audio]\n  source_name = \"unterminated\n",
            "[audio]\n  broken_line_without_equals\n",
            "[[devices]]\n  id = 123\n",
        ];
        for (i, text) in cases.iter().enumerate() {
            let path = base.join(format!("bad-{i}.toml"));
            fs::write(&path, text).unwrap();
            let err = load_from_path(&path).expect_err("invalid TOML must fail");
            assert!(
                err.starts_with(&format!("read {}", path.display())),
                "error for case {i} lacked path context: {err}"
            );
        }
        // Empty TOML file decodes to defaults after normalization.
        let empty = base.join("empty.toml");
        fs::write(&empty, "").unwrap();
        assert_eq!(load_from_path(&empty).unwrap(), Config::new_default());
        let _ = fs::remove_dir_all(&base);
    }
}
