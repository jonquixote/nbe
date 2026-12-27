//! A picture shared with another process: one IOSurface, made on one side and
//! handed over to the other (SPEC v0.4.46 row 28; `handover`, row 50).
//!
//! The web page helper (`nbe-page`) writes a page's pictures into four of
//! these in turn and names the slot it finished; the render node's upload
//! thread reads the bytes straight out of it, so a 1080p picture crosses the
//! process boundary without being sent.
//!
//! It is here and not in `nbe-engine` because locking a surface and reading
//! its memory is FFI, and this crate is the workspace's one home for `unsafe`.

use std::ffi::c_void;

use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString};
use objc2_io_surface::{
    kIOSurfaceBytesPerElement, kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfaceWidth,
    IOSurfaceLockOptions, IOSurfaceRef,
};

/// `'BGRA'`, the byte order every live picture has.
const BGRA: u32 = 0x4247_5241;
/// No picture is larger than this on a side: an id that opens something else
/// is not believed.
const MAX_SIDE: usize = 8192;

/// One shared BGRA8 picture.
#[derive(Debug)]
pub struct SharedPicture {
    surface: CFRetained<IOSurfaceRef>,
    width: u32,
    height: u32,
    bytes_per_row: usize,
}

// SAFETY: an IOSurface exists to be shared between threads and processes; its
// reference counting, its use count and its lock are all thread-safe. The
// pixels are read and written only under that lock, in `read` and `write`.
unsafe impl Send for SharedPicture {}
unsafe impl Sync for SharedPicture {}

impl SharedPicture {
    /// The picture of this id: one this process made, or was handed. `None`
    /// when it has no such surface, or it is not a BGRA picture of a believable
    /// size.
    pub fn open(id: u32) -> Option<Self> {
        Self::of(IOSurfaceRef::lookup(id)?)
    }

    /// The picture a right to it is for, which another process sent. The
    /// right stays the caller's to let go.
    pub(crate) fn of_right(right: u32) -> Option<Self> {
        Self::of(IOSurfaceRef::lookup_from_mach_port(right)?)
    }

    /// A right to the picture, for another process: the caller's to send or to
    /// let go. As long as there is one, the picture counts as in use.
    #[cfg(test)]
    pub(crate) fn right(&self) -> u32 {
        self.surface.create_mach_port()
    }

    /// A picture of this process's own.
    pub fn create(width: u32, height: u32) -> Option<Self> {
        let keys: [&CFString; 4] = unsafe {
            [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfacePixelFormat,
            ]
        };
        let numbers = [
            CFNumber::new_i32(width as i32),
            CFNumber::new_i32(height as i32),
            CFNumber::new_i32(4),
            CFNumber::new_i32(BGRA as i32),
        ];
        let mut kp: Vec<*const c_void> = keys
            .iter()
            .map(|k| (*k) as *const CFString as *const _)
            .collect();
        let mut vp: Vec<*const c_void> = numbers
            .iter()
            .map(|v| (&**v) as *const CFNumber as *const _)
            .collect();
        // SAFETY: four keys and four values, each a live CF object for the
        // length of this call, which copies the pointers it is given; the
        // dictionary has no retain callbacks and does not outlive them.
        let dict = unsafe {
            CFDictionary::new(
                None,
                kp.as_mut_ptr(),
                vp.as_mut_ptr(),
                kp.len() as isize,
                std::ptr::null(),
                std::ptr::null(),
            )
        }?;
        // SAFETY: the dictionary holds only the documented keys and types.
        Self::of(unsafe { IOSurfaceRef::new(&dict) }?)
    }

    fn of(surface: CFRetained<IOSurfaceRef>) -> Option<Self> {
        let (width, height, bytes_per_row) =
            (surface.width(), surface.height(), surface.bytes_per_row());
        let believable = (1..=MAX_SIDE).contains(&width)
            && (1..=MAX_SIDE).contains(&height)
            && surface.pixel_format() == BGRA
            && bytes_per_row >= width * 4
            && surface.alloc_size() >= bytes_per_row * height;
        believable.then_some(Self {
            width: width as u32,
            height: height as u32,
            bytes_per_row,
            surface,
        })
    }

    pub fn id(&self) -> u32 {
        self.surface.id()
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The picture's bytes and the length of one row, for the length of `f`.
    /// While it runs the surface counts as in use, so its writer steps over
    /// it. `None` when the surface could not be locked.
    pub fn read<R>(&self, f: impl FnOnce(&[u8], u32) -> R) -> Option<R> {
        self.surface.increment_use_count();
        let mut seed = 0u32;
        // SAFETY: a valid surface and a valid out-pointer; paired with the
        // unlock below, with the same options.
        let locked = unsafe { self.surface.lock(IOSurfaceLockOptions::ReadOnly, &mut seed) } == 0;
        let out = locked.then(|| {
            // SAFETY: the base address is mapped while the lock is held, for
            // at least `bytes_per_row * height` bytes (checked against the
            // allocation in `of`). The other process does not write a surface
            // that is in use, and writes three others before it returns to
            // this one, so the bytes do not change under the slice.
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    self.surface.base_address().as_ptr() as *const u8,
                    self.bytes_per_row * self.height as usize,
                )
            };
            let r = f(bytes, self.bytes_per_row as u32);
            // SAFETY: the lock taken above, by this thread.
            unsafe {
                self.surface
                    .unlock(IOSurfaceLockOptions::ReadOnly, &mut seed)
            };
            r
        });
        self.surface.decrement_use_count();
        out
    }

    /// Writes the picture: `f` has its bytes and the length of one row.
    /// Whether it was written.
    pub fn write(&self, f: impl FnOnce(&mut [u8], u32)) -> bool {
        let mut seed = 0u32;
        // SAFETY: as in `read`.
        if unsafe { self.surface.lock(IOSurfaceLockOptions::empty(), &mut seed) } != 0 {
            return false;
        }
        // SAFETY: as in `read`; the lock for writing is held.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                self.surface.base_address().as_ptr() as *mut u8,
                self.bytes_per_row * self.height as usize,
            )
        };
        f(bytes, self.bytes_per_row as u32);
        // SAFETY: the lock taken above, by this thread.
        unsafe {
            self.surface
                .unlock(IOSurfaceLockOptions::empty(), &mut seed)
        };
        true
    }

    /// Whether anyone, in any process, is using the picture.
    pub fn in_use(&self) -> bool {
        self.surface.is_in_use()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_opened_by_its_id_is_the_same_picture() {
        let mine = SharedPicture::create(64, 32).expect("a surface");
        assert_eq!(mine.dimensions(), (64, 32));
        assert!(mine.write(|bytes, row| {
            for y in 0..32usize {
                for x in 0..64usize {
                    let i = y * row as usize + x * 4;
                    bytes[i..i + 4].copy_from_slice(&[x as u8, y as u8, 7, 255]);
                }
            }
        }));
        let theirs = SharedPicture::open(mine.id()).expect("opened by id");
        assert_eq!(theirs.dimensions(), (64, 32));
        let px = theirs
            .read(|bytes, row| {
                assert!(mine.in_use(), "in use while it is read");
                let i = 9 * row as usize + 40 * 4;
                [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
            })
            .expect("read");
        assert_eq!(px, [40, 9, 7, 255]);
        assert!(!mine.in_use(), "and free after");
    }

    #[test]
    fn an_id_no_one_has_opens_nothing() {
        assert!(SharedPicture::open(0).is_none());
        assert!(SharedPicture::open(u32::MAX).is_none());
    }
}
