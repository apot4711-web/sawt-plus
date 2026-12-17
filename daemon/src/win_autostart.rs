//! Pure helpers for the Windows per-user Run-key autostart. Always compiled so
//! quoting and expected registry data can be unit-tested on Linux; the Win32
//! registry FFI lives in `autostart_windows.rs`.

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "Sawt+";
pub const LAUNCHER_NAME: &str = "sawt-launch.exe";
pub const LAYER_RUN: &str = "run";

/// Full human-readable registry location for the `Sawt+` value.
pub fn registry_path() -> String {
    format!(r"HKCU\{RUN_KEY}\{VALUE_NAME}")
}

/// Quotes one executable path for a Windows `Run` command line value.
/// The path is always wrapped in double quotes; embedded quotes/backslashes
/// follow the standard Windows command-line escaping rules.
pub fn quote_windows_program(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for c in path.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            other => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(other);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// Expected `HKCU\...\Run\Sawt+` command for the current install: launch
/// `sawt-launch.exe autostart` when the GUI-subsystem launcher sits next to
/// the current binary. Returns None when the launcher is missing (there is
/// no hidden-console fallback command; `sawt.exe daemon` would open a console
/// window at login and `autolaunch` is a settings command, not the daemon).
pub fn expected_run_command(launcher: Option<&str>) -> Option<String> {
    launcher.map(|launcher| format!("{} autostart", quote_windows_program(launcher)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expected_registry_data_uses_launcher_or_fallback() {
        assert_eq!(
            registry_path(),
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Sawt+"
        );
        assert_eq!(
            expected_run_command(Some(r"C:\Program Files\Sawt+\sawt-launch.exe")),
            Some(r#""C:\Program Files\Sawt+\sawt-launch.exe" autostart"#.to_string())
        );
        assert_eq!(expected_run_command(None), None);
        assert_eq!(
            quote_windows_program(r"C:\a b\sawt.exe"),
            r#""C:\a b\sawt.exe""#
        );
    }

    #[test]
    fn quoting_handles_quotes_and_trailing_backslashes() {
        assert_eq!(quote_windows_program(r##"a"b"##), r##""a\"b""##);
        assert_eq!(quote_windows_program(r"C:\dir\"), r##""C:\dir\\""##);
        assert_eq!(quote_windows_program(r##"C:\a\"b"##), r##""C:\a\\\"b""##);
    }
}
