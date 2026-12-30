//! What a television makes of a stream's captions: the standard's pop-on
//! captions of channel CC1, and a complaint about anything it must not be
//! sent. Written from the standard, not from the sender.

#![allow(dead_code)]

const COLUMNS: usize = 32;

#[derive(Default)]
pub struct Screen {
    loaded: Vec<(u8, String)>,
    shown: Vec<(u8, String)>,
    last: Option<[u8; 2]>,
    column: usize,
}

impl Screen {
    pub fn hear(&mut self, p: [u8; 2]) {
        for b in p {
            assert_eq!(b.count_ones() % 2, 1, "odd parity: {p:02x?}");
        }
        let (a, b) = (p[0] & 0x7F, p[1] & 0x7F);
        if (0x10..0x20).contains(&a) {
            // A code comes twice: the second of the two says nothing.
            if self.last.take() == Some(p) {
                return;
            }
            self.last = Some(p);
            match (a, b) {
                (0x14, 0x20) => {}
                (0x14, 0x2E) => self.loaded.clear(),
                (0x14, 0x2C) => self.shown.clear(),
                (0x14, 0x2F) => std::mem::swap(&mut self.shown, &mut self.loaded),
                (0x17, 0x21..=0x23) => self.column += (b - 0x20) as usize,
                (0x11, 0x30..=0x3F) => {
                    const SECOND: [char; 16] = [
                        '®', '°', '½', '¿', '™', '¢', '£', '♪', 'à', ' ', 'è', 'â', 'ê', 'î', 'ô',
                        'û',
                    ];
                    self.write(SECOND[(b - 0x30) as usize]);
                }
                (_, 0x50..=0x5F | 0x70..=0x7F) => {
                    // By the first byte, the row of its lower and upper half.
                    let rows = match a {
                        0x11 => [1, 2],
                        0x12 => [3, 4],
                        0x15 => [5, 6],
                        0x16 => [7, 8],
                        0x17 => [9, 10],
                        0x10 => [11, 0],
                        0x13 => [12, 13],
                        0x14 => [14, 15],
                        _ => panic!("no such row: {a:02x} {b:02x}"),
                    };
                    self.column = ((b & 0x0E) / 2 * 4) as usize;
                    self.loaded
                        .push((rows[usize::from(b & 0x20 != 0)], String::new()));
                }
                other => panic!("a code nobody sends: {other:02x?}"),
            }
            return;
        }
        self.last = None;
        for b in [a, b].into_iter().filter(|b| *b != 0) {
            self.write(match b {
                0x2A => 'á',
                0x5C => 'é',
                0x7E => 'ñ',
                b => b as char,
            });
        }
    }

    fn write(&mut self, c: char) {
        self.column += 1;
        assert!(self.column <= COLUMNS, "past the row's end");
        self.loaded.last_mut().expect("a row first").1.push(c);
    }

    /// What is on the screen, its rows from the top down.
    pub fn words(&self) -> String {
        let rows: Vec<_> = self.shown.iter().map(|(_, w)| w.as_str()).collect();
        rows.join(" / ")
    }

    pub fn rows(&self) -> Vec<u8> {
        self.shown.iter().map(|(row, _)| *row).collect()
    }
}
