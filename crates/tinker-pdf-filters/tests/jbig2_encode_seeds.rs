//! The `jbig2_encode` target's committed seeds, written here and replayed on
//! stable.
//!
//! The target needs nightly, and what it asserts is worth asking on every
//! `cargo test`: the page the JBIG2 encoder was given is the page its decoder
//! reads. So the target's input and its run are `fuzz/src/jbig2_encode.rs`,
//! which this file includes by path: the seeds are written with that file's
//! encoder and replayed through the run the target makes of them.

use std::path::{Path, PathBuf};

/// The target's own file.
#[path = "../../../fuzz/src/jbig2_encode.rs"]
mod jbig2_encode;
use jbig2_encode::{exercise, Input, Picture, Ran, ADAPTIVE, TYPICAL};

/// One seed of `fuzz/corpus/jbig2_encode`: its name, its bytes and what its
/// run comes to.
struct Seed {
    name: String,
    bytes: Vec<u8>,
    comes: Ran,
}

/// Six letters of five dots by seven, each dot two pixels square.
fn letters() -> Vec<Picture> {
    const ROWS: [[u8; 7]; 6] = [
        [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
    ];
    ROWS.map(|rows| {
        let mut letter = Picture::white(10, 14);
        for (y, x) in (0..14).flat_map(|y| (0..10).map(move |x| (y, x))) {
            if rows[y as usize / 2] & (0b10000 >> (x / 2)) != 0 {
                letter.blacken(x, y);
            }
        }
        letter
    })
    .to_vec()
}

/// Bytes in no order, and the same ones every time.
struct Random(u32);

impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) % n
    }
}

/// [`letters`] in lines over a page, in no order, whole and no two touching.
fn print((width, height): (u32, u32)) -> Input {
    let mut random = Random(5);
    let mut places = Vec::new();
    for y in (2..height - 14).step_by(17) {
        let mut x = 2;
        while x + 10 <= width {
            places.push((random.below(6) as u8, x as i16, y as i16));
            x += 11 + random.below(3);
        }
    }
    Input {
        page: (width, height),
        letters: letters(),
        places,
        ..Input::default()
    }
}

/// A page's rows, black where `ink` says, with every bit past the width set.
fn raster((width, height): (u32, u32), ink: impl Fn(u32, u32) -> bool) -> Vec<u8> {
    let columns = width.div_ceil(8) * 8;
    let bits: Vec<bool> = (0..height)
        .flat_map(|y| (0..columns).map(move |x| (x, y)))
        .map(|(x, y)| x >= width || ink(x, y))
        .collect();
    bits.chunks(8)
        .map(|byte| byte.iter().fold(0, |byte, &bit| byte << 1 | u8::from(bit)))
        .collect()
}

/// Every seed: a page of nothing, of print, of print and what else a scan has,
/// and pages with no shape worth a symbol, or with one no decoder would draw;
/// then the letters over every edge of a page and past it, at each template and
/// each height of strip, and with an adaptive pixel where there can be none.
fn seeds() -> Vec<Seed> {
    let seed = |name: &str, input: Input, symbols| Seed {
        name: name.to_string(),
        bytes: input.encode(),
        comes: Ran {
            symbols,
            coded: true,
        },
    };
    let mut random = Random(11);
    let mut noise = |bytes: usize| -> Vec<u8> {
        std::iter::repeat_with(|| random.below(256) as u8)
            .take(bytes)
            .collect()
    };
    let small = print((120, 50));

    let mut seeds = vec![
        Seed {
            bytes: Vec::new(),
            ..seed("empty", Input::default(), false)
        },
        seed("print", print((200, 90)), true),
        seed("print-of-the-largest-page", print((256, 256)), true),
        seed(
            "print-ruled-and-soiled",
            Input {
                loose: raster((203, 90), |x, y| {
                    (y == 40 && x < 100) || (x * 7 + y * 13) % 211 == 0
                }),
                ..print((203, 90))
            },
            true,
        ),
        seed(
            "print-that-saves-too-little",
            Input {
                overhead: 255,
                ..print((200, 90))
            },
            false,
        ),
        // The lines of one length are one shape, a hundred pixels square, and
        // drawing each of them is more than the page's decoder will do.
        seed(
            "hatching-over-print",
            Input {
                page: (256, 136),
                letters: (0..8)
                    .map(|_| Picture {
                        data: noise(32),
                        ..Picture::white(16, 16)
                    })
                    .collect(),
                places: (0..28)
                    .map(|n: i16| (n as u8 % 8, 4 + n % 14 * 18, 102 + n / 14 * 17))
                    .collect(),
                loose: raster((256, 100), |x, y| (x + y) % 3 == 0),
                ..Input::default()
            },
            true,
        ),
        seed(
            "noise",
            Input {
                page: (61, 37),
                loose: noise(8 * 37),
                ..Input::default()
            },
            false,
        ),
        seed(
            "solid",
            Input {
                page: (33, 20),
                loose: vec![0xFF; 5 * 20],
                ..Input::default()
            },
            false,
        ),
        seed(
            "letters-over-every-edge",
            Input {
                places: vec![
                    (0, -5, -7),
                    (1, 115, -7),
                    (2, -5, 43),
                    (3, 115, 43),
                    (4, 50, 20),
                    (4, 53, 22),
                    (5, 50, 20),
                    (5, i16::MIN, 10),
                    (5, -12_000, 10),
                    (5, 60, 10),
                    (6, i16::MAX, 10),
                    (7, 10, i16::MIN),
                    (7, 10, -12_000),
                    (8, 10, i16::MAX),
                ],
                ..small.clone()
            },
            false,
        ),
        Seed {
            comes: Ran {
                symbols: false,
                coded: false,
            },
            ..seed(
                "an-adaptive-pixel-outside-its-field",
                Input {
                    options: ADAPTIVE,
                    ..small.clone()
                },
                false,
            )
        },
    ];
    // SBDSOFFSET at either end of its range, and the first adaptive pixel, the
    // only one three of the templates have, in a place of its own at each.
    let mut at = [(-8, -1), (127, -128), (-128, 0), (5, -3)];
    for template in 0..4 {
        let own = |kind: &str, options, offset, strips_above| {
            let input = Input {
                options: template | options,
                offset,
                strips_above,
                at,
                ..small.clone()
            };
            seed(&format!("template-{template}-{kind}"), input, false)
        };
        seeds.push(own("typical", TYPICAL | template << 4, -16, 0));
        seeds.push(own("adaptive", ADAPTIVE | (3 - template) << 4, 15, 255));
        at.rotate_left(1);
    }
    seeds
}

/// Where the corpus is.
fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/jbig2_encode")
}

/// Writes `fuzz/corpus/jbig2_encode` from [`seeds`], each under its name. Run
/// with `--ignored` when a seed changes; the corpus is committed, and a run
/// that rewrites it is a diff to read.
#[test]
#[ignore = "writes fuzz/corpus/jbig2_encode, which is committed"]
fn write_the_jbig2_encode_seeds() {
    std::fs::create_dir_all(directory()).expect("the corpus directory");
    for seed in seeds() {
        std::fs::write(directory().join(&seed.name), &seed.bytes).expect("a seed is written");
    }
}

/// **Every seed is a page the encoder codes and its decoder reads back**, and
/// comes to what it was written for: symbols, one region, or an adaptive pixel
/// refused. The corpus is [`seeds`]' bytes, seed for seed, and an input written
/// is the input read.
#[test]
fn the_jbig2_encode_seeds_come_to_what_they_were_written_for() {
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(directory())
        .expect("the corpus directory")
        .map(|entry| {
            let path = entry.expect("a directory entry").path();
            let name = path.file_name().expect("a name").to_string_lossy();
            (name.into_owned(), std::fs::read(&path).expect("a seed"))
        })
        .collect();
    files.sort();
    let seeds = seeds();
    let mut written: Vec<(String, Vec<u8>)> = seeds
        .iter()
        .map(|seed| (seed.name.clone(), seed.bytes.clone()))
        .collect();
    written.sort();
    assert!(
        files == written,
        "fuzz/corpus/jbig2_encode is not the seeds this file writes: \
         `cargo test -p tinker-pdf-filters --test jbig2_encode_seeds -- --ignored` writes them"
    );
    for seed in &seeds {
        assert_eq!(exercise(&seed.bytes), seed.comes, "{}", seed.name);
        let input = Input::decode(&seed.bytes);
        assert_eq!(Input::decode(&input.encode()), input, "{}", seed.name);
    }
}

/// **A seed cut short or with a byte turned over is another page**, and coded
/// and read back as any page is: every input is one.
#[test]
fn a_damaged_seed_is_a_page_like_any_other() {
    for seed in seeds() {
        let step = seed.bytes.len() / 8 + 1;
        for at in (0..seed.bytes.len()).step_by(step) {
            let _ = exercise(&seed.bytes[..at]);
            let mut flipped = seed.bytes.clone();
            flipped[at] ^= 0xFF;
            let _ = exercise(&flipped);
        }
    }
}
