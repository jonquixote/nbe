//! The host's local time zone, for the wall clock on air (SPEC v0.4.45 row 2).
//!
//! The clock element's `wall` mode drew seconds since the Unix epoch modulo a
//! day: UTC, on a face that read as the time of day. A show in California
//! aired a clock eight hours ahead. The fix is the host's own offset from UTC
//! at the moment drawn, as `localtime_r` gives it (the system's time zone, so
//! daylight saving changes with the date, as the menu-bar clock does).
//!
//! It lives here because the workspace denies `unsafe_code` everywhere but
//! this crate, and `localtime_r` is an FFI call. It hands out plain seconds.

/// The host's offset from UTC, in seconds east, at Unix time `unix_secs`.
/// Zero if the time cannot be converted.
pub fn utc_offset_secs(unix_secs: i64) -> i64 {
    let t: libc::time_t = unix_secs as libc::time_t;
    // SAFETY: an all-zero `tm` is a valid value of a plain C struct of
    // integers and one pointer (`tm_zone`, null until the call fills it).
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `localtime_r` reads one `time_t` and writes one `tm`, both
    // through valid pointers to locals; it is the reentrant form, so no
    // static buffer is shared with another thread.
    let r = unsafe { libc::localtime_r(&t, &mut tm) };
    if r.is_null() {
        return 0;
    }
    tm.tm_gmtoff as i64
}

/// Re-read the time zone from the environment (`TZ`) and the system: what a
/// test that sets `TZ` calls before reading the clock.
pub fn reload_time_zone() {
    extern "C" {
        // POSIX `<time.h>`; the libc crate does not export it for Apple.
        fn tzset();
    }
    // SAFETY: `tzset` takes no argument and only refreshes libc's zone state.
    unsafe { tzset() };
}

/// Seconds since the Unix epoch, shifted to the host's local time: the time
/// of day is this modulo 86 400.
pub fn local_secs(unix_secs: i64) -> i64 {
    unix_secs + utc_offset_secs(unix_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offset_is_whole_quarter_hours_within_a_day() {
        // Every zone in use is a whole number of quarter hours from UTC, and
        // none is more than 14 hours away.
        for t in [0_i64, 1_700_000_000, 1_766_000_000] {
            let off = utc_offset_secs(t);
            assert_eq!(off % 900, 0, "offset {off} s at {t}");
            assert!(off.abs() <= 14 * 3600, "offset {off} s at {t}");
        }
    }

    #[test]
    fn local_seconds_are_the_epoch_plus_the_offset() {
        let t = 1_766_000_000;
        assert_eq!(local_secs(t), t + utc_offset_secs(t));
    }
}
