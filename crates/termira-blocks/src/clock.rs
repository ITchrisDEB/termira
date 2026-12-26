//! Local time of mark arrival (for the timestamp shown in the margin).
//!
//! Only `libc::localtime_r` gives the user's time zone with no extra dependency (`libc` is already
//! used by `termira-term`).

/// `HH:MM:SS` in local time for a timestamp in milliseconds since the epoch.
#[cfg(unix)]
pub fn local_hms(ms: u64) -> String {
    let secs = (ms / 1000).try_into().unwrap_or(0);
    // SAFETY: `localtime_r` writes only into `tm`, a structure we own and fully zero-initialize.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return hms_utc(ms);
        }
        tm
    };
    format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// `YYYY-MM-DD` in local time for a timestamp in milliseconds since the epoch.
#[cfg(unix)]
pub fn local_date(ms: u64) -> String {
    let secs = (ms / 1000).try_into().unwrap_or(0);
    // SAFETY: as in `local_hms`.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return date_utc(ms);
        }
        tm
    };
    format!("{:04}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
}

/// Local day of the week (0 = Monday .. 6 = Sunday) and minute of the day (0..1440) for a timestamp in milliseconds.
#[cfg(unix)]
pub fn local_day_minute(ms: u64) -> (u8, u16) {
    let secs = (ms / 1000).try_into().unwrap_or(0);
    // SAFETY: as in `local_hms`.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return day_minute_utc(ms);
        }
        tm
    };
    (((tm.tm_wday + 6) % 7) as u8, (tm.tm_hour * 60 + tm.tm_min) as u16)
}

/// Same in UTC (fallback, and other systems).
pub fn day_minute_utc(ms: u64) -> (u8, u16) {
    let days = ms / 86_400_000;
    // 1970-01-01 was a Thursday (3 counting from Monday).
    (((days + 3) % 7) as u8, (ms / 60_000 % 1440) as u16)
}

#[cfg(not(unix))]
pub fn local_day_minute(ms: u64) -> (u8, u16) {
    day_minute_utc(ms)
}

/// UTC date (civil calendar), fallback if local time is unavailable.
pub fn date_utc(ms: u64) -> String {
    // Days since 1970-01-01 to year/month/day (Howard Hinnant's algorithm).
    let z = (ms / 86_400_000) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// UTC fallback if local time is unavailable.
pub fn hms_utc(ms: u64) -> String {
    let s = ms / 1000 % 86_400;
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forme_hh_mm_ss() {
        let s = local_hms(1_700_000_000_000);
        assert_eq!(s.len(), 8);
        assert_eq!(&s[2..3], ":");
        assert_eq!(hms_utc(3_661_000), "01:01:01");
        assert_eq!(hms_utc(86_400_000 + 5_000), "00:00:05");
    }

    #[test]
    fn dates() {
        assert_eq!(date_utc(0), "1970-01-01");
        assert_eq!(date_utc(951_782_400_000), "2000-02-29");
        assert_eq!(date_utc(1_798_675_200_000), "2026-12-31");
        let d = local_date(1_700_000_000_000);
        assert_eq!((d.len(), &d[4..5], &d[7..8]), (10, "-", "-"));
    }

    #[test]
    fn day_and_minute_in_utc() {
        assert_eq!(day_minute_utc(0), (3, 0), "1970-01-01 00:00 was a Thursday");
        assert_eq!(day_minute_utc(4 * 86_400_000 + 13 * 3_600_000 + 7 * 60_000), (0, 13 * 60 + 7), "Monday 13:07");
        assert_eq!(day_minute_utc(1_766_620_740_000), (2, 23 * 60 + 59), "2025-12-24 23:59 UTC, a Wednesday");
    }
}
