//! Preview thumbnails for the local board (GUI PR 5; Johnny's ruling of
//! 2026-12-04: path c, "low-rate thumbnails", an interim local-monitor-only
//! exception to SPEC §5.8, behind a flag, off by default in dress and soak
//! runs, until the IOSurface/XPC path (b) carries the Preview instead).
//!
//! **Off unless `NBE_PREVIEW_THUMBS=<port>` is set.** With it set, the engine
//! listens on `127.0.0.1:<port>` (loopback only) and, while at least one
//! client is connected, reads the Preview (960x540 RGBA8) back five times a
//! second and sends each client the newest frame. With no client connected
//! nothing is read back: the render loop's whole cost is one atomic load a
//! frame.
//!
//! **One poller (#225, R42), and no added poll.** The render thread copies
//! the Preview into a staging buffer and asks for it mapped; it never waits.
//! The map callback fires inside the render thread's own `queue.submit`,
//! which completes finished work and runs every frame (the View and the
//! Preview draw every frame), so the readback adds no device poll: it does
//! not count itself into `PollSync::waiters`, whose frame-start poll once
//! held CI's render thread 40.5 ms (#241). Measured: a client receives frames
//! with no waiter registered (`preview_thumbs.rs`; the 2026-12-04 mutant that
//! removed the registration left every test green, which is how this was
//! found). The collector thread copies the bytes out and unmaps. No thread
//! but the render thread touches the device's poll.
//!
//! **What a client receives**, per frame: a 32-byte header, then
//! `width * height * 4` bytes of RGBA, rows top to bottom, no padding. The
//! header is little-endian: magic `NBEPVW01` (8 bytes), width (u32), height
//! (u32), sequence (u64), master frame (u64). A slow client skips frames;
//! nothing queues for it.

use crate::lock::LockExt;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::gpu::{aligned_bytes_per_row, Gpu};

/// The flag: the port to listen on, loopback only. Unset: off.
pub const THUMBS_ENV: &str = "NBE_PREVIEW_THUMBS";

/// Thumbnails a second.
pub const THUMBS_PER_SECOND: u32 = 5;

/// The header's magic.
pub const MAGIC: &[u8; 8] = b"NBEPVW01";

/// The header's length in bytes.
pub const HEADER_LEN: usize = 32;

/// The port `NBE_PREVIEW_THUMBS` names, or `None` (off). A value that is not
/// a port is off, said once by the caller.
pub fn port_from_env(value: Option<&str>) -> Option<u16> {
    value.and_then(|v| v.trim().parse::<u16>().ok())
}

/// Read back on frames where `frame % every == 0`.
pub fn every_nth(house_rate: u32) -> u64 {
    (house_rate / THUMBS_PER_SECOND).max(1) as u64
}

/// One Preview frame, tight rows.
#[derive(Debug)]
pub struct ThumbFrame {
    pub width: u32,
    pub height: u32,
    pub seq: u64,
    pub master_frame: u64,
    pub rgba: Vec<u8>,
}

impl ThumbFrame {
    /// The 32-byte header a client receives before the pixels.
    pub fn header(&self) -> [u8; HEADER_LEN] {
        let mut h = [0u8; HEADER_LEN];
        h[0..8].copy_from_slice(MAGIC);
        h[8..12].copy_from_slice(&self.width.to_le_bytes());
        h[12..16].copy_from_slice(&self.height.to_le_bytes());
        h[16..24].copy_from_slice(&self.seq.to_le_bytes());
        h[24..32].copy_from_slice(&self.master_frame.to_le_bytes());
        h
    }
}

const FREE: u8 = 0;
const IN_FLIGHT: u8 = 1;
const MAPPED: u8 = 2;
const FAILED: u8 = 3;

/// A staging buffer and where it stands.
struct Slot {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// The master frame its copy was taken on.
    frame: Arc<AtomicU64>,
    /// Its copy came from a BGRA target: the Preview drawn into a publish
    /// surface (v0.4.42 row 6). The collector swaps it to the RGBA the
    /// header promises.
    bgra: Arc<AtomicBool>,
}

/// What the render thread, the collector and the clients share.
struct Shared {
    latest: Mutex<Option<Arc<ThumbFrame>>>,
    /// Woken on a new frame (clients) and on a map callback (collector).
    wake: Condvar,
    clients: AtomicUsize,
    stop: AtomicBool,
    taken: AtomicU64,
    skipped: AtomicU64,
    sent: AtomicU64,
}

/// The counts, for tests and the start line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbCounts {
    /// Readbacks started on the render thread.
    pub taken: u64,
    /// Due frames skipped because both staging buffers were still busy.
    pub skipped: u64,
    /// Frames written to clients (one per client per frame).
    pub sent: u64,
    pub clients: usize,
}

pub struct ThumbServer {
    shared: Arc<Shared>,
    slots: Vec<Slot>,
    every: u64,
    port: u16,
    width: u32,
    height: u32,
    padded_row: u32,
}

impl Drop for ThumbServer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake.notify_all();
    }
}

impl ThumbServer {
    /// Listen on `127.0.0.1:port` (0: any free port; [`port`](Self::port)
    /// says which) and start the collector and the accept thread.
    pub fn start(
        gpu: &Gpu,
        preview: &wgpu::Texture,
        port: u16,
        house_rate: u32,
    ) -> std::io::Result<Self> {
        let listener = bind(port)?;
        let port = listener.local_addr()?.port();
        let (width, height) = (preview.width(), preview.height());
        let padded_row = aligned_bytes_per_row(width * 4);
        let slots: Vec<Slot> = (0..2)
            .map(|i| Slot {
                buffer: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(if i == 0 {
                        "preview-thumb-0"
                    } else {
                        "preview-thumb-1"
                    }),
                    size: padded_row as u64 * height as u64,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(FREE)),
                frame: Arc::new(AtomicU64::new(0)),
                bgra: Arc::new(AtomicBool::new(false)),
            })
            .collect();
        let shared = Arc::new(Shared {
            latest: Mutex::new(None),
            wake: Condvar::new(),
            clients: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            taken: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            sent: AtomicU64::new(0),
        });
        // The collector: copies a mapped buffer out, unmaps it, counts the
        // render thread's waiter out, and publishes the frame.
        let collect: Vec<CollectSlot> = slots
            .iter()
            .map(|s| {
                (
                    s.buffer.clone(),
                    s.state.clone(),
                    s.frame.clone(),
                    s.bgra.clone(),
                )
            })
            .collect();
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("nbe-thumbs-collect".into())
            .spawn(move || collector(sh, collect, width, height, padded_row))?;
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("nbe-thumbs-accept".into())
            .spawn(move || accept(listener, sh))?;
        tracing::warn!(
            port,
            per_second = THUMBS_PER_SECOND,
            width,
            height,
            "preview thumbnails ON (NBE_PREVIEW_THUMBS): loopback only, read back only while a client is connected; a local-monitor exception to SPEC §5.8, never for dress or soak runs"
        );
        Ok(Self {
            shared,
            slots,
            every: every_nth(house_rate),
            port,
            width,
            height,
            padded_row,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn counts(&self) -> ThumbCounts {
        ThumbCounts {
            taken: self.shared.taken.load(Ordering::SeqCst),
            skipped: self.shared.skipped.load(Ordering::SeqCst),
            sent: self.shared.sent.load(Ordering::SeqCst),
            clients: self.shared.clients.load(Ordering::SeqCst),
        }
    }

    /// The newest frame collected, if any (tests).
    pub fn latest(&self) -> Option<Arc<ThumbFrame>> {
        self.shared.latest.locked().clone()
    }

    /// On the render thread, after the Preview drew on `frame`: on a due
    /// frame with a client connected, copy it into a free staging buffer and
    /// ask for the buffer mapped. Never waits.
    pub fn after_preview(&mut self, gpu: &Gpu, preview: &wgpu::Texture, frame: u64) {
        if self.shared.clients.load(Ordering::Relaxed) == 0 || !frame.is_multiple_of(self.every) {
            return;
        }
        let Some(slot) = self
            .slots
            .iter()
            .find(|s| s.state.load(Ordering::Acquire) == FREE)
        else {
            self.shared.skipped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        slot.state.store(IN_FLIGHT, Ordering::Release);
        slot.frame.store(frame, Ordering::Relaxed);
        slot.bgra.store(
            preview.format() == wgpu::TextureFormat::Bgra8Unorm,
            Ordering::Relaxed,
        );
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("preview-thumb"),
            });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: preview,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([enc.finish()]);
        // No waiter is counted in: the next frame's submit fires the callback.
        let (state, shared) = (slot.state.clone(), self.shared.clone());
        slot.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                // Inside the render thread's poll: an atomic and a wake, nothing else.
                state.store(if r.is_ok() { MAPPED } else { FAILED }, Ordering::Release);
                shared.wake.notify_all();
            });
        self.shared.taken.fetch_add(1, Ordering::Relaxed);
    }
}

/// The listener: 127.0.0.1 only, never another interface.
pub(crate) fn bind(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port))
}

/// A BGRA copy as the RGBA the header promises: blue and red trade places in
/// every pixel.
fn bgra_to_rgba(px: &mut [u8]) {
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
}

/// What the collector holds of a slot: its buffer, state, frame and format.
type CollectSlot = (wgpu::Buffer, Arc<AtomicU8>, Arc<AtomicU64>, Arc<AtomicBool>);

fn collector(
    shared: Arc<Shared>,
    slots: Vec<CollectSlot>,
    width: u32,
    height: u32,
    padded_row: u32,
) {
    let mut seq = 0u64;
    // A count line every 10 s while readbacks happen: what CI's flag-on
    // dress reads to know the path ran (and what an operator's log shows).
    let mut logged_at = std::time::Instant::now();
    let mut logged_taken = 0u64;
    loop {
        let taken = shared.taken.load(Ordering::Relaxed);
        if taken != logged_taken && logged_at.elapsed() >= Duration::from_secs(10) {
            tracing::info!(
                taken,
                skipped = shared.skipped.load(Ordering::Relaxed),
                sent = shared.sent.load(Ordering::Relaxed),
                clients = shared.clients.load(Ordering::Relaxed),
                "preview thumbnails: counts"
            );
            logged_at = std::time::Instant::now();
            logged_taken = taken;
        }
        {
            let guard = shared.latest.locked();
            let ready = |s: &CollectSlot| matches!(s.1.load(Ordering::Acquire), MAPPED | FAILED);
            if !slots.iter().any(ready) {
                if shared.stop.load(Ordering::SeqCst) {
                    return;
                }
                let _ = shared
                    .wake
                    .wait_timeout(guard, Duration::from_millis(100))
                    .unwrap();
                continue;
            }
        }
        for (buffer, state, frame, bgra) in &slots {
            match state.load(Ordering::Acquire) {
                MAPPED => {
                    let row = (width * 4) as usize;
                    let mut rgba = Vec::with_capacity(row * height as usize);
                    if let Ok(view) = buffer.slice(..).get_mapped_range() {
                        for y in 0..height as usize {
                            let off = y * padded_row as usize;
                            rgba.extend_from_slice(&view[off..off + row]);
                        }
                    }
                    buffer.unmap();
                    if bgra.load(Ordering::Relaxed) {
                        bgra_to_rgba(&mut rgba);
                    }
                    seq += 1;
                    let f = Arc::new(ThumbFrame {
                        width,
                        height,
                        seq,
                        master_frame: frame.load(Ordering::Relaxed),
                        rgba,
                    });
                    *shared.latest.locked() = Some(f);
                }
                FAILED => {}
                _ => continue,
            }
            state.store(FREE, Ordering::Release);
            shared.wake.notify_all();
        }
    }
}

fn accept(listener: TcpListener, shared: Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else { continue };
        let sh = shared.clone();
        let _ = std::thread::Builder::new()
            .name("nbe-thumbs-client".into())
            .spawn(move || serve(stream, sh));
    }
}

/// One client: the newest frame each time a new one is collected. A write
/// that fails ends the client.
fn serve(mut stream: TcpStream, shared: Arc<Shared>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    shared.clients.fetch_add(1, Ordering::SeqCst);
    let mut last = 0u64;
    loop {
        let frame = {
            let mut guard = shared.latest.locked();
            loop {
                if shared.stop.load(Ordering::SeqCst) {
                    break None;
                }
                if let Some(f) = guard.as_ref().filter(|f| f.seq > last) {
                    break Some(f.clone());
                }
                guard = shared
                    .wake
                    .wait_timeout(guard, Duration::from_millis(200))
                    .unwrap()
                    .0;
            }
        };
        let Some(f) = frame else { break };
        last = f.seq;
        if stream
            .write_all(&f.header())
            .and_then(|()| stream.write_all(&f.rgba))
            .is_err()
        {
            break;
        }
        shared.sent.fetch_add(1, Ordering::Relaxed);
    }
    shared.clients.fetch_sub(1, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bgra_copy_reaches_clients_as_rgba() {
        let mut px = vec![1, 2, 3, 4, 10, 20, 30, 40];
        bgra_to_rgba(&mut px);
        assert_eq!(px, vec![3, 2, 1, 4, 30, 20, 10, 40]);
    }

    #[test]
    fn the_listener_is_loopback_only() {
        let l = bind(0).unwrap();
        let addr = l.local_addr().unwrap();
        assert!(addr.ip().is_loopback(), "{addr}");
        assert_eq!(addr.ip().to_string(), "127.0.0.1");
    }

    #[test]
    fn the_header_is_32_bytes_little_endian() {
        let f = ThumbFrame {
            width: 960,
            height: 540,
            seq: 7,
            master_frame: 42,
            rgba: vec![],
        };
        let h = f.header();
        assert_eq!(&h[0..8], MAGIC);
        assert_eq!(u32::from_le_bytes(h[8..12].try_into().unwrap()), 960);
        assert_eq!(u32::from_le_bytes(h[12..16].try_into().unwrap()), 540);
        assert_eq!(u64::from_le_bytes(h[16..24].try_into().unwrap()), 7);
        assert_eq!(u64::from_le_bytes(h[24..32].try_into().unwrap()), 42);
    }
}
