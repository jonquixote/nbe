//! The board's Preview thumbnails (GUI PR 5, `thumbs.rs`): off without the
//! flag; with it, nothing is read back until a client connects; a client
//! receives the Preview's own pixels; the render thread never waits; a busy
//! pair of staging buffers skips a frame rather than queueing one.

use nbe_engine::render::RenderLoop;
use nbe_engine::state::EngineState;
use nbe_engine::thumbs::{
    every_nth, every_nth_at, port_from_env, ThumbBus, HEADER_LEN, MAGIC, VIEW_MAGIC,
    VIEW_THUMBS_ENV, VIEW_THUMBS_PER_SECOND,
};
use std::io::Read;
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

async fn render() -> Option<RenderLoop> {
    let state = Arc::new(EngineState::new(30));
    match RenderLoop::new(state).await {
        Ok(r) => Some(r),
        Err(_) => {
            eprintln!("SKIP: no wgpu adapter on this machine");
            None
        }
    }
}

#[test]
fn the_flag_reads_a_port_and_the_rate_is_five_a_second() {
    assert_eq!(port_from_env(None), None);
    assert_eq!(port_from_env(Some("18960")), Some(18960));
    assert_eq!(port_from_env(Some(" 0 ")), Some(0));
    assert_eq!(port_from_env(Some("on")), None);
    assert_eq!(port_from_env(Some("70000")), None);
    assert_eq!(every_nth(30), 6);
    assert_eq!(every_nth(25), 5);
    assert_eq!(every_nth(60), 12);
    assert_eq!(every_nth(1), 1);
}

#[tokio::test]
async fn off_by_default() {
    let Some(r) = render().await else { return };
    assert!(r.thumbs.is_none(), "no flag, no thumbnails");
}

/// Frames until `done`, each one a real `render_frame` (whose frame-start
/// poll fires the map callbacks), at most `limit`.
fn frames_until(
    r: &mut RenderLoop,
    start: u64,
    limit: u64,
    mut done: impl FnMut(&RenderLoop) -> bool,
) -> u64 {
    let mut f = start;
    while f < start + limit && !done(r) {
        r.render_frame(f, None);
        std::thread::sleep(Duration::from_millis(5));
        f += 1;
    }
    f
}

#[tokio::test]
async fn a_client_gets_the_previews_own_pixels_and_nothing_is_read_back_without_one() {
    let Some(mut r) = render().await else { return };
    let port = r.enable_thumbs(0, 30).expect("binds");
    // No client: due frames read nothing back.
    let next = frames_until(&mut r, 0, 24, |_| false);
    let c = r.thumbs.as_ref().unwrap().counts();
    assert_eq!(
        (c.taken, c.clients),
        (0, 0),
        "no client, no readback: {c:?}"
    );

    // The client reads on its own thread, as a real one does: the server's
    // 2 MB write fills the socket's buffer, and a reader that waits for the
    // render loop deadlocks it (CI's smaller buffers showed it, #285).
    let client = TcpStream::connect(("127.0.0.1", port)).expect("loopback connect");
    client
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let control = client.try_clone().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<([u8; HEADER_LEN], Vec<u8>)>();
    let reader = std::thread::spawn(move || {
        let mut c = client;
        let mut first = true;
        loop {
            let mut h = [0u8; HEADER_LEN];
            if c.read_exact(&mut h).is_err() {
                break;
            }
            let w = u32::from_le_bytes(h[8..12].try_into().unwrap()) as usize;
            let ht = u32::from_le_bytes(h[12..16].try_into().unwrap()) as usize;
            let mut px = vec![0u8; w * ht * 4];
            if c.read_exact(&mut px).is_err() {
                break;
            }
            if first {
                let _ = tx.send((h, px));
                first = false;
            }
        }
    });
    let start = Instant::now();
    while r.thumbs.as_ref().unwrap().counts().clients == 0
        && start.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    // Render until the client holds a whole frame.
    let mut got = None;
    let next = frames_until(&mut r, next, 240, |_| {
        if got.is_none() {
            got = rx.try_recv().ok();
        }
        got.is_some()
    });
    let (header, pixels) = got.expect("a whole frame within 240 frames");
    assert_eq!(&header[0..8], MAGIC);
    let w = u32::from_le_bytes(header[8..12].try_into().unwrap());
    let h = u32::from_le_bytes(header[12..16].try_into().unwrap());
    let seq = u64::from_le_bytes(header[16..24].try_into().unwrap());
    let master = u64::from_le_bytes(header[24..32].try_into().unwrap());
    assert_eq!((w, h), (960, 540));
    assert!(seq >= 1);
    assert_eq!(master % 6, 0, "taken on a due frame: {master}");
    assert_eq!(pixels.len(), (w * h * 4) as usize);
    // The same Preview, read back the old way: the static scene draws the
    // same picture every frame.
    let reference = r.gpu.readback_rgba(&r.targets.preview).await;
    assert_eq!(pixels.len(), reference.len());
    assert!(pixels == reference, "the client's bytes are the Preview's");

    // The rate: about one readback per six frames while the client stays.
    let before = r.thumbs.as_ref().unwrap().counts().taken;
    let after_frames = frames_until(&mut r, next, 60, |_| false);
    let taken = r.thumbs.as_ref().unwrap().counts().taken - before;
    assert!(
        (8..=11).contains(&taken),
        "60 frames, every 6th: {taken} readbacks"
    );

    // The client leaves: readbacks stop.
    let _ = control.shutdown(std::net::Shutdown::Both);
    reader.join().unwrap();
    let start = Instant::now();
    let mut f = after_frames;
    while r.thumbs.as_ref().unwrap().counts().clients > 0
        && start.elapsed() < Duration::from_secs(10)
    {
        r.render_frame(f, None);
        std::thread::sleep(Duration::from_millis(5));
        f += 1;
    }
    assert_eq!(
        r.thumbs.as_ref().unwrap().counts().clients,
        0,
        "the client's departure is noticed"
    );
    let settled = r.thumbs.as_ref().unwrap().counts().taken;
    frames_until(&mut r, f, 30, |_| false);
    assert_eq!(
        r.thumbs.as_ref().unwrap().counts().taken,
        settled,
        "no client, no more readbacks"
    );
}

/// Due frames with both staging buffers possibly busy (no `render_frame`
/// between them, so no frame-start poll collects them): each due frame is
/// either taken or skipped, never queued, and the render thread never waits.
/// Frame 0 (inside `render_frame`) and 6, 12, 18 are due; 19 is not.
#[tokio::test]
async fn busy_buffers_skip_a_due_frame_and_the_render_thread_never_waits() {
    let Some(mut r) = render().await else { return };
    let port = r.enable_thumbs(0, 30).expect("binds");
    let _client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let start = Instant::now();
    while r.thumbs.as_ref().unwrap().counts().clients == 0
        && start.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    r.render_frame(0, None);
    let (gpu, preview) = (&r.gpu, &r.targets.preview);
    let thumbs = r.thumbs.as_mut().unwrap();
    let t = Instant::now();
    for f in [6, 12, 18, 19] {
        thumbs.after_draw(gpu, preview, f);
    }
    let spent = t.elapsed();
    let c = thumbs.counts();
    assert_eq!(
        c.taken + c.skipped,
        4,
        "four due frames, each taken or skipped: {c:?}"
    );
    assert!(c.taken >= 2, "two buffers: {c:?}");
    assert!(
        spent < Duration::from_millis(250),
        "the render thread never waited: {spent:?}"
    );
}

/// v0.4.42 row 6: with the Preview publish on, the Preview draws into a BGRA
/// publish surface, and the thumbnail copies from there. The client still gets
/// RGBA, the same bytes the built-in (RGBA) target holds for the same picture.
#[tokio::test]
async fn a_preview_drawn_into_a_publish_surface_reaches_clients_as_rgba() {
    let Some(mut r) = render().await else { return };
    let Ok(pool) = nbe_engine::record::preview_zerocopy_pool(&r.gpu.device) else {
        eprintln!("SKIP: no zero-copy chain on this machine (§0.1 assumption 24)");
        return;
    };
    // A picture with colour in it: red and blue must not be interchangeable.
    r.preview_clear = Some(wgpu::Color {
        r: 0.9,
        g: 0.3,
        b: 0.1,
        a: 1.0,
    });
    let port = r.enable_thumbs(0, 30).expect("binds");
    let client = TcpStream::connect(("127.0.0.1", port)).expect("loopback connect");
    client
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut c = client;
        loop {
            let mut h = [0u8; HEADER_LEN];
            if c.read_exact(&mut h).is_err() {
                break;
            }
            let w = u32::from_le_bytes(h[8..12].try_into().unwrap()) as usize;
            let ht = u32::from_le_bytes(h[12..16].try_into().unwrap()) as usize;
            let mut px = vec![0u8; w * ht * 4];
            if c.read_exact(&mut px).is_err() || tx.send(px).is_err() {
                break;
            }
        }
    });
    // A surface of another size is refused: the Preview never draws into
    // the View's (1920x1080) stream surfaces.
    let view_pool = nbe_engine::record::stream_zerocopy_pool(&r.gpu.device).expect("the chain");
    let wrong = view_pool.acquire().expect("a free stream surface");
    let refused = r.set_preview_surface(Some(wrong));
    assert!(
        refused
            .as_ref()
            .is_err_and(|e| e.to_string().contains("1920x1080")),
        "{refused:?}"
    );
    let surface = pool.acquire().expect("a free publish surface");
    r.set_preview_surface(Some(surface.clone()))
        .expect("the publish surface is the Preview's size");
    let mut got = None;
    let next = frames_until(&mut r, 0, 240, |_| {
        if got.is_none() {
            got = rx.try_recv().ok();
        }
        got.is_some()
    });
    let pixels = got.expect("a whole frame within 240 frames");
    r.set_preview_surface(None).unwrap();
    frames_until(&mut r, next, 1, |_| false);
    let reference = r.gpu.readback_rgba(&r.targets.preview).await;
    assert!(
        reference.as_chunks::<4>().0.iter().any(|p| p[0] != p[2]),
        "the reference picture tells red from blue"
    );
    assert!(
        pixels == reference,
        "a BGRA publish surface's thumbnail is the RGBA Preview"
    );
}

/// 2026-12-19 (the operator's principle 3: "nothing waits for START SHOW /
/// START STREAM to be visible"): the board's View had a picture only while
/// the stream was live. `NBE_VIEW_THUMBS` serves the View by the Preview's
/// rules, ten a second, on its own port and under its own magic, so a
/// client can never take one bus for the other.
#[test]
fn the_views_flag_rate_and_magic_are_its_own() {
    assert_eq!(VIEW_THUMBS_ENV, "NBE_VIEW_THUMBS");
    assert_eq!(VIEW_THUMBS_PER_SECOND, 10);
    assert_eq!(every_nth_at(30, VIEW_THUMBS_PER_SECOND), 3);
    assert_eq!(every_nth_at(25, VIEW_THUMBS_PER_SECOND), 2);
    assert_eq!(every_nth_at(5, VIEW_THUMBS_PER_SECOND), 1);
    assert_eq!(ThumbBus::View.magic(), VIEW_MAGIC);
    assert_eq!(ThumbBus::Preview.magic(), MAGIC);
    assert_ne!(VIEW_MAGIC, MAGIC, "one bus is never read as the other");
}

#[tokio::test]
async fn a_view_client_gets_the_views_own_pixels_and_the_preview_reads_nothing_back() {
    let Some(mut r) = render().await else { return };
    assert!(r.view_thumbs.is_none(), "no flag, no View thumbnails");
    let view_port = r.enable_view_thumbs(0, 30).expect("binds");
    let preview_port = r.enable_thumbs(0, 30).expect("binds");
    assert_ne!(view_port, preview_port, "each bus its own port");

    let client = TcpStream::connect(("127.0.0.1", view_port)).expect("loopback connect");
    client
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<([u8; HEADER_LEN], Vec<u8>)>();
    std::thread::spawn(move || {
        let mut c = client;
        let mut h = [0u8; HEADER_LEN];
        if c.read_exact(&mut h).is_err() {
            return;
        }
        let w = u32::from_le_bytes(h[8..12].try_into().unwrap()) as usize;
        let ht = u32::from_le_bytes(h[12..16].try_into().unwrap()) as usize;
        let mut px = vec![0u8; w * ht * 4];
        if c.read_exact(&mut px).is_ok() {
            let _ = tx.send((h, px));
        }
    });
    let start = Instant::now();
    while r.view_thumbs.as_ref().unwrap().counts().clients == 0
        && start.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut got = None;
    frames_until(&mut r, 0, 240, |_| {
        if got.is_none() {
            got = rx.try_recv().ok();
        }
        got.is_some()
    });
    let (header, pixels) = got.expect("a whole View frame within 240 frames");
    assert_eq!(&header[0..8], VIEW_MAGIC, "the View's own magic");
    let w = u32::from_le_bytes(header[8..12].try_into().unwrap());
    let h = u32::from_le_bytes(header[12..16].try_into().unwrap());
    let master = u64::from_le_bytes(header[24..32].try_into().unwrap());
    assert_eq!((w, h), (1920, 1080), "the View at its own size");
    assert_eq!(master % 3, 0, "taken on a due frame: {master}");
    let reference = r.gpu.readback_rgba(&r.targets.view).await;
    assert!(pixels == reference, "the client's bytes are the View's");
    let c = r.thumbs.as_ref().unwrap().counts();
    assert_eq!(c.taken, 0, "no Preview client, no Preview readback: {c:?}");
}
