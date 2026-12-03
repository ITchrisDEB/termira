//! Local time of mark arrival (for the timestamp shown in the margin).
//!
//! Only `libc::localtime_r` gives the user's time zone with no extra dependency (`libc` is already
//! used by `termira-term`).

/// `HH:MM:SS` in local time for a timestamp in milliseconds since the epoch.
#[cfg(unix)]
pub fn local_hms(ms: u64) -> String {
    let secs = (ms / 1000) as libc::time_t;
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
}
