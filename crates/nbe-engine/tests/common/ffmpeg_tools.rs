//! Where the tests find ffprobe and ffmpeg (2026-11-29). Five test binaries
//! hard-coded /usr/local/bin/ffprobe, so a Homebrew relink to a broken build
//! (ffmpeg-full 9.1, missing libggml, on 11-28) failed them with no way to
//! point them at a working one. Resolution order:
//! 1. `NBE_FFPROBE` / `NBE_FFMPEG`, an absolute path (pins it);
//! 2. the first on PATH;
//! 3. Homebrew's two prefixes, /usr/local/bin then /opt/homebrew/bin.
//!
//! Included by each test binary with
//! `#[path = "common/ffmpeg_tools.rs"] mod ffmpeg_tools;`.
#![allow(dead_code)]

use std::path::PathBuf;

fn resolve(env: &str, name: &str) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(env) {
        let p = PathBuf::from(p);
        return (p.is_absolute() && p.is_file()).then_some(p);
    }
    if let Some(path) = std::env::var_os("PATH") {
        if let Some(found) = std::env::split_paths(&path)
            .map(|d| d.join(name))
            .find(|c| c.is_file())
        {
            return Some(found);
        }
    }
    ["/usr/local/bin", "/opt/homebrew/bin"]
        .iter()
        .map(|d| PathBuf::from(d).join(name))
        .find(|c| c.is_file())
}

pub fn ffprobe() -> Option<PathBuf> {
    resolve("NBE_FFPROBE", "ffprobe")
}

pub fn ffmpeg() -> Option<PathBuf> {
    resolve("NBE_FFMPEG", "ffmpeg")
}
