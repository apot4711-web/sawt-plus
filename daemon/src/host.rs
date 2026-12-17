//! Host runtime requirements audit: distro/package-manager detection from
//! `/etc/os-release`, actionable install commands, external dependency checks
//! (`adb`, `pactl`/PipeWire/PulseAudio, optional `avahi-browse`, browser) and
//! understandable phone/ADB states. Shared by `sawt doctor`, `sawt adb
//! devices` and the authenticated read-only `GET /api/host` endpoint.

use crate::adb;
use crate::browser;
use crate::json::J;
use crate::proc;
#[cfg(not(windows))]
use std::env;
#[cfg(not(windows))]
use std::fs;
use std::time::Duration;

pub const DOCS_URL: &str =
    "https://github.com/apot4711-web/sawt-plus/blob/main/README.en.md#requirements";

pub use crate::requirements::ANDROID_SDK_TERMS_URL as WINDOWS_ADB_TERMS_URL;
pub use crate::requirements::PLATFORM_TOOLS_DOWNLOAD_URL as WINDOWS_ADB_DOWNLOAD_URL;
pub use crate::requirements::PLATFORM_TOOLS_PAGE_URL as WINDOWS_ADB_PAGE_URL;
pub const WINDOWS_ADB_TERMS_NOTE: &str = "Google Android Platform-Tools (Android SDK terms)";

pub const PHONE_AR_MISSING: &str =
    "أدوات USB (adb) غير موجودة. نزّل Android Platform-Tools من Google أو استخدم Wi-Fi بدونها.";
pub const PHONE_AR_UNAUTHORIZED: &str =
    "الهاتف موصول لكن لم يُصرّح لهذا الحاسوب. افتح الهاتف ووافق على «السماح بتصحيح USB» ثم أعد المحاولة.";
pub const PHONE_AR_OFFLINE: &str =
    "الهاتف غير متصل بـ adb. افصل الكابل وأعد توصيله ثم أعد المحاولة.";
pub const PHONE_AR_USB_DEBUGGING_OFF: &str =
    "يوجد كابل USB لكن تصحيح USB غير مفعّل أو لم يُقبل التصريح. فعّل خيارات المطوّر ← تصحيح USB ووافق على السماح.";
pub const PHONE_AR_NOT_CONNECTED: &str = "لا يوجد هاتف USB موصول. Wi-Fi لا يحتاج أدوات إضافية.";
pub const PHONE_AR_OK_PREFIX: &str = "هاتف USB مصرّح: ";
pub const PHONE_AR_NO_PERMISSIONS: &str =
    "لا توجد صلاحية للوصول إلى الهاتف عبر USB. ثبّت مشغّل USB الرسمي للهاتف أو أعد توصيل الكابل ووافق على السماح بتصحيح USB.";
pub const PHONE_AR_ADB_ERROR_PREFIX: &str = "تعذّر تشغيل adb: ";
pub const PHONE_AR_ADB_ERROR_SUFFIX: &str =
    ". تحقق من تثبيت Android Platform-Tools وتوصيل الهاتف ثم أعد المحاولة.";

pub fn platform_name() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

pub fn windows_adb_hint() -> String {
    format!(
        "download Android Platform-Tools from {WINDOWS_ADB_PAGE_URL} (direct: {WINDOWS_ADB_DOWNLOAD_URL}; {WINDOWS_ADB_TERMS_NOTE}: {WINDOWS_ADB_TERMS_URL}); Wi-Fi works without adb"
    )
}

pub const INSTALL_FEDORA: &str = "sudo dnf install android-tools pulseaudio-utils pipewire";
pub const INSTALL_DEBIAN: &str = "sudo apt install adb pipewire pipewire-pulse pulseaudio-utils";
pub const INSTALL_ARCH: &str = "sudo pacman -S android-tools pipewire pipewire-pulse libpulse";
pub const INSTALL_OPENSUSE: &str =
    "sudo zypper install android-tools pipewire pipewire-pulseaudio pulseaudio-utils";
pub const INSTALL_ALPINE: &str =
    "sudo apk add android-tools-adb pipewire pipewire-pulse pulseaudio-utils";

pub const CLOSING_PAGE_AR: &str = "إغلاق الصفحة لا يوقف لاقط الصوت؛ للإيقاف استخدم زر الإيقاف هنا";
pub const CLOSING_PAGE_EN: &str =
    "Closing the page does not stop the audio capture; use the Stop button here to stop it";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Distro {
    pub id: String,
    pub id_like: String,
    pub pretty_name: String,
    pub family: &'static str,
    pub install_command: String,
}

impl Distro {
    pub fn known(&self) -> bool {
        !self.install_command.is_empty()
    }

    pub fn to_j(&self) -> J {
        J::Obj(vec![
            ("id".to_string(), J::str(&self.id)),
            ("id_like".to_string(), J::str(&self.id_like)),
            ("pretty_name".to_string(), J::str(&self.pretty_name)),
            ("family".to_string(), J::str(self.family)),
            ("known".to_string(), J::Bool(self.known())),
            ("install_command".to_string(), J::str(&self.install_command)),
        ])
    }
}

fn parse_os_release(content: &str) -> (String, String, String) {
    let mut id = String::new();
    let mut id_like = String::new();
    let mut pretty = String::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim_matches('\'');
        match key.trim() {
            "ID" => id = value.to_ascii_lowercase(),
            "ID_LIKE" => id_like = value.to_ascii_lowercase(),
            "PRETTY_NAME" => pretty = value.to_string(),
            _ => {}
        }
    }
    (id, id_like, pretty)
}

fn distro_family(ids: &[&str]) -> (&'static str, &'static str) {
    for id in ids {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        match id {
            "fedora" | "rhel" | "centos" | "rocky" | "almalinux" | "nobara" => {
                return ("fedora", INSTALL_FEDORA)
            }
            "debian" | "ubuntu" | "linuxmint" | "pop" | "kali" | "elementary" | "raspbian" => {
                return ("debian", INSTALL_DEBIAN)
            }
            "arch" | "manjaro" | "endeavouros" | "garuda" | "artix" | "cachyos" => {
                return ("arch", INSTALL_ARCH)
            }
            "opensuse" | "opensuse-leap" | "opensuse-tumbleweed" | "suse" | "sles" | "sled" => {
                return ("opensuse", INSTALL_OPENSUSE)
            }
            "alpine" | "postmarketos" => return ("alpine", INSTALL_ALPINE),
            _ => {}
        }
    }
    ("", "")
}

pub fn distro_from_content(content: &str) -> Distro {
    let (id, id_like, pretty) = parse_os_release(content);
    let mut ids: Vec<&str> = Vec::new();
    if !id.is_empty() {
        ids.push(id.as_str());
    }
    for part in id_like.split_whitespace() {
        ids.push(part);
    }
    let (family, cmd) = distro_family(&ids);
    Distro {
        pretty_name: if pretty.is_empty() {
            id.clone()
        } else {
            pretty
        },
        id,
        id_like,
        family,
        install_command: cmd.to_string(),
    }
}

/// Reads `/etc/os-release` (or `SAWT_OS_RELEASE_PATH` for isolated tests).
pub fn detect_distro() -> Distro {
    #[cfg(windows)]
    {
        Distro {
            id: "windows".to_string(),
            id_like: String::new(),
            pretty_name: "Windows".to_string(),
            family: "windows",
            install_command: String::new(),
        }
    }
    #[cfg(not(windows))]
    {
        let path = env::var("SAWT_OS_RELEASE_PATH")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "/etc/os-release".to_string());
        match fs::read_to_string(&path) {
            Ok(content) => distro_from_content(&content),
            Err(_) => Distro::default(),
        }
    }
}

pub fn install_commands_j() -> J {
    J::Obj(vec![
        ("fedora".to_string(), J::str(INSTALL_FEDORA)),
        ("debian".to_string(), J::str(INSTALL_DEBIAN)),
        ("arch".to_string(), J::str(INSTALL_ARCH)),
        ("opensuse".to_string(), J::str(INSTALL_OPENSUSE)),
        ("alpine".to_string(), J::str(INSTALL_ALPINE)),
    ])
}

pub fn common_commands_text() -> String {
    format!(
        "Fedora: {INSTALL_FEDORA} · Debian/Ubuntu: {INSTALL_DEBIAN} · Arch: {INSTALL_ARCH} · openSUSE: {INSTALL_OPENSUSE} · Alpine: {INSTALL_ALPINE} · docs: {DOCS_URL}"
    )
}

pub fn adb_install_hint(distro: &Distro) -> String {
    if distro.id == "windows" {
        return windows_adb_hint();
    }
    if distro.known() {
        format!("install adb with: {}", distro.install_command)
    } else {
        format!(
            "install adb (Android platform-tools); common commands: {}",
            common_commands_text()
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhoneState {
    pub state: &'static str,
    pub missing: bool,
    pub unauthorized: bool,
    pub usb_interface: bool,
    pub detail: String,
    pub detail_ar: String,
}

pub fn classify_phone(
    adb_available: bool,
    adb_path: &str,
    devices: Result<Vec<adb::Device>, String>,
    usb_present: bool,
    distro: &Distro,
) -> PhoneState {
    if cfg!(windows) {
        classify_phone_windows(adb_available, adb_path, devices, usb_present)
    } else {
        classify_phone_unix(adb_available, adb_path, devices, usb_present, distro)
    }
}

fn classify_phone_unix(
    adb_available: bool,
    adb_path: &str,
    devices: Result<Vec<adb::Device>, String>,
    usb_present: bool,
    distro: &Distro,
) -> PhoneState {
    if !adb_available {
        return PhoneState {
            state: "missing",
            missing: true,
            unauthorized: false,
            usb_interface: usb_present,
            detail: format!(
                "adb not found; USB/ADB needs Android platform-tools. {}. Wi-Fi works without adb.",
                adb_install_hint(distro)
            ),
            detail_ar: String::new(),
        };
    }
    match devices {
        Err(err) => {
            let state = if usb_present {
                "usb_debugging_off"
            } else {
                "error"
            };
            let detail = format!(
                "adb at {adb_path} failed: {err}. Check the USB cable, enable USB debugging on the phone, and accept the authorization prompt on the phone."
            );
            PhoneState {
                state,
                missing: false,
                unauthorized: false,
                usb_interface: usb_present,
                detail,
                detail_ar: String::new(),
            }
        }
        Ok(list) => {
            if list.iter().any(|d| d.state == "device") {
                let names: Vec<String> = list
                    .iter()
                    .filter(|d| d.state == "device")
                    .map(|d| {
                        if d.model.is_empty() {
                            d.serial.clone()
                        } else {
                            format!("{} ({})", d.serial, d.model)
                        }
                    })
                    .collect();
                return PhoneState {
                    state: "ok",
                    missing: false,
                    unauthorized: false,
                    usb_interface: usb_present,
                    detail: format!("authorized USB device(s): {}", names.join(", ")),
                    detail_ar: String::new(),
                };
            }
            if list.iter().any(|d| d.state == "unauthorized") {
                return PhoneState {
                    state: "unauthorized",
                    missing: false,
                    unauthorized: true,
                    usb_interface: usb_present,
                    detail: "Phone is connected but USB debugging is not authorized on this computer yet. Unlock the phone, tap \"Allow USB debugging\" for this computer (check \"Always allow\"), then retry. If the dialog does not appear, unplug/replug the cable or run: adb kill-server && adb devices".to_string(),
                    detail_ar: String::new(),
                };
            }
            if list.iter().any(|d| d.state == "offline") {
                return PhoneState {
                    state: "offline",
                    missing: false,
                    unauthorized: false,
                    usb_interface: usb_present,
                    detail: "Phone is listed as offline by adb. Unplug/replug the USB cable or restart adb: adb kill-server && adb devices".to_string(),
                    detail_ar: String::new(),
                };
            }
            if let Some(d) = list
                .iter()
                .find(|d| d.state.contains("no permissions") || d.state.contains("permission"))
            {
                return PhoneState {
                    state: "no_permissions",
                    missing: false,
                    unauthorized: false,
                    usb_interface: usb_present,
                    detail: format!("adb has no permission to access {}; install Android udev rules (e.g. android-udev / plugdev group) and replug the cable.", d.serial),
                    detail_ar: String::new(),
                };
            }
            if usb_present {
                return PhoneState {
                    state: "usb_debugging_off",
                    missing: false,
                    unauthorized: false,
                    usb_interface: true,
                    detail: "A USB ADB interface is present but adb lists no usable device. Enable USB debugging on the phone, unlock it, and accept the authorization prompt (check \"Always allow\"). If it is already authorized, unplug/replug the cable or run: adb kill-server && adb devices".to_string(),
                    detail_ar: String::new(),
                };
            }
            PhoneState {
                state: "not_connected",
                missing: false,
                unauthorized: false,
                usb_interface: false,
                detail: "No USB/ADB device connected. Plug the phone in with a data cable and enable USB debugging; Wi-Fi needs nothing extra.".to_string(),
                detail_ar: String::new(),
            }
        }
    }
}

/// Windows phone/ADB classification with Arabic user-facing detail and no
/// Linux/udev wording. Kept compiled on all targets for pure unit tests.
pub fn classify_phone_windows(
    adb_available: bool,
    adb_path: &str,
    devices: Result<Vec<adb::Device>, String>,
    usb_present: bool,
) -> PhoneState {
    if !adb_available {
        return PhoneState {
            state: "missing",
            missing: true,
            unauthorized: false,
            usb_interface: usb_present,
            detail: format!(
                "adb not found; USB/ADB needs Android platform-tools. {}",
                windows_adb_hint()
            ),
            detail_ar: PHONE_AR_MISSING.to_string(),
        };
    }
    match devices {
        Err(err) => PhoneState {
            state: "error",
            missing: false,
            unauthorized: false,
            usb_interface: usb_present,
            detail: format!(
                "adb at {adb_path} failed: {err}. Check that Android Platform-Tools are installed and the USB cable is connected, then retry."
            ),
            detail_ar: format!("{PHONE_AR_ADB_ERROR_PREFIX}{err}{PHONE_AR_ADB_ERROR_SUFFIX}"),
        },
        Ok(list) => {
            if list.iter().any(|d| d.state == "device") {
                let names: Vec<String> = list
                    .iter()
                    .filter(|d| d.state == "device")
                    .map(|d| {
                        if d.model.is_empty() {
                            d.serial.clone()
                        } else {
                            format!("{} ({})", d.serial, d.model)
                        }
                    })
                    .collect();
                return PhoneState {
                    state: "ok",
                    missing: false,
                    unauthorized: false,
                    usb_interface: usb_present,
                    detail: format!("authorized USB device(s): {}", names.join(", ")),
                    detail_ar: format!("{PHONE_AR_OK_PREFIX}{}", names.join(", ")),
                };
            }
            if list.iter().any(|d| d.state == "unauthorized") {
                return PhoneState {
                    state: "unauthorized",
                    missing: false,
                    unauthorized: true,
                    usb_interface: usb_present,
                    detail: "Phone is connected but USB debugging is not authorized on this computer yet. Unlock the phone, tap \"Allow USB debugging\" for this computer (check \"Always allow\"), then retry. If the dialog does not appear, unplug/replug the cable or run: adb kill-server && adb devices".to_string(),
                    detail_ar: PHONE_AR_UNAUTHORIZED.to_string(),
                };
            }
            if list.iter().any(|d| d.state == "offline") {
                return PhoneState {
                    state: "offline",
                    missing: false,
                    unauthorized: false,
                    usb_interface: usb_present,
                    detail: "Phone is listed as offline by adb. Unplug/replug the USB cable or restart adb: adb kill-server && adb devices".to_string(),
                    detail_ar: PHONE_AR_OFFLINE.to_string(),
                };
            }
            if list.iter().any(|d| {
                d.state == "no"
                    || d.state.contains("no permissions")
                    || d.state.contains("permission")
            }) {
                return PhoneState {
                    state: "no_permissions",
                    missing: false,
                    unauthorized: false,
                    usb_interface: usb_present,
                    detail: "adb has no permission to access the phone; install the phone vendor's USB driver (or Google USB Driver), accept the USB debugging authorization prompt, and replug the cable.".to_string(),
                    detail_ar: PHONE_AR_NO_PERMISSIONS.to_string(),
                };
            }
            if usb_present {
                return PhoneState {
                    state: "usb_debugging_off",
                    missing: false,
                    unauthorized: false,
                    usb_interface: true,
                    detail: "A USB ADB interface is present but adb lists no usable device. Enable USB debugging on the phone, unlock it, and accept the authorization prompt (check \"Always allow\"). If it is already authorized, unplug/replug the cable or run: adb kill-server && adb devices".to_string(),
                    detail_ar: PHONE_AR_USB_DEBUGGING_OFF.to_string(),
                };
            }
            PhoneState {
                state: "not_connected",
                missing: false,
                unauthorized: false,
                usb_interface: false,
                detail: "No USB/ADB device connected. Plug the phone in with a data cable and enable USB debugging; Wi-Fi needs nothing extra.".to_string(),
                detail_ar: PHONE_AR_NOT_CONNECTED.to_string(),
            }
        }
    }
}

pub fn phone_status(timeout: Duration) -> PhoneState {
    let distro = detect_distro();
    let path = proc::look_path(&proc::adb_program());
    let available = path.is_some();
    let devices = if available {
        adb::Manager::new("").devices(timeout, None)
    } else {
        Ok(Vec::new())
    };
    classify_phone(
        available,
        &path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        devices,
        adb::usb_adb_interface_present(),
        &distro,
    )
}

pub fn phone_state_to_j(phone: &PhoneState, distro: &Distro) -> J {
    let path = proc::look_path(&proc::adb_program())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut fields = vec![
        ("available".to_string(), J::Bool(!phone.missing)),
        ("path".to_string(), J::str(path)),
        ("state".to_string(), J::str(phone.state)),
        ("missing".to_string(), J::Bool(phone.missing)),
        ("unauthorized".to_string(), J::Bool(phone.unauthorized)),
        ("usb_interface".to_string(), J::Bool(phone.usb_interface)),
        ("detail".to_string(), J::str(&phone.detail)),
        ("detail_ar".to_string(), J::str(&phone.detail_ar)),
        (
            "install_command".to_string(),
            J::str(&distro.install_command),
        ),
        (
            "download_url".to_string(),
            J::str(if cfg!(windows) {
                crate::requirements::PLATFORM_TOOLS_DOWNLOAD_URL
            } else {
                ""
            }),
        ),
    ];
    if cfg!(windows) {
        fields.push((
            "docs_url".to_string(),
            J::str(crate::requirements::PLATFORM_TOOLS_PAGE_URL),
        ));
        fields.push((
            "terms_url".to_string(),
            J::str(crate::requirements::ANDROID_SDK_TERMS_URL),
        ));
        fields.push((
            "hints".to_string(),
            J::Arr(vec![
                J::str(windows_adb_hint()),
                J::str("Wi-Fi works without adb; USB/ADB uses Android Platform-Tools from Google under the Android SDK terms."),
            ]),
        ));
    }
    J::Obj(fields)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioHost {
    pub pactl: bool,
    pub server_ok: bool,
    pub server_kind: String,
    pub detail: String,
    pub available: bool,
    pub matched: String,
    pub state: String,
    pub detail_ar: String,
}

#[cfg(windows)]
pub fn audio_host() -> AudioHost {
    use crate::audio::{self, DEFAULT_DEVICE_MATCH};
    let mut host = AudioHost {
        server_kind: "wasapi".to_string(),
        ..Default::default()
    };
    let page = crate::requirements::VBCABLE_PAGE_URL;
    match audio::list_devices() {
        Err(err) => {
            host.state = "missing".to_string();
            host.detail = format!(
                "WASAPI enumeration failed: {err}; install VB-CABLE from {page} and reboot (VB-CABLE is donationware from VB-Audio; Sawt+ is not affiliated with VB-Audio)"
            );
            host.detail_ar = format!(
                "تعذّر قراءة أجهزة الصوت عبر WASAPI؛ ثبّت كابل VB-CABLE من {page} وأعد تشغيل الجهاز"
            );
        }
        Ok(devices) => {
            let configured = crate::config::load()
                .map(|c| c.audio.device_match)
                .unwrap_or_default();
            let configured = configured.trim();
            let pattern = if configured.is_empty() {
                DEFAULT_DEVICE_MATCH
            } else {
                configured
            };
            let (matched, found) = audio::match_device(&devices, pattern);
            if found && matched.active {
                let display = matched.display_name();
                host.available = true;
                host.state = "active".to_string();
                host.matched = display.clone();
                host.detail = format!(
                    "WASAPI ready: VB-CABLE endpoint \"{display}\" (CABLE Input); VB-CABLE is donationware from VB-Audio; Sawt+ is not affiliated with VB-Audio"
                );
                host.detail_ar = format!("كابل VB-CABLE جاهز عبر WASAPI: \"{display}\"");
            } else if found {
                let display = matched.display_name();
                host.state = "inactive".to_string();
                host.matched = display.clone();
                host.detail = format!(
                    "audio device \"{display}\" is {}; enable it in the Windows sound settings",
                    matched.state
                );
                host.detail_ar = format!(
                    "جهاز الصوت \"{display}\" من كابل VB-CABLE حالته {}؛ فعّله من إعدادات الصوت في ويندوز",
                    matched.state
                );
            } else {
                host.state = "missing".to_string();
                host.detail = format!(
                    "VB-CABLE not found: no playback device matches {pattern:?}; install VB-CABLE from {page} and reboot the computer (found: {}); VB-CABLE is donationware from VB-Audio; Sawt+ is not affiliated with VB-Audio",
                    audio::device_names(&devices)
                );
                host.detail_ar = format!(
                    "لم يتم العثور على CABLE Input من كابل VB-CABLE؛ ثبّت VB-CABLE من {page} وأعد تشغيل الجهاز"
                );
            }
        }
    }
    host
}

#[cfg(not(windows))]
pub fn audio_host() -> AudioHost {
    let Some(pactl) = proc::look_path("pactl") else {
        let distro = detect_distro();
        let hint = if distro.known() {
            format!("install with: {}", distro.install_command)
        } else {
            format!("common commands: {}", common_commands_text())
        };
        return AudioHost {
            pactl: false,
            server_ok: false,
            server_kind: String::new(),
            detail: format!(
                "pactl not found; virtual microphone needs PipeWire or PulseAudio with pulseaudio-utils ({hint})"
            ),
            ..Default::default()
        };
    };
    let _ = pactl;
    match proc::run_command("pactl", &["info".to_string()], Duration::from_secs(3), None) {
        Ok(out) if out.success => {
            let text = out.stdout_string();
            let mut kind = "pulseaudio".to_string();
            if text.to_lowercase().contains("pipewire") {
                kind = "pipewire".to_string();
            }
            AudioHost {
                pactl: true,
                server_ok: true,
                server_kind: kind.clone(),
                detail: format!("{kind} audio server reachable via pactl"),
                ..Default::default()
            }
        }
        Ok(out) => AudioHost {
            pactl: true,
            server_ok: false,
            server_kind: String::new(),
            detail: format!(
                "pactl found but PulseAudio/PipeWire is not reachable: {}",
                proc::failure_message(&out)
            ),
            ..Default::default()
        },
        Err(err) => AudioHost {
            pactl: true,
            server_ok: false,
            server_kind: String::new(),
            detail: format!("pactl could not run: {err}"),
            ..Default::default()
        },
    }
}

pub struct HostReport {
    pub distro: Distro,
    pub phone: PhoneState,
    pub audio: AudioHost,
    pub browser_path: Option<String>,
    pub avahi_browse: Option<String>,
    pub requirements: Option<crate::requirements::RequirementsReport>,
}

impl HostReport {
    pub fn collect() -> Self {
        let distro = detect_distro();
        let phone = phone_status(Duration::from_secs(3));
        let audio = audio_host();
        let browser_path = browser::first_browser();
        let avahi_browse = if cfg!(windows) {
            None
        } else {
            proc::look_path("avahi-browse").map(|p| p.to_string_lossy().into_owned())
        };
        #[cfg(windows)]
        let requirements = {
            let device_match = crate::config::load()
                .map(|c| c.audio.device_match)
                .unwrap_or_default();
            Some(crate::requirements::requirements_report(&device_match))
        };
        #[cfg(not(windows))]
        let requirements = None;
        Self {
            distro,
            phone,
            audio,
            browser_path,
            avahi_browse,
            requirements,
        }
    }

    pub fn to_j(&self) -> J {
        let browser_detail = if cfg!(windows) {
            match &self.browser_path {
                Some(_) => "Windows shell (ShellExecuteW) is available".to_string(),
                None => {
                    "Windows shell (ShellExecuteW) unavailable; $BROWSER is invalid (sawt web prints the URL)"
                        .to_string()
                }
            }
        } else {
            match &self.browser_path {
                Some(p) => format!("browser opener available: {p}"),
                None => "no browser opener found; install xdg-utils or set $BROWSER (sawt web prints the URL)".to_string(),
            }
        };
        let discovery_detail = if cfg!(windows) {
            "mDNS multicast + local /24 scan; avahi-browse is not used on Windows; if discovery is blocked by the network/firewall use sawt pair IP:8765 CODE".to_string()
        } else {
            match &self.avahi_browse {
                Some(p) => format!("avahi-browse available at {p} (optional mDNS discovery fallback)"),
                None => "avahi-browse not found (optional; mDNS discovery falls back to the active local network probe; install avahi-utils/bind-tools if needed)".to_string(),
            }
        };
        J::Obj(vec![
            ("platform".to_string(), J::str(platform_name())),
            ("os".to_string(), J::str(platform_name())),
            ("distro".to_string(), self.distro.to_j()),
            (
                "install_command".to_string(),
                J::str(&self.distro.install_command),
            ),
            ("install_commands".to_string(), install_commands_j()),
            ("docs_url".to_string(), J::str(DOCS_URL)),
            (
                "adb".to_string(),
                phone_state_to_j(&self.phone, &self.distro),
            ),
            (
                "audio".to_string(),
                if cfg!(windows) {
                    J::Obj(vec![
                        ("kind".to_string(), J::str(&self.audio.server_kind)),
                        ("available".to_string(), J::Bool(self.audio.available)),
                        ("matched".to_string(), J::str(&self.audio.matched)),
                        ("state".to_string(), J::str(&self.audio.state)),
                        ("detail".to_string(), J::str(&self.audio.detail)),
                        ("detail_ar".to_string(), J::str(&self.audio.detail_ar)),
                    ])
                } else {
                    J::Obj(vec![
                        ("pactl".to_string(), J::Bool(self.audio.pactl)),
                        ("server_ok".to_string(), J::Bool(self.audio.server_ok)),
                        ("kind".to_string(), J::str(&self.audio.server_kind)),
                        ("detail".to_string(), J::str(&self.audio.detail)),
                    ])
                },
            ),
            (
                "browser".to_string(),
                J::Obj(vec![
                    (
                        "available".to_string(),
                        J::Bool(self.browser_path.is_some()),
                    ),
                    (
                        "path".to_string(),
                        J::str(self.browser_path.as_deref().unwrap_or("")),
                    ),
                    ("detail".to_string(), J::str(browser_detail)),
                ]),
            ),
            (
                "discovery".to_string(),
                J::Obj(vec![
                    ("optional".to_string(), J::Bool(true)),
                    (
                        "avahi_browse".to_string(),
                        J::Bool(self.avahi_browse.is_some()),
                    ),
                    (
                        "path".to_string(),
                        J::str(self.avahi_browse.as_deref().unwrap_or("")),
                    ),
                    ("detail".to_string(), J::str(discovery_detail)),
                ]),
            ),
            (
                "closing_page_note".to_string(),
                J::Obj(vec![
                    ("ar".to_string(), J::str(CLOSING_PAGE_AR)),
                    ("en".to_string(), J::str(CLOSING_PAGE_EN)),
                ]),
            ),
            (
                "requirements".to_string(),
                match &self.requirements {
                    Some(req) => req.to_j(),
                    None => J::Null,
                },
            ),
        ])
    }

    pub fn to_json(&self) -> String {
        self.to_j().compact()
    }
}

pub fn host_json() -> String {
    HostReport::collect().to_json()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distro_mapping_known_and_unknown() {
        let cases = [
            (
                "ID=fedora\nPRETTY_NAME=\"Fedora Linux 45\"\n",
                "fedora",
                INSTALL_FEDORA,
            ),
            ("ID=ubuntu\nID_LIKE=debian\n", "debian", INSTALL_DEBIAN),
            ("ID=debian\n", "debian", INSTALL_DEBIAN),
            ("ID=arch\n", "arch", INSTALL_ARCH),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
                "opensuse",
                INSTALL_OPENSUSE,
            ),
            ("ID=alpine\n", "alpine", INSTALL_ALPINE),
            ("ID=gentoo\n", "", ""),
            ("", "", ""),
        ];
        for (content, want_family, want_cmd) in cases {
            let d = distro_from_content(content);
            assert_eq!(d.family, want_family, "content {content}");
            assert_eq!(d.install_command, want_cmd, "content {content}");
            assert_eq!(d.known(), !want_cmd.is_empty());
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn phone_states_are_understandable() {
        let d = distro_from_content("ID=fedora\n");
        let p = classify_phone(false, "", Ok(vec![]), false, &d);
        assert_eq!(p.state, "missing");
        assert!(p.missing && !p.unauthorized);
        assert!(p.detail.contains(INSTALL_FEDORA));

        let unauthorized = adb::parse_devices_output(
            "List of devices attached\nSER123\tunauthorized usb:1-1 transport_id:1\n",
        );
        let p = classify_phone(true, "/usr/bin/adb", Ok(unauthorized), true, &d);
        assert_eq!(p.state, "unauthorized");
        assert!(p.unauthorized && !p.missing);
        assert!(p.detail.contains("Always allow"));

        let off = classify_phone(true, "/usr/bin/adb", Ok(vec![]), true, &d);
        assert_eq!(off.state, "usb_debugging_off");
        assert!(off.detail.contains("USB debugging"));

        let none = classify_phone(true, "/usr/bin/adb", Ok(vec![]), false, &d);
        assert_eq!(none.state, "not_connected");

        let okdev = adb::parse_devices_output(
            "List of devices attached\nSER123\tdevice usb:1-1 model:Pixel_8 transport_id:1\n",
        );
        let ok = classify_phone(true, "/usr/bin/adb", Ok(okdev), true, &d);
        assert_eq!(ok.state, "ok");
        assert!(ok.detail.contains("Pixel_8"));

        let err = classify_phone(true, "/usr/bin/adb", Err("boom".into()), true, &d);
        assert_eq!(err.state, "usb_debugging_off");
    }

    #[test]
    fn unknown_distro_gives_common_commands_and_docs() {
        let d = distro_from_content("ID=gentoo\n");
        let hint = adb_install_hint(&d);
        assert!(hint.contains("dnf install"));
        assert!(hint.contains("apt install"));
        assert!(hint.contains("pacman -S"));
        assert!(hint.contains("zypper install"));
        assert!(hint.contains("apk add"));
        assert!(hint.contains(DOCS_URL));
    }

    #[test]
    fn windows_adb_hint_has_official_urls_and_wifi_note() {
        let hint = windows_adb_hint();
        assert!(hint.contains(WINDOWS_ADB_PAGE_URL));
        assert!(hint.contains(WINDOWS_ADB_DOWNLOAD_URL));
        assert!(hint.contains("Wi-Fi works without adb"));
        let win = Distro {
            id: "windows".to_string(),
            pretty_name: "Windows".to_string(),
            family: "windows",
            ..Default::default()
        };
        assert_eq!(adb_install_hint(&win), hint);
        assert_eq!(
            platform_name(),
            if cfg!(windows) { "windows" } else { "linux" }
        );
    }

    fn assert_arabic_digits_are_ascii(s: &str) {
        for c in s.chars() {
            if c.is_numeric() {
                assert!(
                    c.is_ascii_digit(),
                    "non-ASCII digit {c:?} (U+{:04X}) in {s:?}",
                    c as u32
                );
            }
        }
        for c in s.chars() {
            assert!(
                !('\u{0660}'..='\u{0669}').contains(&c) && !('\u{06F0}'..='\u{06F9}').contains(&c),
                "Arabic-Indic digit {c:?} in {s:?}"
            );
        }
    }

    #[test]
    fn windows_phone_states_have_arabic_details_without_linux_terms() {
        let unauth = adb::parse_devices_output(
            "List of devices attached\nSER123\tunauthorized usb:1-1 transport_id:1\n",
        );
        let offline = adb::parse_devices_output(
            "List of devices attached\nSER123\toffline usb:1-1 transport_id:1\n",
        );
        let noperm = adb::parse_devices_output(
            "List of devices attached\nSER123\tno permissions (user in plugdev group; are your udev rules wrong?); see [http://developer.android.com/tools/device.html] usb:1-1 transport_id:1\n",
        );
        let okdev = adb::parse_devices_output(
            "List of devices attached\nSER123\tdevice usb:1-1 model:Pixel_8 transport_id:1\n",
        );
        let cases: [(&str, PhoneState); 8] = [
            (
                "missing",
                classify_phone_windows(false, "", Ok(vec![]), false),
            ),
            (
                "error",
                classify_phone_windows(true, r"C:\adb.exe", Err("boom".into()), false),
            ),
            (
                "ok",
                classify_phone_windows(true, r"C:\adb.exe", Ok(okdev.clone()), false),
            ),
            (
                "unauthorized",
                classify_phone_windows(true, r"C:\adb.exe", Ok(unauth.clone()), false),
            ),
            (
                "offline",
                classify_phone_windows(true, r"C:\adb.exe", Ok(offline.clone()), false),
            ),
            (
                "no_permissions",
                classify_phone_windows(true, r"C:\adb.exe", Ok(noperm), false),
            ),
            (
                "usb_debugging_off",
                classify_phone_windows(true, r"C:\adb.exe", Ok(vec![]), true),
            ),
            (
                "not_connected",
                classify_phone_windows(true, r"C:\adb.exe", Ok(vec![]), false),
            ),
        ];
        for (want, p) in cases {
            assert_eq!(p.state, want, "detail={}", p.detail);
            assert!(!p.detail_ar.is_empty(), "missing Arabic detail for {want}");
            assert_arabic_digits_are_ascii(&p.detail_ar);
            for text in [&p.detail, &p.detail_ar] {
                let lower = text.to_lowercase();
                assert!(!lower.contains("udev"), "udev mentioned in {text}");
                assert!(!lower.contains("linux"), "Linux mentioned in {text}");
            }
        }
        let missing = classify_phone_windows(false, "", Ok(vec![]), false);
        assert_eq!(missing.detail_ar, PHONE_AR_MISSING);
        let unauthorized = classify_phone_windows(true, "adb", Ok(unauth.clone()), false);
        assert_eq!(unauthorized.detail_ar, PHONE_AR_UNAUTHORIZED);
        let offline = classify_phone_windows(true, "adb", Ok(offline), false);
        assert_eq!(offline.detail_ar, PHONE_AR_OFFLINE);
        let ok = classify_phone_windows(true, "adb", Ok(okdev), false);
        assert!(ok.detail_ar.starts_with(PHONE_AR_OK_PREFIX));
        assert!(ok.detail_ar.contains("Pixel_8"));
        assert_eq!(
            classify_phone_windows(true, "adb", Ok(unauth), true).detail,
            "Phone is connected but USB debugging is not authorized on this computer yet. Unlock the phone, tap \"Allow USB debugging\" for this computer (check \"Always allow\"), then retry. If the dialog does not appear, unplug/replug the cable or run: adb kill-server && adb devices"
        );
        for s in [
            PHONE_AR_MISSING,
            PHONE_AR_UNAUTHORIZED,
            PHONE_AR_OFFLINE,
            PHONE_AR_USB_DEBUGGING_OFF,
            PHONE_AR_NOT_CONNECTED,
            PHONE_AR_OK_PREFIX,
            PHONE_AR_NO_PERMISSIONS,
            PHONE_AR_ADB_ERROR_PREFIX,
            PHONE_AR_ADB_ERROR_SUFFIX,
        ] {
            assert_arabic_digits_are_ascii(s);
        }
    }
}
