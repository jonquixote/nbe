//! SPEC v0.4.46 row 29 — a live picture on its way to the GPU never holds the
//! render thread.
//!
//! wgpu's `queue.write_texture` keeps the queue's lock while it makes a
//! staging buffer and copies the picture into it, and every queue call the
//! render thread makes waits on that lock: a news site on the air at 30
//! pictures a second dropped 137 frames in 20 s and put the slate up
//! (2026-12-22, a debug build on the reference Mac). `live.rs`'s upload
//! thread copies outside the lock instead.
//!
//! Its own test binary: another test's work on the GPU would be counted.

use nbe_engine::gpu::Gpu;
use nbe_engine::live::{FrameMailbox, FramePixels, LiveFrame, LiveStaging, LiveUploader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SIDE: u32 = 2048;
const PICTURES: u64 = 30;

#[tokio::test]
async fn an_upload_never_holds_the_render_threads_queue() {
    let Ok(gpu) = Gpu::init().await else {
        eprintln!("SKIP: no GPU");
        return;
    };
    let mailbox = Arc::new(FrameMailbox::default());
    let up = LiveUploader::start(
        "camera:test".into(),
        mailbox.clone(),
        gpu.device.clone(),
        gpu.queue.clone(),
    );
    let small = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("a uniform"),
        size: 256,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let size = wgpu::Extent3d {
        width: SIDE,
        height: SIDE,
        depth_or_array_layers: 1,
    };
    // Pictures made ahead: this thread only hands them over.
    let mut waiting: Vec<LiveFrame> = (1..=PICTURES)
        .rev()
        .map(|seq| LiveFrame {
            width: SIDE,
            height: SIDE,
            pixels: FramePixels::Packed(vec![seq as u8; (SIDE * SIDE * 4) as usize]),
            seq,
        })
        .collect();
    let began = Instant::now();
    let mut published = 0;
    // For each picture, the longest one of the render thread's calls took
    // while it went up.
    let mut waits = vec![Duration::ZERO; PICTURES as usize];
    loop {
        let done = up.ring.uploaded.load(Ordering::Acquire);
        if done == PICTURES {
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "{done} of {PICTURES} uploaded"
        );
        // The next picture is there as soon as the last one is up, so an
        // upload is running nearly all the time.
        if done == published {
            mailbox.publish(waiting.pop().expect("a picture left"));
            published += 1;
        }
        // What the render thread does each frame: writes its uniforms, submits.
        for submit in [false, true] {
            let asked = Instant::now();
            if submit {
                gpu.queue.submit(std::iter::empty());
            } else {
                gpu.queue.write_buffer(&small, 0, &[7; 256]);
            }
            let wait = &mut waits[done as usize];
            *wait = asked.elapsed().max(*wait);
        }
        std::thread::sleep(Duration::from_micros(200));
    }
    drop(up);
    // The measure: this machine's `write_texture` of the same picture, which
    // is how long the queue used to be held for each one.
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("the old way"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let picture = vec![9u8; (SIDE * SIDE * 4) as usize];
    let mut old_way: Vec<Duration> = (0..PICTURES)
        .map(|_| {
            let asked = Instant::now();
            gpu.queue.write_texture(
                tex.as_image_copy(),
                &picture,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIDE * 4),
                    rows_per_image: Some(SIDE),
                },
                size,
            );
            let took = asked.elapsed();
            gpu.queue.submit(std::iter::empty());
            took
        })
        .collect();
    // Medians: one late wake of a busy runner is not a held queue.
    waits.sort();
    old_way.sort();
    let (wait, old) = (waits[waits.len() / 2], old_way[old_way.len() / 2]);
    eprintln!(
        "LIVE UPLOAD: the render thread's longest call while a picture goes up: {wait:?} (at most {:?}); written the old way the queue is held {old:?}",
        waits[waits.len() - 1]
    );
    assert!(
        wait < old / 2,
        "the queue is free while a picture is copied: {wait:?} waited, against {old:?}"
    );
}

/// A picture whose rows do not end where the GPU wants them to (a guest's
/// phone held upright), each row its own colour: every row lands in its place.
#[tokio::test]
async fn a_picture_lands_whole_whatever_its_width() {
    let Ok(gpu) = Gpu::init().await else {
        eprintln!("SKIP: no GPU");
        return;
    };
    let (width, height) = (270u32, 480u32);
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("a guest"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut staging = LiveStaging::new(gpu.device.clone(), gpu.queue.clone());
    let go = AtomicBool::new(false);
    // More pictures than there are buffers: each is used again.
    for seq in 1..=8u32 {
        let made: Vec<u8> = (0..height)
            .flat_map(|y| std::iter::repeat_n((y + seq) as u8, width as usize * 4))
            .collect();
        let frame = LiveFrame {
            width,
            height,
            pixels: FramePixels::Packed(made.clone()),
            seq: seq as u64,
        };
        assert!(staging.put(&tex, &frame, &go), "picture {seq} is put");
        assert_eq!(gpu.readback_rgba(&tex).await, made, "picture {seq}, whole");
    }
    // Bytes that are not the picture they say they are are not put, and cost
    // no buffer.
    let wrong = LiveFrame {
        width,
        height,
        pixels: FramePixels::Packed(vec![0; 12]),
        seq: 9,
    };
    for _ in 0..8 {
        assert!(!staging.put(&tex, &wrong, &go));
    }
}
