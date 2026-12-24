//! Keeping the Mac awake (SPEC v0.4.46 row 47, Finding R14).
//!
//! A Mac that nobody touches turns its display off, and then sleeps. An app
//! that must not be interrupted says so to macOS with a power assertion. It
//! changes no setting, `pmset -g assertions` names who holds one, and it ends
//! with the process if not before.
//!
//! It lives here because the workspace denies `unsafe_code` everywhere but
//! this crate, and IOKit's calls are FFI.

/// Held: the display does not turn off, nor does the Mac sleep, for want of a
/// hand on it. Closing the lid, the Apple menu and an empty battery still do.
#[derive(Debug)]
pub struct Awake {
    #[cfg(target_os = "macos")]
    id: u32,
}

#[cfg(target_os = "macos")]
mod iokit {
    use objc2_core_foundation::CFString;

    // `IOKit/pwr_mgt/IOPMLib.h`.
    pub const LEVEL_ON: u32 = 255;
    /// `kIOPMAssertPreventUserIdleDisplaySleep`: "While the display is
    /// prevented from dimming, the system cannot go into idle sleep."
    pub const DISPLAY: &str = "PreventUserIdleDisplaySleep";

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        pub fn IOPMAssertionCreateWithName(
            kind: *const CFString,
            level: u32,
            name: *const CFString,
            id: *mut u32,
        ) -> i32;
        pub fn IOPMAssertionRelease(id: u32) -> i32;
    }
}

impl Awake {
    /// `why` is what `pmset -g assertions` shows. An error is IOKit's code.
    #[cfg(target_os = "macos")]
    pub fn hold(why: &str) -> Result<Self, i32> {
        use objc2_core_foundation::CFString;
        let (kind, name) = (CFString::from_str(iokit::DISPLAY), CFString::from_str(why));
        let mut id = 0;
        // SAFETY: two CFStrings that live past the call, which copies what it
        // keeps, and a pointer to a local it writes the id to.
        let r =
            unsafe { iokit::IOPMAssertionCreateWithName(&*kind, iokit::LEVEL_ON, &*name, &mut id) };
        if r == 0 {
            Ok(Self { id })
        } else {
            Err(r)
        }
    }

    /// Nothing to hold where there is no IOKit.
    #[cfg(not(target_os = "macos"))]
    pub fn hold(_why: &str) -> Result<Self, i32> {
        Ok(Self {})
    }
}

#[cfg(target_os = "macos")]
impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: the id is of an assertion this value made, let go of once.
        unsafe { iokit::IOPMAssertionRelease(self.id) };
    }
}
