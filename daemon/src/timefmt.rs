//! Local-time formatting compatible with Go's RFC3339Nano JSON timestamps
//! and `YYYY-MM-DD HH:MM:SS` log lines (libc tzset/localtime_r on Unix,
//! Win32 UTC-to-local time conversion on Windows).

#[cfg(unix)]
use std::os::raw::{c_char, c_int, c_long};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(unix)]
#[repr(C)]
struct CTm {
    tm_sec: c_int,
    tm_min: c_int,
    tm_hour: c_int,
    tm_mday: c_int,
    tm_mon: c_int,
    tm_year: c_int,
    tm_wday: c_int,
    tm_yday: c_int,
    tm_isdst: c_int,
    tm_gmtoff: c_long,
    tm_zone: *const c_char,
}

#[cfg(unix)]
extern "C" {
    fn tzset();
    fn localtime_r(timep: *const c_long, result: *mut CTm) -> *mut CTm;
}

#[cfg(windows)]
#[repr(C)]
struct WinFileTime {
    low: u32,
    high: u32,
}

#[cfg(windows)]
#[repr(C)]
struct WinSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[cfg(windows)]
extern "system" {
    fn FileTimeToSystemTime(file_time: *const WinFileTime, system_time: *mut WinSystemTime) -> i32;
    fn SystemTimeToFileTime(system_time: *const WinSystemTime, file_time: *mut WinFileTime) -> i32;
    fn SystemTimeToTzSpecificLocalTime(
        time_zone_information: *const std::ffi::c_void,
        universal_time: *const WinSystemTime,
        local_time: *mut WinSystemTime,
    ) -> i32;
}

struct LocalParts {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    min: u32,
    sec: u32,
    nanos: u32,
    offset_secs: i64,
}

fn unix_seconds_and_nanos(time: SystemTime) -> (i64, u32) {
    match time.duration_since(UNIX_EPOCH) {
        Ok(dur) => (dur.as_secs() as i64, dur.subsec_nanos()),
        Err(err) => {
            let dur = err.duration();
            let secs = dur.as_secs() as i64;
            let nanos = dur.subsec_nanos();
            if nanos == 0 {
                (-secs, 0)
            } else {
                (-secs - 1, 1_000_000_000 - nanos)
            }
        }
    }
}

fn utc_parts(secs: i64, nanos: u32) -> LocalParts {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    LocalParts {
        year: y,
        month: m,
        day: d,
        hour: (rem / 3600) as u32,
        min: ((rem % 3600) / 60) as u32,
        sec: (rem % 60) as u32,
        nanos,
        offset_secs: 0,
    }
}

#[cfg(unix)]
fn local_parts(time: SystemTime) -> LocalParts {
    let (secs, nanos) = unix_seconds_and_nanos(time);
    // Safe: tzset has no arguments; localtime_r reads a live time_t and writes
    // a glibc/Linux `struct tm` matching CTm (9 ints, long gmtoff, zone ptr).
    let mut tm: CTm = unsafe { std::mem::zeroed() };
    let secs_t = secs as c_long;
    let ok = unsafe {
        tzset();
        !localtime_r(&secs_t, &mut tm).is_null()
    };
    if !ok {
        // Fallback to UTC components if localtime_r unexpectedly fails.
        return utc_parts(secs, nanos);
    }
    LocalParts {
        year: tm.tm_year as i64 + 1900,
        month: (tm.tm_mon + 1) as u32,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        min: tm.tm_min as u32,
        sec: tm.tm_sec as u32,
        nanos,
        offset_secs: tm.tm_gmtoff as i64,
    }
}

#[cfg(windows)]
const WINDOWS_EPOCH_DIFF_SECS: i128 = 11_644_473_600;

#[cfg(windows)]
fn local_parts(time: SystemTime) -> LocalParts {
    let (secs, nanos) = unix_seconds_and_nanos(time);
    let ticks = (secs as i128 + WINDOWS_EPOCH_DIFF_SECS) * 10_000_000;
    if !(0..=u64::MAX as i128).contains(&ticks) {
        return utc_parts(secs, nanos);
    }
    let utc_ft = WinFileTime {
        low: ticks as u64 as u32,
        high: (ticks as u64 >> 32) as u32,
    };
    let mut utc_st: WinSystemTime = unsafe { std::mem::zeroed() };
    let mut local_st: WinSystemTime = unsafe { std::mem::zeroed() };
    let mut local_ft = WinFileTime { low: 0, high: 0 };
    // Safe: all pointers reference live, correctly sized stack structs.
    let ok = unsafe {
        FileTimeToSystemTime(&utc_ft, &mut utc_st) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc_st, &mut local_st) != 0
            && SystemTimeToFileTime(&local_st, &mut local_ft) != 0
    };
    if !ok {
        return utc_parts(secs, nanos);
    }
    let utc_ticks = ((utc_ft.high as i128) << 32) | utc_ft.low as i128;
    let local_ticks = ((local_ft.high as i128) << 32) | local_ft.low as i128;
    let offset_secs = ((local_ticks - utc_ticks) / 10_000_000) as i64;
    LocalParts {
        year: local_st.year as i64,
        month: local_st.month as u32,
        day: local_st.day as u32,
        hour: local_st.hour as u32,
        min: local_st.minute as u32,
        sec: local_st.second as u32,
        nanos,
        offset_secs,
    }
}

/// Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

fn format_offset(offset_secs: i64) -> String {
    if offset_secs == 0 {
        return "Z".to_string();
    }
    let sign = if offset_secs < 0 { '-' } else { '+' };
    let abs = offset_secs.abs();
    let hours = abs / 3600;
    let mins = (abs % 3600) / 60;
    format!("{sign}{hours:02}:{mins:02}")
}

/// RFC3339Nano timestamp in local time with numeric offset (Go matches
/// `time.Now()` JSON: UTC/offset zero is `Z`), trimming trailing fractional
/// zeros like Go's `time.RFC3339Nano`.
pub fn format_rfc3339_nano(time: SystemTime) -> String {
    let p = local_parts(time);
    let mut out = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        p.year, p.month, p.day, p.hour, p.min, p.sec
    );
    if p.nanos != 0 {
        let frac = format!("{:09}", p.nanos);
        let frac = frac.trim_end_matches('0');
        out.push('.');
        out.push_str(frac);
    }
    out.push_str(&format_offset(p.offset_secs));
    out
}

/// Local clock `HH:MM:SS` (charmbracelet/log CLI lines).
pub fn format_clock(time: SystemTime) -> String {
    let text = format_log_time(time);
    text.get(11..).unwrap_or(&text).to_string()
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Parses RFC3339 timestamps (with offset or Z, optional fractional seconds)
/// as emitted by Go's time.Time JSON marshaling.
pub fn parse_rfc3339_nano(text: &str) -> Option<SystemTime> {
    let b = text.as_bytes();
    if !text.is_ascii()
        || b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b't')
    {
        return None;
    }
    let date = |s: &str| -> Option<i64> { s.parse::<i64>().ok() };
    let year = date(&text[0..4])?;
    let month = date(&text[5..7])? as u32;
    let day = date(&text[8..10])? as u32;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let hour = date(&text[11..13])?;
    let min = date(&text[14..16])?;
    let sec = date(&text[17..19])?;
    if !(0..=23).contains(&hour) || !(0..=59).contains(&min) || !(0..=60).contains(&sec) {
        return None;
    }
    let mut rest = &text[19..];
    let mut nanos: u32 = 0;
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits = after_dot.bytes().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        let frac = &after_dot[..digits];
        let mut padded = frac.to_string();
        while padded.len() < 9 {
            padded.push('0');
        }
        padded.truncate(9);
        nanos = padded.parse::<u32>().ok()?;
        rest = &after_dot[digits..];
    }
    let offset_secs: i64 = if rest == "Z" || rest == "z" {
        0
    } else if rest.len() == 6 && (rest.starts_with('+') || rest.starts_with('-')) {
        let sign = if rest.starts_with('-') { -1 } else { 1 };
        let hh = rest[1..3].parse::<i64>().ok()?;
        let mm = rest[4..6].parse::<i64>().ok()?;
        if rest.as_bytes()[3] != b':' || !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
            return None;
        }
        sign * (hh * 3600 + mm * 60)
    } else {
        return None;
    };
    // Go zero time is represented separately by callers.
    let days = days_from_civil(year, month, day);
    let total = days
        .checked_mul(86_400)?
        .checked_add(hour.checked_mul(3600)?)?
        .checked_add(min * 60 + sec)?
        .checked_sub(offset_secs)?;
    if total < 0 {
        return None;
    }
    Some(UNIX_EPOCH + Duration::new(total as u64, nanos))
}

/// Parses Go `time.ParseDuration` syntax (`300ms`, `1.5s`, `1m30s`, `0`).
/// Returns `(negative, absolute_duration)` so callers can distinguish signs.
pub fn parse_go_duration_signed(input: &str) -> Option<(bool, Duration)> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut neg = false;
    if bytes[i] == b'+' || bytes[i] == b'-' {
        neg = bytes[i] == b'-';
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    if i + 1 == bytes.len() && bytes[i] == b'0' {
        return Some((neg, Duration::ZERO));
    }
    let mut total_nanos = 0f64;
    let mut saw_unit = false;
    while i < bytes.len() {
        let num_start = i;
        let mut saw_digit = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            saw_digit = true;
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                saw_digit = true;
                i += 1;
            }
        }
        if !saw_digit {
            return None;
        }
        let number: f64 = std::str::from_utf8(&bytes[num_start..i])
            .ok()?
            .parse()
            .ok()?;
        let rest = std::str::from_utf8(&bytes[i..]).ok()?;
        let (unit_nanos, bytes_len): (f64, usize) = if rest.starts_with("ns") {
            (1.0, 2)
        } else if rest.starts_with("us") || rest.starts_with("µs") || rest.starts_with("μs") {
            (1_000.0, "µs".len())
        } else if rest.starts_with("ms") {
            (1_000_000.0, 2)
        } else if rest.starts_with('s') {
            (1_000_000_000.0, 1)
        } else if rest.starts_with('m') {
            (60_000_000_000.0, 1)
        } else if rest.starts_with('h') {
            (3_600_000_000_000.0, 1)
        } else {
            return None;
        };
        i += bytes_len;
        saw_unit = true;
        total_nanos += number * unit_nanos;
        if !total_nanos.is_finite() || total_nanos > i64::MAX as f64 {
            return None;
        }
    }
    if !saw_unit {
        return None;
    }
    Some((neg, Duration::from_nanos(total_nanos.trunc() as u64)))
}

/// Positive timeout duration; negative Go durations clamp to zero (immediate
/// deadline in Go callers).
pub fn parse_go_duration(input: &str) -> Option<Duration> {
    parse_go_duration_signed(input).map(|(neg, dur)| if neg { Duration::ZERO } else { dur })
}

/// Go zero `time.Time` JSON representation (always UTC "Z").
pub const GO_ZERO_TIME: &str = "0001-01-01T00:00:00Z";

/// Local log timestamp `YYYY-MM-DD HH:MM:SS` like Go `entry.Time.Format`.
pub fn format_log_time(time: SystemTime) -> String {
    let p = local_parts(time);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        p.year, p.month, p.day, p.hour, p.min, p.sec
    )
}

/// Milliseconds since the Unix epoch (Go `time.Now().UnixMilli()`).
pub fn unix_millis(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

pub fn now_unix_millis() -> i64 {
    unix_millis(SystemTime::now())
}

/// Formats a whole-second duration like Go's `time.Duration.String()`
/// (e.g. `1s`, `1m0s`, `5m0s`).
pub fn format_go_duration(dur: Duration) -> String {
    let total = dur.as_secs();
    if total < 60 {
        if dur.subsec_nanos() == 0 {
            format!("{total}s")
        } else {
            let ms = dur.subsec_millis();
            format!("{total}.{ms:03}s")
        }
    } else if total < 3600 {
        let m = total / 60;
        let s = total % 60;
        format!("{m}m{s}s")
    } else {
        let h = total / 3600;
        let m = (total % 3600) / 60;
        let s = total % 60;
        format!("{h}h{m}m{s}s")
    }
}

/// Rounds a duration to the nearest second like Go `d.Round(time.Second)`.
pub fn round_to_second(dur: Duration) -> Duration {
    let secs = dur.as_secs();
    let nanos = dur.subsec_nanos();
    if nanos >= 500_000_000 {
        Duration::from_secs(secs + 1)
    } else {
        Duration::from_secs(secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::testutil::ENV_LOCK;

    #[test]
    #[cfg(unix)]
    fn local_time_utc_and_riyadh_with_go_rfc3339nano() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_tz = std::env::var_os("TZ");

        std::env::set_var("TZ", "UTC");
        assert_eq!(format_rfc3339_nano(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        let t = UNIX_EPOCH + Duration::new(1_700_000_000, 123_000_000);
        assert_eq!(format_rfc3339_nano(t), "2023-11-14T22:13:20.123Z");
        assert_eq!(format_log_time(t), "2023-11-14 22:13:20");

        std::env::set_var("TZ", "Asia/Riyadh");
        // Riyadh is UTC+03:00 with no DST.
        assert_eq!(
            format_rfc3339_nano(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
            "2023-11-15T01:13:20+03:00"
        );
        let with_frac = UNIX_EPOCH + Duration::new(1_700_000_000, 123_000_000);
        assert_eq!(
            format_rfc3339_nano(with_frac),
            "2023-11-15T01:13:20.123+03:00"
        );
        assert_eq!(format_log_time(with_frac), "2023-11-15 01:13:20");
        let one_ns = UNIX_EPOCH + Duration::new(1_700_000_000, 1);
        assert_eq!(
            format_rfc3339_nano(one_ns),
            "2023-11-15T01:13:20.000000001+03:00"
        );

        match old_tz {
            Some(v) => std::env::set_var("TZ", v),
            None => std::env::remove_var("TZ"),
        }
    }

    #[test]
    fn parse_go_durations_and_rfc3339() {
        assert_eq!(parse_go_duration("3s"), Some(Duration::from_secs(3)));
        assert_eq!(parse_go_duration("500ms"), Some(Duration::from_millis(500)));
        assert_eq!(parse_go_duration("1m30s"), Some(Duration::from_secs(90)));
        assert_eq!(parse_go_duration("1.5s"), Some(Duration::from_millis(1500)));
        assert_eq!(parse_go_duration("0"), Some(Duration::ZERO));
        assert_eq!(parse_go_duration("bad"), None);
        assert_eq!(parse_go_duration(""), None);
        assert_eq!(parse_go_duration("5"), None);
        assert_eq!(
            parse_go_duration_signed("-1.5s"),
            Some((true, Duration::from_millis(1500)))
        );
        assert_eq!(
            parse_go_duration_signed("+2m"),
            Some((false, Duration::from_secs(120)))
        );
        assert_eq!(parse_go_duration("-2s"), Some(Duration::ZERO));
        for bad in ["é", "1é", "+é", "1µ", "µs", "%", "1.2.3s"] {
            assert_eq!(parse_go_duration(bad), None);
            let _ = parse_go_duration_signed(bad);
        }
        assert_eq!(parse_go_duration("1µs"), Some(Duration::from_nanos(1000)));
        for bad_time in [
            "é",
            "2023-é-14T22:13:20Z",
            "2023-11-14T22:13:é0Z",
            "2023-11-14T22:13:20é",
            "2023-11-14T22:13:20+é:00",
            "2023-11-14T22:13:20Zé",
            "0001-01-01T00:00:00Z",
            "%2",
        ] {
            assert!(parse_rfc3339_nano(bad_time).is_none(), "{bad_time}");
        }
        let t = parse_rfc3339_nano("2023-11-14T22:13:20.123Z").unwrap();
        assert_eq!(t, UNIX_EPOCH + Duration::new(1_700_000_000, 123_000_000));
        let t2 = parse_rfc3339_nano("2023-11-15T01:13:20+03:00").unwrap();
        assert_eq!(t2, UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        assert!(parse_rfc3339_nano("0001-01-01T00:00:00Z").is_none());
        assert!(parse_rfc3339_nano("not-a-time").is_none());
    }

    #[test]
    fn go_duration_format() {
        assert_eq!(format_go_duration(Duration::from_secs(1)), "1s");
        assert_eq!(format_go_duration(Duration::from_secs(60)), "1m0s");
        assert_eq!(format_go_duration(Duration::from_secs(300)), "5m0s");
        assert_eq!(format_go_duration(Duration::from_secs(3661)), "1h1m1s");
    }
}
