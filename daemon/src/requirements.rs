//! Windows host requirements detection shared by `GET /api/host`, `sawt
//! doctor` and the setup helper. Pure message/JSON builders are compiled and
//! unit-tested on all targets; actual probes are Windows-only (Linux returns
//! `None` / not applicable).

use crate::json::J;

pub const PLATFORM_TOOLS_PAGE_URL: &str =
    "https://developer.android.com/tools/releases/platform-tools";
pub const PLATFORM_TOOLS_DOWNLOAD_URL: &str =
    "https://dl.google.com/android/repository/platform-tools-latest-windows.zip";
pub const ANDROID_SDK_TERMS_URL: &str = "https://developer.android.com/studio/terms";
pub const VBCABLE_PAGE_URL: &str = "https://vb-audio.com/Cable/";
pub const VBCABLE_DONATION_URL: &str = "https://shop.vb-audio.com/en/win-apps/11-vb-cable.html";
pub const VB_AUDIO_ORIGIN_URL: &str = "https://www.vb-audio.com";
pub const PHONE_PORT: u16 = 8765;

pub const PLATFORM_TOOLS_FILES: [&str; 3] = ["adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll"];
pub const VBCABLE_DRIVER_FILES: [&str; 3] = [
    "vbaudio_cable64_win10.sys",
    "vbaudio_cable64_win7.sys",
    "vbaudio_cable64_vista.sys",
];

pub const PT_AR_MISSING: &str =
    "أدوات USB (adb) غير موجودة. نزّل Android Platform-Tools من Google لاستخدام الكابل، أو استخدم Wi-Fi بدونها.";
pub const PT_AR_PRESENT: &str = "أدوات USB (adb) موجودة.";

const VBCABLE_NOTE_EN: &str =
    "VB-CABLE is donationware from VB-Audio; Sawt+ is not affiliated with VB-Audio.";
const VBCABLE_NOTE_AR: &str = "VB-CABLE برنامج تبرّعات من VB-Audio؛ صوت+ غير تابع لـ VB-Audio.";

pub const VBCABLE_AR_MISSING: &str =
    "لم يُعثر على VB-CABLE. لن يظهر لاقط صوت افتراضي (CABLE Output) حتى تثبّت VB-CABLE من VB-Audio وتعيد التشغيل.";
pub const VBCABLE_AR_INACTIVE: &str =
    "VB-CABLE مثبت لكن جهاز CABLE Input غير مفعّل؛ فعّله من إعدادات الصوت في ويندوز.";
pub const VBCABLE_AR_ACTIVE: &str = "VB-CABLE جاهز (CABLE Input ← CABLE Output).";
pub const VBCABLE_AR_DRIVER: &str = "VB-CABLE مثبت ويحتاج إعادة تشغيل ويندوز ليظهر CABLE Input.";

pub const FIREWALL_AR_BLOCKED: &str = "قد يمنع جدار حماية ويندوز اتصال الهاتف عبر Wi-Fi. اسمح لـ«صوت+» أو للمنفذ 8765 (TCP) يدويًا من إعدادات جدار الحماية؛ لا يعدّل صوت+ قواعد الجدار تلقائيًا. يمكنك أيضًا استخدام sawt.exe pair IP:8765 CODE.";
pub const FIREWALL_AR_ALLOWED: &str =
    "جدار حماية ويندوز مفعّل وتوجد قاعدة تسمح لـ«صوت+» أو للمنفذ 8765 (TCP).";
pub const FIREWALL_AR_DISABLED: &str =
    "جدار حماية ويندوز غير مفعّل؛ لا حاجة لقاعدة إضافية. يمكنك أيضًا استخدام sawt.exe pair IP:8765 CODE.";
pub const FIREWALL_AR_UNSUPPORTED: &str =
    "تعذّر قراءة حالة جدار حماية ويندوز. إن لم يتصل الهاتف عبر Wi-Fi فاسمح لـ«صوت+» أو للمنفذ 8765 (TCP) يدويًا من إعدادات جدار الحماية؛ لا يعدّل صوت+ قواعد الجدار تلقائيًا. يمكنك أيضًا استخدام sawt.exe pair IP:8765 CODE.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformToolsReq {
    pub present: bool,
    pub path: String,
    pub method: String,
    pub app_dir_complete: bool,
    pub detail_en: String,
    pub detail_ar: String,
}

impl PlatformToolsReq {
    pub fn to_j(&self) -> J {
        J::Obj(vec![
            ("present".to_string(), J::Bool(self.present)),
            ("path".to_string(), J::str(&self.path)),
            ("method".to_string(), J::str(&self.method)),
            (
                "app_dir_complete".to_string(),
                J::Bool(self.app_dir_complete),
            ),
            ("page_url".to_string(), J::str(PLATFORM_TOOLS_PAGE_URL)),
            (
                "download_url".to_string(),
                J::str(PLATFORM_TOOLS_DOWNLOAD_URL),
            ),
            ("terms_url".to_string(), J::str(ANDROID_SDK_TERMS_URL)),
            ("detail_en".to_string(), J::str(&self.detail_en)),
            ("detail_ar".to_string(), J::str(&self.detail_ar)),
        ])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VbCableReq {
    pub present: bool,
    pub active: bool,
    pub state: String,
    pub detail_en: String,
    pub detail_ar: String,
}

impl VbCableReq {
    pub fn to_j(&self) -> J {
        J::Obj(vec![
            ("present".to_string(), J::Bool(self.present)),
            ("active".to_string(), J::Bool(self.active)),
            ("state".to_string(), J::str(&self.state)),
            ("page_url".to_string(), J::str(VBCABLE_PAGE_URL)),
            ("donation_url".to_string(), J::str(VBCABLE_DONATION_URL)),
            ("origin_url".to_string(), J::str(VB_AUDIO_ORIGIN_URL)),
            ("detail_en".to_string(), J::str(&self.detail_en)),
            ("detail_ar".to_string(), J::str(&self.detail_ar)),
        ])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirewallReq {
    pub supported: bool,
    pub enabled: bool,
    pub allowed: Option<bool>,
    pub needs_attention: bool,
    pub port: u16,
    pub detail_en: String,
    pub detail_ar: String,
}

impl FirewallReq {
    pub fn to_j(&self) -> J {
        J::Obj(vec![
            ("supported".to_string(), J::Bool(self.supported)),
            ("enabled".to_string(), J::Bool(self.enabled)),
            (
                "allowed".to_string(),
                match self.allowed {
                    Some(true) => J::Bool(true),
                    Some(false) => J::Bool(false),
                    None => J::Null,
                },
            ),
            ("needs_attention".to_string(), J::Bool(self.needs_attention)),
            ("port".to_string(), J::Int(self.port as i64)),
            ("detail_en".to_string(), J::str(&self.detail_en)),
            ("detail_ar".to_string(), J::str(&self.detail_ar)),
        ])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequirementsReport {
    pub all_ok: bool,
    pub platform_tools: PlatformToolsReq,
    pub vbcable: VbCableReq,
    pub firewall: FirewallReq,
}

pub fn links_j() -> J {
    J::Obj(vec![
        (
            "platform_tools_page".to_string(),
            J::str(PLATFORM_TOOLS_PAGE_URL),
        ),
        (
            "platform_tools_download".to_string(),
            J::str(PLATFORM_TOOLS_DOWNLOAD_URL),
        ),
        (
            "platform_tools_terms".to_string(),
            J::str(ANDROID_SDK_TERMS_URL),
        ),
        ("vbcable_page".to_string(), J::str(VBCABLE_PAGE_URL)),
        ("vbcable_donation".to_string(), J::str(VBCABLE_DONATION_URL)),
        ("vb_audio_origin".to_string(), J::str(VB_AUDIO_ORIGIN_URL)),
    ])
}

impl RequirementsReport {
    pub fn from_parts(
        platform_tools: PlatformToolsReq,
        vbcable: VbCableReq,
        firewall: FirewallReq,
    ) -> Self {
        let all_ok = platform_tools.present
            && vbcable.present
            && vbcable.active
            && !firewall.needs_attention;
        Self {
            all_ok,
            platform_tools,
            vbcable,
            firewall,
        }
    }

    pub fn to_j(&self) -> J {
        J::Obj(vec![
            ("all_ok".to_string(), J::Bool(self.all_ok)),
            ("platform_tools".to_string(), self.platform_tools.to_j()),
            ("vbcable".to_string(), self.vbcable.to_j()),
            ("firewall".to_string(), self.firewall.to_j()),
            ("links".to_string(), links_j()),
        ])
    }
}

pub fn platform_tools_info(
    present: bool,
    path: String,
    method: &str,
    app_dir_complete: bool,
) -> PlatformToolsReq {
    let detail_en = if present {
        if path.is_empty() {
            "Android Platform-Tools (adb) present.".to_string()
        } else {
            format!("Android Platform-Tools (adb) present at {path} ({method}).")
        }
    } else {
        "Android Platform-Tools (adb) not found. Download Android Platform-Tools from Google to use the USB cable, or use Wi-Fi without it.".to_string()
    };
    let detail_ar = if present {
        PT_AR_PRESENT
    } else {
        PT_AR_MISSING
    };
    PlatformToolsReq {
        present,
        path,
        method: method.to_string(),
        app_dir_complete,
        detail_en,
        detail_ar: detail_ar.to_string(),
    }
}

pub fn vbcable_info(present: bool, active: bool, state: &str) -> VbCableReq {
    let (en, ar) = match state {
        "active" => (
            "VB-CABLE ready (CABLE Input <- CABLE Output).",
            VBCABLE_AR_ACTIVE,
        ),
        "inactive" => (
            "VB-CABLE is installed but the CABLE Input device is not enabled; enable it in Windows sound settings.",
            VBCABLE_AR_INACTIVE,
        ),
        "driver" => (
            "VB-CABLE is installed and needs a Windows restart before CABLE Input appears.",
            VBCABLE_AR_DRIVER,
        ),
        _ => (
            "VB-CABLE not found. A virtual capture device (CABLE Output) will not appear until you install VB-CABLE from VB-Audio and reboot.",
            VBCABLE_AR_MISSING,
        ),
    };
    VbCableReq {
        present,
        active,
        state: state.to_string(),
        detail_en: format!("{en} {VBCABLE_NOTE_EN}"),
        detail_ar: format!("{ar} {VBCABLE_NOTE_AR}"),
    }
}

pub fn firewall_info(supported: bool, enabled: bool, allowed: Option<bool>) -> FirewallReq {
    let (supported, enabled, allowed, needs_attention, detail_en, detail_ar) = if !supported {
        (
            false,
            false,
            None,
            false,
            "Windows Firewall status could not be read. If the phone cannot connect over Wi-Fi, allow \"Sawt+\" or TCP port 8765 manually in Windows Firewall settings; Sawt+ never changes firewall rules automatically. You can also use sawt.exe pair IP:8765 CODE.",
            FIREWALL_AR_UNSUPPORTED,
        )
    } else if !enabled {
        (
            true,
            false,
            Some(true),
            false,
            "Windows Firewall is off; no inbound rule is needed. You can also use sawt.exe pair IP:8765 CODE.",
            FIREWALL_AR_DISABLED,
        )
    } else if allowed.unwrap_or(false) {
        (
            true,
            true,
            Some(true),
            false,
            "Windows Firewall is enabled and has a matching inbound allow rule for \"Sawt+\" or TCP port 8765.",
            FIREWALL_AR_ALLOWED,
        )
    } else {
        (
            true,
            true,
            Some(false),
            true,
            "Windows Firewall may block the phone over Wi-Fi. Allow \"Sawt+\" or TCP port 8765 manually in Windows Firewall settings; Sawt+ never changes firewall rules automatically. You can also use sawt.exe pair IP:8765 CODE.",
            FIREWALL_AR_BLOCKED,
        )
    };
    FirewallReq {
        supported,
        enabled,
        allowed,
        needs_attention,
        port: PHONE_PORT,
        detail_en: detail_en.to_string(),
        detail_ar: detail_ar.to_string(),
    }
}

#[cfg(windows)]
mod windows_probe {
    use super::*;
    use crate::audio::{self, DEFAULT_DEVICE_MATCH};
    use crate::proc;
    use std::env;
    use std::os::raw::{c_char, c_int};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    extern "C" {
        fn sawt_com_init() -> c_int;
        fn sawt_com_uninit();
        fn sawt_firewall_check(
            port: c_int,
            exe_path: *const u16,
            supported: *mut c_int,
            enabled: *mut c_int,
            allowed: *mut c_int,
            detail: *mut c_char,
            detail_len: usize,
        ) -> c_int;
    }

    fn exe_dir() -> Option<PathBuf> {
        env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    }

    pub fn probe_platform_tools_at(dir: &Path) -> PlatformToolsReq {
        let app_dir_complete = PLATFORM_TOOLS_FILES
            .iter()
            .all(|name| dir.join(name).is_file());
        if app_dir_complete {
            return platform_tools_info(
                true,
                dir.join("adb.exe").to_string_lossy().into_owned(),
                "app-dir",
                true,
            );
        }
        if let Some(found) = proc::look_path("adb") {
            return platform_tools_info(
                true,
                found.to_string_lossy().into_owned(),
                "path",
                app_dir_complete,
            );
        }
        if let Some(local) = env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            let sdk = PathBuf::from(local)
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join("adb.exe");
            if sdk.is_file() {
                return platform_tools_info(
                    true,
                    sdk.to_string_lossy().into_owned(),
                    "sdk",
                    app_dir_complete,
                );
            }
        }
        platform_tools_info(false, String::new(), "", app_dir_complete)
    }

    pub fn probe_platform_tools() -> PlatformToolsReq {
        match exe_dir() {
            Some(dir) => probe_platform_tools_at(&dir),
            None => probe_platform_tools_at(Path::new("")),
        }
    }

    fn vbcable_driver_installed() -> bool {
        let root = env::var_os("SystemRoot")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let drivers = root.join("System32").join("drivers");
        VBCABLE_DRIVER_FILES
            .iter()
            .any(|name| drivers.join(name).is_file())
    }

    pub fn probe_vbcable(device_match: &str) -> VbCableReq {
        let pattern = device_match.trim();
        let pattern = if pattern.is_empty() {
            DEFAULT_DEVICE_MATCH
        } else {
            pattern
        };
        let endpoint_active = audio::list_devices().ok().and_then(|devices| {
            let (matched, found) = audio::match_device(&devices, pattern);
            if found {
                Some(matched.active)
            } else {
                None
            }
        });
        match endpoint_active {
            Some(true) => vbcable_info(true, true, "active"),
            Some(false) => vbcable_info(true, false, "inactive"),
            None => {
                if vbcable_driver_installed() {
                    vbcable_info(true, false, "driver")
                } else {
                    vbcable_info(false, false, "missing")
                }
            }
        }
    }

    pub fn probe_firewall() -> FirewallReq {
        let exe_wide: Vec<u16> = env::current_exe()
            .ok()
            .map(|p| {
                p.as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect()
            })
            .unwrap_or_else(|| vec![0u16]);
        let mut supported: c_int = 0;
        let mut enabled: c_int = 0;
        let mut allowed: c_int = -1;
        let mut detail = vec![0 as c_char; 256];
        unsafe {
            let init = sawt_com_init();
            if init >= 0 {
                let _ = sawt_firewall_check(
                    PHONE_PORT as c_int,
                    exe_wide.as_ptr(),
                    &mut supported,
                    &mut enabled,
                    &mut allowed,
                    detail.as_mut_ptr(),
                    detail.len(),
                );
                sawt_com_uninit();
            }
        }
        if supported == 0 {
            return firewall_info(false, false, None);
        }
        let allowed = if allowed < 0 {
            None
        } else {
            Some(allowed != 0)
        };
        firewall_info(true, enabled != 0, allowed)
    }
}

/// Requirements probe used by the hidden `sawt setup check/apply` helper with
/// an explicit install/app directory instead of the running executable's dir.
#[cfg(windows)]
pub fn setup_probe_platform_tools(app_dir: &std::path::Path) -> PlatformToolsReq {
    windows_probe::probe_platform_tools_at(app_dir)
}

#[cfg(windows)]
pub fn setup_probe_vbcable(device_match: &str) -> VbCableReq {
    windows_probe::probe_vbcable(device_match)
}

#[cfg(windows)]
pub fn requirements_report(device_match: &str) -> RequirementsReport {
    let platform_tools = windows_probe::probe_platform_tools();
    let vbcable = windows_probe::probe_vbcable(device_match);
    let firewall = windows_probe::probe_firewall();
    RequirementsReport::from_parts(platform_tools, vbcable, firewall)
}

#[cfg(not(windows))]
pub fn requirements_report(_device_match: &str) -> Option<RequirementsReport> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    fn assert_arabic_ok(s: &str) {
        assert!(!s.contains("ميكروفون"), "banned word in {s:?}");
        for c in s.chars() {
            if c.is_numeric() {
                assert!(c.is_ascii_digit(), "non-ASCII digit {c:?} in {s:?}");
            }
            assert!(
                !('\u{0660}'..='\u{0669}').contains(&c) && !('\u{06F0}'..='\u{06F9}').contains(&c),
                "Arabic-Indic digit {c:?} in {s:?}"
            );
        }
    }

    #[test]
    fn links_and_ports_are_official() {
        assert_eq!(
            PLATFORM_TOOLS_PAGE_URL,
            "https://developer.android.com/tools/releases/platform-tools"
        );
        assert_eq!(
            PLATFORM_TOOLS_DOWNLOAD_URL,
            "https://dl.google.com/android/repository/platform-tools-latest-windows.zip"
        );
        assert_eq!(
            ANDROID_SDK_TERMS_URL,
            "https://developer.android.com/studio/terms"
        );
        assert_eq!(VBCABLE_PAGE_URL, "https://vb-audio.com/Cable/");
        assert_eq!(
            VBCABLE_DONATION_URL,
            "https://shop.vb-audio.com/en/win-apps/11-vb-cable.html"
        );
        assert_eq!(VB_AUDIO_ORIGIN_URL, "https://www.vb-audio.com");
        assert_eq!(PHONE_PORT, 8765);
        let links = links_j().compact();
        for url in [
            PLATFORM_TOOLS_PAGE_URL,
            PLATFORM_TOOLS_DOWNLOAD_URL,
            ANDROID_SDK_TERMS_URL,
            VBCABLE_PAGE_URL,
            VBCABLE_DONATION_URL,
            VB_AUDIO_ORIGIN_URL,
        ] {
            assert!(links.contains(url), "missing link {url}");
        }
    }

    #[test]
    fn platform_tools_and_vbcable_messages() {
        let missing = platform_tools_info(false, String::new(), "", false);
        assert!(!missing.present);
        assert_eq!(missing.detail_ar, PT_AR_MISSING);
        assert!(missing.detail_en.contains("not found"));
        let present = platform_tools_info(true, r"C:\app\adb.exe".into(), "app-dir", true);
        assert!(present.present && present.app_dir_complete);
        assert_eq!(present.detail_ar, PT_AR_PRESENT);
        assert!(present.detail_en.contains(r"C:\app\adb.exe"));
        assert_arabic_ok(&missing.detail_ar);
        assert_arabic_ok(&present.detail_ar);

        let states = [
            ("active", true, true, VBCABLE_AR_ACTIVE),
            ("inactive", true, false, VBCABLE_AR_INACTIVE),
            ("driver", true, false, VBCABLE_AR_DRIVER),
            ("missing", false, false, VBCABLE_AR_MISSING),
        ];
        for (state, present, active, ar) in states {
            let info = vbcable_info(present, active, state);
            assert_eq!(info.state, state);
            assert_eq!(info.present, present);
            assert_eq!(info.active, active);
            assert!(info.detail_ar.starts_with(ar), "{}", info.detail_ar);
            assert!(info.detail_en.contains("not affiliated with VB-Audio"));
            assert!(!info.detail_en.is_empty());
            assert_arabic_ok(&info.detail_ar);
        }
        assert!(VBCABLE_AR_MISSING.contains("لاقط صوت"));
    }

    #[test]
    fn firewall_cases_and_json_shape() {
        let off = firewall_info(true, false, None);
        assert!(!off.needs_attention);
        assert_eq!(off.allowed, Some(true));
        assert_eq!(off.port, 8765);

        let allowed = firewall_info(true, true, Some(true));
        assert!(!allowed.needs_attention);
        assert_eq!(allowed.allowed, Some(true));

        let blocked = firewall_info(true, true, Some(false));
        assert!(blocked.needs_attention);
        assert_eq!(blocked.allowed, Some(false));
        assert_eq!(blocked.detail_ar, FIREWALL_AR_BLOCKED);
        assert!(blocked.detail_en.contains("never changes firewall rules"));
        assert!(blocked.detail_ar.contains("sawt.exe pair IP:8765 CODE"));

        let unsupported = firewall_info(false, false, None);
        assert!(!unsupported.supported);
        assert!(!unsupported.needs_attention);
        assert_eq!(unsupported.allowed, None);
        assert!(unsupported.detail_ar.contains("8765"));

        for fw in [&off, &allowed, &blocked, &unsupported] {
            assert_arabic_ok(&fw.detail_ar);
            let v = json::parse(&fw.to_j().compact()).unwrap();
            assert_eq!(v.get("port").unwrap().as_i64(), Some(8765));
            assert_eq!(
                v.get("needs_attention").unwrap().as_bool(),
                Some(fw.needs_attention)
            );
            match fw.allowed {
                None => assert_eq!(v.get("allowed"), Some(&json::Value::Null)),
                Some(b) => assert_eq!(v.get("allowed").unwrap().as_bool(), Some(b)),
            }
        }
    }

    #[test]
    fn report_shape_and_all_ok() {
        let pt = platform_tools_info(true, r"C:\app\adb.exe".into(), "app-dir", true);
        let vb = vbcable_info(true, true, "active");
        let fw = firewall_info(true, true, Some(true));
        let report = RequirementsReport::from_parts(pt.clone(), vb.clone(), fw.clone());
        assert!(report.all_ok);
        let j = report.to_j().compact();
        let v = json::parse(&j).unwrap();
        assert_eq!(v.get("all_ok").unwrap().as_bool(), Some(true));
        let reqs = v.get("platform_tools").unwrap();
        for key in [
            "present",
            "path",
            "app_dir_complete",
            "page_url",
            "download_url",
            "terms_url",
            "detail_en",
            "detail_ar",
        ] {
            assert!(reqs.get(key).is_some(), "platform_tools missing {key}");
        }
        let vb_json = v.get("vbcable").unwrap();
        for key in [
            "present",
            "active",
            "state",
            "page_url",
            "donation_url",
            "origin_url",
            "detail_en",
            "detail_ar",
        ] {
            assert!(vb_json.get(key).is_some(), "vbcable missing {key}");
        }
        let fw_json = v.get("firewall").unwrap();
        for key in [
            "supported",
            "enabled",
            "allowed",
            "needs_attention",
            "port",
            "detail_en",
            "detail_ar",
        ] {
            assert!(fw_json.get(key).is_some(), "firewall missing {key}");
        }
        for key in [
            "platform_tools_page",
            "platform_tools_download",
            "platform_tools_terms",
            "vbcable_page",
            "vbcable_donation",
            "vb_audio_origin",
        ] {
            assert!(
                v.get("links").unwrap().get(key).is_some(),
                "links missing {key}"
            );
        }

        let blocked = RequirementsReport::from_parts(
            pt.clone(),
            vb.clone(),
            firewall_info(true, true, Some(false)),
        );
        assert!(!blocked.all_ok);
        let missing_vb = RequirementsReport::from_parts(
            pt.clone(),
            vbcable_info(false, false, "missing"),
            fw.clone(),
        );
        assert!(!missing_vb.all_ok);
        let inactive_vb = RequirementsReport::from_parts(
            pt.clone(),
            vbcable_info(true, false, "inactive"),
            fw.clone(),
        );
        assert!(!inactive_vb.all_ok);
        let missing_pt = RequirementsReport::from_parts(
            platform_tools_info(false, String::new(), "", false),
            vb,
            fw,
        );
        assert!(!missing_pt.all_ok);
    }
}
