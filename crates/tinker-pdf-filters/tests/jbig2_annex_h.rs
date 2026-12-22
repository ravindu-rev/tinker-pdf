//! The symbol encoder against ITU-T T.88 Annex H.1, which prints both what
//! each segment of its file decodes to and the segment itself.
//!
//! What the annex says a segment holds, coded under the parameters the segment
//! states, is the segment byte for byte. A round trip through this crate's own
//! decoder says that nothing is lost; this says that the coding is T.88's.

#[path = "jbig2_support/annex_h.rs"]
mod annex_h;

use annex_h::ANNEX_H;
use std::ops::Range;
use tinker_pdf_filters::{
    jbig2_decode, jbig2_symbol_dictionary_segment, jbig2_text_region_segment, Jbig2Instance,
    Jbig2Params, Jbig2Raster, Jbig2SymbolDictionarySource, Jbig2TextRegionSource,
};

/// Figure H.2.
#[rustfmt::skip]
const LETTER_P: [&str; 8] = [
    "####.",
    "#...#",
    "#...#",
    "#...#",
    "####.",
    "#....",
    "#....",
    "#....",
];

/// Figure H.4 a).
#[rustfmt::skip]
const LETTER_C: [&str; 6] = [
    ".####.",
    "#....#",
    "#.....",
    "#.....",
    "#....#",
    ".####.",
];

/// Figure H.4 b), and Figure H.12 a).
#[rustfmt::skip]
const LETTER_A: [&str; 6] = [
    ".####.",
    ".....#",
    ".#####",
    "#....#",
    "#....#",
    ".#####",
];

/// A picture's rows packed, a 1 for each `#`.
fn packed(rows: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for row in rows {
        for eight in row.as_bytes().chunks(8) {
            let bits = eight.iter().enumerate();
            out.push(bits.fold(0, |byte, (x, &cell)| {
                byte | (u8::from(cell == b'#') << (7 - x))
            }));
        }
    }
    out
}

fn raster<'a>(rows: &[&str], data: &'a [u8]) -> Jbig2Raster<'a> {
    Jbig2Raster {
        width: rows[0].len() as u32,
        height: rows.len() as u32,
        stride: rows[0].len().div_ceil(8),
        data,
    }
}

/// One segment of the annex's file: its number, its page, all its bytes, and
/// its data's.
struct Segment {
    number: u32,
    page: u8,
    bytes: Range<usize>,
    data: Range<usize>,
}

/// The file's segments, by the short form of 7.2's header, which is the only
/// one it uses: the number, the flags, the count of segments referred to with
/// the retention bits, their numbers, the page and the length.
fn segments() -> Vec<Segment> {
    let be32 = |at: usize| u32::from_be_bytes(ANNEX_H[at..at + 4].try_into().expect("four bytes"));
    let mut out = Vec::new();
    // D.4's header is thirteen bytes.
    let mut at = 13;
    while at < ANNEX_H.len() {
        let page = at + 6 + usize::from(ANNEX_H[at + 5] >> 5);
        let data = page + 5..page + 5 + be32(page + 1) as usize;
        out.push(Segment {
            number: be32(at),
            page: ANNEX_H[page],
            bytes: at..data.end,
            data: data.clone(),
        });
        at = data.end;
    }
    out
}

/// The data of segment `number`.
fn segment(number: u32) -> &'static [u8] {
    let segments = segments();
    let found = segments.iter().find(|segment| segment.number == number);
    &ANNEX_H[found.expect("a segment of the annex").data.clone()]
}

/// The segments of page `page`, as a PDF would carry them: those of page 0 are
/// every page's.
fn stream(page: u8) -> Vec<u8> {
    let segments = segments();
    let own = segments.iter().filter(|segment| segment.page == page);
    own.flat_map(|segment| ANNEX_H[segment.bytes.clone()].to_vec())
        .collect()
}

/// `width` by `height` pixels of page 2 from `(x, y)`.
fn page_2(x: usize, y: usize, width: usize, height: usize) -> Vec<String> {
    let mut warnings = Vec::new();
    let params = Jbig2Params {
        globals: &stream(0),
        width: 64,
        height: 56,
        work_ceiling: None,
    };
    let bits = jbig2_decode(&stream(2), &params, 8 * 56, &mut warnings).expect("page 2");
    assert_eq!(warnings, []);
    (y..y + height)
        .map(|y| {
            (x..x + width)
                .map(|x| ['.', '#'][usize::from((bits[y * 8 + x / 8] >> (7 - x % 8)) & 1)])
                .collect()
        })
        .collect()
}

/// The symbols of segments 0 and 9, in the order 7.4.3 numbers them for the text
/// region that refers to the two.
const LETTERS: [&[&str]; 3] = [&LETTER_P, &LETTER_C, &LETTER_A];

/// What segment 10 decodes to, as segment 3's list prints it: each symbol's
/// number in [`LETTERS`] and where its *lower* left corner goes.
const PLACED: [(u32, i32, i32); 5] = [(1, 0, 5), (2, 8, 5), (0, 16, 7), (2, 23, 5), (1, 31, 5)];

/// **The letters here are the annex's.** Segment 2 carries the "c" and the "a"
/// side by side and uncompressed (Figure H.3), six rows of twelve pixels before
/// its export flags; and page 2 draws segment 0's and segment 9's where H.1
/// puts them.
#[test]
fn the_letters_are_the_ones_the_annex_prints() {
    let side_by_side: Vec<String> = LETTER_C
        .iter()
        .zip(LETTER_A)
        .map(|(c, a)| format!("{c}{a}"))
        .collect();
    let rows: Vec<&str> = side_by_side.iter().map(String::as_str).collect();
    let bitmap = packed(&rows);
    assert!(
        segment(2)
            .windows(bitmap.len())
            .any(|bytes| bytes == bitmap),
        "segment 2 holds {bitmap:02X?}"
    );
    // Segment 10's region is at (4, 1).
    for (symbol, x, bottom) in PLACED {
        let letter = LETTERS[symbol as usize];
        let top = 1 + bottom as usize + 1 - letter.len();
        assert_eq!(
            page_2(4 + x as usize, top, letter[0].len(), letter.len()),
            letter
        );
    }
}

/// **H.1's arithmetic dictionaries, coded from the symbols they decode to, are
/// its segments**: segment 9, the "c" and the "a", and segment 16, the "a"
/// alone, both at SDTEMPLATE 2 with A1 at (2, -1).
#[test]
fn h1s_symbol_dictionary_re_encodes_byte_for_byte() {
    let (c, a) = (packed(&LETTER_C), packed(&LETTER_A));
    let (c, a) = (raster(&LETTER_C, &c), raster(&LETTER_A, &a));
    for (number, symbols) in [(9, &[c, a][..]), (16, &[a][..])] {
        let coded = jbig2_symbol_dictionary_segment(&Jbig2SymbolDictionarySource {
            template: 2,
            at: [(2, -1); 4],
            symbols,
        });
        assert_eq!(coded.as_deref(), Ok(segment(number)), "segment {number}");
    }
}

/// **H.1's arithmetic text region, coded from the placements it decodes to, is
/// its segment**: strips of four rows, an SBDSOFFSET of 3, and a coordinate
/// that starts one strip above the region.
#[test]
fn h1s_text_region_re_encodes_byte_for_byte() {
    let sizes = LETTERS.map(|letter| (letter[0].len() as u32, letter.len() as u32));
    let instances = PLACED.map(|(symbol, x, bottom)| Jbig2Instance {
        symbol,
        x,
        y: bottom + 1 - LETTERS[symbol as usize].len() as i32,
    });
    let coded = jbig2_text_region_segment(
        &Jbig2TextRegionSource {
            width: 37,
            height: 8,
            symbols: &sizes,
            instances: &instances,
            strip_rows: 4,
            offset: 3,
            strips_above: 1,
        },
        4,
        1,
        0,
    );
    assert_eq!(coded.as_deref(), Ok(segment(10)));
}
