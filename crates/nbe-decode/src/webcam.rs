//! The show as a camera of this Mac (SPEC v0.4.46 row 51).
//!
//! A camera other programs can choose is a system extension, and macOS takes
//! one only from a developer Apple has given an identity to. OBS has one, and
//! its camera takes pictures from any program: it has a second stream, a
//! *sink*, that is written to where the first is read from. This module writes
//! the show's pictures into it. Nothing of OBS runs for that but the camera
//! itself, which macOS starts and stops.
//!
//! The contract of each call here: a property's size is the size of the type
//! it is read into, every `OSStatus` is checked, and a picture put on the
//! queue is retained for the one who takes it off.

use std::ffi::c_void;
use std::ptr::{null, NonNull};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_media::{
    kCMTimeInvalid, CMClock, CMFormatDescription, CMSampleBuffer, CMSampleTimingInfo,
    CMSimpleQueue, CMTime, CMVideoFormatDescriptionCreateForImageBuffer,
};
use objc2_core_media_io::{
    kCMIODevicePropertyStreams, kCMIOHardwarePropertyDevices, kCMIOObjectPropertyElementMain,
    kCMIOObjectPropertyName, kCMIOObjectPropertyScopeGlobal, kCMIOObjectSystemObject,
    kCMIOStreamPropertyDirection, CMIODeviceStartStream, CMIODeviceStopStream,
    CMIOObjectGetPropertyData, CMIOObjectGetPropertyDataSize, CMIOObjectPropertyAddress,
    CMIOStreamCopyBufferQueue, CMIOStreamID,
};

use crate::zerocopy::SharedSurface;

/// The camera the show goes to, as other programs list it.
pub const CAMERA: &str = "OBS Virtual Camera";

/// A stream that is written to.
const SINK: u32 = 0;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WebcamError {
    /// This Mac has no such camera.
    #[error("this Mac has no camera called {CAMERA}")]
    Missing,
    /// macOS did not do it.
    #[error("the camera did not start ({call}: {status})")]
    Refused { call: &'static str, status: i32 },
}

fn ask(call: &'static str, status: i32) -> Result<(), WebcamError> {
    match status {
        0 => Ok(()),
        status => Err(WebcamError::Refused { call, status }),
    }
}

fn address(selector: u32) -> CMIOObjectPropertyAddress {
    CMIOObjectPropertyAddress {
        mSelector: selector,
        mScope: kCMIOObjectPropertyScopeGlobal,
        mElement: kCMIOObjectPropertyElementMain,
    }
}

/// A property that is a list of numbers; empty when it cannot be read.
fn numbers(object: u32, selector: u32) -> Vec<u32> {
    let at = address(selector);
    let mut size = 0u32;
    // SAFETY: a valid address, no qualifier, and a size to write to.
    let r = unsafe { CMIOObjectGetPropertyDataSize(object, &at, 0, null(), &mut size) };
    let count = size as usize / size_of::<u32>();
    if r != 0 || count == 0 {
        return Vec::new();
    }
    let mut out = vec![0u32; count];
    let mut used = 0u32;
    // SAFETY: `out` has room for the size that is given.
    let r = unsafe {
        let room = (count * size_of::<u32>()) as u32;
        let to = out.as_mut_ptr().cast::<c_void>();
        CMIOObjectGetPropertyData(object, &at, 0, null(), room, &mut used, to)
    };
    if r != 0 {
        return Vec::new();
    }
    out.truncate(used as usize / size_of::<u32>());
    out
}

fn name(object: u32) -> Option<String> {
    let at = address(kCMIOObjectPropertyName);
    let mut text: *const CFString = null();
    let mut used = 0u32;
    // SAFETY: the property is one CFString, which the caller owns.
    let r = unsafe {
        let room = size_of::<*const CFString>() as u32;
        let to = (&raw mut text).cast::<c_void>();
        CMIOObjectGetPropertyData(object, &at, 0, null(), room, &mut used, to)
    };
    let text = NonNull::new(text.cast_mut()).filter(|_| r == 0)?;
    // SAFETY: as above: a +1 reference, released with `text`.
    Some(unsafe { CFRetained::from_raw(text) }.to_string())
}

/// The camera's device and the stream of it that is written to.
fn find(camera: &str) -> Option<(u32, CMIOStreamID)> {
    numbers(kCMIOObjectSystemObject, kCMIOHardwarePropertyDevices)
        .into_iter()
        .filter(|&d| name(d).as_deref() == Some(camera))
        .find_map(|device| {
            let sink = numbers(device, kCMIODevicePropertyStreams)
                .into_iter()
                .find(|&s| numbers(s, kCMIOStreamPropertyDirection).first() == Some(&SINK));
            sink.map(|s| (device, s))
        })
}

/// Nothing is to be done when a picture is taken off the queue: the next one
/// comes with the next frame.
unsafe extern "C-unwind" fn taken(_: CMIOStreamID, _: *mut c_void, _: *mut c_void) {}

/// One camera is open at a time in this program: turned off and at once on
/// again, the one before would otherwise stop the stream of the next.
#[derive(Debug)]
struct Turn;

static TAKEN: Mutex<bool> = Mutex::new(false);
static FREE: Condvar = Condvar::new();

impl Turn {
    /// Waits for the one before to close: a moment.
    fn take() -> Result<Self, WebcamError> {
        let taken = TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut taken, late) = FREE
            .wait_timeout_while(taken, Duration::from_secs(5), |t| *t)
            .unwrap_or_else(PoisonError::into_inner);
        if late.timed_out() {
            let (call, status) = ("turn", 0);
            return Err(WebcamError::Refused { call, status });
        }
        *taken = true;
        Ok(Self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *TAKEN.lock().unwrap_or_else(PoisonError::into_inner) = false;
        FREE.notify_one();
    }
}

/// The camera, open to be written to. Closed when dropped.
#[derive(Debug)]
pub struct Webcam {
    device: u32,
    sink: CMIOStreamID,
    queue: CFRetained<CMSimpleQueue>,
    format: Option<CFRetained<CMFormatDescription>>,
    /// Given back last: after the stream has stopped.
    _turn: Turn,
}

// SAFETY: the queue is made to be filled on one thread and emptied on another,
// a format description does not change, and a `Webcam` is filled by the one
// thread that has it (`&mut self`).
unsafe impl Send for Webcam {}

impl Webcam {
    /// Find the camera and start it. May take some hundred milliseconds:
    /// macOS starts the camera's own process.
    pub fn open(camera: &str) -> Result<Self, WebcamError> {
        let (device, sink) = find(camera).ok_or(WebcamError::Missing)?;
        let _turn = Turn::take()?;
        let mut queue: *mut CMSimpleQueue = std::ptr::null_mut();
        // SAFETY: a stream of the system's, a callback that reads nothing it
        // is given, and a place for the queue, which the caller owns.
        let r = unsafe {
            let out = NonNull::from(&mut queue).as_ptr();
            CMIOStreamCopyBufferQueue(sink, Some(taken), std::ptr::null_mut(), out)
        };
        ask("queue", r)?;
        let queue = NonNull::new(queue).ok_or(WebcamError::Refused {
            call: "queue",
            status: 0,
        })?;
        // SAFETY: "copy": a +1 reference.
        let queue = unsafe { CFRetained::from_raw(queue) };
        // SAFETY: both ids are the system's.
        ask("start", unsafe { CMIODeviceStartStream(device, sink) })?;
        Ok(Self {
            device,
            sink,
            queue,
            format: None,
            _turn,
        })
    }

    /// Put `picture` in front of whoever watches, for one frame at `rate`.
    /// `false` when the camera has not taken the ones before: it is full.
    pub fn show(&mut self, picture: &SharedSurface, rate: u32) -> Result<bool, WebcamError> {
        let pixels = picture.pixel_buffer();
        if self.format.is_none() {
            let mut out: *const CMFormatDescription = null();
            // SAFETY: a pixel buffer, and a place for the description.
            let r = unsafe {
                let to = NonNull::from(&mut out);
                CMVideoFormatDescriptionCreateForImageBuffer(None, pixels, to)
            };
            ask("format", r)?;
            // SAFETY: "create": a +1 reference.
            self.format = NonNull::new(out.cast_mut()).map(|f| unsafe { CFRetained::from_raw(f) });
        }
        let Some(format) = &self.format else {
            return Ok(false);
        };
        // SAFETY: reads the host's clock.
        let now = unsafe { CMClock::host_time_clock().time() };
        let mut timing = CMSampleTimingInfo {
            // SAFETY: both are plain values.
            duration: unsafe { CMTime::new(1, rate.max(1) as i32) },
            presentationTimeStamp: now,
            decodeTimeStamp: unsafe { kCMTimeInvalid },
        };
        let mut sample: *mut CMSampleBuffer = std::ptr::null_mut();
        // SAFETY: everything that is passed lives through the call.
        let r = unsafe {
            let (at, to) = (NonNull::from(&mut timing), NonNull::from(&mut sample));
            CMSampleBuffer::create_ready_with_image_buffer(None, pixels, format, at, to)
        };
        ask("picture", r)?;
        let Some(sample) = NonNull::new(sample) else {
            return Ok(false);
        };
        // SAFETY: the queue holds a reference for the one who takes it off;
        // the +1 of "create" is that one, and is taken back when it is full.
        let full = unsafe { self.queue.enqueue(sample.cast()) } != 0;
        if full {
            drop(unsafe { CFRetained::from_raw(sample) });
        }
        Ok(!full)
    }
}

impl Drop for Webcam {
    fn drop(&mut self) {
        // SAFETY: the ids it was started with.
        let r = unsafe { CMIODeviceStopStream(self.device, self.sink) };
        if r != 0 {
            tracing::warn!(status = r, "the camera did not stop");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_one_waits_until_the_one_before_is_closed() {
        let first = Turn::take().unwrap();
        let next = std::thread::spawn(|| Turn::take().map(|_| std::time::Instant::now()));
        std::thread::sleep(Duration::from_millis(50));
        let closed = std::time::Instant::now();
        drop(first);
        assert!(next.join().unwrap().unwrap() >= closed);
    }

    #[test]
    fn a_camera_this_mac_does_not_have_is_missing() {
        let r = Webcam::open("no camera is called this");
        assert_eq!(r.err(), Some(WebcamError::Missing));
    }
}
