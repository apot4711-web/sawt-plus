#![cfg(unix)]
//! Per-user desktop autostart (legacy Go parity):
//! detection order systemd user manager -> OpenRC user services (only with
//! pam_openrc) -> dinit user instance -> XDG autostart, exactly one layer
//! enabled, exact rendered unit/service/desktop-entry files, and a manual
//! window-manager startup line when no layer can work.

use crate::desktop;
use crate::proc;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const LAYER_SYSTEMD: &str = "systemd";
pub const LAYER_OPENRC: &str = "openrc";
pub const LAYER_DINIT: &str = "dinit";
pub const LAYER_XDG: &str = "xdg";
pub const LAYER_NONE: &str = "none";

pub const FILE_NAME: &str = "sawt-plus.desktop";
pub const SERVICE_NAME: &str = "sawt-plus";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerState {
    pub layer: &'static str,
    pub path: String,
    pub enabled: bool,
    pub up_to_date: bool,
    pub current: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub enabled: bool,
    pub layer: &'static str,
    pub detected: &'static str,
    pub reason: String,
    pub path: String,
    pub exec: String,
    pub up_to_date: bool,
    pub manual: String,
    pub layers: Vec<LayerState>,
}

impl State {
    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        let mut fields = vec![
            ("enabled".to_string(), J::Bool(self.enabled)),
            ("layer".to_string(), J::str(self.layer)),
            ("detected".to_string(), J::str(self.detected)),
        ];
        if !self.reason.is_empty() {
            fields.push(("reason".to_string(), J::str(&self.reason)));
        }
        fields.push(("path".to_string(), J::str(&self.path)));
        fields.push(("exec".to_string(), J::str(&self.exec)));
        fields.push(("up_to_date".to_string(), J::Bool(self.up_to_date)));
        if !self.manual.is_empty() {
            fields.push(("manual".to_string(), J::str(&self.manual)));
        }
        if !self.layers.is_empty() {
            fields.push((
                "layers".to_string(),
                J::Arr(self.layers.iter().map(LayerState::to_j).collect()),
            ));
        }
        J::Obj(fields)
    }

    pub fn to_json(&self) -> String {
        self.to_j().compact()
    }
}

impl LayerState {
    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        J::Obj(vec![
            ("layer".to_string(), J::str(self.layer)),
            ("path".to_string(), J::str(&self.path)),
            ("enabled".to_string(), J::Bool(self.enabled)),
            ("up_to_date".to_string(), J::Bool(self.up_to_date)),
            ("current".to_string(), J::Bool(self.current)),
        ])
    }
}

type GetenvFn = Box<dyn Fn(&str) -> String>;
type LookPathFn = Box<dyn Fn(&str) -> bool>;
type RunFn = Box<dyn Fn(&str, &[String]) -> Result<(), String>>;
type BoolFn = Box<dyn Fn() -> bool>;
type ConfigHomeFn = Box<dyn Fn() -> Result<String, String>>;

/// Injectable environment probe so detection and enable/disable are testable
/// without touching the real user session.
pub struct Probe {
    pub linux: bool,
    pub getenv: GetenvFn,
    pub look_path: LookPathFn,
    pub run: RunFn,
    pub pam_has_openrc: BoolFn,
    pub config_home: ConfigHomeFn,
}

fn svec(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn run_quick(name: &str, args: &[String]) -> Result<(), String> {
    let out =
        proc::run_command(name, args, Duration::from_secs(3), None).map_err(|e| e.to_string())?;
    if out.success {
        return Ok(());
    }
    if out.timed_out || out.canceled {
        return Err("signal: killed".to_string());
    }
    match out.code {
        Some(code) => Err(format!("exit status {code}")),
        None => Err("process terminated".to_string()),
    }
}

fn pam_has_openrc_default() -> bool {
    let Ok(entries) = fs::read_dir("/etc/pam.d") else {
        return false;
    };
    for entry in entries.flatten() {
        if let Ok(data) = fs::read_to_string(entry.path()) {
            if data.contains("pam_openrc") {
                return true;
            }
        }
    }
    false
}

fn config_home_default() -> Result<String, String> {
    if let Ok(dir) = env::var("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return Ok(dir);
        }
    }
    if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            return Ok(Path::new(&home)
                .join(".config")
                .to_string_lossy()
                .into_owned());
        }
    }
    Err("neither $XDG_CONFIG_HOME nor $HOME are defined".to_string())
}

pub fn default_probe() -> Probe {
    Probe {
        linux: cfg!(target_os = "linux"),
        getenv: Box::new(|key| env::var(key).unwrap_or_default()),
        look_path: Box::new(|name| proc::look_path(name).is_some()),
        run: Box::new(run_quick),
        pam_has_openrc: Box::new(pam_has_openrc_default),
        config_home: Box::new(config_home_default),
    }
}

pub fn binary_path() -> Result<String, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    let abs = if exe.is_absolute() {
        exe
    } else {
        env::current_dir().map_err(|e| e.to_string())?.join(exe)
    };
    if let Err(e) = fs::metadata(&abs) {
        return Err(format!("binary {}: {e}", abs.display()));
    }
    Ok(abs.to_string_lossy().into_owned())
}

pub fn manual_quote(s: &str) -> String {
    if !s.contains([' ', '\t', '"', '\'', '\\', '$']) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn manual_only_desktop(desktop: &str) -> bool {
    matches!(
        desktop.to_lowercase().as_str(),
        "hyprland" | "sway" | "i3" | "river"
    )
}

pub fn manual_line(binary: &str, desktop: &str) -> String {
    let cmd = format!("{} daemon", manual_quote(binary));
    match desktop.to_lowercase().as_str() {
        "hyprland" => format!("exec-once = {cmd}"),
        "sway" | "i3" => format!("exec {cmd}"),
        _ => cmd,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detection {
    pub layer: &'static str,
    pub reason: String,
    pub manual: String,
}

pub fn detect_with(p: &Probe, binary: &str) -> Detection {
    if !p.linux {
        return Detection {
            layer: LAYER_NONE,
            reason: "desktop autostart is supported on Linux only".to_string(),
            manual: String::new(),
        };
    }

    if (p.look_path)("systemctl")
        && (p.run)("systemctl", &svec(&["--user", "show-environment"])).is_ok()
    {
        return Detection {
            layer: LAYER_SYSTEMD,
            reason: "systemd user manager is reachable".to_string(),
            manual: String::new(),
        };
    }

    let mut openrc_reason = String::new();
    if (p.look_path)("rc-update") && (p.run)("rc-update", &svec(&["-U", "show"])).is_ok() {
        if (p.pam_has_openrc)() {
            return Detection {
                layer: LAYER_OPENRC,
                reason: "OpenRC user services with pam_openrc".to_string(),
                manual: String::new(),
            };
        }
        openrc_reason = "OpenRC user services need pam_openrc in the PAM stack".to_string();
    }

    if (p.look_path)("dinitctl") && (p.run)("dinitctl", &svec(&["list"])).is_ok() {
        return Detection {
            layer: LAYER_DINIT,
            reason: "dinit user instance is reachable".to_string(),
            manual: String::new(),
        };
    }

    let desktop = (p.getenv)("XDG_CURRENT_DESKTOP").trim().to_string();
    if !desktop.is_empty() && !manual_only_desktop(&desktop) {
        let mut reason = format!("XDG autostart for {desktop}");
        if !openrc_reason.is_empty() {
            reason = format!("{openrc_reason}; using XDG");
        }
        return Detection {
            layer: LAYER_XDG,
            reason,
            manual: String::new(),
        };
    }

    let mut reason =
        "no supported per-user service mechanism and no XDG-capable desktop session".to_string();
    if !openrc_reason.is_empty() {
        reason = openrc_reason;
    }
    if !desktop.is_empty() {
        reason = format!("{desktop} does not read XDG autostart without a session manager");
    }
    Detection {
        layer: LAYER_NONE,
        reason,
        manual: manual_line(binary, &desktop),
    }
}

fn systemd_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn dinit_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub fn render(binary: &str) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("[Desktop Entry]\n");
    out.push_str("Type=Application\n");
    out.push_str("Version=1.0\n");
    out.push_str("Name=Sawt+\n");
    out.push_str("Name[ar]=صوت+\n");
    out.push_str("Comment=Start the Sawt+ daemon when the desktop session starts\n");
    out.push_str("Comment[ar]=تشغيل خادم صوت+ عند بدء جلسة سطح المكتب\n");
    out.push_str(&format!("Exec={}\n", exec_line(binary)));
    out.push_str(&format!("TryExec={}\n", desktop::escape_try_exec(binary)));
    out.push_str("Icon=sawt-plus\n");
    out.push_str("Terminal=false\n");
    out.push_str("NoDisplay=true\n");
    out.push_str("Categories=AudioVideo;Audio;\n");
    out.into_bytes()
}

pub fn exec_line(binary: &str) -> String {
    format!("{} daemon", desktop::quote_exec_arg(binary))
}

pub fn render_systemd(binary: &str) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("[Unit]\n");
    out.push_str("Description=Sawt+ audio daemon\n");
    out.push_str("Documentation=https://github.com/apot4711-web/sawt-plus\n");
    out.push_str("After=pipewire.service pipewire.socket wireplumber.service\n");
    out.push_str("Wants=pipewire.socket\n");
    out.push_str("StartLimitIntervalSec=60\n");
    out.push_str("StartLimitBurst=3\n");
    out.push_str("\n[Service]\n");
    out.push_str("Type=simple\n");
    out.push_str(&format!("ExecStart={} daemon\n", systemd_quote(binary)));
    out.push_str("Restart=on-failure\n");
    out.push_str("RestartSec=2\n");
    out.push_str("\n[Install]\n");
    out.push_str("WantedBy=default.target\n");
    out.into_bytes()
}

pub fn render_openrc(binary: &str) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("#!/sbin/openrc-run\n");
    out.push_str("# Sawt+ user service. Generated by `sawt autostart on`.\n");
    out.push_str("description=\"Sawt+ audio daemon\"\n");
    out.push_str(&format!("command={}\n", shell_quote(binary)));
    out.push_str("command_args=\"daemon\"\n");
    out.push_str("command_background=\"true\"\n");
    out.push_str("pidfile=\"${XDG_RUNTIME_DIR:-/tmp}/sawt-plus.pid\"\n");
    out.into_bytes()
}

pub fn render_dinit(binary: &str) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("# Sawt+ user service. Generated by `sawt autostart on`.\n");
    out.push_str("type = process\n");
    out.push_str(&format!("command = {} daemon\n", dinit_quote(binary)));
    out.push_str("restart = on-failure\n");
    out.into_bytes()
}

fn config_home(p: &Probe) -> Result<PathBuf, String> {
    match (p.config_home)() {
        Ok(dir) if !dir.is_empty() => Ok(PathBuf::from(dir)),
        Ok(_) => Err(
            "locate user config directory: neither $XDG_CONFIG_HOME nor $HOME are defined"
                .to_string(),
        ),
        Err(e) => Err(format!("locate user config directory: {e}")),
    }
}

fn path_in(p: &Probe, parts: &[&str], file: &str) -> Result<String, String> {
    let mut path = config_home(p)?;
    for part in parts {
        path.push(part);
    }
    path.push(file);
    Ok(path.to_string_lossy().into_owned())
}

fn systemd_unit_path(p: &Probe) -> Result<String, String> {
    path_in(p, &["systemd", "user"], &format!("{SERVICE_NAME}.service"))
}

fn systemd_wants_path(p: &Probe) -> Result<String, String> {
    path_in(
        p,
        &["systemd", "user", "default.target.wants"],
        &format!("{SERVICE_NAME}.service"),
    )
}

fn openrc_script_path(p: &Probe) -> Result<String, String> {
    path_in(p, &["rc", "init.d"], SERVICE_NAME)
}

fn openrc_runlevel_path(p: &Probe) -> Result<String, String> {
    path_in(p, &["rc", "runlevels", "default"], SERVICE_NAME)
}

fn dinit_service_path(p: &Probe) -> Result<String, String> {
    path_in(p, &["dinit.d"], SERVICE_NAME)
}

fn dinit_boot_path(p: &Probe) -> Result<String, String> {
    path_in(p, &["dinit.d", "boot.d"], SERVICE_NAME)
}

fn xdg_path(p: &Probe) -> Result<String, String> {
    path_in(p, &["autostart"], FILE_NAME)
}

pub fn xdg_path_default() -> Result<String, String> {
    xdg_path(&default_probe())
}

fn exists(path: &str) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn matches(path: &str, want: Option<&[u8]>) -> bool {
    let Some(want) = want else {
        return true;
    };
    match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        Err(_) => false,
        Ok(data) => data == want,
    }
}

fn write_file(path: &str, data: &[u8], mode: u32) -> Result<(), String> {
    let path = Path::new(path);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = parent.join(format!(
        ".sawt-autostart-{}-{}-{}",
        std::process::id(),
        crate::timefmt::now_unix_millis(),
        TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let res = (|| -> Result<(), String> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        f.set_permissions(fs::Permissions::from_mode(mode))
            .map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        fs::rename(&tmp, path).map_err(|e| e.to_string())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn remove_path(path: &str) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

fn all_paths(p: &Probe) -> Result<Vec<String>, String> {
    Ok(vec![
        systemd_wants_path(p)?,
        systemd_unit_path(p)?,
        openrc_runlevel_path(p)?,
        openrc_script_path(p)?,
        dinit_boot_path(p)?,
        dinit_service_path(p)?,
        xdg_path(p)?,
    ])
}

fn primary_path(layer: &str, p: &Probe) -> Result<String, String> {
    match layer {
        LAYER_SYSTEMD => systemd_unit_path(p),
        LAYER_OPENRC => openrc_script_path(p),
        LAYER_DINIT => dinit_service_path(p),
        LAYER_XDG => xdg_path(p),
        _ => Ok(String::new()),
    }
}

fn write_mode(
    path_result: Result<String, String>,
    data: &[u8],
    mode: u32,
) -> Result<String, String> {
    let path = path_result?;
    write_file(&path, data, mode)?;
    Ok(path)
}

pub fn enable_with(p: &Probe) -> Result<State, String> {
    if !p.linux {
        return Err("desktop autostart is supported on Linux only".to_string());
    }
    let binary = binary_path()?;
    let det = detect_with(p, &binary);
    disable_with(p)?;

    let mut enable_err: Option<String> = None;
    match det.layer {
        LAYER_SYSTEMD => {
            let _ = write_mode(systemd_unit_path(p), &render_systemd(&binary), 0o644)?;
            let _ = (p.run)("systemctl", &svec(&["--user", "daemon-reload"]));
            if let Err(e) = (p.run)(
                "systemctl",
                &svec(&["--user", "enable", &format!("{SERVICE_NAME}.service")]),
            ) {
                enable_err = Some(e);
            }
        }
        LAYER_OPENRC => {
            let _ = write_mode(openrc_script_path(p), &render_openrc(&binary), 0o755)?;
            if let Err(e) = (p.run)("rc-update", &svec(&["-U", "add", SERVICE_NAME, "default"])) {
                enable_err = Some(e);
            }
        }
        LAYER_DINIT => {
            let _ = write_mode(dinit_service_path(p), &render_dinit(&binary), 0o644)?;
            if let Err(e) = (p.run)("dinitctl", &svec(&["enable", SERVICE_NAME])) {
                enable_err = Some(e);
            }
        }
        LAYER_XDG => {
            let _ = write_mode(xdg_path(p), &render(&binary), 0o644)?;
        }
        LAYER_NONE => {}
        _ => {}
    }

    let st = status_with(p)?;
    if let Some(e) = enable_err {
        return Err(e);
    }
    Ok(st)
}

pub fn disable_with(p: &Probe) -> Result<(), String> {
    if (p.look_path)("systemctl") {
        let _ = (p.run)(
            "systemctl",
            &svec(&["--user", "disable", &format!("{SERVICE_NAME}.service")]),
        );
    }
    if (p.look_path)("rc-update") {
        let _ = (p.run)("rc-update", &svec(&["-U", "del", SERVICE_NAME]));
    }
    if (p.look_path)("dinitctl") {
        let _ = (p.run)("dinitctl", &svec(&["disable", SERVICE_NAME]));
    }
    let paths = all_paths(p)?;
    for path in paths {
        remove_path(&path)?;
    }
    Ok(())
}

pub fn status_with(p: &Probe) -> Result<State, String> {
    let binary_res = binary_path();
    let bin_err = binary_res.as_ref().err().cloned();
    let binary = binary_res.unwrap_or_default();
    let det = detect_with(p, &binary);
    let mut st = State {
        enabled: false,
        layer: "",
        detected: det.layer,
        reason: det.reason,
        path: String::new(),
        exec: String::new(),
        up_to_date: true,
        manual: det.manual,
        layers: Vec::new(),
    };

    struct Spec {
        layer: &'static str,
        path: String,
        enabled: bool,
        render: Option<Vec<u8>>,
    }
    let render_if = |err: &Option<String>, f: fn(&str) -> Vec<u8>| -> Option<Vec<u8>> {
        if err.is_none() {
            Some(f(&binary))
        } else {
            None
        }
    };
    let mut specs: Vec<Spec> = Vec::new();
    if let Ok(path) = systemd_unit_path(p) {
        let wants = systemd_wants_path(p).unwrap_or_default();
        specs.push(Spec {
            layer: LAYER_SYSTEMD,
            enabled: exists(&path) && exists(&wants),
            path,
            render: render_if(&bin_err, render_systemd),
        });
    }
    if let Ok(path) = openrc_script_path(p) {
        let runlevel = openrc_runlevel_path(p).unwrap_or_default();
        specs.push(Spec {
            layer: LAYER_OPENRC,
            enabled: exists(&path) && exists(&runlevel),
            path,
            render: render_if(&bin_err, render_openrc),
        });
    }
    if let Ok(path) = dinit_service_path(p) {
        let boot = dinit_boot_path(p).unwrap_or_default();
        specs.push(Spec {
            layer: LAYER_DINIT,
            enabled: exists(&path) && exists(&boot),
            path,
            render: render_if(&bin_err, render_dinit),
        });
    }
    if let Ok(path) = xdg_path(p) {
        specs.push(Spec {
            layer: LAYER_XDG,
            enabled: exists(&path),
            path,
            render: render_if(&bin_err, render),
        });
    }

    for s in specs {
        let ls = LayerState {
            layer: s.layer,
            path: s.path.clone(),
            enabled: s.enabled,
            up_to_date: matches(&s.path, s.render.as_deref()),
            current: s.layer == det.layer,
        };
        st.layers.push(ls.clone());
        if !s.enabled {
            continue;
        }
        st.enabled = true;
        if st.layer.is_empty() || s.layer == det.layer {
            st.layer = s.layer;
            st.path = s.path;
            st.up_to_date = ls.up_to_date;
        }
    }

    if !st.enabled {
        st.layer = LAYER_NONE;
        if let Ok(path) = primary_path(det.layer, p) {
            st.path = path;
        }
    }
    if bin_err.is_none() {
        st.exec = exec_line(&binary);
    }
    Ok(st)
}

pub fn enable() -> Result<State, String> {
    if !cfg!(target_os = "linux") {
        return Err("desktop autostart is supported on Linux only".to_string());
    }
    enable_with(&default_probe())
}

pub fn disable() -> Result<(), String> {
    if !cfg!(target_os = "linux") {
        return Err("desktop autostart is supported on Linux only".to_string());
    }
    disable_with(&default_probe())
}

pub fn status() -> Result<State, String> {
    status_with(&default_probe())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn tmp_dir(tag: &str) -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = env::temp_dir().join(format!(
            "sawt-autostart-{tag}-{}-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_probe(dir: &Path) -> Probe {
        Probe {
            linux: true,
            getenv: Box::new(|k| {
                if k == "XDG_CURRENT_DESKTOP" {
                    "KDE".to_string()
                } else {
                    String::new()
                }
            }),
            look_path: Box::new(|_| false),
            run: Box::new(|_, _| Ok(())),
            pam_has_openrc: Box::new(|| false),
            config_home: Box::new({
                let d = dir.to_string_lossy().into_owned();
                move || Ok(d.clone())
            }),
        }
    }

    fn create_fake_binary(dir: &Path) -> String {
        let bin = dir.join("bin").join("sawt");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, b"#!/bin/sh\n").unwrap();
        bin.to_string_lossy().into_owned()
    }

    // These tests run the real enable/disable path with binary_path() pointing
    // at the test executable; that is fine because render paths are temp.
    #[test]
    fn status_disabled_by_default_and_paths() {
        let dir = tmp_dir("status");
        let p = fake_probe(&dir);
        let st = status_with(&p).unwrap();
        assert!(!st.enabled);
        assert_eq!(st.detected, LAYER_XDG);
        assert_eq!(
            st.path,
            dir.join("autostart").join(FILE_NAME).to_string_lossy()
        );
        assert_eq!(st.layers.len(), 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enable_disable_xdg_renders_exact() {
        let dir = tmp_dir("xdg");
        let p = fake_probe(&dir);
        let other = dir.join("autostart").join("other.desktop");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::write(&other, "[Desktop Entry]\n").unwrap();

        let st = enable_with(&p).unwrap();
        assert!(st.enabled && st.layer == LAYER_XDG && st.up_to_date);
        let path = dir.join("autostart").join(FILE_NAME);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[Desktop Entry]"));
        assert!(text.contains("Name[ar]=صوت+"));
        assert!(text.contains("Comment[ar]=تشغيل خادم صوت+ عند بدء جلسة سطح المكتب"));
        assert!(text.contains("Exec="));
        assert!(text.contains("daemon"));
        assert!(text.contains("TryExec="));
        assert!(text.contains("NoDisplay=true"));
        assert!(!text.contains("X-GNOME-Autostart-enabled"));
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o644
        );

        let st = status_with(&p).unwrap();
        assert!(st.enabled && st.up_to_date && st.layer == LAYER_XDG);

        disable_with(&p).unwrap();
        assert!(!path.exists());
        assert!(other.exists(), "unrelated entry must not be touched");
        assert!(!status_with(&p).unwrap().enabled);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_detects_outdated_entry() {
        let dir = tmp_dir("outdated");
        let p = fake_probe(&dir);
        let path = dir.join("autostart").join(FILE_NAME);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, render("/opt/old/sawt")).unwrap();
        let st = status_with(&p).unwrap();
        assert!(st.enabled && !st.up_to_date);
        let st = enable_with(&p).unwrap();
        assert!(st.up_to_date);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn systemd_layer_enable_disable() {
        let dir = tmp_dir("systemd");
        let mut p = fake_probe(&dir);
        p.look_path = Box::new(|name| name == "systemctl");
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let calls2 = calls.clone();
        let unit_created = dir.join("systemd/user/sawt-plus.service");
        let wants_created = dir.join("systemd/user/default.target.wants/sawt-plus.service");
        p.run = Box::new(move |name, args| {
            calls2
                .lock()
                .unwrap()
                .push(format!("{name} {}", args.join(" ")));
            if name == "systemctl" && args.iter().any(|a| a == "enable") {
                fs::create_dir_all(wants_created.parent().unwrap()).unwrap();
                let _ = fs::remove_file(&wants_created);
                std::os::unix::fs::symlink(&unit_created, &wants_created).unwrap();
            }
            Ok(())
        });
        let det = detect_with(&p, "/usr/bin/sawt");
        assert_eq!(det.layer, LAYER_SYSTEMD);
        assert!(!det.reason.is_empty());
        let st = enable_with(&p).unwrap();
        assert!(st.enabled && st.layer == LAYER_SYSTEMD && st.up_to_date);
        let unit = dir.join("systemd/user/sawt-plus.service");
        let text = fs::read_to_string(&unit).unwrap();
        assert!(text.contains("ExecStart="));
        assert!(text.contains(" daemon\n"));
        assert!(text.contains("WantedBy=default.target"));
        assert!(text.contains("StartLimitBurst=3"));
        assert!(!text.contains("web --no-open"));
        disable_with(&p).unwrap();
        assert!(!unit.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn openrc_requires_pam_openrc() {
        let dir = tmp_dir("openrc");
        let mut p = fake_probe(&dir);
        p.look_path = Box::new(|name| name == "rc-update" || name == "rc-service");
        let det = detect_with(&p, "/usr/bin/sawt");
        assert_eq!(det.layer, LAYER_XDG);
        assert!(det.reason.contains("pam_openrc"));
        p.pam_has_openrc = Box::new(|| true);
        let det = detect_with(&p, "/usr/bin/sawt");
        assert_eq!(det.layer, LAYER_OPENRC);
        let script_created = dir.join("rc/init.d/sawt-plus");
        let runlevel_created = dir.join("rc/runlevels/default/sawt-plus");
        p.run = Box::new(move |name, args| {
            if name == "rc-update" && args.iter().any(|a| a == "add") {
                fs::create_dir_all(runlevel_created.parent().unwrap()).unwrap();
                let _ = fs::remove_file(&runlevel_created);
                std::os::unix::fs::symlink(&script_created, &runlevel_created).unwrap();
            }
            Ok(())
        });
        let st = enable_with(&p).unwrap();
        assert!(st.enabled && st.layer == LAYER_OPENRC);
        let script = dir.join("rc/init.d/sawt-plus");
        let text = fs::read_to_string(&script).unwrap();
        assert!(text.starts_with("#!/sbin/openrc-run"));
        assert!(text.contains("command_background"));
        assert_eq!(
            fs::metadata(&script).unwrap().permissions().mode() & 0o777,
            0o755
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dinit_layer() {
        let dir = tmp_dir("dinit");
        let mut p = fake_probe(&dir);
        p.look_path = Box::new(|name| name == "dinitctl");
        let det = detect_with(&p, "/usr/bin/sawt");
        assert_eq!(det.layer, LAYER_DINIT);
        let service_created = dir.join("dinit.d/sawt-plus");
        let boot_created = dir.join("dinit.d/boot.d/sawt-plus");
        p.run = Box::new(move |name, args| {
            if name == "dinitctl" && args.iter().any(|a| a == "enable") {
                fs::create_dir_all(boot_created.parent().unwrap()).unwrap();
                let _ = fs::remove_file(&boot_created);
                std::os::unix::fs::symlink(&service_created, &boot_created).unwrap();
            }
            Ok(())
        });
        let st = enable_with(&p).unwrap();
        assert!(st.enabled && st.layer == LAYER_DINIT);
        let service = dir.join("dinit.d/sawt-plus");
        let text = fs::read_to_string(&service).unwrap();
        assert!(text.contains("type = process"));
        assert!(text.contains("restart = on-failure"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_layer_gives_manual_lines() {
        for (desktop, prefix) in [
            ("Hyprland", "exec-once = "),
            ("sway", "exec "),
            ("i3", "exec "),
            ("river", ""),
        ] {
            let dir = tmp_dir("manual");
            let mut p = fake_probe(&dir);
            p.getenv = Box::new(move |k| {
                if k == "XDG_CURRENT_DESKTOP" {
                    desktop.to_string()
                } else {
                    String::new()
                }
            });
            let det = detect_with(&p, "/usr/bin/sawt");
            assert_eq!(det.layer, LAYER_NONE);
            assert!(det.manual.starts_with(prefix), "manual={}", det.manual);
            assert!(det.manual.ends_with("daemon"));
            let st = enable_with(&p).unwrap();
            assert!(!st.enabled);
            assert!(!st.manual.is_empty());
            for path in all_paths(&p).unwrap() {
                assert!(!exists(&path), "unexpected file {path}");
            }
            let _ = fs::remove_dir_all(&dir);
        }
        assert_eq!(
            manual_line("/usr/bin/sawt", "hyprland"),
            "exec-once = /usr/bin/sawt daemon"
        );
        assert_eq!(
            manual_line("/opt/a b/sawt", "Hyprland"),
            "exec-once = \"/opt/a b/sawt\" daemon"
        );
        assert_eq!(
            manual_line("/usr/bin/sawt", "sway"),
            "exec /usr/bin/sawt daemon"
        );
    }

    #[test]
    fn detection_prefers_systemd_then_openrc_then_dinit() {
        let dir = tmp_dir("order");
        let mut p = fake_probe(&dir);
        p.look_path = Box::new(|name| matches!(name, "systemctl" | "rc-update" | "dinitctl"));
        p.pam_has_openrc = Box::new(|| true);
        assert_eq!(detect_with(&p, "/usr/bin/sawt").layer, LAYER_SYSTEMD);
        let p2 = Probe {
            linux: true,
            getenv: Box::new(|_| String::new()),
            look_path: Box::new(|name| matches!(name, "rc-update" | "dinitctl")),
            run: Box::new(|_, _| Ok(())),
            pam_has_openrc: Box::new(|| true),
            config_home: Box::new(|| Ok("/tmp".to_string())),
        };
        assert_eq!(detect_with(&p2, "/usr/bin/sawt").layer, LAYER_OPENRC);
        let p3 = Probe {
            linux: true,
            getenv: Box::new(|_| String::new()),
            look_path: Box::new(|name| name == "dinitctl"),
            run: Box::new(|_, _| Ok(())),
            pam_has_openrc: Box::new(|| false),
            config_home: Box::new(|| Ok("/tmp".to_string())),
        };
        assert_eq!(detect_with(&p3, "/usr/bin/sawt").layer, LAYER_DINIT);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_reports_orphans_and_disable_removes_every_layer() {
        let dir = tmp_dir("orphans");
        let mut p = fake_probe(&dir);
        p.look_path = Box::new(|name| name == "systemctl");
        let xdg = dir.join("autostart").join(FILE_NAME);
        fs::create_dir_all(xdg.parent().unwrap()).unwrap();
        fs::write(&xdg, render("/usr/bin/sawt")).unwrap();
        let unit = dir.join("systemd/user/sawt-plus.service");
        let wants = dir.join("systemd/user/default.target.wants/sawt-plus.service");
        fs::create_dir_all(wants.parent().unwrap()).unwrap();
        fs::write(&unit, render_systemd("/usr/bin/sawt")).unwrap();
        std::os::unix::fs::symlink(&unit, &wants).unwrap();
        // Detected is systemd here, so xdg is an orphan but both enabled.
        let st = status_with(&p).unwrap();
        let enabled: Vec<&str> = st
            .layers
            .iter()
            .filter(|l| l.enabled)
            .map(|l| l.layer)
            .collect();
        assert_eq!(enabled.len(), 2);
        assert_eq!(st.layer, LAYER_SYSTEMD);
        // Disable removes every path.
        let script = dir.join("rc/init.d/sawt-plus");
        let runlevel = dir.join("rc/runlevels/default/sawt-plus");
        let service = dir.join("dinit.d/sawt-plus");
        let boot = dir.join("dinit.d/boot.d/sawt-plus");
        for path in [&script, &runlevel, &service, &boot] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        disable_with(&p).unwrap();
        for path in [&unit, &wants, &xdg, &script, &runlevel, &service, &boot] {
            assert!(!path.exists(), "{} survived disable", path.display());
        }
        assert!(create_fake_binary(&dir).ends_with("sawt"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn render_formats_match_go() {
        let xdg = String::from_utf8(render("/tmp/a b/$x%/sawt")).unwrap();
        assert!(xdg.contains("Exec=\"/tmp/a b/\\$x%%/sawt\" daemon"));
        let systemd = String::from_utf8(render_systemd("/tmp/a b/sawt")).unwrap();
        assert!(systemd.contains("ExecStart=\"/tmp/a b/sawt\" daemon"));
        assert!(systemd.contains("WantedBy=default.target"));
        assert!(systemd.contains("After=pipewire.service"));
        assert!(systemd.contains("Restart=on-failure"));
        assert!(systemd.contains("StartLimitBurst=3"));
        let openrc = String::from_utf8(render_openrc("/tmp/a b/sawt")).unwrap();
        assert!(openrc.contains("command='/tmp/a b/sawt'"));
        assert!(openrc.contains("command_args=\"daemon\""));
        let dinit = String::from_utf8(render_dinit("/tmp/a b/sawt")).unwrap();
        assert!(dinit.contains("command = \"/tmp/a b/sawt\" daemon"));
    }
}
