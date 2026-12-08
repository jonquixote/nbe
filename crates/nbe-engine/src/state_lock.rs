//! A wait-time probe on the engine's shared state locks (the operator's go of
//! 2026-12-08). It measures; it never changes what is locked, in what order,
//! or for how long.
//!
//! [`StateMutex`] is a `std::sync::Mutex` with a name. `lock()` and
//! `try_lock()` take the same std lock and hand back the same results; the
//! guard is a [`StateGuard`], which derefs to the value like the std guard, so
//! every `.lock().unwrap()` call site reads as it did.
//!
//! Off unless `NBE_LOCK_TIMING=1`, the switch the wgpu-core probe uses
//! (`vendor/wgpu-core/src/lock/vanilla.rs`, NBE-LOCK), read once per process.
//! Off, an acquire pays one cached flag read and then the plain lock; the
//! guard's drop pays one `Option` check.
//!
//! On:
//! - every acquire stores its thread and the time in two relaxed atomics,
//!   inside the hold (the only work the probe adds there);
//! - `lock()` first tries without waiting; only when the lock is held does it
//!   time the blocking acquire;
//! - a wait of at least `NBE_LOCK_TIMING_MS` (default 10) is logged at warn,
//!   target `nbe_state_lock`, AFTER the waiter's guard is released, so the
//!   log write is never inside the hold:
//!   `NBE-STATE-LOCK <lock> waited <ms> ms on thread <waiter>; last holder
//!   <thread>, holding for <ms> ms when the wait began`;
//! - per lock, the waits of 1 ms or more, the waits at the threshold, and the
//!   longest wait with its waiter and holder are kept for
//!   [`crate::state::EngineState::lock_wait_summary`], logged as
//!   `NBE-STATE-LOCK-SUMMARY`.
//!
//! The probe adds no lock: thread names sit in a fixed table of `OnceLock`s,
//! each written once by its own thread and only read by others, and the
//! counters are atomics. "Last holder" is the last thread to acquire; if a
//! wait begins between another thread's acquire and its stores, the line
//! names the acquirer before it.

use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{
    LockResult, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError, TryLockResult,
};
use std::time::Instant;

/// `NBE_LOCK_TIMING=1`, read once per process.
pub fn enabled() -> bool {
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| std::env::var("NBE_LOCK_TIMING").as_deref() == Ok("1"))
}

fn threshold_ns() -> u64 {
    static T: OnceLock<u64> = OnceLock::new();
    *T.get_or_init(|| {
        std::env::var("NBE_LOCK_TIMING_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(10)
            * 1_000_000
    })
}

/// Nanoseconds since the first call, plus one: 0 means "never".
fn now_ns() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

const NAME_SLOTS: usize = 1024;
static NEXT_THREAD: AtomicU64 = AtomicU64::new(1);
#[allow(clippy::declare_interior_mutable_const)]
const NO_NAME: OnceLock<String> = OnceLock::new();
static THREAD_NAMES: [OnceLock<String>; NAME_SLOTS] = [NO_NAME; NAME_SLOTS];

thread_local! {
    static ME: u64 = {
        let id = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
        if let Some(slot) = THREAD_NAMES.get(id as usize) {
            let _ = slot.set(std::thread::current().name().unwrap_or("<unnamed>").to_string());
        }
        id
    };
}

fn me() -> u64 {
    ME.with(|id| *id)
}

fn name_of(id: u64) -> String {
    if id == 0 {
        return "<none>".into();
    }
    match THREAD_NAMES.get(id as usize).and_then(OnceLock::get) {
        Some(n) => format!("{n}#{id}"),
        None => format!("#{id}"),
    }
}

/// A named `std::sync::Mutex` whose waits the probe can see.
pub struct StateMutex<T> {
    name: &'static str,
    inner: Mutex<T>,
    /// The last acquirer's thread (0: none yet) and when it acquired.
    holder: AtomicU64,
    held_since_ns: AtomicU64,
    waits_1ms: AtomicU64,
    waits_at_threshold: AtomicU64,
    max_wait_ns: AtomicU64,
    max_waiter: AtomicU64,
    max_holder: AtomicU64,
}

/// The guard [`StateMutex::lock`] and [`StateMutex::try_lock`] return: the std
/// guard, plus a wait line to log once the std guard is released.
pub struct StateGuard<'a, T> {
    guard: Option<MutexGuard<'a, T>>,
    report: Option<String>,
}

impl<T> Deref for StateGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.guard.as_deref().expect("held until drop")
    }
}

impl<T> DerefMut for StateGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.guard.as_deref_mut().expect("held until drop")
    }
}

impl<T> Drop for StateGuard<'_, T> {
    fn drop(&mut self) {
        // Release first; the line is written outside the hold.
        drop(self.guard.take());
        if let Some(line) = self.report.take() {
            tracing::warn!(target: "nbe_state_lock", "{line}");
        }
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for StateGuard<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&**self, f)
    }
}

fn wrap<T>(guard: MutexGuard<'_, T>, report: Option<String>) -> StateGuard<'_, T> {
    StateGuard {
        guard: Some(guard),
        report,
    }
}

fn wrap_result<'a, T>(
    result: LockResult<MutexGuard<'a, T>>,
    report: Option<String>,
) -> LockResult<StateGuard<'a, T>> {
    match result {
        Ok(g) => Ok(wrap(g, report)),
        Err(p) => Err(PoisonError::new(wrap(p.into_inner(), report))),
    }
}

/// One lock's line in the summary.
#[derive(Debug, Clone, PartialEq)]
pub struct LockWaits {
    pub name: &'static str,
    pub waits_1ms: u64,
    pub waits_at_threshold: u64,
    pub max_wait_ms: f64,
    pub max_waiter: String,
    pub max_holder: String,
}

impl<T> StateMutex<T> {
    pub const fn new(name: &'static str, value: T) -> Self {
        Self {
            name,
            inner: Mutex::new(value),
            holder: AtomicU64::new(0),
            held_since_ns: AtomicU64::new(0),
            waits_1ms: AtomicU64::new(0),
            waits_at_threshold: AtomicU64::new(0),
            max_wait_ns: AtomicU64::new(0),
            max_waiter: AtomicU64::new(0),
            max_holder: AtomicU64::new(0),
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    fn note_acquire(&self) {
        self.holder.store(me(), Ordering::Relaxed);
        self.held_since_ns.store(now_ns(), Ordering::Relaxed);
    }

    /// `std::sync::Mutex::lock`: the same lock, the same result.
    pub fn lock(&self) -> LockResult<StateGuard<'_, T>> {
        if !enabled() {
            return wrap_result(self.inner.lock(), None);
        }
        match self.inner.try_lock() {
            Ok(guard) => {
                self.note_acquire();
                return Ok(wrap(guard, None));
            }
            Err(TryLockError::Poisoned(p)) => {
                self.note_acquire();
                return Err(PoisonError::new(wrap(p.into_inner(), None)));
            }
            Err(TryLockError::WouldBlock) => {}
        }
        let holder = self.holder.load(Ordering::Relaxed);
        let held_since = self.held_since_ns.load(Ordering::Relaxed);
        let began = now_ns();
        let result = self.inner.lock();
        let waited = now_ns().saturating_sub(began);
        self.note_acquire();
        let report = self.record(waited, holder, began.saturating_sub(held_since));
        wrap_result(result, report)
    }

    /// `std::sync::Mutex::try_lock`: the same lock, the same result. Never
    /// waits, so never reports; it does record its acquire as the last holder.
    pub fn try_lock(&self) -> TryLockResult<StateGuard<'_, T>> {
        match self.inner.try_lock() {
            Ok(g) => {
                if enabled() {
                    self.note_acquire();
                }
                Ok(wrap(g, None))
            }
            Err(TryLockError::Poisoned(p)) => {
                if enabled() {
                    self.note_acquire();
                }
                Err(TryLockError::Poisoned(PoisonError::new(wrap(
                    p.into_inner(),
                    None,
                ))))
            }
            Err(TryLockError::WouldBlock) => Err(TryLockError::WouldBlock),
        }
    }

    /// Counts the wait; returns the line to log, if it reached the threshold.
    fn record(&self, waited_ns: u64, holder: u64, held_for_ns: u64) -> Option<String> {
        if waited_ns >= 1_000_000 {
            self.waits_1ms.fetch_add(1, Ordering::Relaxed);
        }
        let waiter = me();
        if waited_ns > self.max_wait_ns.load(Ordering::Relaxed) {
            self.max_wait_ns.store(waited_ns, Ordering::Relaxed);
            self.max_waiter.store(waiter, Ordering::Relaxed);
            self.max_holder.store(holder, Ordering::Relaxed);
        }
        if waited_ns < threshold_ns() {
            return None;
        }
        self.waits_at_threshold.fetch_add(1, Ordering::Relaxed);
        Some(format!(
            "NBE-STATE-LOCK {} waited {:.3} ms on thread {}; last holder {}, holding for {:.3} ms when the wait began",
            self.name,
            waited_ns as f64 / 1e6,
            name_of(waiter),
            name_of(holder),
            held_for_ns as f64 / 1e6,
        ))
    }

    /// This lock's waits so far.
    pub fn waits(&self) -> LockWaits {
        LockWaits {
            name: self.name,
            waits_1ms: self.waits_1ms.load(Ordering::Relaxed),
            waits_at_threshold: self.waits_at_threshold.load(Ordering::Relaxed),
            max_wait_ms: self.max_wait_ns.load(Ordering::Relaxed) as f64 / 1e6,
            max_waiter: name_of(self.max_waiter.load(Ordering::Relaxed)),
            max_holder: name_of(self.max_holder.load(Ordering::Relaxed)),
        }
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for StateMutex<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateMutex")
            .field("name", &self.name)
            .field("inner", &self.inner)
            .finish()
    }
}

/// The summary line for a set of locks: `NBE-STATE-LOCK-SUMMARY` then, per
/// lock, `<name> waits>=1ms <n> waits>=threshold <n> max <ms> ms (<waiter>
/// waiting on <holder>)`. Says `probe off` when `NBE_LOCK_TIMING` is not 1, so
/// a quiet log is never mistaken for a watched one.
pub fn summary_line(locks: &[LockWaits]) -> String {
    if !enabled() {
        return "NBE-STATE-LOCK-SUMMARY probe off (NBE_LOCK_TIMING is not 1)".into();
    }
    let parts: Vec<String> = locks
        .iter()
        .map(|l| {
            if l.max_wait_ms > 0.0 {
                format!(
                    "{} waits>=1ms {} waits>=threshold {} max {:.3} ms ({} waiting on {})",
                    l.name,
                    l.waits_1ms,
                    l.waits_at_threshold,
                    l.max_wait_ms,
                    l.max_waiter,
                    l.max_holder
                )
            } else {
                format!("{} waits>=1ms 0 waits>=threshold 0 max 0 ms", l.name)
            }
        })
        .collect();
    format!(
        "NBE-STATE-LOCK-SUMMARY threshold {} ms; {}",
        threshold_ns() / 1_000_000,
        parts.join("; ")
    )
}
