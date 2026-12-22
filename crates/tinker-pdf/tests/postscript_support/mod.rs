//! CFF and Type 1 programs whose glyphs declare hints, written byte by byte,
//! and pages that embed them (`docs/design/hinting.md`, *CFF and Type 1 hint
//! application*): what `cff_type1_hinting.rs`, `render_regions.rs` and
//! `determinism.rs` draw hinted, built here so that a test knows every stem,
//! zone and glyph of what it draws and no target reads a file.
//!
//! One face, written five ways: a bare CFF, the same CFF in an `OTTO` sfnt,
//! a CID-keyed CFF whose one Font DICT carries the hints, and a Type 1
//! program. Its glyphs, in units of a 1 000-unit em:
//!
//! - `H`: stems from 80 to 160 and 440 to 520, a crossbar from 330 to 380,
//!   and edge hints at the baseline and at the cap height, 700;
//! - `I`: a stem from 100 to 180 between serifs from 40 to 240, its foot bar
//!   0 to 50 and its head bar 650 to 700, both bars stems;
//! - `i`: a stem from 100 to 170 up to the x-height, 500, and a dot from 600
//!   to 670, drawn under hints of its own: a `hintmask` in CFF and a hint
//!   replacement in Type 1;
//! - `m`: stems from 60 to 130, 255 to 325 and 450 to 520 up to the
//!   x-height, a counter group in CFF's `cntrmask` and Type 1's `vstem3`;
//! - `hyphen`: a bar from 250 to 320, its top a flex 10 units deep.
//!
//! Its zones are `BlueValues` −15 0 500 515 700 715, with `StdHW` 50 and
//! `StdVW` 80.
//!
//! # Why the allow
//!
//! Each binary compiles its own copy of this module and uses a different
//! subset.

#![allow(
    dead_code,
    reason = "shared by several test binaries; each uses a different subset"
)]

use tinker_pdf_font::type1::{encrypt, CHARSTRING_KEY, EEXEC_KEY};

/// The face's glyphs: each one's name, its StandardEncoding and WinAnsi
/// code, its CFF string ID, its CID in the CID-keyed program, and its
/// advance.
pub const GLYPHS: [(&str, u8, u16, u16, i32); 5] = [
    ("H", b'H', 41, 1, 600),
    ("I", b'I', 42, 2, 280),
    ("i", b'i', 74, 3, 270),
    ("m", b'm', 78, 4, 580),
    ("hyphen", b'-', 14, 5, 500),
];

/// Which program a font of the page embeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    /// A bare CFF, `/FontFile3 /Type1C`.
    Cff,
    /// The same CFF in an `OTTO` sfnt, `/FontFile3 /OpenType`.
    OpenType,
    /// A CID-keyed CFF under a composite font, `/FontFile3 /CIDFontType0C`.
    CidKeyed,
    /// A Type 1 program, `/FontFile`.
    Type1,
}

impl Program {
    /// Every program, in the order the page's fonts name them.
    pub const ALL: [Program; 4] = [
        Program::Cff,
        Program::OpenType,
        Program::CidKeyed,
        Program::Type1,
    ];

    /// The resource name of the font embedding it.
    pub fn font(self) -> &'static str {
        match self {
            Program::Cff => "F0",
            Program::OpenType => "F1",
            Program::CidKeyed => "F2",
            Program::Type1 => "F3",
        }
    }

    /// `text`, a string of the face's characters, as this font's string
    /// operand: one byte a character, or the CID-keyed font's two-byte CIDs.
    pub fn shown(self, text: &str) -> String {
        if self != Program::CidKeyed {
            return format!("({text})");
        }
        let cids: String = text
            .bytes()
            .map(|code| {
                let cid = GLYPHS
                    .iter()
                    .find(|glyph| glyph.1 == code)
                    .map_or(0, |glyph| glyph.3);
                format!("{cid:04X}")
            })
            .collect();
        format!("<{cids}>")
    }
}

// ---- CFF ------------------------------------------------------------------

/// A Type 2 charstring: each run's numbers, every one in the three-byte
/// 16-bit form, then its operator's bytes.
fn type2(runs: &[(&[i16], &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (numbers, op) in runs {
        for value in *numbers {
            out.push(28);
            out.extend_from_slice(&value.to_be_bytes());
        }
        out.extend_from_slice(op);
    }
    out
}

/// The face's charstrings in Type 2, `.notdef` first then [`GLYPHS`]' order.
/// Every width is written, after `nominalWidthX` 0.
fn type2_charstrings() -> Vec<Vec<u8>> {
    let h = type2(&[
        (&[600, 21, -21, 330, 50, 320, -20], &[1]),
        (&[80, 80, 280, 80], &[3]),
        (&[80, 0], &[21]),
        (
            &[
                80, 0, 0, 330, 280, 0, 0, -330, 80, 0, 0, 700, -80, 0, 0, -320, -280, 0, 0, 320,
                -80, 0,
            ],
            &[5],
        ),
        (&[], &[14]),
    ]);
    let i_capital = type2(&[
        (&[280, 0, 50, 600, 50], &[1]),
        (&[100, 80], &[3]),
        (&[40, 0], &[21]),
        (
            &[
                200, 0, 0, 50, -60, 0, 0, 600, 60, 0, 0, 50, -200, 0, 0, -50, 60, 0, 0, -600, -60,
                0,
            ],
            &[5],
        ),
        (&[], &[14]),
    ]);
    // The stem under its bottom and top edge hints and the stem's `vstem`,
    // then the dot under its own `hstem` and the same `vstem`.
    let i_small = type2(&[
        (&[270, 21, -21, 500, -20, 120, 70], &[18]),
        (&[100, 70], &[23]),
        (&[], &[19, 0b1101_0000]),
        (&[100, 0], &[21]),
        (&[70, 0, 0, 500, -70, 0], &[5]),
        (&[], &[19, 0b0011_0000]),
        (&[0, 100], &[21]),
        (&[70, 0, 0, 70, -70, 0], &[5]),
        (&[], &[14]),
    ]);
    // A `cntrmask` naming the three vertical stems.
    let m = type2(&[
        (&[580, 21, -21, 500, -20], &[18]),
        (&[60, 70, 125, 70, 125, 70], &[23]),
        (&[], &[20, 0b0011_1000]),
        (&[60, 0], &[21]),
        (
            &[
                70, 0, 0, 440, 125, 0, 0, -440, 70, 0, 0, 440, 125, 0, 0, -440, 70, 0, 0, 500,
                -460, 0,
            ],
            &[5],
        ),
        (&[], &[14]),
    ]);
    let hyphen = type2(&[
        (&[500, 250, 70], &[1]),
        (&[60, 250], &[21]),
        (&[380, 0, 0, 70], &[5]),
        (
            &[-40, 0, -110, 10, -40, 0, -50, 0, -110, -10, -30, 0, 50],
            &[12, 35],
        ),
        (&[], &[14]),
    ]);
    vec![vec![14], h, i_capital, i_small, m, hyphen]
}

/// Wraps `items` as a CFF INDEX with four-byte offsets.
fn index(items: &[Vec<u8>]) -> Vec<u8> {
    if items.is_empty() {
        return vec![0, 0];
    }
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    out.push(4);
    let mut offset = 1u32;
    out.extend_from_slice(&offset.to_be_bytes());
    for item in items {
        offset += item.len() as u32;
        out.extend_from_slice(&offset.to_be_bytes());
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

/// One DICT entry: operands in the fixed five-byte integer form, then the
/// operator, so a DICT's length does not depend on the offsets it holds.
fn entry(op: u16, operands: &[i32]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in operands {
        out.push(29);
        out.extend_from_slice(&value.to_be_bytes());
    }
    if op > 0xFF {
        out.extend([12, (op & 0xFF) as u8]);
    } else {
        out.push(op as u8);
    }
    out
}

/// The Private DICT: both widths 0, `BlueValues` as deltas, `StdHW` and
/// `StdVW`.
fn private_dict() -> Vec<u8> {
    let mut out = entry(20, &[0]);
    out.extend(entry(21, &[0]));
    out.extend(entry(6, &[-15, 15, 500, 15, 185, 15]));
    out.extend(entry(10, &[50]));
    out.extend(entry(11, &[80]));
    out
}

/// The face as a CFF program: name-keyed, its charset the glyphs' standard
/// strings, or CID-keyed, its charset their CIDs, one Font DICT holding the
/// Private DICT and FDSelect one range of it.
pub fn cff(cid: bool) -> Vec<u8> {
    let charstrings = index(&type2_charstrings());
    let mut charset = vec![0u8];
    for glyph in GLYPHS {
        let value = if cid { glyph.3 } else { glyph.2 };
        charset.extend_from_slice(&value.to_be_bytes());
    }
    let mut fd_select = Vec::new();
    if cid {
        fd_select.extend_from_slice(&[3, 0, 1, 0, 0, 0]);
        fd_select.extend_from_slice(&(GLYPHS.len() as u16 + 1).to_be_bytes());
    }
    let private = private_dict();
    let strings = if cid {
        index(&[b"Adobe".to_vec(), b"Identity".to_vec()])
    } else {
        index(&[])
    };
    let top = |at: [i32; 6]| {
        let mut out = Vec::new();
        if cid {
            out.extend(entry(0x0C1E, &[391, 392, 0]));
        }
        out.extend(entry(15, &[at[0]]));
        out.extend(entry(17, &[at[1]]));
        if cid {
            out.extend(entry(0x0C24, &[at[4]]));
            out.extend(entry(0x0C25, &[at[5]]));
        } else {
            out.extend(entry(18, &[at[2], at[3]]));
        }
        out
    };
    let header = [1u8, 0, 4, 4];
    let names = index(&[b"Hinted".to_vec()]);
    let top_len = top([0; 6]).len();
    let charset_at = header.len() + names.len() + (2 + 1 + 8 + top_len) + strings.len() + 2;
    let fd_select_at = charset_at + charset.len();
    let charstrings_at = fd_select_at + fd_select.len();
    let private_at = charstrings_at + charstrings.len();
    let fd_array_at = private_at + private.len();
    let at = [
        charset_at as i32,
        charstrings_at as i32,
        private.len() as i32,
        private_at as i32,
        fd_array_at as i32,
        fd_select_at as i32,
    ];
    let mut out = header.to_vec();
    out.extend(names);
    out.extend(index(&[top(at)]));
    out.extend(strings);
    out.extend(index(&[]));
    assert_eq!(out.len(), charset_at, "the charset lands where it was put");
    out.extend(charset);
    out.extend(fd_select);
    assert_eq!(out.len(), charstrings_at);
    out.extend(charstrings);
    assert_eq!(out.len(), private_at);
    out.extend(&private);
    if cid {
        let font_dict = entry(18, &[private.len() as i32, private_at as i32]);
        out.extend(index(&[font_dict]));
    }
    out
}

/// The bare CFF in an `OTTO` sfnt, as OpenType carries one.
pub fn otto() -> Vec<u8> {
    let program = cff(false);
    let tables: [(&[u8; 4], &[u8]); 2] = [(b"CFF ", &program), (b"head", &[0u8; 54])];
    let mut out = b"OTTO".to_vec();
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    let mut offset = 12 + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, data) in tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len();
        body.extend_from_slice(data);
    }
    out.extend(body);
    out
}

// ---- Type 1 ---------------------------------------------------------------

/// A Type 1 charstring: each run's numbers in their shortest forms, then its
/// operator's bytes.
fn type1(runs: &[(&[i32], &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (numbers, op) in runs {
        for &v in *numbers {
            if (-107..=107).contains(&v) {
                out.push((v + 139) as u8);
            } else if (108..=1131).contains(&v) {
                let u = v - 108;
                out.push((u / 256 + 247) as u8);
                out.push((u % 256) as u8);
            } else if (-1131..=-108).contains(&v) {
                let u = -v - 108;
                out.push((u / 256 + 251) as u8);
                out.push((u % 256) as u8);
            } else {
                out.push(255);
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
        out.extend_from_slice(op);
    }
    out
}

/// The face's charstrings in Type 1, in [`GLYPHS`]' order, each placed by
/// `hsbw` at its left side bearing, its stems relative to it: ghost stems for
/// the edges, `vstem3` for the `m`, a hint replacement for the `i`'s dot and
/// a flex for the hyphen's top.
fn type1_charstrings() -> Vec<Vec<u8>> {
    let h = type1(&[
        (&[80, 600], &[13]),
        (&[0, 21], &[1]),
        (&[330, 50], &[1]),
        (&[679, 21], &[1]),
        (&[0, 80], &[3]),
        (&[360, 80], &[3]),
        (&[0, 0], &[21]),
        (&[80], &[6]),
        (&[330], &[7]),
        (&[280], &[6]),
        (&[-330], &[7]),
        (&[80], &[6]),
        (&[700], &[7]),
        (&[-80], &[6]),
        (&[-320], &[7]),
        (&[-280], &[6]),
        (&[320], &[7]),
        (&[-80], &[6]),
        (&[], &[9, 14]),
    ]);
    let i_capital = type1(&[
        (&[40, 280], &[13]),
        (&[0, 50], &[1]),
        (&[650, 50], &[1]),
        (&[60, 80], &[3]),
        (&[0, 0], &[21]),
        (&[200], &[6]),
        (&[50], &[7]),
        (&[-60], &[6]),
        (&[600], &[7]),
        (&[60], &[6]),
        (&[50], &[7]),
        (&[-200], &[6]),
        (&[-50], &[7]),
        (&[60], &[6]),
        (&[-600], &[7]),
        (&[-60], &[6]),
        (&[], &[9, 14]),
    ]);
    let i_small = type1(&[
        (&[100, 270], &[13]),
        (&[0, 21], &[1]),
        (&[479, 21], &[1]),
        (&[0, 70], &[3]),
        (&[0, 0], &[21]),
        (&[70], &[6]),
        (&[500], &[7]),
        (&[-70], &[6]),
        (&[], &[9]),
        (&[4, 1, 3], &[12, 16]),
        (&[], &[12, 17, 10]),
        (&[0, 100], &[21]),
        (&[70], &[6]),
        (&[70], &[7]),
        (&[-70], &[6]),
        (&[], &[9, 14]),
    ]);
    let m = type1(&[
        (&[60, 580], &[13]),
        (&[0, 21], &[1]),
        (&[479, 21], &[1]),
        (&[0, 70, 195, 70, 390, 70], &[12, 1]),
        (&[0, 0], &[21]),
        (&[70], &[6]),
        (&[440], &[7]),
        (&[125], &[6]),
        (&[-440], &[7]),
        (&[70], &[6]),
        (&[440], &[7]),
        (&[125], &[6]),
        (&[-440], &[7]),
        (&[70], &[6]),
        (&[500], &[7]),
        (&[-460], &[6]),
        (&[], &[9, 14]),
    ]);
    let mut hyphen_runs: Vec<(Vec<i32>, Vec<u8>)> = vec![
        (vec![60, 500], vec![13]),
        (vec![250, 70], vec![1]),
        (vec![0, 250], vec![21]),
        (vec![380], vec![6]),
        (vec![70], vec![7]),
        (vec![1], vec![10]),
    ];
    // Section 8.3's form: the reference point, then the six control and end
    // points, each an `rmoveto` and a call of subroutine 2; then the height
    // control, 50, the end point and subroutine 0.
    for pair in [
        [-190, 0],
        [150, 0],
        [-110, 10],
        [-40, 0],
        [-50, 0],
        [-110, -10],
        [-30, 0],
    ] {
        hyphen_runs.push((pair.to_vec(), vec![21]));
        hyphen_runs.push((vec![2], vec![10]));
    }
    hyphen_runs.push((vec![50, 60, 320, 0], vec![10]));
    hyphen_runs.push((Vec::new(), vec![9, 14]));
    let borrowed: Vec<(&[i32], &[u8])> = hyphen_runs
        .iter()
        .map(|(numbers, op)| (numbers.as_slice(), op.as_slice()))
        .collect();
    let hyphen = type1(&borrowed);
    vec![h, i_capital, i_small, m, hyphen]
}

/// The subroutines: the four flex and hint replacement call (the Type 1
/// book's 8.4), and the `i`'s dot hints, subroutine 4.
fn type1_subrs() -> Vec<Vec<u8>> {
    vec![
        type1(&[(&[3, 0], &[12, 16]), (&[], &[12, 17, 12, 17, 12, 33, 11])]),
        type1(&[(&[0, 1], &[12, 16]), (&[], &[11])]),
        type1(&[(&[0, 2], &[12, 16]), (&[], &[11])]),
        vec![11],
        type1(&[(&[600, 70], &[1]), (&[0, 70], &[3]), (&[], &[11])]),
    ]
}

/// The lead bytes the program's charstrings and eexec section carry.
const PAD: [u8; 4] = [0x55; 4];

/// The face as a Type 1 program, and Table 125's three lengths.
pub fn type1_program() -> (Vec<u8>, [usize; 3]) {
    let mut clear = b"%!PS-AdobeFont-1.0: Hinted 001.000\n11 dict begin\n\
        /FontName /Hinted def\n/FontType 1 def\n\
        /FontMatrix [0.001 0 0 0.001 0 0] readonly def\n\
        /FontBBox {0 0 1000 1000} readonly def\n\
        /Encoding StandardEncoding def\ncurrentdict end\ncurrentfile eexec\n"
        .to_vec();
    let mut private = b"dup /Private 8 dict dup begin\n/lenIV 4 def\n\
        /BlueValues [-15 0 500 515 700 715] def\n/StdHW [50] def\n/StdVW [80] def\n"
        .to_vec();
    let subrs = type1_subrs();
    private.extend_from_slice(format!("/Subrs {} array\n", subrs.len()).as_bytes());
    for (index, code) in subrs.iter().enumerate() {
        let encrypted = encrypt(code, CHARSTRING_KEY, &PAD);
        private.extend_from_slice(format!("dup {index} {} RD ", encrypted.len()).as_bytes());
        private.extend_from_slice(&encrypted);
        private.extend_from_slice(b" NP\n");
    }
    private.extend_from_slice(b"ND\n");
    let glyphs = type1_charstrings();
    private.extend_from_slice(
        format!("2 index /CharStrings {} dict dup begin\n", glyphs.len() + 1).as_bytes(),
    );
    let notdef = type1(&[(&[0, 0], &[13]), (&[], &[14])]);
    let named = [(".notdef", notdef)]
        .into_iter()
        .chain(GLYPHS.iter().map(|glyph| glyph.0).zip(glyphs));
    for (name, code) in named {
        let encrypted = encrypt(&code, CHARSTRING_KEY, &PAD);
        private.extend_from_slice(format!("/{name} {} RD ", encrypted.len()).as_bytes());
        private.extend_from_slice(&encrypted);
        private.extend_from_slice(b" ND\n");
    }
    private.extend_from_slice(
        b"end\nend\nreadonly put\nnoaccess put\n\
          dup /FontName get exch definefont pop\nmark currentfile closefile\n",
    );
    let encrypted = encrypt(&private, EEXEC_KEY, &PAD);
    let mut trailer = b"\n".to_vec();
    for _ in 0..8 {
        trailer.extend_from_slice(&[b'0'; 64]);
        trailer.push(b'\n');
    }
    trailer.extend_from_slice(b"cleartomark\n");
    let lengths = [clear.len(), encrypted.len(), trailer.len()];
    clear.extend(encrypted);
    clear.extend(trailer);
    (clear, lengths)
}

// ---- the page -------------------------------------------------------------

/// One run of text the page shows: in `program`'s font, at `size` points,
/// its origin `at`.
#[derive(Clone, Debug)]
pub struct Run {
    pub program: Program,
    pub text: &'static str,
    pub size: f64,
    pub at: (f64, f64),
}

/// A stream object of `dict`'s entries and `data`.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// The `/FirstChar`, `/LastChar` and `/Widths` of a simple font of the face.
fn widths() -> String {
    let first = GLYPHS.iter().map(|glyph| glyph.1).min().unwrap_or(0);
    let last = GLYPHS.iter().map(|glyph| glyph.1).max().unwrap_or(0);
    let widths: Vec<String> = (first..=last)
        .map(|code| {
            GLYPHS
                .iter()
                .find(|glyph| glyph.1 == code)
                .map_or(0, |glyph| glyph.4)
                .to_string()
        })
        .collect();
    format!(
        "/FirstChar {first} /LastChar {last} /Widths [{}]",
        widths.join(" ")
    )
}

/// A page `width` by `height` points showing `runs`, each in a text object
/// of its own, filled black; with a cross-reference table, so it opens
/// without repair. Its fonts: `/F0` the bare CFF, `/F1` the `OTTO` face,
/// `/F2` the CID-keyed CFF under `/Identity-H`, and `/F3` the Type 1
/// program, each simple font under `/WinAnsiEncoding`.
pub fn page(runs: &[Run], (width, height): (f64, f64)) -> Vec<u8> {
    let mut content = String::new();
    for run in runs {
        content.push_str(&format!(
            "BT 0 g /{} {} Tf {} {} Td {} Tj ET\n",
            run.program.font(),
            run.size,
            run.at.0,
            run.at.1,
            run.program.shown(run.text)
        ));
    }
    let descriptor = |name: &str, file: &str| {
        format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags 32 \
             /FontBBox [0 -50 700 800] /ItalicAngle 0 /Ascent 800 /Descent -50 \
             /CapHeight 700 /StemV 80 {file} >>"
        )
        .into_bytes()
    };
    let simple = |name: &str, descriptor: u32| {
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding \
             {} /FontDescriptor {descriptor} 0 R >>",
            widths()
        )
        .into_bytes()
    };
    let (type1, [one, two, three]) = type1_program();
    let cid_widths: Vec<String> = GLYPHS
        .iter()
        .map(|glyph| format!("{} [{}]", glyph.3, glyph.4))
        .collect();
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] \
             /Resources << /Font << /F0 5 0 R /F1 8 0 R /F2 11 0 R /F3 15 0 R >> >> \
             /Contents 4 0 R >>"
        )
        .into_bytes(),
        stream("", content.as_bytes()),
        // 5 to 7: the bare CFF.
        simple("HintedCFF", 6),
        descriptor("HintedCFF", "/FontFile3 7 0 R"),
        stream("/Subtype /Type1C", &cff(false)),
        // 8 to 10: the OTTO face.
        simple("HintedOTF", 9),
        descriptor("HintedOTF", "/FontFile3 10 0 R"),
        stream("/Subtype /OpenType", &otto()),
        // 11 to 14: the CID-keyed CFF.
        b"<< /Type /Font /Subtype /Type0 /BaseFont /HintedCID /Encoding /Identity-H \
          /DescendantFonts [12 0 R] >>"
            .to_vec(),
        format!(
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HintedCID \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
             /DW 500 /W [{}] /FontDescriptor 13 0 R >>",
            cid_widths.join(" ")
        )
        .into_bytes(),
        descriptor("HintedCID", "/FontFile3 14 0 R"),
        stream("/Subtype /CIDFontType0C", &cff(true)),
        // 15 to 17: the Type 1 program.
        simple("HintedT1", 16),
        descriptor("HintedT1", "/FontFile 17 0 R"),
        stream(
            &format!("/Length1 {one} /Length2 {two} /Length3 {three}"),
            &type1,
        ),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// The text page's size, in points.
pub const TEXT_PAGE: (f64, f64) = (180.0, 140.0);

/// The text page: `HImi-` in each of the four fonts, side by side, on a line
/// at each whole size from 9 to 16 points, each origin at a fraction of a
/// point on each axis, so a render at 1x asks for each glyph at 9 to 16
/// pixels an em and rounds its origin from a phase of its own.
pub fn text_runs() -> Vec<Run> {
    let mut runs = Vec::new();
    let mut y = TEXT_PAGE.1 - 4.0;
    for (line, size) in (9..=16).enumerate() {
        let size = f64::from(size);
        y -= size + 2.0;
        for (column, program) in Program::ALL.into_iter().enumerate() {
            let fraction = [0.13, 0.37, 0.61, 0.84][(line + column) % 4];
            runs.push(Run {
                program,
                text: "HImi-",
                size,
                at: (3.0 + 44.0 * column as f64 + fraction, y + fraction / 2.0),
            });
        }
    }
    runs
}

/// [`text_runs`] on a [`TEXT_PAGE`].
pub fn text_page() -> Vec<u8> {
    page(&text_runs(), TEXT_PAGE)
}
