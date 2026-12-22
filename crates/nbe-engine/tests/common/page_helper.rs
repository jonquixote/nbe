//! A stand-in for the web page helper (`nbe-page`), for the tests that check
//! the engine's side of its wire.
#![allow(dead_code)]

use nbe_decode::surface::SharedPicture;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Longer than anything here should take; a wait past it is a failure.
pub const PATIENCE: Duration = Duration::from_secs(20);

pub fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(t) = f() {
            return t;
        }
        assert!(Instant::now() < deadline, "waited {PATIENCE:?} for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A stand-in helper. Each start appends `start` to its log and each order
/// it is given a line; `body` is what it does, with `$SURFACES` the two
/// pictures' ids. `say` prints a line of news.
pub struct Helper {
    dir: tempfile::TempDir,
    /// Shared while this lives; slot 0 is all 10s, slot 1 all 20s.
    pub pictures: [SharedPicture; 2],
}

impl Helper {
    pub fn new(body: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let pictures = [solid(10), solid(20)];
        let script = format!(
            r#"#!/bin/sh
LOG='{log}'
SURFACES='{a},{b}'
echo "start $1" >> "$LOG"
say() {{ printf '%s\n' "$1"; }}
ready() {{ say '{{"on":"ready","width":64,"height":36,"surfaces":['"$SURFACES"']}}'; }}
page() {{ say '{{"on":"page","page":{{"url":"'"$1"'","title":"T","loading":false,"back":true,"forward":false,"filled":false,"controls":false}}}}'; }}
{body}
"#,
            log = dir.path().join("log").display(),
            a = pictures[0].id(),
            b = pictures[1].id(),
        );
        let path = dir.path().join("helper.sh");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir, pictures }
    }

    /// Answers at once, shows the first picture, and notes its orders.
    pub fn plain() -> Self {
        Self::new(
            r#"ready
say '{"on":"frame","slot":0,"seq":1}'
while read -r line; do echo "$line" >> "$LOG"; say '{"on":"alive"}'; done
echo end >> "$LOG""#,
        )
    }

    pub fn program(&self) -> PathBuf {
        self.dir.path().join("helper.sh")
    }

    pub fn log(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    pub fn wait_for(&self, line: &str) {
        until(line, || self.log().iter().any(|l| l == line).then_some(()));
    }
}

fn solid(v: u8) -> SharedPicture {
    let p = SharedPicture::create(64, 36).expect("a surface");
    assert!(p.write(|bytes, _| bytes.fill(v)));
    p
}
