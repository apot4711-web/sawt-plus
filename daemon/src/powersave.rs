//! Host Wi-Fi power-save warning (legacy Go parity).
//! Read-only diagnosis: never changes host settings.

#[cfg(target_os = "linux")]
use crate::proc;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
fn default_route_interface() -> String {
    let Ok(data) = fs::read_to_string("/proc/net/route") else {
        return String::new();
    };
    for line in data.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 2 {
            continue;
        }
        if fields[1] == "00000000" {
            return fields[0].to_string();
        }
    }
    String::new()
}

#[cfg(target_os = "linux")]
pub fn wifi_power_save_warning() -> String {
    let iface = default_route_interface();
    if iface.is_empty() {
        return String::new();
    }
    if proc::look_path("iw").is_none() {
        return String::new();
    }
    let args = vec![
        "dev".to_string(),
        iface.clone(),
        "get".to_string(),
        "power_save".to_string(),
    ];
    let Ok(out) = proc::run_command("iw", &args, Duration::from_secs(5), None) else {
        return String::new();
    };
    if !out.success {
        return String::new();
    }
    let mut combined = out.stdout_string();
    combined.push_str(&out.stderr_string());
    if !combined.to_lowercase().contains("power save: on") {
        return String::new();
    }
    format!(
        "Wi-Fi power save is ON on {iface} and can cause audio dropouts; disable it with: sudo iw dev {iface} set power_save off (NetworkManager: set wifi.powersave=2 and reconnect)"
    )
}

#[cfg(not(target_os = "linux"))]
pub fn wifi_power_save_warning() -> String {
    String::new()
}
