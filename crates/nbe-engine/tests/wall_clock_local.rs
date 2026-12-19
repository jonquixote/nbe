//! The wall clock on air reads the host's local time (SPEC v0.4.45 row 2).
//!
//! Before it, a `wall` clock drew seconds since the Unix epoch modulo a day,
//! which is UTC: the live show's first run aired 05:52 at 21:52 in
//! California. This binary holds one test, so setting `TZ` races nothing. The
//! zone is India's (UTC+05:30, no daylight saving): far from UTC, the
//! runners' own zone, and half an hour off, so neither a UTC clock nor one
//! off by whole hours passes.

use nbe_engine::scene::ClockSpec;

#[test]
fn a_wall_clock_shows_the_hosts_local_time_of_day() {
    std::env::set_var("TZ", "Asia/Kolkata");
    nbe_decode::local_time::reload_time_zone();
    let face = || {
        nbe_engine::render::clock_face_for_test(
            &ClockSpec {
                show_elapsed: false,
                format: "HH:mm".into(),
                blink_colon: false,
            },
            0,
            30,
        )
    };
    let expected = || {
        let utc = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let local = (utc + 5 * 3600 + 30 * 60) % 86_400;
        format!("{:02}:{:02}", local / 3600, (local / 60) % 60)
    };
    // A minute can turn between the two reads: three tries, one must agree.
    let mut seen = Vec::new();
    for _ in 0..3 {
        let (want, got) = (expected(), face());
        if want == got {
            return;
        }
        seen.push((want, got));
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    panic!("the wall clock is not the host's local time (UTC+05:30): (expected, drawn) {seen:?}");
}
