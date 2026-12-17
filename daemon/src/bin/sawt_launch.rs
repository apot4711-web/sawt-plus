#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

//! Tiny GUI-subsystem launcher placed next to `sawt.exe` by the Windows
//! installer. It starts the headless daemon without a console or browser at
//! login (`autostart`), or starts `sawt web` on demand (no argument / `web`).

#[cfg(not(target_os = "windows"))]
fn main() {}

#[cfg(target_os = "windows")]
fn main() {
    std::process::exit(run());
}

#[cfg(target_os = "windows")]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(target_os = "windows")]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        hwnd: *mut core::ffi::c_void,
        text: *const u16,
        caption: *const u16,
        utype: u32,
    ) -> i32;
}

#[cfg(target_os = "windows")]
fn wide(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(target_os = "windows")]
fn show_error(text: &str) {
    let text = wide(text);
    let caption = wide("Sawt+");
    const MB_OK: u32 = 0x0000_0000;
    const MB_ICONERROR: u32 = 0x0000_0010;
    // Safe: both pointers reference live NUL-terminated UTF-16 buffers.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(target_os = "windows")]
fn run() -> i32 {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(err) => {
            show_error(&format!("Sawt+ could not locate itself: {err}"));
            return 1;
        }
    };
    let dir = exe
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let sawt = dir.join("sawt.exe");
    if !sawt.is_file() {
        show_error(&format!(
            "Sawt+ could not find sawt.exe next to sawt-launch.exe ({}). Reinstall Sawt+.",
            sawt.display()
        ));
        return 1;
    }
    let arg = std::env::args().nth(1).unwrap_or_default();
    let (target, flags) = match arg.as_str() {
        "" | "web" => ("web", CREATE_NO_WINDOW),
        "autostart" => (
            "daemon",
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW,
        ),
        other => {
            show_error(&format!("Unsupported sawt-launch argument: {other}"));
            return 2;
        }
    };
    let spawned = Command::new(&sawt)
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .current_dir(&dir)
        .creation_flags(flags)
        .spawn();
    match spawned {
        Ok(_) => 0,
        Err(err) => {
            show_error(&format!("Sawt+ could not start sawt.exe: {err}"));
            1
        }
    }
}
