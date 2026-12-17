//! Subprocess helper with timeout and cooperative cancellation, mirroring
//! Go's `exec.CommandContext` usage for `pactl` and `adb`.

use crate::cancel::Cancel;
use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub struct CommandOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
    pub canceled: bool,
}

impl CommandOutput {
    pub fn stdout_string(&self) -> String {
        String::from_utf8_lossy(&self.stdout).to_string()
    }

    pub fn stderr_string(&self) -> String {
        String::from_utf8_lossy(&self.stderr).to_string()
    }

    pub fn stdout_trimmed(&self) -> String {
        self.stdout_string().trim().to_string()
    }

    pub fn stderr_trimmed(&self) -> String {
        self.stderr_string().trim().to_string()
    }
}

fn read_all<R: Read + Send + 'static>(mut r: R) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.read_to_end(&mut buf);
        buf
    })
}

/// Runs a command with stdout/stderr captured, killing it after `timeout` or
/// when `cancel` triggers.
pub fn run_command(
    program: &str,
    args: &[String],
    timeout: Duration,
    cancel: Option<&Cancel>,
) -> std::io::Result<CommandOutput> {
    run_command_inner(program, args, timeout, cancel, || ())
}

/// Like `run_command`, but `acquire` is called (and its guard dropped) around
/// only the spawn itself. Long-lived commands such as `adb wait-for-device`
/// use this to serialize process startup without blocking short callers for
/// the command's whole lifetime.
pub fn run_command_with_spawn_guard<T>(
    program: &str,
    args: &[String],
    timeout: Duration,
    cancel: Option<&Cancel>,
    acquire: impl FnOnce() -> T,
) -> std::io::Result<CommandOutput> {
    run_command_inner(program, args, timeout, cancel, acquire)
}

fn run_command_inner<T>(
    program: &str,
    args: &[String],
    timeout: Duration,
    cancel: Option<&Cancel>,
    acquire: impl FnOnce() -> T,
) -> std::io::Result<CommandOutput> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = {
        let _guard = acquire();
        cmd.spawn()?
    };
    let stdout_handle = child.stdout.take().map(read_all);
    let stderr_handle = child.stderr.take().map(read_all);
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let mut canceled = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if cancel.is_some_and(Cancel::is_cancelled) {
                    canceled = true;
                    let _ = child.kill();
                    break child.wait().ok();
                }
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait().ok();
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                let _ = child.kill();
                break child.wait().ok();
            }
        }
    };
    let stdout = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let success = status.is_some_and(|s| s.success()) && !timed_out && !canceled;
    Ok(CommandOutput {
        success,
        code: status.and_then(|s| s.code()),
        stdout,
        stderr,
        timed_out,
        canceled,
    })
}

/// Formats the error message Go's `run`/`runLong` helpers produce on a
/// non-zero exit: trimmed stderr, else trimmed stdout, else `exit status N`.
pub fn failure_message(out: &CommandOutput) -> String {
    let stderr = out.stderr_trimmed();
    if !stderr.is_empty() {
        return stderr;
    }
    let stdout = out.stdout_trimmed();
    if !stdout.is_empty() {
        return stdout;
    }
    if out.timed_out {
        return "signal: killed".to_string();
    }
    if out.canceled {
        return "signal: killed".to_string();
    }
    match out.code {
        Some(code) => format!("exit status {code}"),
        None => "process terminated".to_string(),
    }
}

/// Finds an executable in `$PATH` like Go's `exec.LookPath`.
#[cfg(unix)]
pub fn look_path(program: &str) -> Option<std::path::PathBuf> {
    if program.contains('/') {
        let p = std::path::PathBuf::from(program);
        return if is_executable(&p) { Some(p) } else { None };
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

/// Finds an executable in `$PATH` on Windows: `/` and `\` denote a path, no
/// Unix execute bits exist, and PATHEXT extensions are tried when the name
/// has no extension.
#[cfg(windows)]
pub fn look_path(program: &str) -> Option<std::path::PathBuf> {
    if program.is_empty() {
        return None;
    }
    let direct = program.contains('/') || program.contains('\\') || program.contains(':');
    if direct {
        return find_with_ext(std::path::Path::new(program));
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(program);
        if let Some(found) = find_with_ext(&candidate) {
            return Some(found);
        }
    }
    None
}

#[cfg(windows)]
fn path_extensions() -> Vec<String> {
    let raw = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
    let mut exts: Vec<String> = raw
        .split(';')
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty())
        .collect();
    if exts.is_empty() {
        exts = vec![".EXE".into(), ".BAT".into(), ".CMD".into(), ".COM".into()];
    }
    exts
}

#[cfg(windows)]
fn find_with_ext(candidate: &std::path::Path) -> Option<std::path::PathBuf> {
    if candidate.extension().is_none() {
        for ext in path_extensions() {
            let mut name = candidate.as_os_str().to_os_string();
            name.push(&ext);
            let p = std::path::PathBuf::from(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if candidate.is_file() {
        Some(candidate.to_path_buf())
    } else {
        None
    }
}

/// Program name used for all `adb` invocations. Unix resolves `adb` via PATH
/// exactly as before; Windows prefers an `adb.exe` next to this executable,
/// then PATH, then the default Android SDK platform-tools location.
#[cfg(unix)]
pub fn adb_program() -> String {
    "adb".to_string()
}

#[cfg(windows)]
pub fn adb_program() -> String {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside = dir.join("adb.exe");
            if beside.is_file() {
                return beside.to_string_lossy().into_owned();
            }
        }
    }
    if let Some(found) = look_path("adb") {
        return found.to_string_lossy().into_owned();
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        if !local.is_empty() {
            let sdk = std::path::PathBuf::from(local)
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join("adb.exe");
            if sdk.is_file() {
                return sdk.to_string_lossy().into_owned();
            }
        }
    }
    "adb".to_string()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn captures_output_and_status() {
        let out = run_command(
            "/bin/sh",
            &args(&["-c", "echo hi; echo err >&2; exit 3"]),
            Duration::from_secs(2),
            None,
        )
        .unwrap();
        assert!(!out.success);
        assert_eq!(out.code, Some(3));
        assert_eq!(out.stdout_trimmed(), "hi");
        assert_eq!(out.stderr_trimmed(), "err");
        assert_eq!(failure_message(&out), "err");
    }

    #[test]
    fn times_out_and_kills() {
        let out = run_command(
            "/bin/sh",
            &args(&["-c", "sleep 5"]),
            Duration::from_millis(50),
            None,
        )
        .unwrap();
        assert!(out.timed_out);
        assert!(!out.success);
        assert_eq!(failure_message(&out), "signal: killed");
    }

    #[test]
    fn cancel_kills() {
        let cancel = Cancel::new();
        let c = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            c.cancel();
        });
        let out = run_command(
            "/bin/sh",
            &args(&["-c", "sleep 5"]),
            Duration::from_secs(5),
            Some(&cancel),
        )
        .unwrap();
        assert!(out.canceled);
        assert!(!out.success);
    }
}
