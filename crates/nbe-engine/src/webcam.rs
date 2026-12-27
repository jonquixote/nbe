//! The show is a camera in other programs (SPEC v0.4.46 row 51): Zoom, Meet
//! and whatever else lists this Mac's cameras can choose it.
//!
//! The View is drawn once more, into a picture of this module's own pool, in
//! the same submission as the View ([`crate::render`]). A thread waits until
//! the graphics card is done with it and gives it to the camera
//! ([`nbe_decode::webcam`]). The show waits for nothing here: with no free
//! picture, or no room, this frame is not shown there and the next one is.
//!
//! - **It is this Mac's, not the show's.** It stays on through a load, an
//!   unload and an engine restart, until the operator turns it off.
//! - **A camera that is not there is waited for**, and so is one that has
//!   stopped taking pictures: both are said, and tried again.

use crate::lock::LockExt;
use crate::record::{AwaitDraw, DrawDone, DRAW_WAIT};
use nbe_decode::webcam::WebcamError;
use nbe_decode::zerocopy::{SharedSurface, SurfacePool};
use nbe_protocol::{WebcamReport, WebcamState};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Pictures that wait for the thread.
const WAITING: usize = 1;
/// The one being drawn, the ones that wait, the one the thread has, and two
/// for the program that shows them: a camera's reader keeps one or two.
const PICTURES: usize = 1 + WAITING + 1 + 2;
/// A camera that is not there, or that stands still, is tried again.
const AGAIN: Duration = Duration::from_secs(3);
/// How long the thread waits for a picture before it looks around.
const LOOK: Duration = Duration::from_millis(500);

/// A camera that can be written to.
pub trait Camera: Send {
    /// Whether it took the picture: `false` when it has no room.
    fn show(&mut self, picture: &SharedSurface, rate: u32) -> Result<bool, WebcamError>;
}

impl Camera for nbe_decode::webcam::Webcam {
    fn show(&mut self, picture: &SharedSurface, rate: u32) -> Result<bool, WebcamError> {
        Self::show(self, picture, rate)
    }
}

/// Opens the camera.
pub type Open = Arc<dyn Fn() -> Result<Box<dyn Camera>, WebcamError> + Send + Sync>;

/// This Mac's.
pub fn of_this_mac() -> Open {
    Arc::new(|| {
        let camera = nbe_decode::webcam::Webcam::open(nbe_decode::webcam::CAMERA)?;
        Ok(Box::new(camera) as Box<dyn Camera>)
    })
}

/// One that takes everything and shows it to nobody: an engine that was
/// started with a camera of the tests leaves this Mac's alone.
pub fn of_the_tests() -> Open {
    struct Nobody;
    impl Camera for Nobody {
        fn show(&mut self, _: &SharedSurface, _: u32) -> Result<bool, WebcamError> {
            Ok(true)
        }
    }
    Arc::new(|| Ok(Box::new(Nobody) as Box<dyn Camera>))
}

/// A drawn picture on its way to the camera.
struct Picture {
    surface: Arc<SharedSurface>,
    drawn: DrawDone,
}

/// What the render loop holds of it for one frame.
#[derive(Clone)]
pub struct Hand {
    pictures: SyncSender<Picture>,
    pool: Arc<SurfacePool>,
    /// Frames in a row the camera has not had.
    missed: Arc<AtomicU32>,
}

impl Hand {
    /// A picture nobody has, to draw this frame into.
    pub fn free_picture(&self) -> Option<Arc<SharedSurface>> {
        let free = self.pool.acquire_unshown();
        if free.is_none() {
            self.missed.fetch_add(1, Ordering::SeqCst);
        }
        free
    }

    /// This frame was drawn into `surface`. Never waits.
    pub fn give(&self, surface: Arc<SharedSurface>, drawn: DrawDone) {
        // Full: the thread is still at the one before.
        let _ = self.pictures.try_send(Picture { surface, drawn });
    }
}

/// The camera while it is on. Dropped, it is off: its thread ends when nobody
/// can give it a picture any more, and closes the camera.
pub struct Webcam {
    hand: Hand,
}

impl std::fmt::Debug for Webcam {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Webcam").finish_non_exhaustive()
    }
}

impl Webcam {
    /// Turn it on. `says` hears how it stands, at every change. An error, for
    /// the operator, when this Mac cannot draw such pictures at all.
    pub fn start(
        device: Option<Arc<wgpu::Device>>,
        rate: u32,
        open: Open,
        says: impl Fn(WebcamReport) + Send + 'static,
    ) -> Result<Self, String> {
        let device = device.ok_or("the show is not being drawn yet")?;
        let (w, h) = (crate::render::VIEW_W, crate::render::VIEW_H);
        let pool = SurfacePool::new(&device, w, h, PICTURES).map_err(|e| e.to_string())?;
        let (pictures, rx) = std::sync::mpsc::sync_channel(WAITING);
        let missed = Arc::new(AtomicU32::new(0));
        let hand = Hand {
            pictures,
            pool: Arc::new(pool),
            missed: missed.clone(),
        };
        std::thread::Builder::new()
            .name("nbe-webcam".into())
            .spawn(move || feed(rx, rate, &missed, &open, &says))
            .map_err(|e| e.to_string())?;
        Ok(Self { hand })
    }

    pub fn hand(&self) -> Hand {
        self.hand.clone()
    }
}

fn report(state: WebcamState, reason: Option<String>) -> WebcamReport {
    WebcamReport { state, reason }
}

fn feed(
    rx: Receiver<Picture>,
    rate: u32,
    missed: &AtomicU32,
    open: &Open,
    says: &dyn Fn(WebcamReport),
) {
    let mut camera: Option<Box<dyn Camera>> = None;
    let mut try_at = Instant::now();
    let last = Mutex::new(report(WebcamState::Opening, None));
    let say = |r: WebcamReport| {
        let mut last = last.locked();
        if *last != r {
            match (&r.state, &r.reason) {
                (WebcamState::On, _) => tracing::info!("the show is a camera in other programs"),
                (state, reason) => {
                    tracing::warn!(?state, reason, "the show is no camera in other programs");
                }
            }
            last.clone_from(&r);
            says(r);
        }
    };
    loop {
        let picture = match rx.recv_timeout(LOOK) {
            Ok(p) => Some(p),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if camera.is_none() && Instant::now() >= try_at {
            missed.store(0, Ordering::SeqCst);
            try_at = Instant::now() + AGAIN;
            match open() {
                Ok(c) => camera = Some(c),
                Err(WebcamError::Missing) => say(report(WebcamState::Missing, None)),
                Err(e) => say(report(WebcamState::Failed, Some(e.to_string()))),
            }
        }
        let Some(shows) = &mut camera else { continue };
        let taken = match picture {
            Some(p) if p.drawn.wait(DRAW_WAIT) => {
                let taken = shows.show(&p.surface, rate);
                if let Ok(false) = taken {
                    missed.fetch_add(1, Ordering::SeqCst);
                }
                taken
            }
            // Nothing was drawn: not the camera's doing.
            _ => Ok(false),
        };
        match taken {
            Ok(true) => {
                missed.store(0, Ordering::SeqCst);
                say(report(WebcamState::On, None));
            }
            // A second of the show that it has not had: it stands still.
            Ok(false) if missed.load(Ordering::SeqCst) < rate => {}
            Ok(false) => {
                camera = None;
                try_at = Instant::now() + AGAIN;
                let why = "the camera has stopped taking the picture";
                say(report(WebcamState::Failed, Some(why.into())));
            }
            Err(e) => {
                camera = None;
                try_at = Instant::now() + AGAIN;
                say(report(WebcamState::Failed, Some(e.to_string())));
            }
        }
    }
}
