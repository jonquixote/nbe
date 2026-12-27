//! How a helper's pictures come to this process and to no other (SPEC v0.4.46
//! row 50).
//!
//! A surface any process may open by its id is open to every program of this
//! Mac, also to one macOS does not let see the screen. So the helper makes
//! surfaces that are its own, and sends the right to each to the one process
//! that waits for them: a Mach message to a name this process has checked in
//! with macOS. The name may be known; what matters is who sent, and that is
//! macOS's word: a message from any other process is let go unread.
//!
//! It is here for the reason `surface` is: Mach messages are FFI.

use std::ffi::CString;
use std::sync::atomic::{AtomicU32, Ordering};

use mach2::bootstrap::{bootstrap_check_in, bootstrap_port};
use mach2::mach_port::mach_port_mod_refs;
use mach2::message::{
    mach_msg, mach_msg_audit_trailer_t, mach_msg_base_t, mach_msg_destroy, mach_msg_header_t,
    mach_msg_port_descriptor_t, MACH_MSGH_BITS_COMPLEX, MACH_MSG_PORT_DESCRIPTOR, MACH_RCV_MSG,
    MACH_RCV_TIMED_OUT, MACH_RCV_TIMEOUT, MACH_RCV_TRAILER_AUDIT,
};
use mach2::port::{mach_port_t, MACH_PORT_NULL, MACH_PORT_RIGHT_RECEIVE};
use mach2::traps::mach_task_self;

use crate::surface::SharedPicture;

/// The most surfaces one message has.
const MOST: usize = 8;
/// A message's length in 8-byte words, with what macOS says of its sender.
const WORDS: usize = (size_of::<mach_msg_base_t>()
    + MOST * size_of::<mach_msg_port_descriptor_t>()
    + size_of::<mach_msg_audit_trailer_t>())
.div_ceil(8);
/// Messages looked at in one go. More than a helper ever sends, and an end to
/// it when some program sends without one.
const LOOKED_AT: usize = 64;

/// A place one other process hands its pictures over at.
#[derive(Debug)]
pub struct Handover {
    port: mach_port_t,
    name: String,
}

impl Handover {
    /// A new place, under a name of its own. `None` when macOS gives none.
    pub fn open() -> Option<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        // Another program may sit on a name; it cannot sit on all of them.
        (0..8).find_map(|_| {
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("nbe.page.{}.{n}", std::process::id());
            let c = CString::new(name.as_str()).ok()?;
            let mut port = MACH_PORT_NULL;
            // SAFETY: a name with its end, and a valid out-pointer.
            let r = unsafe { bootstrap_check_in(bootstrap_port, c.as_ptr(), &mut port) };
            (r == 0 && port != MACH_PORT_NULL).then_some(Self { port, name })
        })
    }

    /// What the other process looks it up by.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The pictures the process `from` has handed over by now, in its order.
    /// Does not wait. While they are held, `SharedPicture::open` finds each by
    /// its id in this process.
    pub fn take(&self, from: u32) -> Vec<SharedPicture> {
        for _ in 0..LOOKED_AT {
            let mut words = [0u64; WORDS];
            let head = words.as_mut_ptr().cast::<mach_msg_header_t>();
            // SAFETY: the buffer is aligned for a header and as long as said;
            // the port is this value's own.
            let got = unsafe {
                mach_msg(
                    head,
                    MACH_RCV_MSG | MACH_RCV_TIMEOUT | ((MACH_RCV_TRAILER_AUDIT as i32) << 24),
                    0,
                    size_of_val(&words) as u32,
                    self.port,
                    0,
                    MACH_PORT_NULL,
                )
            };
            if got == MACH_RCV_TIMED_OUT {
                break;
            }
            // One that is too long was let go by macOS.
            if got != 0 {
                continue;
            }
            let pictures = if sender(&words) == Some(from) {
                rights(&words).filter_map(SharedPicture::of_right).collect()
            } else {
                Vec::new()
            };
            // SAFETY: a message just received, whose rights nothing has kept:
            // a picture holds its surface, not the right to it. As long as a
            // right is there, the surface counts as in use.
            unsafe { mach_msg_destroy(head) };
            if !pictures.is_empty() {
                return pictures;
            }
        }
        Vec::new()
    }
}

impl Drop for Handover {
    fn drop(&mut self) {
        // SAFETY: the receive right `open` was given, let go once.
        unsafe { mach_port_mod_refs(mach_task_self(), self.port, MACH_PORT_RIGHT_RECEIVE, -1) };
    }
}

/// A `T` at `at` bytes into a message, if it is all inside.
fn part<T: Copy>(words: &[u64; WORDS], at: usize) -> Option<T> {
    let whole = at.checked_add(size_of::<T>())? <= size_of_val(words);
    // SAFETY: inside the buffer; the message's parts are plain numbers, for
    // which any bytes will do; read without asking for alignment.
    whole.then(|| unsafe {
        words
            .as_ptr()
            .cast::<u8>()
            .add(at)
            .cast::<T>()
            .read_unaligned()
    })
}

/// The process a message came from, as macOS has it: the sixth word of the
/// audit token, which follows the message.
fn sender(words: &[u64; WORDS]) -> Option<u32> {
    let header: mach_msg_header_t = part(words, 0)?;
    let after = (header.msgh_size as usize).next_multiple_of(4);
    let trailer: mach_msg_audit_trailer_t = part(words, after)?;
    let whole = trailer.msgh_trailer_size as usize >= size_of::<mach_msg_audit_trailer_t>();
    whole.then_some(trailer.msgh_audit.val[5])
}

/// The rights a message carries, as far as they are nothing but rights.
fn rights(words: &[u64; WORDS]) -> impl Iterator<Item = mach_port_t> + '_ {
    let base: Option<mach_msg_base_t> = part(words, 0);
    let count = base
        .filter(|b| b.header.msgh_bits & MACH_MSGH_BITS_COMPLEX != 0)
        .map_or(0, |b| b.body.msgh_descriptor_count as usize);
    (0..count.min(MOST))
        .map_while(|i| {
            let at = size_of::<mach_msg_base_t>() + i * size_of::<mach_msg_port_descriptor_t>();
            part::<mach_msg_port_descriptor_t>(words, at)
        })
        .take_while(|d| u32::from(d.type_) == MACH_MSG_PORT_DESCRIPTOR)
        .map(|d| d.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mach2::bootstrap::bootstrap_look_up;
    use mach2::mach_port::mach_port_deallocate;
    use mach2::message::{
        MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MOVE_SEND, MACH_SEND_MSG, MACH_SEND_TIMEOUT,
    };
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    /// The other side, as the helper does it in Swift.
    fn give(name: &str, pictures: &[&SharedPicture]) {
        let c = CString::new(name).unwrap();
        let mut to = MACH_PORT_NULL;
        let mut words = [0u64; WORDS];
        let base = size_of::<mach_msg_base_t>();
        let each = size_of::<mach_msg_port_descriptor_t>();
        let size = (base + pictures.len() * each) as u32;
        // SAFETY: a message laid out in a buffer of its own, longer than it.
        unsafe {
            assert_eq!(bootstrap_look_up(bootstrap_port, c.as_ptr(), &mut to), 0);
            let m = words.as_mut_ptr().cast::<u8>();
            let mut b: mach_msg_base_t = std::mem::zeroed();
            b.header.msgh_bits = MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND;
            b.header.msgh_size = size;
            b.header.msgh_remote_port = to;
            b.body.msgh_descriptor_count = pictures.len() as u32;
            m.cast::<mach_msg_base_t>().write_unaligned(b);
            for (i, p) in pictures.iter().enumerate() {
                let mut d: mach_msg_port_descriptor_t = std::mem::zeroed();
                d.name = p.right();
                d.disposition = MACH_MSG_TYPE_MOVE_SEND as u8;
                d.type_ = MACH_MSG_PORT_DESCRIPTOR as u8;
                m.add(base + i * each)
                    .cast::<mach_msg_port_descriptor_t>()
                    .write_unaligned(d);
            }
            let options = MACH_SEND_MSG | MACH_SEND_TIMEOUT;
            let sent = mach_msg(m.cast(), options, size, 0, 0, 1000, 0);
            assert_eq!(sent, 0, "sent");
            mach_port_deallocate(mach_task_self(), to);
        }
    }

    fn picture(v: u8) -> SharedPicture {
        let p = SharedPicture::create(64, 32).expect("a surface");
        assert!(p.write(|bytes, _| bytes.fill(v)));
        p
    }

    fn first_byte(p: &SharedPicture) -> u8 {
        p.read(|b, _| b[0]).expect("read")
    }

    /// A picture another process made is not to be had by its id, by this
    /// process or any, until it is handed over; then it is the same picture.
    #[test]
    fn a_picture_is_seen_by_the_one_it_is_handed_to() {
        const NAME: &str = "NBE_TEST_HANDOVER";
        if let Ok(name) = std::env::var(NAME) {
            // The other process.
            let mine = [picture(7), picture(9)];
            println!("ids {} {}", mine[0].id(), mine[1].id());
            let mut go = String::new();
            std::io::stdin().read_line(&mut go).unwrap();
            give(&name, &[&mine[0], &mine[1]]);
            println!("given");
            std::io::stdin().read_line(&mut go).unwrap();
            println!("in use {}", mine[0].in_use());
            return;
        }
        let place = Handover::open().expect("a place");
        let test = "handover::tests::a_picture_is_seen_by_the_one_it_is_handed_to";
        let mut other = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env(NAME, place.name())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut go = other.stdin.take().unwrap();
        let mut said = BufReader::new(other.stdout.take().unwrap()).lines();
        let mut hear = |what: &str| loop {
            let line = said.next().expect("the other says it").unwrap();
            if let Some(at) = line.find(what) {
                return line[at + what.len()..].trim().to_string();
            }
        };
        let ids: Vec<u32> = hear("ids ")
            .split(' ')
            .map(|id| id.parse().unwrap())
            .collect();
        assert!(SharedPicture::open(ids[0]).is_none(), "its id is no key");
        assert!(place.take(other.id()).is_empty(), "nothing yet, no wait");
        writeln!(go, "go").unwrap();
        hear("given");
        let got = place.take(other.id());
        assert_eq!(got.iter().map(SharedPicture::id).collect::<Vec<_>>(), ids);
        assert_eq!(got.iter().map(first_byte).collect::<Vec<_>>(), [7, 9]);
        let by_id = SharedPicture::open(ids[1]).expect("by its id, once it is here");
        assert_eq!(first_byte(&by_id), 9);
        writeln!(go, "go").unwrap();
        assert_eq!(hear("in use "), "false", "its maker may write it again");
        assert!(other.wait().unwrap().success());
    }

    #[test]
    fn what_another_process_sends_is_let_go() {
        let place = Handover::open().expect("a place");
        let mine = picture(3);
        give(place.name(), &[&mine]);
        assert!(place.take(std::process::id() + 1).is_empty(), "not from it");
        assert!(!mine.in_use(), "and nothing of it is kept");
        assert!(place.take(std::process::id()).is_empty(), "nor kept back");
        give(place.name(), &[&mine]);
        let got = place.take(std::process::id());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id(), mine.id());
    }

    #[test]
    fn each_place_has_a_name_of_its_own_and_takes_it_along() {
        let (a, b) = (Handover::open().unwrap(), Handover::open().unwrap());
        assert_ne!(a.name(), b.name());
        let c = CString::new(a.name()).unwrap();
        drop(a);
        let mut to = MACH_PORT_NULL;
        // SAFETY: a name with its end, and a valid out-pointer.
        let r = unsafe { bootstrap_look_up(bootstrap_port, c.as_ptr(), &mut to) };
        assert_ne!(r, 0, "gone with it");
    }
}
