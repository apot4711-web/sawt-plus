//! Host runtime requirements audit: distro/package-manager detection from
//! `/etc/os-release`, actionable install commands, external dependency checks
//! (`adb`, `pactl`/PipeWire/PulseAudio, optional `avahi-browse`, browser) and
//! understandable phone/ADB states. Shared by `sawt doctor`, `sawt adb
//! devices` and the authenticated read-only `GET /api/host` endpoint.

use crate::adb;
use crate::browser;
use crate::json::J;
use crate::proc;
use std::env;
use std::fs;
use std::time::Duration;

pub const DOCS_URL: &str =
    "https://github.com/apot4711-web/sawt-plus/blob/main/README.en.md#requirements";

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
    let path = env::var("SAWT_OS_RELEASE_PATH")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "/etc/os-release".to_string());
    match fs::read_to_string(&path) {
        Ok(content) => distro_from_content(&content),
        Err(_) => Distro::default(),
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
}

pub fn classify_phone(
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
                };
            }
            if list.iter().any(|d| d.state == "unauthorized") {
                return PhoneState {
                    state: "unauthorized",
                    missing: false,
                    unauthorized: true,
                    usb_interface: usb_present,
                    detail: "Phone is connected but USB debugging is not authorized on this computer yet. Unlock the phone, tap \"Allow USB debugging\" for this computer (check \"Always allow\"), then retry. If the dialog does not appear, unplug/replug the cable or run: adb kill-server && adb devices".to_string(),
                };
            }
            if list.iter().any(|d| d.state == "offline") {
                return PhoneState {
                    state: "offline",
                    missing: false,
                    unauthorized: false,
                    usb_interface: usb_present,
                    detail: "Phone is listed as offline by adb. Unplug/replug the USB cable or restart adb: adb kill-server && adb devices".to_string(),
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
                };
            }
            if usb_present {
                return PhoneState {
                    state: "usb_debugging_off",
                    missing: false,
                    unauthorized: false,
                    usb_interface: true,
                    detail: "A USB ADB interface is present but adb lists no usable device. Enable USB debugging on the phone, unlock it, and accept the authorization prompt (check \"Always allow\"). If it is already authorized, unplug/replug the cable or run: adb kill-server && adb devices".to_string(),
                };
            }
            PhoneState {
                state: "not_connected",
                missing: false,
                unauthorized: false,
                usb_interface: false,
                detail: "No USB/ADB device connected. Plug the phone in with a data cable and enable USB debugging; Wi-Fi needs nothing extra.".to_string(),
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
    J::Obj(vec![
        ("available".to_string(), J::Bool(!phone.missing)),
        ("path".to_string(), J::str(path)),
        ("state".to_string(), J::str(phone.state)),
        ("missing".to_string(), J::Bool(phone.missing)),
        ("unauthorized".to_string(), J::Bool(phone.unauthorized)),
        ("usb_interface".to_string(), J::Bool(phone.usb_interface)),
        ("detail".to_string(), J::str(&phone.detail)),
        (
            "install_command".to_string(),
            J::str(&distro.install_command),
        ),
    ])
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioHost {
    pub pactl: bool,
    pub server_ok: bool,
    pub server_kind: String,
    pub detail: String,
}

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
        },
        Err(err) => AudioHost {
            pactl: true,
            server_ok: false,
            server_kind: String::new(),
            detail: format!("pactl could not run: {err}"),
        },
    }
}

pub struct HostReport {
    pub distro: Distro,
    pub phone: PhoneState,
    pub audio: AudioHost,
    pub browser_path: Option<String>,
    pub avahi_browse: Option<String>,
}

impl HostReport {
    pub fn collect() -> Self {
        let distro = detect_distro();
        let phone = phone_status(Duration::from_secs(3));
        let audio = audio_host();
        let browser_path = browser::first_browser();
        let avahi_browse =
            proc::look_path("avahi-browse").map(|p| p.to_string_lossy().into_owned());
        Self {
            distro,
            phone,
            audio,
            browser_path,
            avahi_browse,
        }
    }

    pub fn to_j(&self) -> J {
        let browser_detail = match &self.browser_path {
            Some(p) => format!("browser opener available: {p}"),
            None => "no browser opener found; install xdg-utils or set $BROWSER (sawt web prints the URL)".to_string(),
        };
        let discovery_detail = match &self.avahi_browse {
            Some(p) => format!("avahi-browse available at {p} (optional mDNS discovery fallback)"),
            None => "avahi-browse not found (optional; mDNS discovery falls back to the active local network probe; install avahi-utils/bind-tools if needed)".to_string(),
        };
        J::Obj(vec![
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
                J::Obj(vec![
                    ("pactl".to_string(), J::Bool(self.audio.pactl)),
                    ("server_ok".to_string(), J::Bool(self.audio.server_ok)),
                    ("kind".to_string(), J::str(&self.audio.server_kind)),
                    ("detail".to_string(), J::str(&self.audio.detail)),
                ]),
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
}
