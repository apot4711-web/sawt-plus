//! Windows desktop shortcuts: T1A stubs so the daemon compiles on Windows.
//! Shortcuts are created and removed by the Windows installer in T1B.

pub const APP_ID: &str = "sawt-plus";
pub const ENTRY_FILE: &str = "sawt-plus.desktop";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paths {
    pub data_home: String,
    pub apps: String,
    pub desktop: String,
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

fn clean_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut out = std::path::PathBuf::new();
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
    let path = std::path::Path::new(binary);
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    Ok(clean_path(&abs).to_string_lossy().into_owned())
}

pub fn install(_binary: &str, _with_desktop: bool) -> Result<InstallResult, String> {
    Err("desktop shortcuts are managed by the Windows installer".to_string())
}

pub fn remove() -> Result<InstallResult, String> {
    Err("desktop shortcuts are managed by the Windows installer".to_string())
}

pub fn check(_binary: &str) -> Result<Report, String> {
    Err("desktop shortcuts are managed by the Windows installer".to_string())
}
