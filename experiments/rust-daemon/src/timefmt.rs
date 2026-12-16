//! Local-time formatting compatible with Go's RFC3339Nano JSON timestamps
//! and `YYYY-MM-DD HH:MM:SS` log lines, using libc tzset/localtime_r.

use std::os::raw::{c_char, c_int, c_long};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

extern "C" {
    fn tzset();
    fn localtime_r(timep: *const c_long, result: *mut CTm) -> *mut CTm;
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
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        return LocalParts {
            year: y,
            month: m,
            day: d,
            hour: (rem / 3600) as u32,
            min: ((rem % 3600) / 60) as u32,
            sec: (rem % 60) as u32,
            nanos,
            offset_secs: 0,
        };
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
    use crate::testutil::ENV_LOCK;

    #[test]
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
    fn go_duration_format() {
        assert_eq!(format_go_duration(Duration::from_secs(1)), "1s");
        assert_eq!(format_go_duration(Duration::from_secs(60)), "1m0s");
        assert_eq!(format_go_duration(Duration::from_secs(300)), "5m0s");
        assert_eq!(format_go_duration(Duration::from_secs(3661)), "1h1m1s");
    }
}
