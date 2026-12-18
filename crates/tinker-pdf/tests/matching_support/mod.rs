//! Faces a provider substitutes and pages that name fonts they do not embed,
//! written byte by byte (`docs/design/metric-substitution.md`): what
//! `metric_substitution.rs` holds metric matching to and `determinism.rs`
//! fingerprints, built here so that a test knows every point, advance and
//! style fact of the face it draws and no target reads a file.
//!
//! A face is a TrueType face of a 1000-unit em: its glyphs' contours and
//! advances as the test states them, a `(3,1)` `cmap` from each glyph's
//! character, and the style facts metric matching reads — `post`'s italic
//! angle, `OS/2`'s weight class, selection, x-height and cap height, `head`'s
//! `macStyle` — as the test sets them.
//!
//! # Why the allow
//!
//! Each binary compiles its own copy of this module and uses a different
//! subset.

#![allow(
    dead_code,
    reason = "shared by two test binaries; each uses a different subset"
)]

use std::sync::Arc;

use tinker_pdf::{Document, OpenOptions, SimpleFontProvider};

/// A point of a contour: `x`, `y` in font units, and whether it is on the
/// curve.
pub type Point = (i16, i16, bool);

/// One glyph of a face: the character its `cmap` maps to it, its advance in
/// font units, and its contours.
#[derive(Clone, Debug)]
pub struct Glyph {
    pub ch: char,
    pub advance: u16,
    pub contours: Vec<Vec<Point>>,
}

/// A box from `(x0, y0)` to `(x1, y1)`, one contour of four on-curve points
/// wound counterclockwise, as a TrueType outer contour is not — the winding a
/// fill does not care about.
pub fn rect(x0: i16, y0: i16, x1: i16, y1: i16) -> Vec<Point> {
    vec![
        (x0, y0, true),
        (x1, y0, true),
        (x1, y1, true),
        (x0, y1, true),
    ]
}

/// `OS/2` as a face states it: its version — 2 and later carry `sxHeight`
/// and `sCapHeight` — `usWeightClass`, `fsSelection`, `sxHeight` and
/// `sCapHeight`.
#[derive(Clone, Copy, Debug)]
pub struct Os2 {
    pub version: u16,
    pub weight_class: u16,
    pub selection: u16,
    pub x_height: i16,
    pub cap_height: i16,
}

/// A face: its glyphs, glyph 0 an empty `.notdef` before them, and the style
/// facts it states.
#[derive(Clone, Debug)]
pub struct Face {
    pub glyphs: Vec<Glyph>,
    /// `OS/2`, or none.
    pub os2: Option<Os2>,
    /// `post`'s `italicAngle`, in degrees.
    pub italic_angle: f64,
    /// `head`'s `macStyle`.
    pub mac_style: u16,
}

impl Face {
    /// A face of `glyphs` that states no style: no `OS/2`, an upright
    /// `post` and a plain `macStyle`.
    pub fn of(glyphs: Vec<Glyph>) -> Face {
        Face {
            glyphs,
            os2: None,
            italic_angle: 0.0,
            mac_style: 0,
        }
    }
}

/// One glyph's `glyf` entry: its contours' points as word deltas, its box
/// the box of its points.
fn glyph_data(glyph: &Glyph) -> Vec<u8> {
    if glyph.contours.is_empty() {
        return Vec::new();
    }
    let points: Vec<Point> = glyph.contours.iter().flatten().copied().collect();
    let xs = || points.iter().map(|p| p.0);
    let ys = || points.iter().map(|p| p.1);
    let mut out = Vec::new();
    out.extend_from_slice(&(glyph.contours.len() as i16).to_be_bytes());
    for value in [
        xs().min().unwrap_or(0),
        ys().min().unwrap_or(0),
        xs().max().unwrap_or(0),
        ys().max().unwrap_or(0),
    ] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    let mut end = 0usize;
    for contour in &glyph.contours {
        end += contour.len();
        out.extend_from_slice(&((end - 1) as u16).to_be_bytes());
    }
    out.extend_from_slice(&0u16.to_be_bytes()); // no instructions
    for (_, _, on_curve) in &points {
        out.push(u8::from(*on_curve));
    }
    let mut previous = 0i16;
    for (x, _, _) in &points {
        out.extend_from_slice(&(x - previous).to_be_bytes());
        previous = *x;
    }
    let mut previous = 0i16;
    for (_, y, _) in &points {
        out.extend_from_slice(&(y - previous).to_be_bytes());
        previous = *y;
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out
}

/// A `(3,1)` format-4 `cmap`, one segment a character and the terminating
/// segment, each mapping its character to its glyph by `idDelta`.
fn cmap(glyphs: &[Glyph]) -> Vec<u8> {
    let mut mapped: Vec<(u16, u16)> = glyphs
        .iter()
        .enumerate()
        .map(|(at, glyph)| {
            let code = u16::try_from(u32::from(glyph.ch)).expect("the BMP");
            (code, u16::try_from(at + 1).expect("few glyphs"))
        })
        .collect();
    mapped.sort_unstable();
    let segments = mapped.len() + 1;
    let seg_count_x2 = u16::try_from(segments * 2).expect("few segments");
    let mut selector = 0u16;
    while 1usize << (selector + 1) <= segments {
        selector += 1;
    }
    let range = 2u16 << selector;
    let mut sub = Vec::new();
    for value in [
        4u16,
        0,
        0,
        seg_count_x2,
        range,
        selector,
        seg_count_x2 - range,
    ] {
        sub.extend_from_slice(&value.to_be_bytes());
    }
    for (code, _) in &mapped {
        sub.extend_from_slice(&code.to_be_bytes());
    }
    sub.extend_from_slice(&0xFFFFu16.to_be_bytes());
    sub.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
    for (code, _) in &mapped {
        sub.extend_from_slice(&code.to_be_bytes());
    }
    sub.extend_from_slice(&0xFFFFu16.to_be_bytes());
    for (code, glyph) in &mapped {
        sub.extend_from_slice(&glyph.wrapping_sub(*code).to_be_bytes());
    }
    sub.extend_from_slice(&1u16.to_be_bytes());
    for _ in 0..segments {
        sub.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset
    }
    let length = u16::try_from(sub.len()).expect("a small subtable");
    sub[2..4].copy_from_slice(&length.to_be_bytes());
    let mut out = Vec::new();
    for value in [0u16, 1, 3, 1] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    out.extend_from_slice(&12u32.to_be_bytes());
    out.extend_from_slice(&sub);
    out
}

/// A table directory around `tables`, sorted by tag, each padded to four
/// bytes.
fn sfnt(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|(tag, _)| *tag);
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut padded = data.clone();
        while padded.len() % 4 != 0 {
            padded.push(0);
        }
        offset += padded.len();
        body.extend_from_slice(&padded);
    }
    out.extend_from_slice(&body);
    out
}

/// `face` as a TrueType face.
pub fn truetype(face: &Face) -> Vec<u8> {
    let count = u16::try_from(face.glyphs.len() + 1).expect("few glyphs");
    let mut glyf = Vec::new();
    let mut loca: Vec<u32> = vec![0];
    for glyph in &face.glyphs {
        glyf.extend_from_slice(&glyph_data(glyph));
        loca.push(glyf.len() as u32);
    }
    // `.notdef` is empty: its `loca` range is the one before the first glyph.
    loca.insert(0, 0);
    let loca: Vec<u8> = loca
        .iter()
        .flat_map(|offset| offset.to_be_bytes())
        .collect();

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[44..46].copy_from_slice(&face.mac_style.to_be_bytes());
    head[50..52].copy_from_slice(&1i16.to_be_bytes()); // long loca

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
    hhea[34..36].copy_from_slice(&count.to_be_bytes());

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&count.to_be_bytes());

    let mut hmtx = Vec::new();
    hmtx.extend_from_slice(&500u16.to_be_bytes());
    hmtx.extend_from_slice(&0i16.to_be_bytes());
    for glyph in &face.glyphs {
        hmtx.extend_from_slice(&glyph.advance.to_be_bytes());
        let lsb = glyph
            .contours
            .iter()
            .flatten()
            .map(|p| p.0)
            .min()
            .unwrap_or(0);
        hmtx.extend_from_slice(&lsb.to_be_bytes());
    }

    // Version 3.0: no glyph names.
    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    let angle = (face.italic_angle * 65_536.0).round() as i32;
    post[4..8].copy_from_slice(&angle.to_be_bytes());

    let mut tables = vec![
        (*b"cmap", cmap(&face.glyphs)),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"post", post),
    ];
    if let Some(os2) = face.os2 {
        let mut table = vec![0u8; 96];
        table[0..2].copy_from_slice(&os2.version.to_be_bytes());
        table[4..6].copy_from_slice(&os2.weight_class.to_be_bytes());
        table[6..8].copy_from_slice(&5u16.to_be_bytes()); // usWidthClass
        table[62..64].copy_from_slice(&os2.selection.to_be_bytes());
        table[86..88].copy_from_slice(&os2.x_height.to_be_bytes());
        table[88..90].copy_from_slice(&os2.cap_height.to_be_bytes());
        tables.push((*b"OS/2", table));
    }
    sfnt(tables)
}

/// What a font's descriptor states (9.8.1, Table 120), in glyph space.
#[derive(Clone, Copy, Debug)]
pub struct Descriptor {
    /// `/Flags` (Table 121).
    pub flags: u32,
    /// `/ItalicAngle`, degrees counterclockwise from the vertical.
    pub italic_angle: f64,
    /// `/XHeight`, or none.
    pub x_height: Option<f64>,
    /// `/CapHeight`, or none.
    pub cap_height: Option<f64>,
    /// `/StemV`.
    pub stem_v: f64,
    /// `/FontWeight`, or none.
    pub font_weight: Option<f64>,
}

impl Default for Descriptor {
    /// A nonsymbolic upright font stating no heights, a stem of zero —
    /// Table 120's unknown — and no weight.
    fn default() -> Descriptor {
        Descriptor {
            flags: 32,
            italic_angle: 0.0,
            x_height: None,
            cap_height: None,
            stem_v: 0.0,
            font_weight: None,
        }
    }
}

/// A simple font: its `/BaseFont`, the code `/Widths` starts at and the
/// widths it states, its descriptor and, where the font embeds one, its
/// program under `/FontFile2`.
pub struct Font<'a> {
    pub base_font: &'a str,
    pub first_char: u8,
    pub widths: &'a [f64],
    pub descriptor: Descriptor,
    pub program: Option<&'a [u8]>,
}

/// A document of one `width` by `height` page drawing `content` in `/F0`, a
/// `/TrueType` font as `font` describes it, `/Encoding /WinAnsiEncoding`,
/// `/MissingWidth 300`; with a cross-reference table.
pub fn page(font: &Font<'_>, content: &str, (width, height): (f64, f64)) -> Vec<u8> {
    let d = font.descriptor;
    let mut descriptor = format!(
        "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [-200 -300 1200 1000] \
         /ItalicAngle {} /Ascent 800 /Descent -200 /StemV {} /MissingWidth 300",
        font.base_font, d.flags, d.italic_angle, d.stem_v
    );
    if let Some(x_height) = d.x_height {
        descriptor.push_str(&format!(" /XHeight {x_height}"));
    }
    if let Some(cap_height) = d.cap_height {
        descriptor.push_str(&format!(" /CapHeight {cap_height}"));
    }
    if let Some(weight) = d.font_weight {
        descriptor.push_str(&format!(" /FontWeight {weight}"));
    }
    if font.program.is_some() {
        descriptor.push_str(" /FontFile2 7 0 R");
    }
    descriptor.push_str(" >>");
    let widths: Vec<String> = font.widths.iter().map(f64::to_string).collect();
    let last = usize::from(font.first_char) + font.widths.len().saturating_sub(1);
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] \
             /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
        )
        .into_bytes(),
        stream(content.as_bytes()),
        format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /{} /Encoding /WinAnsiEncoding \
             /FirstChar {} /LastChar {last} /Widths [{}] /FontDescriptor 6 0 R >>",
            font.base_font,
            font.first_char,
            widths.join(" ")
        )
        .into_bytes(),
        descriptor.into_bytes(),
    ];
    if let Some(program) = font.program {
        objects.push(stream(program));
    }
    pdf(&objects)
}

/// A stream object holding `bytes`.
fn stream(bytes: &[u8]) -> Vec<u8> {
    let mut out = format!("<< /Length {} >>\nstream\n", bytes.len()).into_bytes();
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\nendstream");
    out
}

/// A document of `objects`, numbered from one, the first its catalog, with
/// its cross-reference table.
fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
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

/// `bytes` opened with `face` as the host's provider, answering symbolic
/// requests too, its metric matching `on` or off.
pub fn opened(bytes: Vec<u8>, face: Vec<u8>, on: bool) -> Document {
    Document::open_with(
        bytes,
        &OpenOptions::default()
            .with_fonts(Arc::new(
                SimpleFontProvider::new(face).substituting_symbolic(),
            ))
            .with_metric_matching(on),
    )
    .expect("it opens")
}

/// The face `determinism.rs`'s `metric_matched` fixture is drawn through
/// (FT-14.6): an upright regular face whose `l` is one stem 80 units wide,
/// `H` two such stems and a bar, and `o` a ring about its counter, its
/// `OS/2` stating an x-height of 500 and a cap height of 700.
pub fn matched_face() -> Face {
    let mut counter = rect(140, 80, 420, 420);
    counter.reverse();
    Face {
        os2: Some(Os2 {
            version: 4,
            weight_class: 400,
            selection: 1 << 6,
            x_height: 500,
            cap_height: 700,
        }),
        ..Face::of(vec![
            Glyph {
                ch: 'l',
                advance: 300,
                contours: vec![rect(110, 0, 190, 700)],
            },
            Glyph {
                ch: 'H',
                advance: 600,
                contours: vec![
                    rect(80, 0, 160, 700),
                    rect(440, 0, 520, 700),
                    rect(160, 310, 440, 390),
                ],
            },
            Glyph {
                ch: 'o',
                advance: 560,
                contours: vec![rect(60, 0, 500, 500), counter],
            },
        ])
    }
}

/// The page that fixture draws: `lHo` at 36 points and `oHl` at 24 in an
/// unembedded TrueType font whose `/Widths` are wider than the face's
/// advances and whose descriptor slopes 12 degrees to the right, states an
/// x-height of 520 and a cap height of 730, and asks a stem of 120 — so with
/// the switch on each glyph is emboldened, scaled, fitted and sheared.
pub fn matched_page() -> Vec<u8> {
    let width = |code: u8| match code {
        b'H' => 640.0,
        b'l' => 330.0,
        b'o' => 590.0,
        _ => 0.0,
    };
    let widths: Vec<f64> = (b'H'..=b'o').map(width).collect();
    let font = Font {
        base_font: "Matched-Italic",
        first_char: b'H',
        widths: &widths,
        descriptor: Descriptor {
            flags: 32 | 64,
            italic_angle: -12.0,
            x_height: Some(520.0),
            cap_height: Some(730.0),
            stem_v: 120.0,
            font_weight: None,
        },
        program: None,
    };
    page(
        &font,
        "BT /F0 36 Tf 10 50 Td (lHo) Tj ET\nBT /F0 24 Tf 10 14 Td (oHl) Tj ET\n",
        (120.0, 100.0),
    )
}
