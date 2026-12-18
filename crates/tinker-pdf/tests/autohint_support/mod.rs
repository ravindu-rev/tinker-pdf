//! A face that carries no hints, written byte by byte, and pages that embed
//! it (`docs/design/hinting.md`, "An autohinter"): what `autohinting.rs`,
//! `render_regions.rs` and `determinism.rs` draw autohinted, built here so
//! that a test knows every stem, zone and glyph of what it draws and no
//! target reads a file.
//!
//! One face, written five ways: a TrueType face with no `fpgm`, no `prep`
//! and no glyph program, a bare CFF, the same CFF in an `OTTO` sfnt, a
//! CID-keyed CFF and a Type 1 program, none of whose glyphs declares a stem
//! or an edge hint. Its glyphs, in units of a 1 000-unit em, each a polygon
//! of on-curve points but the `o`:
//!
//! - `H`: stems from 60 to 140 and 460 to 540 up to the cap height, 700, and
//!   a crossbar from 320 to 380;
//! - `l`: a stem from 100 to 180 up to the ascender, 720;
//! - `n`: stems from 60 to 140 and 360 to 440 under a bar from 440 to the
//!   x-height, 500;
//! - `o`: a ring from −10 to 510, its stems 80 units wide and its bowls 70
//!   high, of quadratic curves in TrueType and cubic ones elsewhere;
//! - `x`: two strokes 110 units wide crossing from the baseline to the
//!   x-height;
//! - `z`: bars from 0 to 60 and 440 to 500, from 40 to 440, and a stroke
//!   between them.
//!
//! So the autohinter measures its Latin baseline at 0, its x-height at 500
//! with an overshoot of 10, its cap height at 700 and its ascender at 720,
//! its standard vertical stem 80, `l`'s, and its standard horizontal stem
//! 60, `z`'s; the CID-keyed program names no glyph, so its glyphs reach no
//! writing system and meet no zone.
//!
//! # Why the allow
//!
//! Each binary compiles its own copy of this module and uses a different
//! subset.

#![allow(
    dead_code,
    reason = "shared by three test binaries; each uses a different subset"
)]

use tinker_pdf_font::type1::{encrypt, CHARSTRING_KEY, EEXEC_KEY};

/// A point of a glyph's contour: across and up in font units, and whether it
/// is on the curve.
type Point = (i16, i16, bool);

/// The face's glyphs, in glyph order from 1: each one's name, its WinAnsi
/// code, its CFF string ID, its CID in the CID-keyed program, and its
/// advance.
pub const GLYPHS: [(&str, u8, u16, u16, i32); 6] = [
    ("H", b'H', 41, 1, 600),
    ("l", b'l', 77, 2, 280),
    ("n", b'n', 79, 3, 500),
    ("o", b'o', 80, 4, 500),
    ("x", b'x', 89, 5, 480),
    ("z", b'z', 91, 6, 480),
];

/// The polygons of the face's glyphs but the `o`, in [`GLYPHS`]' order, each
/// contour clockwise.
fn polygons(name: &str) -> Vec<Vec<(i16, i16)>> {
    match name {
        "H" => vec![vec![
            (60, 0),
            (60, 700),
            (140, 700),
            (140, 380),
            (460, 380),
            (460, 700),
            (540, 700),
            (540, 0),
            (460, 0),
            (460, 320),
            (140, 320),
            (140, 0),
        ]],
        "l" => vec![vec![(100, 0), (100, 720), (180, 720), (180, 0)]],
        "n" => vec![vec![
            (60, 0),
            (60, 500),
            (440, 500),
            (440, 0),
            (360, 0),
            (360, 440),
            (140, 440),
            (140, 0),
        ]],
        "x" => vec![
            vec![(40, 0), (330, 500), (440, 500), (150, 0)],
            vec![(330, 0), (40, 500), (150, 500), (440, 0)],
        ],
        "z" => vec![vec![
            (40, 0),
            (40, 60),
            (330, 440),
            (40, 440),
            (40, 500),
            (440, 500),
            (440, 440),
            (150, 60),
            (440, 60),
            (440, 0),
        ]],
        _ => Vec::new(),
    }
}

/// The `o` in TrueType's quadratic form: the outer contour clockwise, on the
/// curve at its extremes and off it at its corners, and the counter
/// anticlockwise.
fn quadratic_o() -> Vec<Vec<Point>> {
    vec![
        vec![
            (40, 250, true),
            (40, 510, false),
            (250, 510, true),
            (460, 510, false),
            (460, 250, true),
            (460, -10, false),
            (250, -10, true),
            (40, -10, false),
        ],
        vec![
            (120, 250, true),
            (120, 60, false),
            (250, 60, true),
            (380, 60, false),
            (380, 250, true),
            (380, 440, false),
            (250, 440, true),
            (120, 440, false),
        ],
    ]
}

/// A contour of cubic curves: its start, and each curve's two control points
/// and its end.
type Cubic = ((i16, i16), Vec<[(i16, i16); 3]>);

/// The `o` in cubic form, as CFF and Type 1 draw it: each contour its start
/// and then four curves, each two control points and an end.
fn cubic_o() -> Vec<Cubic> {
    vec![
        (
            (40, 250),
            vec![
                [(40, 394), (134, 510), (250, 510)],
                [(366, 510), (460, 394), (460, 250)],
                [(460, 106), (366, -10), (250, -10)],
                [(134, -10), (40, 106), (40, 250)],
            ],
        ),
        (
            (120, 250),
            vec![
                [(120, 150), (175, 60), (250, 60)],
                [(325, 60), (380, 150), (380, 250)],
                [(380, 350), (325, 440), (250, 440)],
                [(175, 440), (120, 350), (120, 250)],
            ],
        ),
    ]
}

/// A glyph's contours as TrueType states them.
fn truetype_contours(name: &str) -> Vec<Vec<Point>> {
    if name == "o" {
        return quadratic_o();
    }
    polygons(name)
        .into_iter()
        .map(|contour| contour.into_iter().map(|(x, y)| (x, y, true)).collect())
        .collect()
}

/// A drawing step of a glyph in CFF or Type 1: a move to a contour's start,
/// a line, or a curve, each in absolute font units.
#[derive(Clone, Copy)]
enum Step {
    Move(i16, i16),
    Line(i16, i16),
    Curve([(i16, i16); 3]),
}

/// A glyph's steps as CFF and Type 1 draw it, each contour ending where its
/// last step ends and closed after it.
fn steps(name: &str) -> Vec<Vec<Step>> {
    if name == "o" {
        return cubic_o()
            .into_iter()
            .map(|(start, curves)| {
                let mut contour = vec![Step::Move(start.0, start.1)];
                contour.extend(curves.into_iter().map(Step::Curve));
                contour
            })
            .collect();
    }
    polygons(name)
        .into_iter()
        .map(|contour| {
            let mut points = contour.into_iter();
            let (x, y) = points.next().expect("a contour has a point");
            let mut steps = vec![Step::Move(x, y)];
            steps.extend(points.map(|(x, y)| Step::Line(x, y)));
            steps
        })
        .collect()
}

// ---- TrueType -------------------------------------------------------------

/// What the TrueType face carries beside its outlines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrueType {
    /// No `fpgm`, no `prep` and no glyph program: the autohinter's.
    Unhinted,
    /// A `prep` that pushes a value and pops it: a face that carries hints,
    /// which the autohinter never fits.
    WithPrep,
    /// The `l` carrying a glyph program that pushes a value and pops it, in
    /// a face with neither `fpgm` nor `prep`: that glyph is its program's.
    ProgramOnL,
}

/// A program that does nothing: `PUSHB[0] 1`, then `POP`.
const NOTHING: [u8; 3] = [0xB0, 0x01, 0x21];

/// A simple glyph's `glyf` entry: its contours and `instructions`, every
/// flag spelled out and every coordinate a word; no entry at all for a glyph
/// with no contour.
fn simple_glyph(contours: &[Vec<Point>], instructions: &[u8]) -> Vec<u8> {
    if contours.is_empty() {
        return Vec::new();
    }
    let points: Vec<Point> = contours.iter().flatten().copied().collect();
    let xs = || points.iter().map(|p| p.0);
    let ys = || points.iter().map(|p| p.1);
    let mut g = Vec::new();
    g.extend((contours.len() as i16).to_be_bytes());
    for v in [
        xs().min().unwrap_or(0),
        ys().min().unwrap_or(0),
        xs().max().unwrap_or(0),
        ys().max().unwrap_or(0),
    ] {
        g.extend(v.to_be_bytes());
    }
    let mut end = 0usize;
    for contour in contours {
        end += contour.len();
        g.extend(((end - 1) as u16).to_be_bytes());
    }
    g.extend((instructions.len() as u16).to_be_bytes());
    g.extend_from_slice(instructions);
    for &(_, _, on) in &points {
        g.push(u8::from(on));
    }
    let mut previous = 0i16;
    for x in xs() {
        g.extend((x - previous).to_be_bytes());
        previous = x;
    }
    previous = 0;
    for y in ys() {
        g.extend((y - previous).to_be_bytes());
        previous = y;
    }
    g
}

/// A (3,1) format 4 `cmap` mapping each `(character, glyph)` pair, one
/// segment a character and the closing `0xFFFF`.
fn unicode_cmap(pairs: &[(u16, u16)]) -> Vec<u8> {
    let mut pairs = pairs.to_vec();
    pairs.sort_unstable();
    let segments = pairs.len() as u16 + 1;
    let mut power = 1u16;
    let mut selector = 0u16;
    while power * 2 <= segments {
        power *= 2;
        selector += 1;
    }
    let mut sub = Vec::new();
    for v in [
        4u16,
        0,
        0,
        segments * 2,
        power * 2,
        selector,
        (segments - power) * 2,
    ] {
        sub.extend(v.to_be_bytes());
    }
    for &(code, _) in &pairs {
        sub.extend(code.to_be_bytes());
    }
    sub.extend(0xFFFFu16.to_be_bytes());
    sub.extend(0u16.to_be_bytes());
    for &(code, _) in &pairs {
        sub.extend(code.to_be_bytes());
    }
    sub.extend(0xFFFFu16.to_be_bytes());
    for &(code, glyph) in &pairs {
        sub.extend(glyph.wrapping_sub(code).to_be_bytes());
    }
    sub.extend(1u16.to_be_bytes());
    for _ in 0..segments {
        sub.extend(0u16.to_be_bytes());
    }
    let length = sub.len() as u16;
    sub[2..4].copy_from_slice(&length.to_be_bytes());
    let mut cmap = Vec::new();
    for v in [0u16, 1, 3, 1] {
        cmap.extend(v.to_be_bytes());
    }
    cmap.extend(12u32.to_be_bytes());
    cmap.extend(sub);
    cmap
}

/// An sfnt of `version` holding `tables`, its directory in the order given.
fn sfnt(version: u32, tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    let mut out = version.to_be_bytes().to_vec();
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0u8; 6]);
    let mut offset = 12 + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend(0u32.to_be_bytes());
        out.extend((offset as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        let mut padded = data.clone();
        while padded.len() % 4 != 0 {
            padded.push(0);
        }
        offset += padded.len();
        body.extend(padded);
    }
    out.extend(body);
    out
}

/// The face as a TrueType program, carrying what `carries` says: `cmap`
/// (3,1), `glyf`, `head` at 1 000 units an em with long `loca` offsets,
/// `hhea`, `hmtx`, `loca`, a version 1.0 `maxp`, and a `prep` only where
/// asked.
pub fn truetype(carries: TrueType) -> Vec<u8> {
    let count = GLYPHS.len() as u16 + 1;
    let mut glyf = Vec::new();
    let mut loca = vec![0u32, 0];
    for glyph in GLYPHS {
        let program: &[u8] = if carries == TrueType::ProgramOnL && glyph.0 == "l" {
            &NOTHING
        } else {
            &[]
        };
        glyf.extend(simple_glyph(&truetype_contours(glyph.0), program));
        loca.push(glyf.len() as u32);
    }
    let loca: Vec<u8> = loca.iter().flat_map(|o| o.to_be_bytes()).collect();
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[50..52].copy_from_slice(&1i16.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&count.to_be_bytes());
    let mut hmtx = vec![0u8; 4];
    for glyph in GLYPHS {
        hmtx.extend((glyph.4 as u16).to_be_bytes());
        hmtx.extend(0i16.to_be_bytes());
    }
    // Version 1.0: the limits a TrueType profile states, each enough for
    // the one program the face may carry.
    let mut maxp = 0x0001_0000u32.to_be_bytes().to_vec();
    for v in [count, 64, 4, 0, 0, 2, 0, 0, 0, 0, 16, 16, 0, 0] {
        maxp.extend(v.to_be_bytes());
    }
    let pairs: Vec<(u16, u16)> = GLYPHS
        .iter()
        .zip(1u16..)
        .map(|(glyph, id)| (u16::from(glyph.1), id))
        .collect();
    let mut tables = vec![
        (*b"cmap", unicode_cmap(&pairs)),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
    ];
    if carries == TrueType::WithPrep {
        tables.push((*b"prep", NOTHING.to_vec()));
    }
    sfnt(0x0001_0000, tables)
}

// ---- CFF ------------------------------------------------------------------

/// A Type 2 operand in the three-byte 16-bit form.
fn t2(value: i16) -> [u8; 3] {
    let [hi, lo] = value.to_be_bytes();
    [28, hi, lo]
}

/// A glyph's Type 2 charstring: its width over a `nominalWidthX` of 0 on
/// the first `rmoveto`, each contour's start an `rmoveto`, each line an
/// `rlineto` and each curve an `rrcurveto`, all relative to the point
/// before; then `endchar`.
fn type2_charstring(name: &str, advance: i32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = (0i16, 0i16);
    let mut first = true;
    for contour in steps(name) {
        for step in contour {
            match step {
                Step::Move(x, y) => {
                    if first {
                        out.extend(t2(advance as i16));
                        first = false;
                    }
                    out.extend(t2(x - at.0));
                    out.extend(t2(y - at.1));
                    out.push(21);
                    at = (x, y);
                }
                Step::Line(x, y) => {
                    out.extend(t2(x - at.0));
                    out.extend(t2(y - at.1));
                    out.push(5);
                    at = (x, y);
                }
                Step::Curve(points) => {
                    for (x, y) in points {
                        out.extend(t2(x - at.0));
                        out.extend(t2(y - at.1));
                        at = (x, y);
                    }
                    out.push(8);
                }
            }
        }
    }
    out.push(14);
    out
}

/// Wraps `items` as a CFF INDEX with four-byte offsets.
fn index(items: &[Vec<u8>]) -> Vec<u8> {
    if items.is_empty() {
        return vec![0, 0];
    }
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    out.push(4);
    let mut offset = 1u32;
    out.extend(offset.to_be_bytes());
    for item in items {
        offset += item.len() as u32;
        out.extend(offset.to_be_bytes());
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
        out.extend(value.to_be_bytes());
    }
    if op > 0xFF {
        out.extend([12, (op & 0xFF) as u8]);
    } else {
        out.push(op as u8);
    }
    out
}

/// The face as a CFF program: name-keyed, its charset the glyphs' standard
/// strings, or CID-keyed, its charset their CIDs, one Font DICT holding the
/// Private DICT and FDSelect one range of it. The Private DICT holds both
/// widths, 0, and no hint value.
pub fn cff(cid: bool) -> Vec<u8> {
    let mut charstrings = vec![vec![14u8]];
    charstrings.extend(
        GLYPHS
            .iter()
            .map(|glyph| type2_charstring(glyph.0, glyph.4)),
    );
    let charstrings = index(&charstrings);
    let mut charset = vec![0u8];
    for glyph in GLYPHS {
        let value = if cid { glyph.3 } else { glyph.2 };
        charset.extend(value.to_be_bytes());
    }
    let mut fd_select = Vec::new();
    if cid {
        fd_select.extend([3, 0, 1, 0, 0, 0]);
        fd_select.extend((GLYPHS.len() as u16 + 1).to_be_bytes());
    }
    let mut private = entry(20, &[0]);
    private.extend(entry(21, &[0]));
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
    let names = index(&[b"Unhinted".to_vec()]);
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
    sfnt(
        0x4F54_544F,
        vec![(*b"CFF ", cff(false)), (*b"head", vec![0u8; 54])],
    )
}

// ---- Type 1 ---------------------------------------------------------------

/// A Type 1 charstring number in its shortest form.
fn t1(v: i32) -> Vec<u8> {
    if (-107..=107).contains(&v) {
        vec![(v + 139) as u8]
    } else if (108..=1131).contains(&v) {
        let u = v - 108;
        vec![(u / 256 + 247) as u8, (u % 256) as u8]
    } else if (-1131..=-108).contains(&v) {
        let u = -v - 108;
        vec![(u / 256 + 251) as u8, (u % 256) as u8]
    } else {
        let mut out = vec![255];
        out.extend(v.to_be_bytes());
        out
    }
}

/// A glyph's Type 1 charstring: `hsbw` at a side bearing of 0, each
/// contour's start an `rmoveto`, each line an `rlineto` and each curve an
/// `rrcurveto`, all relative to the point before, each contour closed by
/// `closepath`; then `endchar`.
fn type1_charstring(name: &str, advance: i32) -> Vec<u8> {
    let mut out = t1(0);
    out.extend(t1(advance));
    out.push(13);
    let mut at = (0i32, 0i32);
    for contour in steps(name) {
        for step in contour {
            let points: Vec<(i16, i16)> = match step {
                Step::Move(x, y) | Step::Line(x, y) => vec![(x, y)],
                Step::Curve(points) => points.to_vec(),
            };
            for (x, y) in points {
                let (x, y) = (i32::from(x), i32::from(y));
                out.extend(t1(x - at.0));
                out.extend(t1(y - at.1));
                at = (x, y);
            }
            out.push(match step {
                Step::Move(..) => 21,
                Step::Line(..) => 5,
                Step::Curve(_) => 8,
            });
        }
        out.push(9);
    }
    out.push(14);
    out
}

/// The lead bytes the program's charstrings and eexec section carry.
const PAD: [u8; 4] = [0x55; 4];

/// The face as a Type 1 program, and Table 125's three lengths. Its Private
/// dictionary holds no hint value but the empty `BlueValues` the format asks
/// for.
pub fn type1_program() -> (Vec<u8>, [usize; 3]) {
    let mut clear = b"%!PS-AdobeFont-1.0: Unhinted 001.000\n11 dict begin\n\
        /FontName /Unhinted def\n/FontType 1 def\n\
        /FontMatrix [0.001 0 0 0.001 0 0] readonly def\n\
        /FontBBox {0 -10 600 720} readonly def\n\
        /Encoding StandardEncoding def\ncurrentdict end\ncurrentfile eexec\n"
        .to_vec();
    let mut private = b"dup /Private 8 dict dup begin\n/lenIV 4 def\n\
        /BlueValues [ ] def\n/Subrs 0 array\nND\n"
        .to_vec();
    private.extend_from_slice(
        format!("2 index /CharStrings {} dict dup begin\n", GLYPHS.len() + 1).as_bytes(),
    );
    let mut notdef = t1(0);
    notdef.extend(t1(0));
    notdef.extend([13, 14]);
    let named = [(".notdef", notdef)].into_iter().chain(
        GLYPHS
            .iter()
            .map(|glyph| (glyph.0, type1_charstring(glyph.0, glyph.4))),
    );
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

/// Which program a font of the page embeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    /// The TrueType face, `/FontFile2`.
    TrueType,
    /// The bare CFF, `/FontFile3 /Type1C`.
    Cff,
    /// The same CFF in an `OTTO` sfnt, `/FontFile3 /OpenType`.
    OpenType,
    /// The CID-keyed CFF under a composite font, `/FontFile3 /CIDFontType0C`.
    CidKeyed,
    /// The Type 1 program, `/FontFile`.
    Type1,
}

impl Program {
    /// Every program, in the order the page's fonts name them.
    pub const ALL: [Program; 5] = [
        Program::TrueType,
        Program::Cff,
        Program::OpenType,
        Program::CidKeyed,
        Program::Type1,
    ];

    /// The resource name of the font embedding it.
    pub fn font(self) -> &'static str {
        match self {
            Program::TrueType => "F0",
            Program::Cff => "F1",
            Program::OpenType => "F2",
            Program::CidKeyed => "F3",
            Program::Type1 => "F4",
        }
    }

    /// Whether its glyphs reach a writing system: every program's but the
    /// CID-keyed one's, which names no glyph.
    pub fn named(self) -> bool {
        self != Program::CidKeyed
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

/// One run of text the page shows: in `program`'s font, at `size` points,
/// its origin `at`.
#[derive(Clone, Debug)]
pub struct Run {
    pub program: Program,
    pub text: String,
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

/// [`page_with`] over the TrueType face that carries no hints.
pub fn page(runs: &[Run], size: (f64, f64)) -> Vec<u8> {
    page_with(&truetype(TrueType::Unhinted), runs, size)
}

/// A page `width` by `height` points showing `runs`, each in a text object
/// of its own, filled black; with a cross-reference table, so it opens
/// without repair. Its fonts: `/F0` the TrueType program `truetype`, `/F1`
/// the bare CFF, `/F2` the `OTTO` face, `/F3` the CID-keyed CFF under
/// `/Identity-H`, and `/F4` the Type 1 program, each simple font under
/// `/WinAnsiEncoding`.
pub fn page_with(truetype: &[u8], runs: &[Run], (width, height): (f64, f64)) -> Vec<u8> {
    let mut content = String::new();
    for run in runs {
        content.push_str(&format!(
            "BT 0 g /{} {} Tf {} {} Td {} Tj ET\n",
            run.program.font(),
            run.size,
            run.at.0,
            run.at.1,
            run.program.shown(&run.text)
        ));
    }
    let descriptor = |name: &str, file: &str| {
        format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags 32 \
             /FontBBox [0 -10 600 720] /ItalicAngle 0 /Ascent 720 /Descent -10 \
             /CapHeight 700 /StemV 80 {file} >>"
        )
        .into_bytes()
    };
    let simple = |subtype: &str, name: &str, descriptor: u32| {
        format!(
            "<< /Type /Font /Subtype /{subtype} /BaseFont /{name} /Encoding /WinAnsiEncoding \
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
             /Resources << /Font << /F0 5 0 R /F1 8 0 R /F2 11 0 R /F3 14 0 R \
             /F4 18 0 R >> >> /Contents 4 0 R >>"
        )
        .into_bytes(),
        stream("", content.as_bytes()),
        // 5 to 7: the TrueType face.
        simple("TrueType", "UnhintedTT", 6),
        descriptor("UnhintedTT", "/FontFile2 7 0 R"),
        stream(&format!("/Length1 {}", truetype.len()), truetype),
        // 8 to 10: the bare CFF.
        simple("Type1", "UnhintedCFF", 9),
        descriptor("UnhintedCFF", "/FontFile3 10 0 R"),
        stream("/Subtype /Type1C", &cff(false)),
        // 11 to 13: the OTTO face.
        simple("Type1", "UnhintedOTF", 12),
        descriptor("UnhintedOTF", "/FontFile3 13 0 R"),
        stream("/Subtype /OpenType", &otto()),
        // 14 to 17: the CID-keyed CFF.
        b"<< /Type /Font /Subtype /Type0 /BaseFont /UnhintedCID /Encoding /Identity-H \
          /DescendantFonts [15 0 R] >>"
            .to_vec(),
        format!(
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /UnhintedCID \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
             /DW 500 /W [{}] /FontDescriptor 16 0 R >>",
            cid_widths.join(" ")
        )
        .into_bytes(),
        descriptor("UnhintedCID", "/FontFile3 17 0 R"),
        stream("/Subtype /CIDFontType0C", &cff(true)),
        // 18 to 20: the Type 1 program.
        simple("Type1", "UnhintedT1", 19),
        descriptor("UnhintedT1", "/FontFile 20 0 R"),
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
pub const TEXT_PAGE: (f64, f64) = (240.0, 170.0);

/// The text page: `Hlnoxz` in each of the five fonts, side by side, on a
/// line at each whole size from 8 to 16 points, each origin at a fraction of
/// a point on each axis, so a render at 1x asks for each glyph at 8 to 16
/// pixels an em and rounds its origin from a phase of its own.
pub fn text_runs() -> Vec<Run> {
    let mut runs = Vec::new();
    let mut y = TEXT_PAGE.1 - 4.0;
    for (line, size) in (8..=16).enumerate() {
        let size = f64::from(size);
        y -= size + 2.0;
        for (column, program) in Program::ALL.into_iter().enumerate() {
            let fraction = [0.13, 0.37, 0.61, 0.84, 0.29][(line + column) % 5];
            runs.push(Run {
                program,
                text: "Hlnoxz".to_owned(),
                size,
                at: (2.0 + 47.0 * column as f64 + fraction, y + fraction / 2.0),
            });
        }
    }
    runs
}

/// [`text_runs`] on a [`TEXT_PAGE`].
pub fn text_page() -> Vec<u8> {
    page(&text_runs(), TEXT_PAGE)
}
