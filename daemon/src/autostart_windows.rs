//! Windows per-user autostart (opt-in, off by default): one `REG_SZ` value
//! named `Sawt+` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//! Never touches HKLM, Task Scheduler, or the Startup folder.
//! No browser is opened at login: the value launches `sawt-launch.exe autostart`.

use crate::win_autostart;
use std::env;
use std::ffi::c_void;
use std::path::PathBuf;

pub const LAYER_SYSTEMD: &str = "systemd";
pub const LAYER_OPENRC: &str = "openrc";
pub const LAYER_DINIT: &str = "dinit";
pub const LAYER_XDG: &str = "xdg";
pub const LAYER_NONE: &str = "none";
pub const LAYER_RUN: &str = win_autostart::LAYER_RUN;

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

type Hkey = *mut c_void;

const HKEY_CURRENT_USER: Hkey = 0x8000_0001usize as Hkey;
const KEY_READ: u32 = 0x0002_0019;
const KEY_SET_VALUE: u32 = 0x0000_0002;
const REG_SZ: u32 = 1;
const ERROR_SUCCESS: i32 = 0;
const ERROR_FILE_NOT_FOUND: i32 = 2;

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        hkey: Hkey,
        subkey: *const u16,
        options: u32,
        sam_desired: u32,
        result: *mut Hkey,
    ) -> i32;
    fn RegQueryValueExW(
        hkey: Hkey,
        value_name: *const u16,
        reserved: *mut u32,
        value_type: *mut u32,
        data: *mut u8,
        data_size: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hkey: Hkey,
        value_name: *const u16,
        reserved: u32,
        value_type: u32,
        data: *const u8,
        data_size: u32,
    ) -> i32;
    fn RegDeleteValueW(hkey: Hkey, value_name: *const u16) -> i32;
    fn RegCreateKeyExW(
        hkey: Hkey,
        subkey: *const u16,
        reserved: u32,
        class: *mut u16,
        options: u32,
        sam_desired: u32,
        security: *mut c_void,
        result: *mut Hkey,
        disposition: *mut u32,
    ) -> i32;
    fn RegCloseKey(hkey: Hkey) -> i32;
}

struct RegKey(Hkey);

impl Drop for RegKey {
    fn drop(&mut self) {
        // Safe: handle was opened by RegOpenKeyExW and is closed once.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn win_error(op: &str, code: i32) -> String {
    let ioerr = std::io::Error::from_raw_os_error(code);
    format!("{op} failed: {ioerr} (Win32 error {code})")
}

fn to_wide(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn open_run_key(access: u32) -> Result<Option<RegKey>, String> {
    let subkey = to_wide(win_autostart::RUN_KEY);
    let mut handle: Hkey = std::ptr::null_mut();
    // Safe: pointers reference live buffers; handle is only used on success.
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, access, &mut handle) };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        return Err(win_error("RegOpenKeyExW", rc));
    }
    Ok(Some(RegKey(handle)))
}

fn query_run_value(key: &RegKey) -> Result<Option<String>, String> {
    let name = to_wide(win_autostart::VALUE_NAME);
    let mut value_type: u32 = 0;
    let mut size: u32 = 0;
    // Safe: first call asks for the required byte size; null data pointer is allowed.
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut value_type,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        return Err(win_error("RegQueryValueExW", rc));
    }
    if value_type != REG_SZ {
        return Err(format!(
            "registry value {} is not REG_SZ (type {value_type})",
            win_autostart::VALUE_NAME
        ));
    }
    let mut buf: Vec<u16> = vec![0; (size as usize + 1) / 2 + 1];
    let mut bytes = (buf.len() * 2) as u32;
    // Safe: buffer is sized from the previous query and NUL padded.
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut value_type,
            buf.as_mut_ptr() as *mut u8,
            &mut bytes,
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(win_error("RegQueryValueExW", rc));
    }
    let len = buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or((bytes as usize / 2).min(buf.len()));
    Ok(Some(String::from_utf16_lossy(&buf[..len])))
}

fn current_binary() -> Result<PathBuf, String> {
    let exe = env::current_exe().map_err(|e| format!("locate current executable: {e}"))?;
    if exe.is_absolute() {
        Ok(exe)
    } else {
        Ok(env::current_dir()
            .map_err(|e| format!("locate current directory: {e}"))?
            .join(exe))
    }
}

fn launcher_for(exe: &std::path::Path) -> Option<PathBuf> {
    exe.parent()
        .map(|dir| dir.join(win_autostart::LAUNCHER_NAME))
        .filter(|path| path.is_file())
}

fn expected_command_for(exe: &std::path::Path) -> Option<String> {
    let launcher = launcher_for(exe)?;
    win_autostart::expected_run_command(Some(&launcher.to_string_lossy()))
}

pub fn status() -> Result<State, String> {
    let exe = current_binary()?;
    let expected = expected_command_for(&exe);
    let stored = match open_run_key(KEY_READ)? {
        Some(key) => query_run_value(&key)?,
        None => None,
    };
    let enabled = stored.is_some();
    let up_to_date = match (&stored, &expected) {
        (Some(value), Some(want)) => value.to_lowercase() == want.to_lowercase(),
        (None, _) => true,
        (Some(_), None) => false,
    };
    let path = win_autostart::registry_path();
    let layer = LayerState {
        layer: LAYER_RUN,
        path: path.clone(),
        enabled,
        up_to_date,
        current: true,
    };
    Ok(State {
        enabled,
        layer: LAYER_RUN,
        detected: LAYER_RUN,
        reason: match &expected {
            Some(_) => "per-user HKCU Run registry value (opt-in)".to_string(),
            None => "sawt-launch.exe is missing next to sawt.exe".to_string(),
        },
        path,
        exec: expected.unwrap_or_default(),
        up_to_date,
        manual: String::new(),
        layers: vec![layer],
    })
}

pub fn enable() -> Result<State, String> {
    let exe = current_binary()?;
    let expected = expected_command_for(&exe).ok_or_else(|| {
        format!(
            "sawt-launch.exe was not found next to {}; keep sawt-launch.exe beside sawt.exe (installer/portable package) before enabling autostart",
            exe.display()
        )
    })?;
    let key = match open_run_key(KEY_SET_VALUE)? {
        Some(key) => key,
        None => {
            let subkey = to_wide(win_autostart::RUN_KEY);
            let mut handle: Hkey = std::ptr::null_mut();
            // Safe: subkey is a live NUL-terminated buffer; HKCU Run always
            // exists on Windows, but create it defensively without admin.
            let rc = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    KEY_SET_VALUE,
                    std::ptr::null_mut(),
                    &mut handle,
                    std::ptr::null_mut(),
                )
            };
            if rc != ERROR_SUCCESS {
                return Err(win_error("RegCreateKeyExW", rc));
            }
            RegKey(handle)
        }
    };
    let name = to_wide(win_autostart::VALUE_NAME);
    let data: Vec<u16> = expected.encode_utf16().chain(std::iter::once(0)).collect();
    // Safe: name and data are live NUL-terminated buffers; data_size is in bytes.
    let rc = unsafe {
        RegSetValueExW(
            key.0,
            name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr() as *const u8,
            (data.len() * 2) as u32,
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(win_error("RegSetValueExW", rc));
    }
    drop(key);
    status()
}

pub fn disable() -> Result<(), String> {
    let Some(key) = open_run_key(KEY_SET_VALUE)? else {
        return Ok(());
    };
    let name = to_wide(win_autostart::VALUE_NAME);
    // Safe: name is a live NUL-terminated buffer; handle is valid.
    let rc = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
    if rc != ERROR_SUCCESS && rc != ERROR_FILE_NOT_FOUND {
        return Err(win_error("RegDeleteValueW", rc));
    }
    Ok(())
}
