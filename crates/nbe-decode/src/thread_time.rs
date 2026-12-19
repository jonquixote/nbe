//! The calling thread's own CPU time (R21's diagnostic, the user's ruling of
//! 2026-11-14).
//!
//! A render phase that takes 50 ms of wall time either did 50 ms of work or
//! spent most of it off the CPU (descheduled, or blocked on a lock). Wall time
//! cannot tell the two apart; the thread's CPU clock can. This reads
//! `CLOCK_THREAD_CPUTIME_ID`, which counts only the time the calling thread
//! itself ran.
//!
//! It lives here because the workspace denies `unsafe_code` everywhere but
//! this crate, and `clock_gettime` is an FFI call. It hands out a plain
//! `Duration`.

use std::time::Duration;

/// CPU time the calling thread has run so far. `Duration::ZERO` if the clock
/// cannot be read (it can on every macOS this engine supports).
pub fn thread_cpu_time() -> Duration {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `clock_gettime` writes one `timespec` through a valid pointer
    // to a local; CLOCK_THREAD_CPUTIME_ID needs no other argument.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    if rc != 0 {
        return Duration::ZERO;
    }
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

/// CPU time the whole process has run so far, every thread summed
/// (`CLOCK_PROCESS_CPUTIME_ID`): the engine's load on the machine, for
/// `engineCpuPercent` (SPEC v0.4.26 row 1). `Duration::ZERO` if the clock
/// cannot be read.
pub fn process_cpu_time() -> Duration {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: as `thread_cpu_time`: one `timespec` written through a valid
    // pointer to a local.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    if rc != 0 {
        return Duration::ZERO;
    }
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

#[cfg(test)]
mod tests {
    use super::{process_cpu_time, thread_cpu_time};
    use std::time::{Duration, Instant};

    /// Sleeping costs wall time and almost no CPU; spinning costs both. A
    /// clock that copied wall time would fail the first; one that read
    /// nothing would fail the second.
    #[test]
    fn the_thread_clock_counts_running_not_sleeping() {
        let c0 = thread_cpu_time();
        std::thread::sleep(Duration::from_millis(60));
        let slept = thread_cpu_time() - c0;
        assert!(
            slept < Duration::from_millis(20),
            "60 ms asleep counted {slept:?} of CPU"
        );

        let c1 = thread_cpu_time();
        let t1 = Instant::now();
        let mut x = 0u64;
        while t1.elapsed() < Duration::from_millis(60) {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        }
        std::hint::black_box(x);
        let spun = thread_cpu_time() - c1;
        assert!(
            spun > Duration::from_millis(20),
            "60 ms of spinning counted only {spun:?} of CPU"
        );
    }

    /// The process clock counts every thread: two threads spinning 60 ms
    /// each count well over what the calling thread alone did. A process
    /// clock that read the thread clock, or nothing, fails.
    #[test]
    fn the_process_clock_counts_every_thread() {
        fn spin(d: Duration) {
            let t0 = Instant::now();
            let mut x = 0u64;
            while t0.elapsed() < d {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            }
            std::hint::black_box(x);
        }
        // The other thread stays alive, blocked, until the process clock
        // has been read. On macOS the process clock is the terminated
        // threads' total plus a walk of the live threads, read one after the
        // other, and `join` returns before an exiting thread is folded into
        // the first: a thread exiting while the clock is read is in neither
        // (CI run 50454191129: process 59.72 ms, mine 59.25 ms, the other
        // thread's 59.75 ms missing). The test harness runs other tests'
        // threads in this process too, and one of those may exit during a
        // read, so the highest of three reads, a few ms apart, is taken; a
        // read that missed a thread is low, never high.
        let p0 = process_cpu_time();
        let c0 = thread_cpu_time();
        let (spun_tx, spun_rx) = std::sync::mpsc::channel();
        let (read_tx, read_rx) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            let c = thread_cpu_time();
            spin(Duration::from_millis(60));
            spun_tx.send(thread_cpu_time() - c).unwrap();
            let _ = read_rx.recv();
        });
        spin(Duration::from_millis(60));
        let other_spun = spun_rx.recv().unwrap();
        let mine = thread_cpu_time() - c0;
        let process = (0..3)
            .map(|i| {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(3));
                }
                process_cpu_time()
            })
            .max()
            .unwrap()
            - p0;
        read_tx.send(()).unwrap();
        other.join().unwrap();
        assert!(
            other_spun > Duration::from_millis(20),
            "the other thread barely ran: {other_spun:?}"
        );
        assert!(
            process >= mine + other_spun - Duration::from_millis(5),
            "process {process:?} < mine {mine:?} + the other thread's {other_spun:?}"
        );
    }
}
