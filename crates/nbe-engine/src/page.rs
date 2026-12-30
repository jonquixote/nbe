//! A web page as a live source (SPEC §7.3 `browser` elements; v0.4.46 row 28).
//!
//! The page itself runs in a helper process, `nbe-page` (the operator shell's
//! package, `apps/nbe-macos`): a WebKit page in a window parked off the
//! screen. This side starts it, tells it what to open, and takes its pictures
//! as it takes a camera's: newest first, through the source's mailbox, never
//! waited on by the render loop.
//!
//! - **Orders** go to the helper's standard input and **news** comes from its
//!   standard output, one JSON object a line. The other end's words are in
//!   `apps/nbe-macos/Sources/NBEPageKit/PageWire.swift`.
//! - **Pictures** are written by the helper into four surfaces it has handed
//!   to this process and to no other ([`nbe_decode::handover`]); a line names
//!   the one just finished.
//! - **A helper that ends or stops answering is started again** and opens the
//!   page it had. The layer holds its last picture meanwhile: a page on air
//!   stands still for a moment and the slate never goes up for it
//!   ([`crate::live::loss_takes_the_slate`]).
//! - **What it plays** comes the same way, as `sound` lines, once macOS lets
//!   the helper hear its page (v0.4.46 row 45). The programme reads it as it
//!   does a microphone, and the helper is told when it does: the page is then
//!   no longer heard on this Mac beside the show.
//! - **Nobody watching**: when the page is on neither bus the helper sends
//!   two pictures a second, so an open page costs next to nothing.
//!
//! - **A window or a screen of this Mac** (v0.4.46 row 50) is a page with one
//!   address, [`SCREEN`]: the helper shows macOS's own list, and sends what
//!   the operator chose there in place of a page. Which one it was, neither
//!   this side nor a show can say, so a new helper has to ask again. Its app
//!   goes on playing on this Mac, which then does not play the show's copy.
//!
//! An address may hold a private link: the log names a page's site alone.

use crate::audio::CHANNELS;
use crate::audio_ring::RingProducer;
use crate::live::{CaptureHandle, FrameMailbox, FramePixels, LiveAudio, LiveFrame};
use crate::lock::LockExt;
use base64::prelude::{Engine, BASE64_STANDARD};
use nbe_decode::handover::Handover;
use nbe_decode::surface::SharedPicture;
use nbe_protocol::BrowserLine;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A helper says it runs twice a second. Silent for this long but for its
/// pictures, it is stuck, and is replaced.
const SILENT_IS_STUCK: Duration = Duration::from_secs(5);
/// And how long it may take to say its first word. A busy Mac needs seconds to
/// start a program, and the next one would be no faster.
const SLOW_START: Duration = Duration::from_secs(30);
/// How long a helper whose orders have closed gets to end by itself.
const END_DEADLINE: Duration = Duration::from_secs(2);
/// The wait before a helper that ended is started again: doubled each time it
/// ends soon after it started, up to the second figure.
const RESTART_WAIT: (Duration, Duration) = (Duration::from_millis(250), Duration::from_secs(8));
/// A helper that ran this long had started well.
const RAN_WELL: Duration = Duration::from_secs(20);
/// A page whose layer was drawn this recently is being watched. Longer than
/// any gap between two frames, so a slow frame does not slow the page.
const WATCHED_FOR: Duration = Duration::from_millis(400);
/// The rates an audio device of this Mac may have, in samples a second.
const SOUND_RATES: std::ops::RangeInclusive<f64> = 8_000.0..=384_000.0;
/// The most of a page's title that travels.
const TITLE_MAX: usize = 200;

/// The helper program, `NBE_PAGE_BIN`; the launcher (`scripts/nbe`) builds it
/// and names it.
pub fn helper_program() -> Option<PathBuf> {
    std::env::var_os("NBE_PAGE_BIN")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

/// What an operator may tell an open page to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageAct {
    Back,
    Forward,
    Reload,
    Fill(bool),
    /// Its background is taken away, or put back (v0.4.46 row 88).
    SeeThrough(bool),
    Bigger,
    Smaller,
    Controls(bool),
    /// Let the viewers hear the page: macOS asks the operator once.
    Hear,
    /// Which window or screen of this Mac to show: macOS's list opens.
    Choose,
}

/// The address of whatever window, app or screen of this Mac the operator
/// chooses in macOS's list.
pub const SCREEN: &str = "screen:";

impl PageAct {
    /// `browser.control`'s `action`.
    pub fn named(action: &str) -> Option<Self> {
        Some(match action {
            "back" => Self::Back,
            "forward" => Self::Forward,
            "reload" => Self::Reload,
            "fill" => Self::Fill(true),
            "unfill" => Self::Fill(false),
            "seeThrough" => Self::SeeThrough(true),
            "solid" => Self::SeeThrough(false),
            "bigger" => Self::Bigger,
            "smaller" => Self::Smaller,
            "showControls" => Self::Controls(true),
            "hideControls" => Self::Controls(false),
            "hear" => Self::Hear,
            "choose" => Self::Choose,
            _ => return None,
        })
    }

    fn line(self) -> String {
        let (what, on) = match self {
            Self::Back => ("back", None),
            Self::Forward => ("forward", None),
            Self::Reload => ("reload", None),
            Self::Fill(on) => ("fill", Some(on)),
            Self::SeeThrough(on) => ("seeThrough", Some(on)),
            Self::Bigger => ("bigger", None),
            Self::Smaller => ("smaller", None),
            Self::Controls(on) => ("controls", Some(on)),
            Self::Hear => ("hear", None),
            Self::Choose => ("choose", None),
        };
        match on {
            Some(on) => serde_json::json!({ "do": what, "on": on }),
            None => serde_json::json!({ "do": what }),
        }
        .to_string()
    }
}

/// Whether an address is on the web: http or https, with a host. The control
/// plane checks it first; nothing else reaches a helper from here either.
pub fn is_web_address(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|r| {
        let host = r.split(['/', '?', '#']).next().unwrap_or("");
        !host.is_empty() && !url.chars().any(|c| c.is_control() || c.is_whitespace())
    })
}

/// What a page may open: the web, or this Mac's own windows.
pub fn is_page_address(url: &str) -> bool {
    url == SCREEN || is_web_address(url)
}

/// An address's site, without its user, path or query: what a log line says.
pub fn site(url: &str) -> &str {
    if url == SCREEN {
        return "this Mac";
    }
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.rsplit('@').next().unwrap_or("")
}

/// What a page plays, on its way to the programme.
struct Sound {
    into: RingProducer,
    /// The rate it comes at, once some of it has.
    rate: Option<f64>,
}

impl std::fmt::Debug for Sound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sound({:?})", self.rate)
    }
}

/// The way to the helper, while there is one.
#[derive(Debug, Default)]
struct Orders {
    to: Option<ChildStdin>,
    /// Asked which window to show with no helper there: the next one is.
    choose: bool,
}

/// One helper's pictures: where it hands them over, and those it has.
struct Pictures {
    place: Handover,
    /// The helper's process: nobody else's are taken.
    from: u32,
    opened: Vec<Arc<SharedPicture>>,
}

impl Pictures {
    /// Opens the pictures of these ids, in their order, and says how many did.
    /// An id says nothing here until its picture has been handed over.
    fn open<'a>(&mut self, ids: impl Iterator<Item = &'a serde_json::Value>) -> usize {
        let handed = self.place.take(self.from);
        self.opened = ids
            .filter_map(|v| u32::try_from(v.as_u64()?).ok())
            .filter_map(SharedPicture::open)
            .map(Arc::new)
            .collect();
        drop(handed);
        self.opened.len()
    }
}

/// One page, shared by its session's threads and by the commands.
#[derive(Debug)]
pub struct Page {
    id: String,
    program: PathBuf,
    rate: u32,
    mailbox: Arc<FrameMailbox>,
    stop: AtomicBool,
    /// When the render loop last drew the page's layer, in milliseconds since
    /// `began`, plus one; 0 before the first time.
    drawn_at: AtomicU64,
    began: Instant,
    child: Mutex<Option<Child>>,
    orders: Mutex<Orders>,
    /// When the helper last said something, and how long it may be silent.
    heard: Mutex<(Instant, Duration)>,
    /// The page to open again when the helper is replaced: the one asked for,
    /// then wherever its links have led.
    want: Mutex<String>,
    /// And whether it is shown without its background (v0.4.46 row 88).
    see_through: AtomicBool,
    line: Mutex<BrowserLine>,
    /// Pictures taken in, over every helper this page has had.
    pictures: AtomicU64,
    /// What the page plays: the programme's end of it, and this one's.
    sound: Arc<LiveAudio>,
    played: Mutex<Sound>,
    /// The programme reads it: the page is on the View, and heard.
    on_air: AtomicBool,
    level: Mutex<PageLevel>,
}

/// The operator's level of one page, under the clips' (`audio.bus.set` with a
/// `browserId`). A page opens at 0 dB.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PageLevel {
    pub gain_db: f32,
    pub muted: bool,
}

impl PageLevel {
    /// This level with what `given` (a directive's payload, or the page's part
    /// of a resync's `browserLevels`) says of it.
    pub fn with(self, given: &serde_json::Value) -> Self {
        let gain = given.get("gainDb").and_then(|v| v.as_f64());
        Self {
            gain_db: gain.map_or(self.gain_db, |db| (db as f32).clamp(-60.0, 12.0)),
            muted: given
                .get("muted")
                .and_then(|v| v.as_bool())
                .unwrap_or(self.muted),
        }
    }

    /// What its sound is multiplied by.
    pub fn linear(self) -> f32 {
        if self.muted {
            0.0
        } else {
            crate::audio::db_to_linear(self.gain_db)
        }
    }
}

impl Page {
    /// Open an address, in the page that is there: with its background, or
    /// without.
    pub fn open(&self, url: &str, see_through: bool) {
        *self.want.locked() = url.to_string();
        self.see_through.store(see_through, Ordering::SeqCst);
        tracing::info!(page = %self.id, site = %site(url), see_through, "a web page opens");
        self.say(&open_line(url, see_through));
    }

    /// Whether the page is asked for without its background.
    pub fn is_seen_through(&self) -> bool {
        self.see_through.load(Ordering::SeqCst)
    }

    pub fn act(&self, act: PageAct) {
        if let PageAct::SeeThrough(on) = act {
            self.see_through.store(on, Ordering::SeqCst);
        }
        let mut orders = self.orders.locked();
        // The window is asked for in the same breath as the page it is for,
        // whose helper is still starting: that one question waits for it.
        if !Self::send(&mut orders, &act.line()) && act == PageAct::Choose {
            orders.choose = true;
        }
    }

    /// The render loop drew the page's layer, on the View or in the Preview.
    pub fn note_drawn(&self) {
        let now = self.began.elapsed().as_millis() as u64 + 1;
        self.drawn_at.store(now, Ordering::SeqCst);
    }

    /// Whether anybody sees the page: it is on the View or in the Preview.
    pub fn watched(&self) -> bool {
        let drawn = self.drawn_at.load(Ordering::SeqCst);
        let now = self.began.elapsed().as_millis() as u64 + 1;
        drawn > 0 && now.saturating_sub(drawn) < WATCHED_FOR.as_millis() as u64
    }

    /// How loud the programme has it.
    pub fn level(&self) -> PageLevel {
        *self.level.locked()
    }

    pub fn set_level(&self, level: PageLevel) {
        *self.level.locked() = level;
        self.sound.set_level(level.linear());
    }

    /// Whether it is a window, an app or a screen of this Mac.
    pub fn is_of_this_mac(&self) -> bool {
        *self.want.locked() == SCREEN
    }

    /// What the page plays, as the programme reads it.
    pub fn sound(&self) -> Arc<LiveAudio> {
        self.sound.clone()
    }

    /// The telemetry line.
    pub fn line(&self) -> BrowserLine {
        self.line.locked().clone()
    }

    /// An order to the helper. One that is away takes the page's address and
    /// its window when it is back; a key pressed meanwhile is not replayed.
    fn say(&self, line: &str) {
        Self::send(&mut self.orders.locked(), line);
    }

    /// Whether the order went.
    fn send(orders: &mut Orders, line: &str) -> bool {
        if let Some(to) = orders.to.as_mut() {
            if writeln!(to, "{line}").and_then(|()| to.flush()).is_err() {
                orders.to = None;
            }
        }
        orders.to.is_some()
    }

    /// A new helper's first orders: where the page is, and how the last helper
    /// had it. No other order comes before them or between them.
    fn begin(&self, to: Option<ChildStdin>) {
        let mut orders = self.orders.locked();
        orders.to = to;
        let want = self.want.locked().clone();
        if !want.is_empty() {
            Self::send(&mut orders, &open_line(&want, self.is_seen_through()));
        }
        if self.line.locked().controls_shown {
            Self::send(&mut orders, &PageAct::Controls(true).line());
        }
        if std::mem::take(&mut orders.choose) {
            Self::send(&mut orders, &PageAct::Choose.line());
        }
        Self::send(&mut orders, &watched_line(self.watched()));
        Self::send(&mut orders, &air_line(self.on_air.load(Ordering::SeqCst)));
    }

    /// A new helper: what it says, the way to it, and where it hands its
    /// pictures over.
    fn start(&self) -> std::io::Result<(ChildStdout, Option<ChildStdin>, Pictures)> {
        let place = Handover::open()
            .ok_or_else(|| std::io::Error::other("nowhere to hand pictures over"))?;
        let mut child = Command::new(&self.program)
            .arg(self.rate.to_string())
            .arg(place.name())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let out = child.stdout.take();
        let orders = child.stdin.take();
        let pictures = Pictures {
            place,
            from: child.id(),
            opened: Vec::new(),
        };
        *self.child.locked() = Some(child);
        *self.heard.locked() = (Instant::now(), SLOW_START);
        let out = out.ok_or_else(|| std::io::Error::other("the helper has no output"))?;
        Ok((out, orders, pictures))
    }

    /// The helper has closed its output, or has to end: its orders close, it
    /// gets a moment to end by itself, and then it is ended.
    fn end(&self) {
        drop(self.orders.locked().to.take());
        let Some(mut child) = self.child.locked().take() else {
            return;
        };
        let deadline = Instant::now() + END_DEADLINE;
        while Instant::now() < deadline {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    /// One line of news. Unreadable lines are dropped: WebKit or a library in
    /// the helper may print one.
    fn hear(&self, line: &str, pictures: &mut Pictures) {
        let Ok(news) = serde_json::from_str::<serde_json::Value>(line) else {
            return;
        };
        let on = news.get("on").and_then(|v| v.as_str());
        // Pictures and sound alone are not an answer: they go on coming from a
        // page that moves while the thread that takes the orders is stuck.
        if !matches!(on, Some("frame" | "sound")) {
            *self.heard.locked() = (Instant::now(), SILENT_IS_STUCK);
        }
        match on {
            Some("ready") => {
                let ids = news.get("surfaces").and_then(|v| v.as_array());
                let opened = pictures.open(ids.into_iter().flatten());
                if opened != ids.map(Vec::len).unwrap_or(0) || opened == 0 {
                    tracing::warn!(page = %self.id, opened, "the web page helper's pictures did not all open");
                }
            }
            Some("frame") => {
                let slot = news
                    .get("slot")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(u64::MAX);
                let Some(picture) = usize::try_from(slot)
                    .ok()
                    .and_then(|s| pictures.opened.get(s))
                else {
                    return;
                };
                let (width, height) = picture.dimensions();
                // This side's own count, so a new helper's pictures follow on.
                let seq = self.pictures.fetch_add(1, Ordering::SeqCst) + 1;
                self.mailbox.publish(LiveFrame {
                    width,
                    height,
                    pixels: FramePixels::Shared(picture.clone()),
                    seq,
                });
            }
            Some("page") => {
                if let Some(page) = news.get("page") {
                    self.note(page);
                }
            }
            Some("sound") => self.play(&news),
            _ => {}
        }
    }

    /// Some of what the page plays: both sides, 32-bit floats, at the rate of
    /// whatever this Mac plays through.
    fn play(&self, news: &serde_json::Value) {
        let rate = news.get("rate").and_then(|v| v.as_f64());
        let Some(rate) = rate.filter(|r| SOUND_RATES.contains(r)) else {
            return;
        };
        let pcm = news.get("pcm").and_then(|v| v.as_str()).unwrap_or("");
        let Ok(bytes) = BASE64_STANDARD.decode(pcm) else {
            return;
        };
        if bytes.len() % (CHANNELS * 4) != 0 {
            return;
        }
        // A page can work out any number at all; a loudspeaker plays none
        // beyond full scale.
        let samples: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .map(|v| {
                if v.is_finite() {
                    v.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect();
        let mut sound = self.played.locked();
        if sound.rate != Some(rate) {
            sound.rate = Some(rate);
            self.sound
                .is_read_by(crate::voice::Retimer::of_a_page(rate));
        }
        sound.into.push(&samples);
        let frames = (samples.len() / CHANNELS) as u64;
        self.sound.frames_in.fetch_add(frames, Ordering::Relaxed);
    }

    fn note(&self, page: &serde_json::Value) {
        let text = |k: &str| {
            page.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let on = |k: &str| page.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
        let url = text("url");
        if is_page_address(&url) {
            *self.want.locked() = url.clone();
        }
        // What a page plays is taken from this Mac's own loudspeaker while the
        // show has it; what an app plays is not the helper's to take.
        self.sound.set_heard_here(url == SCREEN);
        let mut line = self.line.locked();
        *line = BrowserLine {
            browser_id: line.browser_id.clone(),
            state: "open".into(),
            url,
            title: text("title").chars().take(TITLE_MAX).collect(),
            loading: on("loading"),
            can_go_back: on("back"),
            can_go_forward: on("forward"),
            filled: on("filled"),
            see_through: on("seeThrough"),
            controls_shown: on("controls"),
            error: page
                .get("error")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            sound: page
                .get("sound")
                .and_then(|v| v.as_str())
                .filter(|s| BrowserLine::SOUNDS.contains(s))
                .map(str::to_string),
            playing: on("playing"),
            restarts: line.restarts,
        };
    }

    /// The session's thread: a helper, its news until it ends, and the next.
    fn run(&self) {
        let mut wait = RESTART_WAIT.0;
        while !self.stop.load(Ordering::SeqCst) {
            let began = Instant::now();
            match self.start() {
                Ok((out, orders, mut pictures)) => {
                    self.begin(orders);
                    for line in BufReader::new(out).lines() {
                        let Ok(line) = line else { break };
                        self.hear(&line, &mut pictures);
                    }
                    self.end();
                }
                Err(e) => {
                    tracing::warn!(page = %self.id, error = %e, "the web page helper did not start");
                }
            }
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            if began.elapsed() >= RAN_WELL {
                wait = RESTART_WAIT.0;
            }
            {
                let mut line = self.line.locked();
                line.state = "restarting".into();
                line.restarts += 1;
            }
            tracing::warn!(page = %self.id, ran_ms = began.elapsed().as_millis() as u64, wait_ms = wait.as_millis() as u64, "the web page helper ended; starting it again");
            let until = Instant::now() + wait;
            while Instant::now() < until && !self.stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(20));
            }
            wait = (wait * 2).min(RESTART_WAIT.1);
        }
    }

    /// The second thread: tells the helper when the page goes on or off a
    /// bus and on or off the air, and ends a helper that has gone silent.
    fn mind(&self) {
        let mut told = self.watched();
        let mut read = (self.sound.blocks_read.load(Ordering::Relaxed), None);
        while !self.stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(40));
            let watched = self.watched();
            if watched != told {
                told = watched;
                self.say(&watched_line(watched));
            }
            let blocks = self.sound.blocks_read.load(Ordering::Relaxed);
            if blocks != read.0 {
                read = (blocks, Some(Instant::now()));
            }
            let on_air = read.1.is_some_and(|at| at.elapsed() < WATCHED_FOR);
            if on_air != self.on_air.swap(on_air, Ordering::SeqCst) {
                self.say(&air_line(on_air));
            }
            let (heard, patience) = *self.heard.locked();
            if heard.elapsed() > patience {
                if let Some(child) = self.child.locked().as_mut() {
                    tracing::warn!(page = %self.id, "the web page helper stopped answering; ending it");
                    let _ = child.kill();
                }
                *self.heard.locked() = (Instant::now(), patience);
            }
        }
    }
}

fn open_line(url: &str, see_through: bool) -> String {
    let mut line = serde_json::json!({ "do": "open", "url": url });
    if see_through {
        line["seeThrough"] = true.into();
    }
    line.to_string()
}

fn watched_line(on: bool) -> String {
    serde_json::json!({ "do": "watched", "on": on }).to_string()
}

fn air_line(on: bool) -> String {
    serde_json::json!({ "do": "air", "on": on }).to_string()
}

/// A page's helper and the two threads that keep it. Dropping it closes the
/// page.
#[derive(Debug)]
pub struct PageSession {
    page: Arc<Page>,
}

impl CaptureHandle for PageSession {}

impl PageSession {
    /// Start a helper on `url`, with its background or without. Its pictures
    /// go to `mailbox`.
    pub fn start(
        browser_id: &str,
        program: PathBuf,
        rate: u32,
        url: &str,
        see_through: bool,
        mailbox: Arc<FrameMailbox>,
    ) -> (Self, Arc<Page>) {
        let (sound, into) = LiveAudio::new();
        let page = Arc::new(Page {
            id: browser_id.to_string(),
            program,
            rate,
            mailbox,
            stop: AtomicBool::new(false),
            drawn_at: AtomicU64::new(0),
            began: Instant::now(),
            child: Mutex::new(None),
            orders: Mutex::default(),
            heard: Mutex::new((Instant::now(), SLOW_START)),
            want: Mutex::new(url.to_string()),
            see_through: AtomicBool::new(see_through),
            line: Mutex::new(BrowserLine::opening(browser_id)),
            pictures: AtomicU64::new(0),
            sound,
            played: Mutex::new(Sound { into, rate: None }),
            on_air: AtomicBool::new(false),
            level: Mutex::default(),
        });
        tracing::info!(page = %browser_id, site = %site(url), "a web page opens in a new helper");
        for (name, body) in [
            ("nbe-page", Page::run as fn(&Page)),
            ("nbe-page-mind", Page::mind as fn(&Page)),
        ] {
            let p = page.clone();
            std::thread::Builder::new()
                .name(format!("{name}-{browser_id}"))
                .spawn(move || body(&p))
                .expect("spawn a web page thread");
        }
        (Self { page: page.clone() }, page)
    }
}

impl Drop for PageSession {
    /// Closes the page without waiting for it: with its orders closed the
    /// helper ends by itself, and the session's thread sees it out.
    fn drop(&mut self) {
        self.page.stop.store(true, Ordering::SeqCst);
        drop(self.page.orders.locked().to.take());
        tracing::info!(page = %self.page.id, "the web page closes");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_web_is_an_address() {
        for ok in [
            "https://example.com",
            "http://localhost:8080/x",
            "HTTPS://Example.com/a?b#c",
        ] {
            assert!(is_web_address(ok), "{ok}");
        }
        for no in [
            "",
            "example.com",
            "https://",
            "https:///x",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://example.com/a b",
            "https://example.com/\n{\"do\":\"open\"}",
        ] {
            assert!(!is_web_address(no), "{no:?}");
            assert!(!is_page_address(no), "{no:?}");
        }
        // This Mac's own windows are one address, which names none of them.
        assert!(is_page_address(SCREEN) && !is_web_address(SCREEN));
        for no in ["screen", "screen:1", "screen://main", "Screen:", " screen:"] {
            assert!(!is_page_address(no), "{no:?}");
        }
        assert_eq!(site(SCREEN), "this Mac");
    }

    #[test]
    fn a_log_line_names_the_site_alone() {
        assert_eq!(
            site("https://me:secret@example.com:8443/room/k3y?token=t"),
            "example.com:8443"
        );
        assert_eq!(site(""), "");
    }

    #[test]
    fn every_action_the_command_names_has_its_line() {
        for (name, line) in [
            ("back", r#"{"do":"back"}"#),
            ("forward", r#"{"do":"forward"}"#),
            ("reload", r#"{"do":"reload"}"#),
            ("fill", r#"{"do":"fill","on":true}"#),
            ("unfill", r#"{"do":"fill","on":false}"#),
            ("seeThrough", r#"{"do":"seeThrough","on":true}"#),
            ("solid", r#"{"do":"seeThrough","on":false}"#),
            ("bigger", r#"{"do":"bigger"}"#),
            ("smaller", r#"{"do":"smaller"}"#),
            ("showControls", r#"{"do":"controls","on":true}"#),
            ("hideControls", r#"{"do":"controls","on":false}"#),
            ("hear", r#"{"do":"hear"}"#),
            ("choose", r#"{"do":"choose"}"#),
        ] {
            assert_eq!(PageAct::named(name).expect(name).line(), line);
        }
        assert!(PageAct::named("format").is_none());
        assert_eq!(
            open_line("https://example.com/\"q\"", false),
            r#"{"do":"open","url":"https://example.com/\"q\""}"#
        );
        assert_eq!(
            open_line("https://example.com/", true),
            r#"{"do":"open","seeThrough":true,"url":"https://example.com/"}"#
        );
    }
}
