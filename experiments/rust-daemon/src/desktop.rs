//! Linux desktop shortcuts: one visible XDG application entry (`sawt-plus.desktop`)
//! with right-click desktop actions (Open UI, Stop service, Status/doctor),
//! five embedded hicolor icon sizes, optional trusted desktop copy, legacy
//! two-entry migration (safe content-matched cleanup), cache refresh/validation
//! warnings and status checking.

use crate::proc;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const APP_ID: &str = "sawt-plus";
pub const ENTRY_FILE: &str = "sawt-plus.desktop";
/// Old two-entry names shipped by earlier Rust/Go builds; only removed when
/// their content matches a Sawt+ desktop entry.
pub const LEGACY_ENTRIES: [&str; 2] = ["sawt-plus-start.desktop", "sawt-plus-ui.desktop"];

const CACHE_SKIP_ENV: &str = "SAWT_NO_CACHE_REFRESH";
const DESKTOP_DIR_ENV: &str = "SAWT_DESKTOP_DIR";

pub const ICON_SIZES: [usize; 5] = [48, 64, 128, 256, 512];

static ICON_48: &[u8] = include_bytes!("../../../internal/desktop/icons/sawt-plus-48.png");
static ICON_64: &[u8] = include_bytes!("../../../internal/desktop/icons/sawt-plus-64.png");
static ICON_128: &[u8] = include_bytes!("../../../internal/desktop/icons/sawt-plus-128.png");
static ICON_256: &[u8] = include_bytes!("../../../internal/desktop/icons/sawt-plus-256.png");
static ICON_512: &[u8] = include_bytes!("../../../internal/desktop/icons/sawt-plus-512.png");

fn icon_bytes(size: usize) -> &'static [u8] {
    match size {
        48 => ICON_48,
        64 => ICON_64,
        128 => ICON_128,
        256 => ICON_256,
        512 => ICON_512,
        _ => &[],
    }
}

#[derive(Clone, Debug)]
pub struct Action {
    pub id: &'static str,
    pub name: &'static str,
    pub name_ar: &'static str,
    pub args: &'static [&'static str],
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub file: &'static str,
    pub name: &'static str,
    pub name_ar: &'static str,
    pub comment: &'static str,
    pub comment_ar: &'static str,
    pub args: &'static [&'static str],
    pub actions: &'static [Action],
}

pub fn actions() -> Vec<Action> {
    vec![
        Action {
            id: "open",
            name: "Open interface",
            name_ar: "فتح الواجهة",
            args: &["web"],
        },
        Action {
            id: "stop",
            name: "Stop service",
            name_ar: "إيقاف الخدمة",
            args: &["shutdown"],
        },
        Action {
            id: "doctor",
            name: "Status / doctor",
            name_ar: "الحالة / التشخيص",
            args: &["doctor"],
        },
    ]
}

pub fn entries() -> Vec<Entry> {
    let actions = actions();
    let actions: &'static [Action] = Box::leak(actions.into_boxed_slice());
    vec![Entry {
        file: ENTRY_FILE,
        name: "Sawt+",
        name_ar: "صوت+",
        comment: "Open the Sawt+ interface (starts the daemon if it is not running)",
        comment_ar: "فتح واجهة صوت+ (يشغّل الخادم إذا لم يكن يعمل)",
        args: &["web"],
        actions,
    }]
}

pub fn legacy_entries() -> Vec<&'static str> {
    LEGACY_ENTRIES.to_vec()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paths {
    pub data_home: String,
    pub apps: String,
    pub desktop: String,
}

impl Paths {
    pub fn icon_path(&self, size: usize) -> String {
        Path::new(&self.data_home)
            .join("icons")
            .join("hicolor")
            .join(format!("{size}x{size}"))
            .join("apps")
            .join(format!("{APP_ID}.png"))
            .to_string_lossy()
            .into_owned()
    }

    pub fn entry_path(&self, file: &str) -> String {
        Path::new(&self.apps)
            .join(file)
            .to_string_lossy()
            .into_owned()
    }

    pub fn desktop_entry_path(&self, file: &str) -> String {
        Path::new(&self.desktop)
            .join(file)
            .to_string_lossy()
            .into_owned()
    }
}

fn resolve_desktop_dir(home: &str) -> String {
    if let Ok(dir) = env::var(DESKTOP_DIR_ENV) {
        let dir = dir.trim();
        if !dir.is_empty() {
            return dir.to_string();
        }
    }
    if let Ok(out) = proc::run_command(
        "xdg-user-dir",
        &["DESKTOP".to_string()],
        Duration::from_secs(2),
        None,
    ) {
        if out.success {
            let dir = out.stdout_trimmed();
            if !dir.is_empty() && dir != home {
                return dir;
            }
        }
    }
    Path::new(home)
        .join("Desktop")
        .to_string_lossy()
        .into_owned()
}

pub fn default_paths() -> Result<Paths, String> {
    let home = env::var("HOME").map_err(|_| "$HOME is not defined".to_string())?;
    if home.is_empty() {
        return Err("$HOME is not defined".to_string());
    }
    let data = match env::var("XDG_DATA_HOME") {
        Ok(v) if !v.is_empty() => v,
        _ => Path::new(&home)
            .join(".local")
            .join("share")
            .to_string_lossy()
            .into_owned(),
    };
    let apps = Path::new(&data)
        .join("applications")
        .to_string_lossy()
        .into_owned();
    let desktop = resolve_desktop_dir(&home);
    Ok(Paths {
        data_home: data,
        apps,
        desktop,
    })
}

/// Quote one Exec argument per the Desktop Entry spec: always quoted,
/// reserved characters backslash-escaped and `%` doubled.
pub fn quote_exec_arg(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' | '"' | '`' | '$' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub fn escape_try_exec(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' | '\t' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

pub fn render_entry_command(binary: &str, args: &[&str]) -> String {
    if args.is_empty() {
        quote_exec_arg(binary)
    } else {
        format!("{} {}", quote_exec_arg(binary), args.join(" "))
    }
}

pub fn render(e: &Entry, binary: &str) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("[Desktop Entry]\n");
    out.push_str("Type=Application\n");
    out.push_str("Version=1.0\n");
    out.push_str(&format!("Name={}\n", e.name));
    out.push_str(&format!("Name[ar]={}\n", e.name_ar));
    out.push_str(&format!("Comment={}\n", e.comment));
    out.push_str(&format!("Comment[ar]={}\n", e.comment_ar));
    out.push_str(&format!("Exec={}\n", render_entry_command(binary, e.args)));
    out.push_str(&format!("TryExec={}\n", escape_try_exec(binary)));
    out.push_str(&format!("Icon={APP_ID}\n"));
    out.push_str("Terminal=false\n");
    out.push_str("Categories=AudioVideo;Audio;\n");
    out.push_str("Keywords=sawt;phone;microphone;audio;\n");
    out.push_str("Keywords[ar]=صوت+;هاتف;لاقط الصوت;\n");
    if !e.actions.is_empty() {
        let ids: Vec<&str> = e.actions.iter().map(|a| a.id).collect();
        out.push_str(&format!("Actions={};\n", ids.join(";")));
    }
    out.push_str("StartupNotify=false\n");
    out.push_str("NoDisplay=false\n");
    for a in e.actions {
        out.push('\n');
        out.push_str(&format!("[Desktop Action {}]\n", a.id));
        out.push_str(&format!("Name={}\n", a.name));
        out.push_str(&format!("Name[ar]={}\n", a.name_ar));
        out.push_str(&format!("Exec={}\n", render_entry_command(binary, a.args)));
    }
    out.into_bytes()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallResult {
    pub written: Vec<String>,
    pub icons: Vec<String>,
    pub removed: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub path: String,
    pub present: bool,
    pub up_to_date: bool,
    pub optional: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub paths: Paths,
    pub items: Vec<Status>,
    pub ok: bool,
}

fn write_atomic(path: &str, data: &[u8], mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let path = Path::new(path);
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = dir.join(format!(
        ".sawt-{}-{}-{}",
        std::process::id(),
        crate::timefmt::now_unix_millis(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let res = (|| -> Result<(), String> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
        drop(f);
        fs::rename(&tmp, path).map_err(|e| e.to_string())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn trust(path: &str) {
    if env::var(CACHE_SKIP_ENV)
        .map(|v| !v.is_empty())
        .unwrap_or(false)
    {
        return;
    }
    if proc::look_path("gio").is_none() {
        return;
    }
    let _ = proc::run_command(
        "gio",
        &[
            "set".to_string(),
            path.to_string(),
            "metadata::trusted".to_string(),
            "true".to_string(),
        ],
        Duration::from_secs(5),
        None,
    );
}

fn command_error_message(out: &proc::CommandOutput) -> String {
    if out.timed_out || out.canceled {
        "signal: killed".to_string()
    } else if let Some(code) = out.code {
        format!("exit status {code}")
    } else {
        "process terminated".to_string()
    }
}

fn refresh_caches(p: &Paths) -> Vec<String> {
    if env::var(CACHE_SKIP_ENV)
        .map(|v| !v.is_empty())
        .unwrap_or(false)
    {
        return Vec::new();
    }
    let mut warnings = Vec::new();
    let mut run = |name: &str, args: &[String]| {
        if proc::look_path(name).is_none() {
            return;
        }
        match proc::run_command(name, args, Duration::from_secs(10), None) {
            Ok(out) if out.success => {}
            Ok(out) => warnings.push(format!("{name}: {}", command_error_message(&out))),
            Err(e) => warnings.push(format!("{name}: {e}")),
        }
    };
    run("update-desktop-database", std::slice::from_ref(&p.apps));
    let hicolor = Path::new(&p.data_home)
        .join("icons")
        .join("hicolor")
        .to_string_lossy()
        .into_owned();
    run(
        "gtk-update-icon-cache",
        &["-f".to_string(), "-t".to_string(), hicolor],
    );
    let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if desktop.to_uppercase().contains("KDE") {
        if proc::look_path("kbuildsycoca6").is_some() {
            run("kbuildsycoca6", &["--noincremental".to_string()]);
        } else {
            run("kbuildsycoca5", &["--noincremental".to_string()]);
        }
    }
    warnings
}

fn validate(dir: &str) -> Result<Vec<String>, String> {
    if env::var(CACHE_SKIP_ENV)
        .map(|v| !v.is_empty())
        .unwrap_or(false)
    {
        return Err("validation skipped".to_string());
    }
    if proc::look_path("desktop-file-validate").is_none() {
        return Err("not found".to_string());
    }
    let args = vec![Path::new(dir)
        .join(ENTRY_FILE)
        .to_string_lossy()
        .into_owned()];
    let out = proc::run_command(
        "desktop-file-validate",
        &args,
        Duration::from_secs(10),
        None,
    )
    .map_err(|e| e.to_string())?;
    if !out.success {
        if out.timed_out {
            return Err("signal: killed".to_string());
        }
        let mut combined = out.stdout_string();
        combined.push_str(&out.stderr_string());
        let mut warnings = Vec::new();
        for line in combined.trim().split('\n') {
            if !line.is_empty() {
                warnings.push(format!("desktop-file-validate: {line}"));
            }
        }
        return Ok(warnings);
    }
    Ok(Vec::new())
}

fn clean_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(p) => out.push(p),
        }
    }
    out
}

/// Absolute path for a binary argument (Go filepath.Abs: joins cwd and cleans).
pub fn abs_path(binary: &str) -> Result<String, String> {
    let path = Path::new(binary);
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir().map_err(|e| e.to_string())?.join(path)
    };
    Ok(clean_path(&abs).to_string_lossy().into_owned())
}

/// True only for a file that looks like one of our legacy Sawt+ entries.
fn legacy_owned(path: &Path) -> bool {
    let Ok(data) = fs::read_to_string(path) else {
        return false;
    };
    data.contains("[Desktop Entry]")
        && data.contains("Sawt+")
        && data.contains("Exec=")
        && (data.contains("sawt-plus") || data.contains("sawt"))
}

fn cleanup_legacy(p: &Paths, res: &mut InstallResult) -> Result<(), String> {
    for e in legacy_entries() {
        for path in [p.entry_path(e), p.desktop_entry_path(e)] {
            let path_ref = Path::new(&path);
            if path_ref.exists() && legacy_owned(path_ref) {
                fs::remove_file(path_ref).map_err(|err| err.to_string())?;
                res.removed.push(path);
            }
        }
    }
    Ok(())
}

pub fn install(binary: &str, with_desktop: bool) -> Result<InstallResult, String> {
    if !cfg!(target_os = "linux") {
        return Err("desktop shortcuts are supported on Linux only".to_string());
    }
    let abs = abs_path(binary)?;
    if let Err(e) = fs::metadata(&abs) {
        return Err(format!("binary {abs}: {e}"));
    }
    let p = default_paths()?;
    let mut res = InstallResult::default();

    for dir in [&p.apps, &p.desktop] {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    cleanup_legacy(&p, &mut res)?;
    for e in entries() {
        let path = p.entry_path(e.file);
        write_atomic(&path, &render(&e, &abs), 0o644)?;
        res.written.push(path);
    }
    for size in ICON_SIZES {
        let data = icon_bytes(size);
        if data.is_empty() {
            return Err(format!("missing embedded icon {size}"));
        }
        let path = p.icon_path(size);
        if let Some(parent) = Path::new(&path).parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        write_atomic(&path, data, 0o644)?;
        res.icons.push(path);
    }
    if with_desktop {
        for e in entries() {
            let path = p.desktop_entry_path(e.file);
            write_atomic(&path, &render(&e, &abs), 0o755)?;
            trust(&path);
            res.written.push(path);
        }
    }

    res.warnings.extend(refresh_caches(&p));
    if let Ok(warnings) = validate(&p.apps) {
        res.warnings.extend(warnings);
    }
    Ok(res)
}

pub fn remove() -> Result<InstallResult, String> {
    if !cfg!(target_os = "linux") {
        return Err("desktop shortcuts are supported on Linux only".to_string());
    }
    let p = default_paths()?;
    let mut res = InstallResult::default();
    let mut targets = Vec::new();
    for e in entries() {
        targets.push(p.entry_path(e.file));
        targets.push(p.desktop_entry_path(e.file));
    }
    for size in ICON_SIZES {
        targets.push(p.icon_path(size));
    }
    for path in targets {
        match fs::remove_file(&path) {
            Ok(()) => res.removed.push(path),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    // Legacy files are deleted only when they are identifiable Sawt+ entries.
    for e in legacy_entries() {
        for path in [p.entry_path(e), p.desktop_entry_path(e)] {
            let path_ref = Path::new(&path);
            if path_ref.exists() && legacy_owned(path_ref) {
                match fs::remove_file(path_ref) {
                    Ok(()) => res.removed.push(path),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
    }
    res.warnings.extend(refresh_caches(&p));
    Ok(res)
}

pub fn check(binary: &str) -> Result<Report, String> {
    let abs = abs_path(binary)?;
    let p = default_paths()?;
    let mut rep = Report {
        paths: p.clone(),
        items: Vec::new(),
        ok: true,
    };
    let mut check = |path: String, want: &[u8], optional: bool| {
        let mut st = Status {
            path,
            present: false,
            up_to_date: false,
            optional,
        };
        if let Ok(got) = fs::read(&st.path) {
            st.present = true;
            st.up_to_date = got == want;
        }
        if st.present && !st.up_to_date {
            rep.ok = false;
        }
        if !st.present && !optional {
            rep.ok = false;
        }
        rep.items.push(st);
    };
    for e in entries() {
        let want = render(&e, &abs);
        check(p.entry_path(e.file), &want, false);
        check(p.desktop_entry_path(e.file), &want, true);
    }
    for size in ICON_SIZES {
        check(p.icon_path(size), icon_bytes(size), false);
    }
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::ENV_LOCK;

    fn setup(tag: &str) -> (std::sync::MutexGuard<'static, ()>, PathBuf, String) {
        let guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = env::temp_dir().join(format!(
            "sawt-desktop-{tag}-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        env::set_var("HOME", &home);
        env::set_var("XDG_DATA_HOME", home.join("data"));
        env::set_var("SAWT_DESKTOP_DIR", home.join("Desktop"));
        env::set_var("SAWT_NO_CACHE_REFRESH", "1");
        env::set_var("XDG_CURRENT_DESKTOP", "");
        let binary = home.join("bin").join("sawt");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(&binary, b"#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        (guard, home, binary.to_string_lossy().into_owned())
    }

    fn cleanup(home: &Path) {
        for key in [
            "HOME",
            "XDG_DATA_HOME",
            "SAWT_DESKTOP_DIR",
            "SAWT_NO_CACHE_REFRESH",
            "XDG_CURRENT_DESKTOP",
        ] {
            env::remove_var(key);
        }
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn quote_exec_arg_cases() {
        for (input, want) in [
            ("/usr/bin/sawt", "\"/usr/bin/sawt\""),
            ("/home/a b/sawt", "\"/home/a b/sawt\""),
            ("/tmp/50%/sawt", "\"/tmp/50%%/sawt\""),
            ("/tmp/a\"b/sawt", "\"/tmp/a\\\"b/sawt\""),
            ("/tmp/$x/y", "\"/tmp/\\$x/y\""),
            ("/tmp/صوت/sawt", "\"/tmp/صوت/sawt\""),
        ] {
            assert_eq!(quote_exec_arg(input), want);
        }
    }

    #[test]
    fn render_entry_contains_single_entry_actions_and_arabic() {
        let (_guard, home, binary) = setup("render");
        let entries = entries();
        assert_eq!(entries.len(), 1);
        let e = entries[0].clone();
        let out = String::from_utf8(render(&e, &binary)).unwrap();
        for want in [
            "[Desktop Entry]",
            "Type=Application",
            "Name=Sawt+",
            "Name[ar]=صوت+",
            &format!("Exec=\"{binary}\" web"),
            &format!("TryExec={binary}"),
            "Icon=sawt-plus",
            "Terminal=false",
            "Keywords[ar]=صوت+;هاتف;لاقط الصوت;",
            "Actions=open;stop;doctor;",
            "[Desktop Action open]",
            &format!("Exec=\"{binary}\" web"),
            "[Desktop Action stop]",
            &format!("Exec=\"{binary}\" shutdown"),
            "[Desktop Action doctor]",
            &format!("Exec=\"{binary}\" doctor"),
        ] {
            assert!(out.contains(want), "missing {want:?} in {out}");
        }
        assert_eq!(out.matches("[Desktop Entry]").count(), 1);
        assert!(!out.contains("ميكروفون"));
        assert!(!out.contains("web --no-open"));
        cleanup(&home);
    }

    #[test]
    fn render_validates_with_desktop_file_validate() {
        if proc::look_path("desktop-file-validate").is_none() {
            return;
        }
        let (_guard, home, binary) = setup("validate");
        let p = default_paths().unwrap();
        fs::create_dir_all(&p.apps).unwrap();
        let path = p.entry_path(ENTRY_FILE);
        write_atomic(&path, &render(&entries()[0], &binary), 0o644).unwrap();
        let out = proc::run_command(
            "desktop-file-validate",
            std::slice::from_ref(&path),
            Duration::from_secs(10),
            None,
        )
        .unwrap();
        assert!(
            out.success,
            "desktop-file-validate failed: {}{}",
            out.stdout_string(),
            out.stderr_string()
        );
        cleanup(&home);
    }

    #[test]
    fn install_check_remove_and_desktop_copies() {
        let (_guard, home, binary) = setup("install");
        let res = install(&binary, false).unwrap();
        assert_eq!(res.written.len(), 1);
        assert_eq!(res.icons.len(), ICON_SIZES.len());
        let p = default_paths().unwrap();
        use std::os::unix::fs::PermissionsExt;
        for e in entries() {
            let path = p.entry_path(e.file);
            let meta = fs::metadata(&path).unwrap();
            assert_eq!(meta.permissions().mode() & 0o777, 0o644);
            assert!(!Path::new(&p.desktop_entry_path(e.file)).exists());
        }
        for size in ICON_SIZES {
            assert!(Path::new(&p.icon_path(size)).exists());
            assert_eq!(fs::read(p.icon_path(size)).unwrap(), icon_bytes(size));
        }
        let rep = check(&binary).unwrap();
        assert!(rep.ok, "report: {rep:?}");

        let moved = home.join("moved-sawt");
        fs::write(&moved, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&moved, fs::Permissions::from_mode(0o755)).unwrap();
        let rep = check(moved.to_string_lossy().as_ref()).unwrap();
        assert!(!rep.ok);

        let res = install(&binary, true).unwrap();
        assert_eq!(res.written.len(), 2);
        for e in entries() {
            let path = p.desktop_entry_path(e.file);
            let meta = fs::metadata(&path).unwrap();
            assert_eq!(meta.permissions().mode() & 0o777, 0o755);
        }

        let removed = remove().unwrap();
        assert_eq!(removed.removed.len(), 2 + ICON_SIZES.len());
        for item in rep.items {
            assert!(!Path::new(&item.path).exists());
        }
        let again = remove().unwrap();
        assert!(again.removed.is_empty());
        cleanup(&home);
    }

    #[test]
    fn install_and_remove_migrate_legacy_entries_but_keep_unrelated_files() {
        let (_guard, home, binary) = setup("legacy");
        let p = default_paths().unwrap();
        fs::create_dir_all(&p.apps).unwrap();
        fs::create_dir_all(&p.desktop).unwrap();
        let legacy_app = p.entry_path(LEGACY_ENTRIES[0]);
        let legacy_desk = p.desktop_entry_path(LEGACY_ENTRIES[1]);
        fs::write(
            &legacy_app,
            "[Desktop Entry]\nName=Sawt+ — Start\nExec=\"/old/sawt\" web --no-open\n",
        )
        .unwrap();
        fs::write(
            &legacy_desk,
            "[Desktop Entry]\nName=Sawt+ — Interface\nExec=\"/old/sawt\" web\n",
        )
        .unwrap();
        // An unrelated file using a legacy name must never be deleted.
        let unrelated = p.entry_path("sawt-plus-ui.desktop");
        fs::write(&unrelated, "[Desktop Entry]\nName=Something else\n").unwrap();

        let res = install(&binary, false).unwrap();
        assert!(!Path::new(&legacy_app).exists());
        assert!(!Path::new(&legacy_desk).exists());
        assert!(Path::new(&unrelated).exists());
        assert_eq!(res.removed.len(), 2);
        assert!(Path::new(&p.entry_path(ENTRY_FILE)).exists());

        remove().unwrap();
        assert!(Path::new(&unrelated).exists());
        let _ = fs::remove_file(&unrelated);
        cleanup(&home);
    }

    #[test]
    fn clean_path_normalizes_dotdot_like_filepath_abs() {
        assert_eq!(
            clean_path(Path::new("/a/b/../c/./d")),
            PathBuf::from("/a/c/d")
        );
        assert_eq!(clean_path(Path::new("/../../a")), PathBuf::from("/a"));
        assert_eq!(clean_path(Path::new("/a/b/..")), PathBuf::from("/a"));
    }

    #[test]
    fn install_requires_existing_binary() {
        let (_guard, home, _binary) = setup("missing");
        let missing = home.join("missing");
        assert!(install(missing.to_string_lossy().as_ref(), false).is_err());
        cleanup(&home);
    }
}
