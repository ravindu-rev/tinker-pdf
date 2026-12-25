//! Ruling 4 for shaping: the same text shapes to the same integers, on every
//! target.
//!
//! `docs/design/shaping.md`'s milestone 2 asks for *"shaping fingerprints
//! committed and reproduced by the determinism CI legs on all four targets"*,
//! and this is that file. `crates/tinker-pdf/tests/determinism.rs` does the
//! same job for rendered pages and this one is deliberately in its register,
//! including the two things that file learned the hard way:
//!
//! - **A fingerprint of nothing is extremely stable.** That file's `text`
//!   fixture hashed a blank page for months because the face never loaded.
//!   So every corpus here is checked for how much it produced *before* it is
//!   hashed, and a run that stopped shaping fails rather than becoming the
//!   new baseline.
//! - **When one of these fails it means one of two opposite things.** Either
//!   shaping deliberately changed — update the constant in the same commit and
//!   say what moved — or two targets disagree, which is a determinism bug and
//!   the constant is not the thing to change.
//!
//! # Why this is not SHA-256
//!
//! `determinism.rs` hashes with `tinker_pdf_crypto::sha2`, and this crate does
//! not depend on `tinker-pdf-crypto`. Adding the edge to fingerprint six
//! numbers per glyph would be a dependency bought for a test, so the digest
//! below is FNV-1a, written out in nine lines. Nothing here is defending
//! against an adversary choosing the input to collide: it is defending against
//! a `f32` creeping into an advance and rounding differently on aarch64, and
//! for that any avalanching function over the bytes does the job. What matters
//! is that the arithmetic is integer and the input is canonical, and both are
//! visible in this file.
//!
//! # What the corpora are
//!
//! Nine, because there are nine things to pin. The shaping one drives the
//! committed text-rendering-tests faces through [`Shaper::shape_text`], the
//! entry point a consumer calls, and Hangul syllables through a face built
//! here that covers their jamo and not them, and folds in every field of
//! every glyph. The
//! bidi one drives paragraphs of mixed direction through
//! [`Paragraph::new`] and folds in the levels and the visual order. The
//! vertical one drives paragraphs of mixed orientation through
//! [`Shaper::shape_text_vertical`] over faces with vertical metrics and
//! features, and folds in each run's direction, how it stands and every
//! field of every glyph (FT-07b.8). The AAT one drives every `MORX` section
//! through its face, and a face built here carrying a `morx`, a `kerx` of
//! every format, a `trak`, a `feat` and an `ankr`, through
//! [`Shaper::shape_text`] at a size, and folds in each run's direction and
//! warning count and every field of every glyph (FT-07c.18). The Graphite
//! one drives the vendored Graphite faces and the synthetic ones
//! `graphite.rs` assembles through [`Shaper::shape_text`], and folds in the
//! same (FT-07d.15). The variation one drives texts through a variable face
//! built here — feature variations in `GSUB` and `GPOS`, `GDEF` deltas and an
//! `HVAR` — as it stands and at instances across its design space, and folds
//! in each instance's coordinates and the same (FT-07a.6). The variable
//! column one drives a column through a variable face for each place a
//! column's metrics come from — `HVAR`, `VVAR`, `gvar`'s phantom points and a
//! `VORG` — at the same instances, through
//! [`Shaper::shape_text_vertical`], and folds in each instance's coordinates
//! and what the vertical one does (FT-07b.7). The justification one justifies
//! runs through a Latin face under a `JSTF` and an Arabic face kashida
//! elongates (`Shaper::justify`) to a list of widths, and folds in each
//! width, what the call took, by which priority and how many glyphs it
//! inserted, and the same (FT-07e.4). The Graphite justification one does
//! that to runs of faces justified by the levels their glyphs state — the
//! face `graphite_compiled` holds and one built here, which inserts and kerns
//! at three levels — and to runs of one that states none, and folds in what
//! each run's glyphs can take beside them (FT-07d.13).
//!
//! The first two, the AAT sections, the vendored Graphite faces and the
//! compiled one are
//! `include_str!`/`include_bytes!` rather than read from disk, and the jamo
//! face, the vertical faces, the AAT one, the synthetic Graphite ones, the
//! variable ones and the justified ones are built here byte by byte (the jamo
//! and vertical ones and the variable columns' by `column_face`, which
//! `vertical.rs` shares, the
//! Graphite ones by `graphite_face`, which `graphite.rs` shares, the variable
//! one by `variation_face`, which `synthetic.rs` and `variations.rs` share,
//! and the justified ones by `justify_face`, which `justify.rs` shares),
//! because
//! the fourth target is `wasm32-wasip1` under wasmtime and it has no
//! filesystem unless somebody remembers to grant one.

use std::collections::BTreeMap;

use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::bidi::{BaseDirection, Paragraph};
use tinker_pdf_shape::shape::itemize;
use tinker_pdf_shape::{Orientation, Plans, ShapedRun, Shaper, Tag};

// The face assembler `vertical.rs` writes its columns' faces with.
mod column_face;
use column_face::{
    cursive_pos, gdef, layout_table, ligature_subst, lookup, mark_pos, pair_pos, single_pos,
    single_subst, variable_columns, Face,
};

/// FNV-1a, 64 bits. Integer, associative over a byte stream, and identical on
/// every target because it is `u64` multiplication and exclusive-or.
struct Digest(u64);

impl Digest {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    fn new() -> Self {
        Self(Self::OFFSET)
    }

    fn byte(&mut self, byte: u8) {
        self.0 ^= u64::from(byte);
        self.0 = self.0.wrapping_mul(Self::PRIME);
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.byte(*byte);
        }
    }

    fn i32(&mut self, value: i32) {
        self.bytes(&value.to_be_bytes());
    }

    fn finish(&self) -> String {
        format!("{:016x}", self.0)
    }
}

/// The faces the shaping corpus drives, embedded so the wasm leg can read
/// them.
fn face_bytes(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "TestGSUBOne.otf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestGSUBOne.otf").as_slice()
        }
        "TestGPOSOne.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestGPOSOne.ttf").as_slice()
        }
        "TestGPOSTwo.otf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestGPOSTwo.otf").as_slice()
        }
        "TestGPOSThree.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestGPOSThree.ttf").as_slice()
        }
        "TestShapeEthi.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestShapeEthi.ttf").as_slice()
        }
        // The one right-to-left face in the corpus, and the only one whose
        // glyphs reach cursive attachment, the joining forms and the
        // direction-dependent half of attachment propagation. Without it a
        // `f32` creeping into a cursive chain would not move any number here.
        "TestShapeAran.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestShapeAran.ttf").as_slice()
        }
        "TestCMAP14.otf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestCMAP14.otf").as_slice()
        }
        // Two Brahmic faces, for the same reason the Arabic one is here: the
        // Universal Shaping Engine's syllables and its reordering pause are
        // reached by no other case in this corpus, so without them a defect in
        // either would move no number.
        "NotoSansBalinese-Regular.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/NotoSansBalinese-Regular.ttf")
                .as_slice()
        }
        "TestShapeLana.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestShapeLana.ttf").as_slice()
        }
        // Kannada, added after milestone 5's last commits found this corpus
        // blind to three of its own behaviours: the reph, the joiner deleted
        // after `GSUB`, and a syllable-final base plus halant appear in no
        // other section here. A fingerprint that cannot see a behaviour cannot
        // report that two targets disagree about it.
        "NotoSansKannada-Regular.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/NotoSansKannada-Regular.ttf")
                .as_slice()
        }
        // The declined sections' faces, and the billion-laughs one, are not
        // fingerprinted: two of them shape to `.notdef` today and one is a
        // budget test whose output is a refusal.
        _ => return None,
    })
}

/// The fixtures the render strings come from.
const FIXTURES: &[&str] = &[
    include_str!("../data/text-rendering-tests/testcases/CMAP-1.html"),
    include_str!("../data/text-rendering-tests/testcases/CMAP-2.html"),
    include_str!("../data/text-rendering-tests/testcases/GSUB-1.html"),
    include_str!("../data/text-rendering-tests/testcases/GSUB-2.html"),
    include_str!("../data/text-rendering-tests/testcases/GPOS-1.html"),
    include_str!("../data/text-rendering-tests/testcases/GPOS-2.html"),
    include_str!("../data/text-rendering-tests/testcases/GPOS-3.html"),
    include_str!("../data/text-rendering-tests/testcases/GPOS-4.html"),
    include_str!("../data/text-rendering-tests/testcases/SHARAN-1.html"),
    include_str!("../data/text-rendering-tests/testcases/SHBALI-1.html"),
    include_str!("../data/text-rendering-tests/testcases/SHLANA-3.html"),
    include_str!("../data/text-rendering-tests/testcases/SHKNDA-2.html"),
    include_str!("../data/text-rendering-tests/testcases/SHKNDA-3.html"),
    // What FT-08 added to the Universal Shaping Engine's plan, which no
    // section above reaches: the cluster grammar's halant joining its base
    // across a mark, the grapheme joiner and the other default-ignorables
    // kept through `GSUB` and dropped after it, the fifteen cases whose
    // gid311 the face cannot make, and the six whose marks it attaches where
    // their fixtures draw them unattached.
    include_str!("../data/text-rendering-tests/testcases/SHLANA-2.html"),
    include_str!("../data/text-rendering-tests/testcases/SHLANA-7.html"),
    include_str!("../data/text-rendering-tests/testcases/SHLANA-10.html"),
];

/// Hangul syllables a face that covers their jamo and not them draws as the
/// jamo (FT-08.15): the Unicode Standard's worked example, U+D4DB, whose
/// jamo are U+1111 U+1171 U+11B6, and U+AC00, U+1100 U+1161, which has no
/// trailing consonant.
const HANGUL: &str = "\u{D4DB}\u{AC00}";

/// The face [`HANGUL`] is shaped through: a glyph for each of its five jamo,
/// each with an advance of its own, and none for either syllable.
fn jamo_face() -> Face {
    let cmap = [
        ('\u{1100}', 1),
        ('\u{1111}', 2),
        ('\u{1161}', 3),
        ('\u{1171}', 4),
        ('\u{11B6}', 5),
    ];
    let mut face = Face::new(6, &cmap);
    face.advances = vec![1000, 610, 630, 470, 450, 520];
    face
}

/// The paragraphs the bidi corpus resolves.
///
/// Chosen to reach every branch of UAX #9 that has one: a strong right-to-left
/// run, a number inside it (I1's two-level bump), a bracket pair whose
/// contents decide its direction (N0), an isolate, an overflowing embedding,
/// and trailing whitespace (L1).
const PARAGRAPHS: &[&str] = &[
    "hello world",
    "\u{05D0}\u{05D1}\u{05D2}",
    "abc \u{05D0}\u{05D1} 123 def",
    "\u{05D0}\u{05D1} (\u{05D2} 42) \u{05D0}",
    "abc (\u{0627}\u{0628} def) ghi",
    "a\u{2067}bc\u{05D0}\u{2069}d",
    "a\u{202B}\u{05D0}1\u{202C}b   ",
    "\u{0627}\u{0644}\u{0639}\u{0631}\u{0628}\u{064A}\u{0629} 2026",
    "\u{05D0}\u{05D1}\u{05D2} ",
];

/// The shaping fingerprint, and how many glyphs went into it.
fn shaping() -> (String, usize) {
    shaping_with(None)
}

/// [`shaping`], with every shaper over a face made with that face's entry
/// in `kept` where one is given — what a caller that keeps a face's
/// [`Plans`] does.
fn shaping_with(kept: Option<&BTreeMap<String, Plans>>) -> (String, usize) {
    let mut digest = Digest::new();
    let mut glyphs = 0usize;
    for fixture in FIXTURES {
        for (font, render) in cases(fixture) {
            let Some(bytes) = face_bytes(&font) else {
                continue;
            };
            let face = Sfnt::parse(bytes).expect("a fixture font is a valid sfnt");
            let shaper = Shaper::new(&face);
            let shaper = match kept.and_then(|kept| kept.get(&font)) {
                Some(plans) => shaper.with_plans(plans),
                None => shaper,
            };
            // The font name and the text go into the digest as well, so that a
            // corpus that lost a case is a different fingerprint rather than a
            // shorter one that happens to collide.
            digest.bytes(font.as_bytes());
            digest.bytes(render.as_bytes());
            digest.bytes(&face.units_per_em.to_be_bytes());
            // `Auto` rather than a fixed direction, so that the Arabic
            // fixture resolves to a right-to-left paragraph the way a
            // consumer's would. Every other case in the corpus is Latin,
            // Ethiopic or Han and resolves to base level zero either way, so
            // this changes nothing about them.
            let (_, runs) = shaper.shape_text(&render, BaseDirection::Auto);
            for run in &runs {
                digest.byte(u8::from(run.direction().is_forward()));
                for glyph in run.glyphs() {
                    digest.bytes(&glyph.glyph.to_be_bytes());
                    digest.bytes(&glyph.cluster.to_be_bytes());
                    digest.i32(glyph.x_advance);
                    digest.i32(glyph.y_advance);
                    digest.i32(glyph.x_offset);
                    digest.i32(glyph.y_offset);
                    glyphs += 1;
                }
            }
        }
    }
    let jamo = jamo_face().build();
    let face = Sfnt::parse(&jamo).expect("the jamo face is a valid sfnt");
    digest.bytes(HANGUL.as_bytes());
    digest.bytes(&face.units_per_em.to_be_bytes());
    let (_, runs) = Shaper::new(&face).shape_text(HANGUL, BaseDirection::Auto);
    for run in &runs {
        digest.byte(u8::from(run.direction().is_forward()));
        for glyph in run.glyphs() {
            digest.bytes(&glyph.glyph.to_be_bytes());
            digest.bytes(&glyph.cluster.to_be_bytes());
            digest.i32(glyph.x_advance);
            digest.i32(glyph.y_advance);
            digest.i32(glyph.x_offset);
            digest.i32(glyph.y_offset);
            glyphs += 1;
        }
    }
    (digest.finish(), glyphs)
}

/// The bidi fingerprint, and how many characters went into it.
fn bidi() -> (String, usize) {
    let mut digest = Digest::new();
    let mut characters = 0usize;
    for text in PARAGRAPHS {
        for direction in [
            BaseDirection::Auto,
            BaseDirection::LeftToRight,
            BaseDirection::RightToLeft,
        ] {
            let paragraph = Paragraph::new(text, direction);
            digest.bytes(text.as_bytes());
            digest.byte(paragraph.base_level().number());
            let line = paragraph.line(0..paragraph.len());
            for level in line.levels() {
                digest.byte(level.number());
            }
            for at in line.visual_order() {
                digest.bytes(&u32::try_from(*at).unwrap_or(u32::MAX).to_be_bytes());
                characters += 1;
            }
        }
    }
    (digest.finish(), characters)
}

// --- the vertical corpus ---------------------------------------------------

/// Ideographs upright: 漢, 字, 一 and 二, the ideographic comma and full stop,
/// each with a `vmtx` entry and a `glyf` top of its own; the comma and stop
/// take `vert` forms (glyphs 7, 8) and `vrt2` ones (9, 10), and 一 joins 二
/// down the column under `curs`.
fn vertical_ideographs() -> Face {
    let cmap = [
        ('\u{6F22}', 1),
        ('\u{5B57}', 2),
        ('\u{4E00}', 3),
        ('\u{4E8C}', 4),
        ('\u{3001}', 5),
        ('\u{3002}', 6),
    ];
    let mut face = Face::new(11, &cmap).with_vertical(
        &[
            (1000, 100),
            (1000, 90),
            (980, 120),
            (1000, 110),
            (1100, 60),
            (1000, 700),
            (1000, 650),
            (1000, 120),
            (1000, 130),
            (990, 140),
            (1010, 150),
        ],
        &[0, 820, 830, 760, 840, 150, 160, 790, 800, 770, 780],
    );
    face.advances = vec![
        500, 1000, 1000, 1000, 900, 1000, 1000, 1000, 1000, 1000, 1000,
    ];
    face.gsub = Some(layout_table(
        &[*b"DFLT", *b"hani"],
        &[(*b"vert", vec![0]), (*b"vrt2", vec![1])],
        &[
            lookup(1, 0, &[single_subst(&[(5, 7), (6, 8)])]),
            lookup(1, 0, &[single_subst(&[(5, 9), (6, 10)])]),
        ],
    ));
    face.gpos = Some(layout_table(
        &[*b"DFLT", *b"hani"],
        &[(*b"curs", vec![0])],
        &[lookup(3, 0, &[cursive_pos(3, (520, -100), 4, (450, 900))])],
    ));
    face
}

/// Katakana ス and ト kerned down the column under `vkrn` — a `YAdvance` on
/// the first, a `YPlacement` on the second, and an `XAdvance` a column does
/// not take — and か with the combining voiced sound mark attached under
/// `mark`, `GDEF` naming the mark.
fn vertical_kana() -> Face {
    let cmap = [
        ('\u{30B9}', 1),
        ('\u{30C8}', 2),
        ('\u{304B}', 3),
        ('\u{3099}', 4),
    ];
    let mut face = Face::new(5, &cmap).with_vertical(
        &[
            (1000, 120),
            (1000, 120),
            (1000, 110),
            (1000, 120),
            (1000, 0),
        ],
        &[760, 760, 750, 770, 900],
    );
    face.advances[4] = 600;
    face.gdef = Some(gdef(&[(1, 1), (2, 1), (3, 1), (4, 3)]));
    face.gpos = Some(layout_table(
        &[*b"DFLT", *b"kana"],
        &[(*b"vkrn", vec![0]), (*b"mark", vec![1])],
        &[
            lookup(
                2,
                0,
                &[pair_pos(1, 2, 0x000C, &[-300, -200], 0x0002, &[-40])],
            ),
            lookup(4, 0, &[mark_pos(4, (300, 900), 3, (900, 800))]),
        ],
    ));
    face
}

/// A paragraph's other orientations: an ideograph and a full-width digit
/// upright, kerned under `vkrn`; Latin and digits sideways along a line,
/// under `liga` (`fi`, glyph 16), `kern` (`a` then `b`) and `vrtr` (`v`,
/// glyph 18), with a `vert` form for `v` (glyph 17) a sideways run must not
/// take; and a Hebrew word sideways at its right-to-left level.
fn vertical_mixed() -> Face {
    let cmap = [
        ('\u{6F22}', 1),
        ('a', 2),
        ('b', 3),
        ('v', 4),
        (' ', 5),
        ('f', 6),
        ('i', 7),
        ('2', 8),
        ('0', 9),
        ('6', 10),
        ('\u{FF12}', 11),
        ('\u{05E9}', 12),
        ('\u{05DC}', 13),
        ('\u{05D5}', 14),
        ('\u{05DD}', 15),
        ('\u{5B57}', 19),
    ];
    let mut face = Face::new(20, &cmap);
    face.advances = (0..20u16).map(|glyph| 400 + glyph * 13).collect();
    let metrics: Vec<(u16, i16)> = (0..20u16)
        .map(|glyph| (1000 - glyph * 3, 100 + glyph as i16))
        .collect();
    let tops: Vec<i16> = (0..20i16).map(|glyph| 700 + glyph).collect();
    face = face.with_vertical(&metrics, &tops);
    face.gsub = Some(layout_table(
        &[*b"DFLT", *b"latn", *b"hani"],
        &[
            (*b"liga", vec![0]),
            (*b"vert", vec![1]),
            (*b"vrtr", vec![2]),
        ],
        &[
            lookup(4, 0, &[ligature_subst(6, &[7], 16)]),
            lookup(1, 0, &[single_subst(&[(4, 17)])]),
            lookup(1, 0, &[single_subst(&[(4, 18)])]),
        ],
    ));
    face.gpos = Some(layout_table(
        &[*b"DFLT", *b"latn", *b"hani"],
        &[(*b"kern", vec![0]), (*b"vkrn", vec![1])],
        &[
            lookup(2, 0, &[pair_pos(2, 3, 0x0004, &[-50], 0, &[])]),
            lookup(2, 0, &[pair_pos(1, 11, 0x0008, &[-90], 0, &[])]),
        ],
    ));
    face
}

/// Mongolian letters with an initial, a medial and a final form each, under
/// `mong`'s `init`, `medi` and `fina`, set sideways and joined in a column,
/// and an ideograph upright before them.
fn vertical_mongolian() -> Face {
    let cmap = [
        ('\u{182E}', 1),
        ('\u{1823}', 2),
        ('\u{1829}', 3),
        ('\u{6F22}', 13),
    ];
    let mut face = Face::new(14, &cmap);
    face.advances = (0..14u16).map(|glyph| 400 + glyph * 10).collect();
    face = face.with_vertical(&[(1000, 100); 14], &[700; 14]);
    let forms = |block: u16| -> Vec<(u16, u16)> { (1..=3).map(|g| (g, g + block)).collect() };
    face.gsub = Some(layout_table(
        &[*b"mong"],
        &[
            (*b"init", vec![0]),
            (*b"medi", vec![1]),
            (*b"fina", vec![2]),
        ],
        &[
            lookup(1, 0, &[single_subst(&forms(3))]),
            lookup(1, 0, &[single_subst(&forms(6))]),
            lookup(1, 0, &[single_subst(&forms(9))]),
        ],
    ));
    face
}

/// The ideographic comma's heights: `vhal`, `vpal` and `valt` as single
/// adjustments of its placement and height, and `vkrn` kerning 漢 before it,
/// each of which a setting below switches on or off.
fn vertical_heights() -> Face {
    let mut face = Face::new(3, &[('\u{3001}', 1), ('\u{6F22}', 2)])
        .with_vertical(&[(1000, 120), (1000, 690), (1000, 110)], &[760, 140, 770]);
    face.gpos = Some(layout_table(
        &[*b"DFLT", *b"hani"],
        &[
            (*b"vhal", vec![0]),
            (*b"vpal", vec![1]),
            (*b"vkrn", vec![2]),
            (*b"valt", vec![3]),
        ],
        &[
            lookup(1, 0, &[single_pos(&[1], 0x000A, &[240, -510])]),
            lookup(1, 0, &[single_pos(&[1], 0x000A, &[110, -290])]),
            lookup(2, 0, &[pair_pos(2, 1, 0x0008, &[-115], 0, &[])]),
            lookup(1, 0, &[single_pos(&[1], 0x0002, &[-65])]),
        ],
    ));
    face
}

/// A face with no `glyf` whose vertical origins are its `VORG`'s: a default
/// and two glyphs' own.
fn vertical_origins() -> Face {
    let mut face = Face::new(4, &[('\u{6F22}', 1), ('\u{5B57}', 2), ('\u{3002}', 3)]);
    face.vertical = Some(vec![(1000, 0), (1100, 0), (900, 0), (1000, 0)]);
    face.vorg = Some((880, vec![(2, 950), (3, 300)]));
    face
}

/// A face with no vertical metrics at all, set on the synthesis a column
/// makes, and saying so.
fn vertical_synthesized() -> Face {
    let mut face = Face::new(3, &[('\u{6F22}', 1), ('\u{5B57}', 2)]);
    face.em = 2048;
    face.advances = vec![1024, 2048, 1900];
    face
}

/// The vertical corpus: each face by name, and the paragraphs shaped through
/// it as a column, each under the feature settings beside it.
///
/// Mixed orientation throughout: upright ideographs and kana, their `vert`
/// and `vrt2` forms, a cursive join, `vkrn`, a mark on its base; Latin,
/// digits, a Hebrew word and Mongolian sideways beside them, along a line's
/// plan; the comma's heights under each setting that changes them; a `VORG`
/// face; and a face whose metrics are synthesized.
#[allow(clippy::type_complexity, reason = "a table of cases, read once")]
fn vertical_cases() -> Vec<(&'static str, Face, Vec<(&'static str, Vec<(Tag, u32)>)>)> {
    let on = |name: &[u8; 4], value: u32| (Tag::new(name), value);
    vec![
        (
            "ideographs",
            vertical_ideographs(),
            vec![
                ("\u{6F22}\u{3001}\u{5B57}\u{3002}", vec![]),
                ("\u{6F22}\u{3001}\u{5B57}\u{3002}", vec![on(b"vrt2", 1)]),
                ("\u{4E00}\u{4E8C}", vec![]),
            ],
        ),
        (
            "kana",
            vertical_kana(),
            vec![("\u{30B9}\u{30C8}\u{304B}\u{3099}\u{30B9}", vec![])],
        ),
        (
            "mixed",
            vertical_mixed(),
            vec![
                (
                    "\u{6F22}abv fi\u{5B57}2026\u{FF12}\u{05E9}\u{05DC}\u{05D5}\u{05DD}",
                    vec![],
                ),
                ("\u{6F22}\u{FF12}", vec![on(b"vkrn", 0)]),
            ],
        ),
        (
            "mongolian",
            vertical_mongolian(),
            vec![("\u{6F22}\u{182E}\u{1823}\u{1829}", vec![])],
        ),
        (
            "heights",
            vertical_heights(),
            vec![
                ("\u{6F22}\u{3001}", vec![]),
                ("\u{6F22}\u{3001}", vec![on(b"vhal", 1)]),
                ("\u{6F22}\u{3001}", vec![on(b"vpal", 1)]),
                ("\u{6F22}\u{3001}", vec![on(b"valt", 0)]),
                ("\u{6F22}\u{3001}", vec![on(b"vhal", 1), on(b"vkrn", 1)]),
            ],
        ),
        (
            "origins",
            vertical_origins(),
            vec![("\u{6F22}\u{5B57}\u{3002}", vec![])],
        ),
        (
            "synthesized",
            vertical_synthesized(),
            vec![("\u{6F22}\u{5B57}", vec![])],
        ),
    ]
}

/// The vertical fingerprint, how many glyphs went into it, and how many runs
/// stood upright and sideways: every run of every paragraph of
/// [`vertical_cases`], shaped as a column — its direction, how it stands, the
/// text it covers and how many warnings it carries, and every field of every
/// glyph.
fn vertical() -> (String, usize, usize, usize) {
    let mut digest = Digest::new();
    let (mut glyphs, mut upright, mut sideways) = (0usize, 0usize, 0usize);
    for (name, face, paragraphs) in vertical_cases() {
        let bytes = face.build();
        let sfnt = Sfnt::parse(&bytes).expect("a face built here is a valid sfnt");
        for (text, settings) in &paragraphs {
            let shaper = Shaper::new(&sfnt).with_settings(settings);
            // The case goes into the digest as well, so that a corpus that
            // lost one is a different fingerprint rather than a shorter one
            // that happens to collide.
            digest.bytes(name.as_bytes());
            digest.bytes(text.as_bytes());
            for (tag, value) in settings {
                digest.bytes(&tag.to_bytes());
                digest.bytes(&value.to_be_bytes());
            }
            digest.bytes(&sfnt.units_per_em.to_be_bytes());
            let (paragraph, runs) = shaper.shape_text_vertical(text, BaseDirection::Auto);
            digest.byte(paragraph.base_level().number());
            for run in &runs {
                match run.orientation() {
                    Orientation::Horizontal => {}
                    Orientation::Upright => upright += 1,
                    Orientation::Sideways => sideways += 1,
                }
                glyphs += fold_column_run(&mut digest, run);
            }
        }
    }
    (digest.finish(), glyphs, upright, sideways)
}

/// Folds one run of a column into `digest` — its direction, how it stands,
/// the text it covers and how many warnings it carries, and every field of
/// every glyph — and says how many glyphs it has.
fn fold_column_run(digest: &mut Digest, run: &ShapedRun) -> usize {
    let direction = run.direction();
    digest.byte(u8::from(direction.is_vertical()));
    digest.byte(u8::from(direction.is_forward()));
    digest.byte(match run.orientation() {
        Orientation::Horizontal => 0,
        Orientation::Upright => 1,
        Orientation::Sideways => 2,
    });
    let span = run.text();
    for at in [span.start, span.end, run.warnings().len()] {
        digest.bytes(&u32::try_from(at).unwrap_or(u32::MAX).to_be_bytes());
    }
    for glyph in run.glyphs() {
        digest.bytes(&glyph.glyph.to_be_bytes());
        digest.bytes(&glyph.cluster.to_be_bytes());
        digest.i32(glyph.x_advance);
        digest.i32(glyph.y_advance);
        digest.i32(glyph.x_offset);
        digest.i32(glyph.y_offset);
    }
    run.glyphs().len()
}

// --- the AAT corpus (FT-07c.18) ---------------------------------------------

/// The text-rendering-tests sections `tests/text_rendering.rs` runs through a
/// face's `morx` chain: every `MORX` section that states an expected
/// rendering. `MORX-24`, `MORX-34` and `MORX-36` hold crash tests alone and
/// state none, and `MORT-1`'s table is a stated non-goal.
const AAT_FIXTURES: &[&str] = &[
    include_str!("../data/text-rendering-tests/testcases/MORX-1.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-2.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-3.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-4.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-5.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-6.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-7.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-8.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-9.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-10.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-11.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-12.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-13.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-14.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-16.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-17.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-18.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-19.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-20.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-21.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-22.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-23.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-25.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-26.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-27.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-28.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-29.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-30.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-31.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-32.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-33.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-35.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-37.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-38.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-39.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-40.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-41.html"),
    include_str!("../data/text-rendering-tests/testcases/MORX-42.html"),
];

/// The faces the AAT sections shape through, embedded so the wasm leg can
/// read them; every face a section names is here.
fn aat_face_bytes(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "TestAATMorx.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestAATMorx.ttf").as_slice()
        }
        "TestMORXEight.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXEight.ttf").as_slice()
        }
        "TestMORXEighteen.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXEighteen.ttf").as_slice()
        }
        "TestMORXEleven.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXEleven.ttf").as_slice()
        }
        "TestMORXForty.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXForty.ttf").as_slice()
        }
        "TestMORXFour.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXFour.ttf").as_slice()
        }
        "TestMORXFourteen.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXFourteen.ttf").as_slice()
        }
        "TestMORXFourtyone.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXFourtyone.ttf").as_slice()
        }
        "TestMORXNine.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXNine.ttf").as_slice()
        }
        "TestMORXOne.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXOne.ttf").as_slice()
        }
        "TestMORXSeventeen.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXSeventeen.ttf").as_slice()
        }
        "TestMORXSixteen.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXSixteen.ttf").as_slice()
        }
        "TestMORXTen.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTen.ttf").as_slice()
        }
        "TestMORXThirteen.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXThirteen.ttf").as_slice()
        }
        "TestMORXThirtyeight.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXThirtyeight.ttf").as_slice()
        }
        "TestMORXThirtyfive.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXThirtyfive.ttf").as_slice()
        }
        "TestMORXThirtynine.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXThirtynine.ttf").as_slice()
        }
        "TestMORXThirtyone.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXThirtyone.ttf").as_slice()
        }
        "TestMORXThirtyseven.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXThirtyseven.ttf").as_slice()
        }
        "TestMORXThirtythree.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXThirtythree.ttf").as_slice()
        }
        "TestMORXThirtytwo.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXThirtytwo.ttf").as_slice()
        }
        "TestMORXThree.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXThree.ttf").as_slice()
        }
        "TestMORXTwelve.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwelve.ttf").as_slice()
        }
        "TestMORXTwenty.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwenty.ttf").as_slice()
        }
        "TestMORXTwentyeight.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwentyeight.ttf").as_slice()
        }
        "TestMORXTwentyfive.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwentyfive.ttf").as_slice()
        }
        "TestMORXTwentynine.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwentynine.ttf").as_slice()
        }
        "TestMORXTwentyone.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwentyone.ttf").as_slice()
        }
        "TestMORXTwentyseven.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwentyseven.ttf").as_slice()
        }
        "TestMORXTwentysix.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwentysix.ttf").as_slice()
        }
        "TestMORXTwentythree.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwentythree.ttf").as_slice()
        }
        "TestMORXTwentytwo.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwentytwo.ttf").as_slice()
        }
        "TestMORXTwo.ttf" => {
            include_bytes!("../data/text-rendering-tests/fonts/TestMORXTwo.ttf").as_slice()
        }
        _ => return None,
    })
}

/// `values` as big-endian bytes.
fn be16(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// `values` as big-endian bytes.
fn be32(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A length or count as the `uint16` a table stores it in.
fn len16(n: usize) -> u16 {
    u16::try_from(n).expect("a small table")
}

/// A length or count as the `uint32` a table stores it in.
fn len32(n: usize) -> u32 {
    u32::try_from(n).expect("a small table")
}

/// Pads `bytes` to a multiple of four.
fn pad4(mut bytes: Vec<u8>) -> Vec<u8> {
    while bytes.len() % 4 != 0 {
        bytes.push(0);
    }
    bytes
}

/// An AAT lookup table of format 6, `unitSize` bytes a unit: each glyph and
/// its value, sorted, the binary-search header's fields as *AAT special
/// tables* defines them, and the `0xFFFF` guard. `wide` writes four-byte
/// values.
fn aat_lookup(pairs: &[(u16, u32)], wide: bool) -> Vec<u8> {
    let mut sorted = pairs.to_vec();
    sorted.sort_unstable();
    let unit: u16 = if wide { 6 } else { 4 };
    let units = len16(sorted.len());
    let mut power = 1u16;
    let mut log = 0u16;
    while power <= units / 2 {
        power *= 2;
        log += 1;
    }
    let mut out = be16(&[6, unit, units, unit * power, log, unit * (units - power)]);
    for (glyph, value) in sorted.iter().chain([&(0xFFFF, 0)]) {
        out.extend(glyph.to_be_bytes());
        if wide {
            out.extend(value.to_be_bytes());
        } else {
            out.extend(u16::try_from(*value).expect("a short value").to_be_bytes());
        }
    }
    out
}

/// An extended state table: its header — `classes` and the offsets of its
/// three parts — and `words` more words for the subtable to fill, then its
/// class lookup, its state array a line of entry indices a state, and its
/// entries, each part padded to four bytes.
fn state_table(
    words: usize,
    classes: &[(u16, u16)],
    states: &[&[u16]],
    entries: &[&[u16]],
) -> Vec<u8> {
    let count = states.first().map_or(4, |line| line.len());
    let lookup: Vec<(u16, u32)> = classes.iter().map(|(g, c)| (*g, u32::from(*c))).collect();
    let mut out = vec![0u8; 16 + 4 * words];
    let class_at = out.len();
    out = pad4([out, aat_lookup(&lookup, false)].concat());
    let state_at = out.len();
    out = pad4([out, states.iter().flat_map(|line| be16(line)).collect()].concat());
    let entry_at = out.len();
    out = pad4([out, entries.iter().flat_map(|entry| be16(entry)).collect()].concat());
    let header = be32(&[
        len32(count),
        len32(class_at),
        len32(state_at),
        len32(entry_at),
    ]);
    out[..16].copy_from_slice(&header);
    out
}

/// Writes `value` as a `uint32` at `at`.
fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

/// The synthetic AAT face's glyphs: `A`, `V`, `T`, `o`, `x` and its swash, the
/// marks `m` and `n`, alef and bet, and the space.
const AAT_A: u16 = 1;
/// See [`AAT_A`].
const AAT_V: u16 = 2;
/// See [`AAT_A`].
const AAT_T: u16 = 3;
/// See [`AAT_A`].
const AAT_O: u16 = 4;
/// See [`AAT_A`].
const AAT_X: u16 = 5;
/// See [`AAT_A`].
const AAT_SWASH: u16 = 6;
/// See [`AAT_A`].
const AAT_M: u16 = 7;
/// See [`AAT_A`].
const AAT_N: u16 = 8;
/// See [`AAT_A`].
const AAT_ALEF: u16 = 9;
/// See [`AAT_A`].
const AAT_BET: u16 = 10;
/// See [`AAT_A`].
const AAT_SPACE: u16 = 11;
/// How many glyphs the face has, `.notdef` first.
const AAT_GLYPHS: u16 = 12;

/// The face's `morx`: one chain whose default flag swashes `x`, the
/// Ligatures feature's common setting turning the flag on and its off
/// setting off.
fn synthetic_morx() -> Vec<u8> {
    let lookup = aat_lookup(&[(AAT_X, u32::from(AAT_SWASH))], false);
    let body = pad4(lookup);
    let mut subtable = be32(&[len32(12 + body.len()), 0x2000_0004, 1]);
    subtable.extend(body);
    let features = [(1u16, 2u16, 1u32, !1u32), (1, 3, 0, !1)];
    let mut chain = be32(&[1, len32(16 + 12 * features.len() + subtable.len()), 2, 1]);
    for (feature, setting, enable, disable) in features {
        chain.extend(be16(&[feature, setting]));
        chain.extend(be32(&[enable, disable]));
    }
    chain.extend(subtable);
    let mut out = be16(&[2, 0]);
    out.extend(be32(&[1]));
    out.extend(chain);
    out
}

/// One `kerx` subtable of `coverage` around `body`, padded to four bytes.
fn kerx_subtable(coverage: u32, body: Vec<u8>) -> Vec<u8> {
    let body = pad4(body);
    let mut out = be32(&[len32(12 + body.len()), coverage, 0]);
    out.extend(body);
    out
}

/// A format 0 body: ordered pairs, sorted, each kerning by its value.
fn kerx_pairs(pairs: &[(u16, u16, i16)]) -> Vec<u8> {
    let mut sorted = pairs.to_vec();
    sorted.sort_unstable();
    let mut out = be32(&[len32(sorted.len()), 6, 0, 0]);
    for (left, right, value) in sorted {
        out.extend(be16(&[left, right]));
        out.extend(value.to_be_bytes());
    }
    out
}

/// A format 2 body: `left` and `right` give glyphs a row and a column of
/// `rows`, the class tables holding each as its byte offset in the array,
/// every offset from the subtable's start.
fn kerx_classes(left: &[(u16, u16)], right: &[(u16, u16)], rows: &[&[i16]]) -> Vec<u8> {
    let width = len16(rows.first().map_or(0, |row| row.len()) * 2);
    let left: Vec<(u16, u32)> = left
        .iter()
        .map(|(g, row)| (*g, u32::from(row * width)))
        .collect();
    let right: Vec<(u16, u32)> = right
        .iter()
        .map(|(g, column)| (*g, u32::from(column * 2)))
        .collect();
    let (left, right) = (aat_lookup(&left, false), aat_lookup(&right, false));
    let left_at = 12 + 16;
    let right_at = left_at + left.len();
    let array_at = right_at + right.len();
    let mut out = be32(&[
        u32::from(width),
        len32(left_at),
        len32(right_at),
        len32(array_at),
    ]);
    out.extend(left);
    out.extend(right);
    for row in rows {
        for value in *row {
            out.extend(value.to_be_bytes());
        }
    }
    out
}

/// A format 6 body with four-byte values: `rows` and `columns` index a
/// glyph's row and column of `cells`, the row's pre-multiplied by the
/// column count.
fn kerx_indices(rows: &[(u16, u32)], columns: &[(u16, u32)], cells: &[&[i32]]) -> Vec<u8> {
    let width = len16(cells.first().map_or(0, |row| row.len()));
    let rows: Vec<(u16, u32)> = rows
        .iter()
        .map(|(g, row)| (*g, row * u32::from(width)))
        .collect();
    let (rows, columns) = (aat_lookup(&rows, true), aat_lookup(columns, true));
    let rows_at = 12 + 20;
    let columns_at = rows_at + rows.len();
    let array_at = columns_at + columns.len();
    let mut out = be32(&[1]);
    out.extend(be16(&[len16(cells.len()), width]));
    out.extend(be32(&[len32(rows_at), len32(columns_at), len32(array_at)]));
    out.extend(rows);
    out.extend(columns);
    for row in cells {
        for value in *row {
            out.extend(value.to_be_bytes());
        }
    }
    out
}

/// A format 1 body kerning `A V A`: an `A` clears the stack and pushes
/// itself, a `V` after it pushes itself, and an `A` after the two pushes
/// itself and pops all three, by −30, −20 and −10.
fn kerx_contextual() -> Vec<u8> {
    let mut out = state_table(
        1,
        &[(AAT_A, 4), (AAT_V, 5)],
        &[
            &[0, 0, 0, 0, 1, 0],
            &[0, 0, 0, 0, 1, 0],
            &[0, 0, 0, 0, 1, 2],
            &[0, 0, 0, 0, 3, 0],
        ],
        &[
            &[0, 0, 0xFFFF],
            &[2, 0xA000, 0xFFFF],
            &[3, 0x8000, 0xFFFF],
            &[0, 0x8000, 0],
        ],
    );
    let values_at = len32(out.len());
    put32(&mut out, 16, values_at);
    for value in [-30i16, -20, -10] {
        out.extend(value.to_be_bytes());
    }
    out.extend(be16(&[0xFFFF]));
    out
}

/// A format 4 body attaching a mark after a base to it by action 0 of
/// `kind` — 0 control points, 1 anchor points, 2 coordinates — `actions`
/// its control point table: the base marks itself, and the mark takes the
/// action.
fn kerx_attachment(base: u16, mark: u16, kind: u32, actions: &[u16]) -> Vec<u8> {
    let mut out = state_table(
        1,
        &[(base, 4), (mark, 5)],
        &[
            &[0, 0, 0, 0, 1, 0],
            &[0, 0, 0, 0, 1, 0],
            &[0, 0, 0, 0, 1, 2],
        ],
        &[&[0, 0, 0xFFFF], &[2, 0x8000, 0xFFFF], &[2, 0, 0]],
    );
    let actions_at = len32(out.len());
    put32(&mut out, 16, (kind << 30) | actions_at);
    out.extend(be16(actions));
    out
}

/// The face's `kerx`: every format — pairs, along the line and across it,
/// a class array, an index array of four-byte values, contextual kerning,
/// and attachment by control points, anchor points and coordinates.
fn synthetic_kerx() -> Vec<u8> {
    let coordinates: Vec<u16> = [300i16, 650, 40, 10]
        .iter()
        .map(|value| u16::from_be_bytes(value.to_be_bytes()))
        .collect();
    let subtables = [
        kerx_subtable(
            0,
            kerx_pairs(&[
                (AAT_A, AAT_V, -80),
                (AAT_T, AAT_O, -50),
                (AAT_BET, AAT_ALEF, -30),
            ]),
        ),
        kerx_subtable(0x4000_0000, kerx_pairs(&[(AAT_O, AAT_X, 60)])),
        kerx_subtable(
            2,
            kerx_classes(&[(AAT_V, 1)], &[(AAT_A, 1)], &[&[0, 0], &[0, -40]]),
        ),
        kerx_subtable(
            6,
            kerx_indices(&[(AAT_O, 1)], &[(AAT_X, 1)], &[&[0, 0], &[0, -25]]),
        ),
        kerx_subtable(1, kerx_contextual()),
        kerx_subtable(4, kerx_attachment(AAT_A, AAT_M, 0, &[3, 1])),
        kerx_subtable(4, kerx_attachment(AAT_A, AAT_N, 1, &[0, 0])),
        kerx_subtable(4, kerx_attachment(AAT_T, AAT_M, 2, &coordinates)),
    ];
    let mut out = be16(&[2, 0]);
    out.extend(be32(&[len32(subtables.len())]));
    for subtable in subtables {
        out.extend(subtable);
    }
    out
}

/// The face's `trak`: a normal track of 41 units at 12 points and 20 at 24,
/// beside a tight one, so a size between or past them is interpolated.
fn synthetic_trak() -> Vec<u8> {
    let sizes = [12i32, 24];
    let tracks: [(i32, [i16; 2]); 2] = [(-1, [-9, -3]), (0, [41, 20])];
    let size_table_at = 20 + 8 * tracks.len();
    let values_at = size_table_at + 4 * sizes.len();
    let mut out = be32(&[0x0001_0000]);
    out.extend(be16(&[0, 12, 0, 0]));
    out.extend(be16(&[len16(tracks.len()), len16(sizes.len())]));
    out.extend(be32(&[len32(size_table_at)]));
    for (n, (track, _)) in tracks.iter().enumerate() {
        out.extend((track << 16).to_be_bytes());
        out.extend(be16(&[len16(256 + n), len16(values_at + n * 4)]));
    }
    for size in sizes {
        out.extend((size << 16).to_be_bytes());
    }
    for (_, values) in tracks {
        for value in values {
            out.extend(value.to_be_bytes());
        }
    }
    out
}

/// The face's `feat`: the Ligatures feature, not exclusive, its common
/// setting on and off.
fn synthetic_feat() -> Vec<u8> {
    let mut out = be32(&[0x0001_0000]);
    out.extend(be16(&[1, 0]));
    out.extend(be32(&[0]));
    out.extend(be16(&[1, 2]));
    out.extend(be32(&[24]));
    out.extend(be16(&[0, 256, 2, 257, 3, 258]));
    out
}

/// The face's `ankr`: `A`'s anchor (240, 710) and `n`'s (50, 20).
fn synthetic_ankr() -> Vec<u8> {
    let point = |x: i16, y: i16| -> Vec<u8> {
        let mut out = be32(&[1]);
        out.extend(x.to_be_bytes());
        out.extend(y.to_be_bytes());
        out
    };
    let lookup = aat_lookup(&[(AAT_A, 0), (AAT_N, 8)], false);
    let data_at = 12 + lookup.len();
    let mut out = be16(&[0, 0]);
    out.extend(be32(&[12, len32(data_at)]));
    out.extend(lookup);
    out.extend(point(240, 710));
    out.extend(point(50, 20));
    out
}

/// A simple glyph of one contour, on the curve at `points`, padded to an
/// even length for a short `loca`.
fn simple_glyph(points: &[(i16, i16)]) -> Vec<u8> {
    let xs: Vec<i16> = points.iter().map(|(x, _)| *x).collect();
    let ys: Vec<i16> = points.iter().map(|(_, y)| *y).collect();
    let mut out = 1i16.to_be_bytes().to_vec();
    for edge in [
        xs.iter().copied().min().unwrap_or(0),
        ys.iter().copied().min().unwrap_or(0),
        xs.iter().copied().max().unwrap_or(0),
        ys.iter().copied().max().unwrap_or(0),
    ] {
        out.extend(edge.to_be_bytes());
    }
    out.extend(be16(&[len16(points.len() - 1), 0]));
    out.extend(vec![0x01u8; points.len()]);
    for coordinates in [&xs, &ys] {
        let mut last = 0i16;
        for value in coordinates.iter() {
            out.extend((value - last).to_be_bytes());
            last = *value;
        }
    }
    if out.len() % 2 != 0 {
        out.push(0);
    }
    out
}

/// The synthetic AAT face: [`AAT_GLYPHS`] glyphs at 1000 units per em,
/// glyph `n` `400 + 37 × n` units wide, `A` and `m` with control points in
/// `glyf`, and its `morx`, `kerx`, `trak`, `feat` and `ankr`; no OpenType
/// Layout table, so the face is shaped through its AAT tables.
fn synthetic_aat_face() -> Vec<u8> {
    let cmap_of = [
        ('A', AAT_A),
        ('V', AAT_V),
        ('T', AAT_T),
        ('o', AAT_O),
        ('x', AAT_X),
        ('m', AAT_M),
        ('n', AAT_N),
        ('\u{5D0}', AAT_ALEF),
        ('\u{5D1}', AAT_BET),
        (' ', AAT_SPACE),
    ];
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&AAT_GLYPHS.to_be_bytes());
    let hmtx: Vec<u8> = (0..AAT_GLYPHS)
        .flat_map(|glyph| be16(&[400 + 37 * glyph, 0]))
        .collect();
    let mut maxp = be32(&[0x0000_5000]);
    maxp.extend(AAT_GLYPHS.to_be_bytes());
    let mut sorted = cmap_of.to_vec();
    sorted.sort_unstable();
    let mut sub = be16(&[12, 0]);
    sub.extend(be32(&[
        len32(16 + 12 * sorted.len()),
        0,
        len32(sorted.len()),
    ]));
    for (c, glyph) in &sorted {
        sub.extend(be32(&[u32::from(*c), u32::from(*c), u32::from(*glyph)]));
    }
    let mut cmap = be16(&[0, 1, 3, 10]);
    cmap.extend(be32(&[12]));
    cmap.extend(sub);
    let mut glyf: Vec<u8> = Vec::new();
    let mut loca: Vec<u16> = vec![0];
    for glyph in 0..AAT_GLYPHS {
        match glyph {
            AAT_A => glyf.extend(simple_glyph(&[(0, 0), (400, 0), (400, 700), (250, 720)])),
            AAT_M => glyf.extend(simple_glyph(&[(100, 0), (60, 30)])),
            _ => {}
        }
        loca.push(len16(glyf.len() / 2));
    }
    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"ankr", synthetic_ankr()),
        (*b"cmap", cmap),
        (*b"feat", synthetic_feat()),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"kerx", synthetic_kerx()),
        (*b"loca", be16(&loca)),
        (*b"maxp", maxp),
        (*b"morx", synthetic_morx()),
        (*b"trak", synthetic_trak()),
    ];
    tables.sort_by_key(|(tag, _)| *tag);
    let mut out = be32(&[0x0001_0000]);
    out.extend(be16(&[len16(tables.len()), 0, 0, 0]));
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, table) in &tables {
        out.extend_from_slice(tag);
        out.extend(be32(&[0, len32(offset), len32(table.len())]));
        body.extend_from_slice(table);
        body = pad4(body);
        offset = 12 + 16 * tables.len() + body.len();
    }
    out.extend(body);
    out
}

/// The synthetic face's cases: each text, the size it is set at in points
/// as 16.16 — none, a listed size, one between, and one past either end —
/// and the feature settings it is shaped under.
#[allow(clippy::type_complexity, reason = "a table of cases, read once")]
fn synthetic_aat_cases() -> Vec<(&'static str, Option<i32>, Vec<(Tag, u32)>)> {
    let liga_off = vec![(Tag::new(b"liga"), 0)];
    vec![
        ("AVTox", Some(12 << 16), vec![]),
        ("AVTox", None, vec![]),
        ("AVAVA", Some((18 << 16) | 0x8000), vec![]),
        ("AmAn Tm", Some(9 << 16), vec![]),
        ("\u{5D0}\u{5D1} AV", Some(30 << 16), vec![]),
        ("xox", Some(12 << 16), vec![]),
        ("xox", Some(12 << 16), liga_off),
        ("AV", Some(12 << 16), vec![(Tag::new(b"kern"), 0)]),
    ]
}

/// Folds one shaped run into `digest`: its direction and how many warnings
/// it carries, and every field of every glyph. Returns how many glyphs went
/// in and how many of them the face's tables moved — kerned, tracked,
/// attached or set off the baseline — off the advance `face` gives them.
fn fold_run(
    digest: &mut Digest,
    face: &Sfnt<'_>,
    run: &tinker_pdf_shape::ShapedRun,
) -> (usize, usize) {
    digest.byte(u8::from(run.direction().is_forward()));
    digest.bytes(&len32(run.warnings().len()).to_be_bytes());
    let mut moved = 0usize;
    for glyph in run.glyphs() {
        digest.bytes(&glyph.glyph.to_be_bytes());
        digest.bytes(&glyph.cluster.to_be_bytes());
        digest.i32(glyph.x_advance);
        digest.i32(glyph.y_advance);
        digest.i32(glyph.x_offset);
        digest.i32(glyph.y_offset);
        digest.byte(u8::from(glyph.inserted));
        let advance = i32::from(face.advance(glyph.glyph).unwrap_or(0));
        if glyph.x_advance != advance || glyph.x_offset != 0 || glyph.y_offset != 0 {
            moved += 1;
        }
    }
    (run.glyphs().len(), moved)
}

/// The AAT fingerprint, how many glyphs went into it, and how many of the
/// synthetic face's its tables moved: every case of every `MORX` section
/// through its face, and every case of [`synthetic_aat_cases`] through
/// [`synthetic_aat_face`], each shaped through [`Shaper::shape_text`] at its
/// size — the sections' at twelve points.
fn aat() -> (String, usize, usize) {
    let mut digest = Digest::new();
    let mut glyphs = 0usize;
    for fixture in AAT_FIXTURES {
        for (font, render) in cases(fixture) {
            let bytes = aat_face_bytes(&font).unwrap_or_else(|| panic!("{font} is embedded"));
            let face = Sfnt::parse(bytes).expect("a fixture font is a valid sfnt");
            digest.bytes(font.as_bytes());
            digest.bytes(render.as_bytes());
            digest.bytes(&face.units_per_em.to_be_bytes());
            let shaper = Shaper::new(&face).with_size(12 << 16);
            for run in &shaper.shape_text(&render, BaseDirection::Auto).1 {
                glyphs += fold_run(&mut digest, &face, run).0;
            }
        }
    }
    let bytes = synthetic_aat_face();
    let face = Sfnt::parse(&bytes).expect("a face built here is a valid sfnt");
    let mut moved = 0usize;
    for (text, size, settings) in synthetic_aat_cases() {
        digest.bytes(text.as_bytes());
        digest.bytes(&size.map_or(0, |size| i64::from(size) + 1).to_be_bytes());
        for (tag, value) in &settings {
            digest.bytes(&tag.to_bytes());
            digest.bytes(&value.to_be_bytes());
        }
        let shaper = Shaper::new(&face).with_settings(&settings);
        let shaper = match size {
            Some(size) => shaper.with_size(size),
            None => shaper,
        };
        for run in &shaper.shape_text(text, BaseDirection::Auto).1 {
            let (count, by_tables) = fold_run(&mut digest, &face, run);
            glyphs += count;
            moved += by_tables;
        }
    }
    (digest.finish(), glyphs, moved)
}

// --- the Graphite corpus (FT-07d.15) -----------------------------------------

// The face assembler and the description builders `graphite.rs` writes its
// Graphite faces with.
mod graphite_face;

/// The Graphite faces vendored for FT-07d.3, embedded so the wasm leg can
/// read them: Dai Banna SIL, a Graphite description alone; Tagmukay, one
/// beside a `GSUB` that takes its every run; and Awami Nastaliq, compressed
/// tables beside a `GPOS` for Devanagari alone.
const DAI_BANNA: &[u8] = include_bytes!("../data/graphite/DaiBannaSIL-Regular.ttf");
/// See [`DAI_BANNA`].
const TAGMUKAY: &[u8] = include_bytes!("../data/graphite/Tagmukay-Regular.ttf");
/// See [`DAI_BANNA`].
const AWAMI: &[u8] = include_bytes!("../data/graphite/AwamiNastaliq-Regular.ttf");

/// One Graphite case: the face's name, the text, its paragraph's direction,
/// and the language and settings the shaper asks for.
struct GraphiteCase {
    face: &'static str,
    text: &'static str,
    direction: BaseDirection,
    language: Option<Tag>,
    settings: Vec<(Tag, u32)>,
}

/// A case in the paragraph's own direction, at the face's defaults.
fn graphite_case(face: &'static str, text: &'static str) -> GraphiteCase {
    GraphiteCase {
        face,
        text,
        direction: BaseDirection::Auto,
        language: None,
        settings: Vec::new(),
    }
}

/// The synthetic Graphite faces `graphite.rs` assembles, each mapping the
/// characters its cases type: FT-07d.2's face given passes, whose
/// substitution pass ligates `f i` and makes an alpha a beta and whose
/// positioning pass shifts `x`; the same description in a compressed
/// `Silf` 5; a description whose bidi pass mirrors a parenthesis at an odd
/// level around a ligature; and FT-07d.11's pair, a mark flagged to move and
/// one shifted into it, moved clear by collision avoidance.
fn synthetic_graphite_faces() -> Vec<(&'static str, Vec<u8>)> {
    let ligature = |first: u16, second: u16| graphite_face::RuleSpec {
        slots: vec![vec![first], vec![second]],
        action: vec![0x1C, 0, 0x21, 2, 0, 1, 0x19, 0x20, 0x19, 0x31],
        ..graphite_face::RuleSpec::default()
    };
    let mut mirroring = graphite_face::passing_description(
        vec![graphite_face::compile(&[ligature(1, 2)], 32, 5, 0)],
        &[vec![3]],
        &[],
        4,
    );
    mirroring.order[3] = 0;
    let maps: Vec<BTreeMap<u16, i16>> = vec![BTreeMap::new(); 20]
        .into_iter()
        .chain([BTreeMap::from([(3, 21)]), BTreeMap::from([(3, 20)])])
        .collect();
    let mut bidi = graphite_face::passing_face_of(32, 4, mirroring, &maps, None);
    bidi.cmap = vec![('\u{5D0}', 1), ('\u{5D1}', 2), ('(', 20), (')', 21)];
    let room: &[(u16, i16)] = &[(1, -300), (2, -300), (3, 300), (4, 300)];
    let mut collision = graphite_face::colliding_face_of(
        &[(3, 0), (5, 0)],
        &[(3, [0, 0, 100, 100]), (5, [0, 0, 100, 100])],
        &[(3, room)],
        vec![
            graphite_face::compile(&[graphite_face::shift_rule(5, 50, 0)], 16, 5, 0),
            graphite_face::collision_pass(&[graphite_face::flag_rule(&[3], 1)], 1, false, 0),
        ],
    );
    collision.cmap = vec![('m', 3), ('n', 5)];
    let compressed = graphite_face::graphite_face().with(
        b"Silf",
        graphite_face::lz4_literals(&graphite_face::silf_table(
            5,
            &[graphite_face::passes_description()],
        )),
    );
    vec![
        ("passes", graphite_face::passes_face().build()),
        ("compressed", compressed.build()),
        ("mirroring", bidi.build()),
        ("collision", collision.build()),
    ]
}

/// The Graphite corpus's cases: every vendored face's — Dai Banna SIL's
/// Latin letters its passes compose with an accent from its pseudo-glyph
/// map and one they do not, and New Tai Lue; Tagmukay's Tifinagh, on and
/// off its stylistic sets; Awami Nastaliq's Urdu through its every pass,
/// under a language of its `Sill` and its `hehk` and `lamv` features — and
/// every synthetic face's.
fn graphite_cases() -> Vec<GraphiteCase> {
    let mut urdu_set = graphite_case("awami", "\u{628}\u{6CC}\u{646} \u{6C1}\u{6CC}");
    urdu_set.language = Some(Tag::new(b"ks  "));
    urdu_set.settings = vec![(Tag::new(b"hehk"), 1), (Tag::new(b"lamv"), 1)];
    let mut tifinagh_set = graphite_case(
        "tagmukay",
        "\u{2D30}\u{2D4E}\u{2D30}\u{2D63}\u{2D49}\u{2D56}",
    );
    tifinagh_set.settings = vec![(Tag::new(b"ss01"), 1), (Tag::new(b"ss02"), 1)];
    let mut mirrored = graphite_case("mirroring", "(\u{5D0}\u{5D1})");
    mirrored.direction = BaseDirection::RightToLeft;
    vec![
        graphite_case(
            "dai banna",
            "e\u{301} C\u{327}a\u{30A} n\u{303}o\u{308}s\u{30C} b\u{301}",
        ),
        graphite_case("dai banna", "\u{19B6}\u{1982} \u{1980}\u{19B1}"),
        graphite_case(
            "tagmukay",
            "\u{2D30}\u{2D4E}\u{2D30}\u{2D63}\u{2D49}\u{2D56}",
        ),
        tifinagh_set,
        graphite_case(
            "awami",
            "\u{628}\u{6CC}\u{646} \u{627}\u{631}\u{62F}\u{648}",
        ),
        graphite_case("awami", "\u{6A9}\u{62A}\u{627}\u{628}"),
        urdu_set,
        graphite_case("passes", "fix \u{3B1}\u{3B2} xfi"),
        graphite_case("compressed", "fix"),
        mirrored,
        graphite_case("collision", "mn"),
    ]
}

/// The Graphite fingerprint, how many glyphs went into it, and how many of
/// them the faces' descriptions changed — a glyph other than its
/// character's in `cmap`, or an advance or offset other than its `hmtx`
/// advance and none: every case of [`graphite_cases`], shaped through
/// [`Shaper::shape_text`], each run's direction and warning count and every
/// field of every glyph folded in.
fn graphite() -> (String, usize, usize) {
    let synthetic = synthetic_graphite_faces();
    let bytes_of = |name: &str| -> &[u8] {
        match name {
            "dai banna" => DAI_BANNA,
            "tagmukay" => TAGMUKAY,
            "awami" => AWAMI,
            _ => synthetic
                .iter()
                .find(|(face, _)| *face == name)
                .map(|(_, bytes)| bytes.as_slice())
                .unwrap_or_else(|| panic!("a face named {name}")),
        }
    };
    let mut digest = Digest::new();
    let (mut glyphs, mut changed) = (0usize, 0usize);
    for case in graphite_cases() {
        let face = Sfnt::parse(bytes_of(case.face)).expect("a Graphite face is a valid sfnt");
        digest.bytes(case.face.as_bytes());
        digest.bytes(case.text.as_bytes());
        digest.byte(match case.direction {
            BaseDirection::LeftToRight => 0,
            BaseDirection::RightToLeft => 1,
            BaseDirection::Auto => 2,
        });
        if let Some(language) = case.language {
            digest.bytes(&language.to_bytes());
        }
        for (tag, value) in &case.settings {
            digest.bytes(&tag.to_bytes());
            digest.bytes(&value.to_be_bytes());
        }
        digest.bytes(&face.units_per_em.to_be_bytes());
        let shaper = Shaper::new(&face).with_settings(&case.settings);
        let shaper = match case.language {
            Some(language) => shaper.with_language(language),
            None => shaper,
        };
        for run in &shaper.shape_text(case.text, case.direction).1 {
            digest.byte(u8::from(run.direction().is_forward()));
            digest.bytes(&len32(run.warnings().len()).to_be_bytes());
            for glyph in run.glyphs() {
                digest.bytes(&glyph.glyph.to_be_bytes());
                digest.bytes(&glyph.cluster.to_be_bytes());
                digest.i32(glyph.x_advance);
                digest.i32(glyph.y_advance);
                digest.i32(glyph.x_offset);
                digest.i32(glyph.y_offset);
                digest.byte(u8::from(glyph.inserted));
                glyphs += 1;
                let typed = usize::try_from(glyph.cluster)
                    .ok()
                    .and_then(|at| case.text.get(at..))
                    .and_then(|rest| rest.chars().next())
                    .and_then(|c| face.glyph_for_char(c));
                let advance = i32::from(face.advance(glyph.glyph).unwrap_or(0));
                if typed != Some(glyph.glyph)
                    || glyph.x_advance != advance
                    || (glyph.x_offset, glyph.y_offset) != (0, 0)
                {
                    changed += 1;
                }
            }
        }
    }
    (digest.finish(), glyphs, changed)
}

// --- the variation corpus (FT-07a.6) -----------------------------------------

// The variable-face assembler `synthetic.rs` and `variations.rs` write their
// tables with.
mod variation_face;

/// [`varied_face`]'s glyphs: `.notdef`, `a`, `b`, `c`, `d`, `a`'s required
/// variation alternate, `b`'s varied ligature-stage alternate, a combining
/// acute, alef, bet and a space.
const VARIED_A: u16 = 1;
/// See [`VARIED_A`].
const VARIED_B: u16 = 2;
/// See [`VARIED_A`].
const VARIED_C: u16 = 3;
/// See [`VARIED_A`].
const VARIED_D: u16 = 4;
/// See [`VARIED_A`].
const VARIED_A_ALT: u16 = 5;
/// See [`VARIED_A`].
const VARIED_B_ALT: u16 = 6;
/// See [`VARIED_A`].
const VARIED_ACUTE: u16 = 7;
/// See [`VARIED_A`].
const VARIED_ALEF: u16 = 8;
/// See [`VARIED_A`].
const VARIED_BET: u16 = 9;
/// See [`VARIED_A`].
const VARIED_SPACE: u16 = 10;

/// A whole axis's range, in 2.14.
const AXIS: i16 = 0x4000;
/// Half of it.
const HALF_AXIS: i16 = 0x2000;
/// A region's entry for an axis it does not span.
const UNSPANNED: (i16, i16, i16) = (0, 0, 0);

/// The variable face the variation corpus shapes: two axes, `wght` 100 to
/// 900 and `wdth` 50 to 200, carrying
///
/// - `GSUB` feature variations, three records in order: where the weight is
///   at least half its way to the heaviest and the width at least half its
///   way to the narrowest, `rvrn` takes `a` to its alternate and `liga` `b`
///   to its own; where the weight alone is, `rvrn`; where the width alone
///   is, `liga`;
/// - `GPOS` feature variations: where the weight is at least half its way to
///   the lightest, `kern` adds a single adjustment of `a` and its alternate;
/// - `GPOS` values and anchors moved through `VariationIndex` tables by
///   `GDEF`'s store: `c` kerned before `d`, alef before bet, the acute on
///   `d`, and that single adjustment;
/// - and an `HVAR` moving every advance but the acute's.
fn varied_face() -> Vec<u8> {
    use variation_face::{
        anchor3, axis_range, feature_variations, fvar, gdef, hvar, item_variation_store,
        layout_table, lookup, mark_base_pos, pair_pos, single_pos, single_subst, variation_index,
        Data, Face, Record, Value,
    };
    let heavy = || axis_range(0, HALF_AXIS, AXIS);
    let narrow = || axis_range(1, -AXIS, -HALF_AXIS);
    let light = || axis_range(0, -AXIS, -HALF_AXIS);
    let gsub = layout_table(
        &[*b"DFLT"],
        &[(*b"rvrn", vec![]), (*b"liga", vec![])],
        &[
            lookup(1, &[single_subst(&[(VARIED_A, VARIED_A_ALT)])]),
            lookup(1, &[single_subst(&[(VARIED_B, VARIED_B_ALT)])]),
        ],
        Some(feature_variations(&[
            Record::new(&[heavy(), narrow()], &[(0, vec![0]), (1, vec![1])]),
            Record::new(&[heavy()], &[(0, vec![0])]),
            Record::new(&[narrow()], &[(1, vec![1])]),
        ])),
    );
    let gpos = layout_table(
        &[*b"DFLT"],
        &[(*b"kern", vec![0, 2]), (*b"mark", vec![1])],
        &[
            lookup(
                2,
                &[pair_pos(VARIED_C, VARIED_D, &Value::advance(-80, 0, 0))],
            ),
            lookup(
                4,
                &[mark_base_pos(
                    VARIED_ACUTE,
                    anchor3(
                        0,
                        600,
                        Some(variation_index(0, 1)),
                        Some(variation_index(0, 2)),
                    ),
                    VARIED_D,
                    anchor3(
                        250,
                        650,
                        Some(variation_index(0, 3)),
                        Some(variation_index(0, 4)),
                    ),
                )],
            ),
            lookup(
                2,
                &[pair_pos(
                    VARIED_ALEF,
                    VARIED_BET,
                    &Value::advance(-60, 0, 5),
                )],
            ),
            lookup(
                1,
                &[single_pos(
                    &[VARIED_A, VARIED_A_ALT],
                    &Value::advance(35, 0, 6),
                )],
            ),
        ],
        Some(feature_variations(&[Record::new(
            &[light()],
            &[(0, vec![0, 2, 3])],
        )])),
    );
    let gdef_regions = vec![
        vec![(0, AXIS, AXIS), UNSPANNED],
        vec![UNSPANNED, (-AXIS, -AXIS, 0)],
        vec![(0, HALF_AXIS, AXIS), UNSPANNED],
        vec![(-AXIS, -AXIS, 0), UNSPANNED],
    ];
    let gdef_rows = Data {
        regions: vec![0, 1, 2, 3],
        rows: vec![
            vec![-30, 20, -10, 12],
            vec![5, 0, 3, -2],
            vec![0, 12, 0, 4],
            vec![40, -15, 9, -11],
            vec![25, 0, -7, 3],
            vec![-18, 22, 6, -9],
            vec![14, -8, 0, 27],
        ],
    };
    let hvar_regions = vec![
        vec![(0, AXIS, AXIS), UNSPANNED],
        vec![UNSPANNED, (-AXIS, -AXIS, 0)],
        vec![UNSPANNED, (0, AXIS, AXIS)],
        vec![(-AXIS, -AXIS, 0), UNSPANNED],
        vec![(0, HALF_AXIS, AXIS), UNSPANNED],
    ];
    let hvar_rows = Data {
        regions: vec![0, 1, 2, 3, 4],
        rows: vec![
            vec![0, 0, 0, 0, 0],
            vec![60, -40, 30, -25, 9],
            vec![80, -50, 45, -30, -7],
            vec![40, -20, 25, -15, 3],
            vec![70, -35, 35, -28, 11],
            vec![90, -30, 20, -10, 0],
            vec![20, -60, 10, -5, 5],
            vec![0, 0, 0, 0, 0],
            vec![55, -25, 15, -20, 6],
            vec![65, -45, 30, -22, -4],
            vec![10, -15, 20, -5, 0],
        ],
    };
    Face {
        advances: vec![500, 520, 540, 480, 560, 600, 450, 0, 510, 530, 250],
        fvar: Some(fvar(
            &[(*b"wght", 100, 400, 900), (*b"wdth", 50, 100, 200)],
            &[vec![700, 100], vec![400, 50], vec![900, 200]],
        )),
        hvar: Some(hvar(item_variation_store(
            2,
            &hvar_regions,
            &[Some(hvar_rows)],
        ))),
        gdef: Some(gdef(
            &[(VARIED_D, 1), (VARIED_ACUTE, 3)],
            None,
            Some(item_variation_store(2, &gdef_regions, &[Some(gdef_rows)])),
        )),
        gsub: Some(gsub),
        gpos: Some(gpos),
        ..Face::new(
            11,
            &[
                ('a', VARIED_A),
                ('b', VARIED_B),
                ('c', VARIED_C),
                ('d', VARIED_D),
                ('\u{301}', VARIED_ACUTE),
                ('\u{5D0}', VARIED_ALEF),
                ('\u{5D1}', VARIED_BET),
                (' ', VARIED_SPACE),
            ],
        )
    }
    .build()
}

/// The texts the variation corpus shapes: each a left-to-right run and a
/// right-to-left one, the acute on `d` and on `a`.
const VARIED_TEXTS: &[&str] = &[
    "abcd\u{301} \u{5D0}\u{5D1}",
    "dcba\u{301} \u{5D1}\u{5D0}\u{5D1}",
];

/// The instances the variation corpus shapes at, in 2.14, beside the face as
/// it stands: the default, each axis's extremes alone and together, points on
/// the records' bounds and between them, and one coordinate for two axes.
const VARIED_INSTANCES: &[&[i16]] = &[
    &[0, 0],
    &[-AXIS, 0],
    &[AXIS, 0],
    &[0, -AXIS],
    &[0, AXIS],
    &[AXIS, -AXIS],
    &[-AXIS, AXIS],
    &[HALF_AXIS, -HALF_AXIS],
    &[-HALF_AXIS, -HALF_AXIS],
    &[0x1555, -0x1800],
    &[0x3000, 0x0CCD],
    &[-0x0F5C, 0x3333],
    &[-0x3000],
];

/// Folds a position in a design space into `digest`: none, or its
/// coordinates and how many there are.
fn fold_position(digest: &mut Digest, coordinates: Option<&[i16]>) {
    match coordinates {
        None => digest.byte(0),
        Some(at) => {
            digest.byte(1);
            digest.bytes(&len32(at.len()).to_be_bytes());
            for coordinate in at {
                digest.bytes(&coordinate.to_be_bytes());
            }
        }
    }
}

/// The variation fingerprint, how many glyphs went into it, and how many an
/// instance moved off the face as it stands: every text of [`VARIED_TEXTS`]
/// shaped through [`varied_face`] with no coordinates and at each of
/// [`VARIED_INSTANCES`], through `plans` where it is given.
fn varied_with(plans: Option<&Plans>) -> (String, usize, usize) {
    let bytes = varied_face();
    let face = Sfnt::parse(&bytes).expect("a face built here is a valid sfnt");
    let mut digest = Digest::new();
    digest.bytes(&face.units_per_em.to_be_bytes());
    let (mut glyphs, mut moved) = (0usize, 0usize);
    for text in VARIED_TEXTS {
        let shape = |coordinates: Option<&[i16]>| {
            let shaper = Shaper::new(&face);
            let shaper = match plans {
                Some(plans) => shaper.with_plans(plans),
                None => shaper,
            };
            let shaper = match coordinates {
                Some(coordinates) => shaper.with_coordinates(coordinates),
                None => shaper,
            };
            shaper.shape_text(text, BaseDirection::Auto).1
        };
        let standing = shape(None);
        let positions = core::iter::once(None).chain(VARIED_INSTANCES.iter().copied().map(Some));
        for coordinates in positions {
            digest.bytes(text.as_bytes());
            fold_position(&mut digest, coordinates);
            for (index, run) in shape(coordinates).iter().enumerate() {
                glyphs += fold_run(&mut digest, &face, run).0;
                if let Some(still) = standing.get(index) {
                    moved += run
                        .glyphs()
                        .iter()
                        .zip(still.glyphs())
                        .filter(|(at, stood)| at != stood)
                        .count();
                }
            }
        }
    }
    (digest.finish(), glyphs, moved)
}

/// [`varied_with`], through no `Plans`.
fn varied() -> (String, usize, usize) {
    varied_with(None)
}

// --- the variable column corpus (FT-07b.7) -----------------------------------

/// The text every variable column is set in: `漢、字漢`, upright whole.
const VARIED_COLUMN: &str = "\u{6F22}\u{3001}\u{5B57}\u{6F22}";

/// The variable column fingerprint, how many glyphs went into it, and how
/// many an instance moved off the face as it stands: [`VARIED_COLUMN`] set as
/// a column through every face of [`variable_columns`] with no coordinates
/// and at each of [`VARIED_INSTANCES`].
fn varied_columns() -> (String, usize, usize) {
    let mut digest = Digest::new();
    let (mut glyphs, mut moved) = (0usize, 0usize);
    for (name, varying) in variable_columns() {
        let bytes = varying.build();
        let face = Sfnt::parse(&bytes).expect("a face built here is a valid sfnt");
        digest.bytes(name.as_bytes());
        digest.bytes(&face.units_per_em.to_be_bytes());
        let shape = |coordinates: Option<&[i16]>| {
            let shaper = Shaper::new(&face);
            let shaper = match coordinates {
                Some(coordinates) => shaper.with_coordinates(coordinates),
                None => shaper,
            };
            shaper
                .shape_text_vertical(VARIED_COLUMN, BaseDirection::Auto)
                .1
        };
        let standing = shape(None);
        let positions = core::iter::once(None).chain(VARIED_INSTANCES.iter().copied().map(Some));
        for coordinates in positions {
            fold_position(&mut digest, coordinates);
            for (run, still) in shape(coordinates).iter().zip(&standing) {
                glyphs += fold_column_run(&mut digest, run);
                let pairs = run.glyphs().iter().zip(still.glyphs());
                moved += pairs.filter(|(at, stood)| at != stood).count();
            }
        }
    }
    (digest.finish(), glyphs, moved)
}

// --- the justification corpus (FT-07e.4) -------------------------------------

// The `JSTF` writer and the faces `justify.rs` justifies its runs through.
mod justify_face;

/// One face of the justification corpus, its texts and the widths each is
/// justified to.
type JustifiedCase = (Vec<u8>, &'static [&'static str], &'static [i32]);

/// The justification corpus: the Latin face `justify.rs` assembles, under a
/// `JSTF` of every kind of priority — the ligature and the kerning disabled,
/// the space widened, and a `JstfMax` of the space and `o` beside a
/// contextual lookup it skips — and the Arabic face kashida elongates, plain,
/// ligating lam and alef, joined by `curs` and under a `JSTF` that lists two
/// extenders; each text justified to every width listed, shrinking and
/// extending.
fn justified_cases() -> Vec<JustifiedCase> {
    use justify_face::{
        arabic_extenders, arabic_face, empty_lookup, justified_face, latin_jstf, single_pos_lookup,
        ArabicFace, PrioritySpec, LONG_EXTENDER, O, SHORT_EXTENDER, SPACE,
    };
    let priorities = vec![
        PrioritySpec {
            extension: [None, Some(vec![0]), None, None],
            shrinkage: [None, None, Some(vec![3]), None],
            ..PrioritySpec::default()
        },
        PrioritySpec {
            extension: [None, None, None, Some(vec![0])],
            ..PrioritySpec::default()
        },
        PrioritySpec {
            extension: [Some(vec![1]), None, Some(vec![1]), None],
            ..PrioritySpec::default()
        },
        PrioritySpec {
            extension_max: Some(vec![
                single_pos_lookup(SPACE, 360),
                empty_lookup(7),
                single_pos_lookup(O, 200),
            ]),
            ..PrioritySpec::default()
        },
    ];
    const LATIN: &[&str] = &["office office", "o\u{301} o", "office", "coffee office"];
    const LATIN_WIDTHS: &[i32] = &[-100, -50, 50, 90, 100, 299, 300, 301, 380, 1_000, 3_000];
    const ARABIC: &[&str] = &[
        "\u{0633}\u{0644}\u{0627}\u{0645} \u{0643}\u{062A}\u{0628}",
        "\u{0633}\u{0644}\u{0627}\u{0645} \u{0633}\u{0644}\u{0627}\u{0645}",
        "\u{062A}\u{0637}\u{0628}\u{064A}\u{0642} \u{0633}\u{0644}\u{0627}\u{0645}",
        "\u{0633}\u{0644}\u{064E}\u{0627}\u{0645}",
        "\u{0641}\u{064A} \u{062F}\u{0627}\u{0631}",
        "\u{062A}\u{0628}\u{0643}\u{0645}",
        "\u{0643}\u{062A}\u{0628} \u{0628}\u{0646}\u{062A}\u{0640}\u{0643}\u{0645}",
    ];
    const ARABIC_WIDTHS: &[i32] = &[-200, 100, 200, 400, 600, 1_000, 1_300, 1_400, 2_500];
    vec![
        (
            justified_face(Some(latin_jstf(priorities))),
            LATIN,
            LATIN_WIDTHS,
        ),
        (arabic_face(&ArabicFace::default()), ARABIC, ARABIC_WIDTHS),
        (
            arabic_face(&ArabicFace {
                ligature: true,
                ..ArabicFace::default()
            }),
            ARABIC,
            ARABIC_WIDTHS,
        ),
        (
            arabic_face(&ArabicFace {
                cursive: true,
                ..ArabicFace::default()
            }),
            ARABIC,
            ARABIC_WIDTHS,
        ),
        (
            arabic_face(&ArabicFace {
                jstf: Some(arabic_extenders(vec![SHORT_EXTENDER, LONG_EXTENDER])),
                ..ArabicFace::default()
            }),
            ARABIC,
            ARABIC_WIDTHS,
        ),
    ]
}

/// The justification fingerprint, how many glyphs went into it, how many
/// extender glyphs kashida inserted, and how many runs a `JSTF` priority
/// took width in: every run of every text of [`justified_cases`] shaped
/// through its face and justified to each of its widths, each answer folded
/// in with the width, what was taken, by which priority and how many glyphs
/// were inserted.
fn justified() -> (String, usize, usize, usize) {
    let mut digest = Digest::new();
    let mut all = Took::default();
    for case in justified_cases() {
        fold_justified(&mut digest, &case, &mut all);
    }
    (digest.finish(), all.glyphs, all.inserted, all.prioritised)
}

/// What the justify calls of a corpus made of its runs.
#[derive(Default)]
struct Took {
    /// The glyphs of the runs they answered with.
    glyphs: usize,
    /// The glyphs they inserted.
    inserted: usize,
    /// The runs a `JSTF` priority took width in.
    prioritised: usize,
    /// The runs any width was taken in.
    widened: usize,
}

/// Folds into `digest` every run of every text of `case`, shaped through its
/// face and justified to each of its widths, and counts them in `all`.
fn fold_justified(digest: &mut Digest, (bytes, texts, widths): &JustifiedCase, all: &mut Took) {
    let face = Sfnt::parse(bytes).expect("a face of the corpus is a valid sfnt");
    digest.bytes(&face.units_per_em.to_be_bytes());
    let shaper = Shaper::new(&face);
    for text in *texts {
        let paragraph = Paragraph::new(text, BaseDirection::Auto);
        for run in itemize(text, &paragraph) {
            let shaped = shaper.shape(text, &run);
            for width in *widths {
                let justified = shaper.justify(text, &run, &shaped, *width);
                digest.bytes(text.as_bytes());
                digest.i32(*width);
                digest.i32(justified.taken());
                match justified.priority() {
                    Some(priority) => {
                        digest.byte(1);
                        digest.bytes(&len32(priority).to_be_bytes());
                        all.prioritised += 1;
                    }
                    None => digest.byte(0),
                }
                digest.bytes(&len32(justified.inserted()).to_be_bytes());
                all.inserted += justified.inserted();
                all.widened += usize::from(justified.taken() != 0);
                all.glyphs += fold_run(digest, &face, justified.run()).0;
            }
        }
    }
}

// --- the Graphite justification corpus (FT-07d.13) ---------------------------

/// The face the Graphite description language's compiler compiled from this
/// repository's own `justify.gdl` (`graphite_compiled`).
const COMPILED: &[u8] = include_bytes!("graphite_compiled/justify.ttf");

/// The Graphite justification corpus: [`COMPILED`], whose ligature is undone
/// for the width it is narrower by; a face of three levels, whose letters `b`
/// and alef take kashidas at level 0, the others kerning at 1 and 2, by
/// unlike weights and some in steps, and whose space takes the rest; and a
/// face that states no level, justified by its white space; each text
/// justified to every width listed, shrinking and extending.
fn graphite_justified_cases() -> Vec<JustifiedCase> {
    use graphite_face::{
        compile, insert_by_width, justifying_face, kern_by_width, LineGlyph, LinePasses, Stated,
    };
    let by = |stretch: i32, shrink: i16, step: i16, weight: i16| Stated {
        stretch,
        shrink,
        step,
        weight,
    };
    let glyphs = [
        LineGlyph::of(' ', 250).states(0, by(250 * 9_000, 62, 0, 10)),
        LineGlyph::of('a', 500)
            .states(0, by(40, 30, 0, 0))
            .states(1, by(120, 0, 0, 0))
            .states(2, by(400, 0, 0, 2)),
        LineGlyph::of('b', 510)
            .states(0, by(500, 90, 100, 3))
            .states(2, by(170, 0, 17, 0)),
        LineGlyph::of('c', 480)
            .states(0, by(60, 48, -16, 0))
            .states(1, by(90, 0, 0, 4))
            .states(2, by(300, 0, 0, 4)),
        LineGlyph::unmapped(100),
        LineGlyph::of('\u{627}', 400).states(0, by(800, 0, 100, 0)),
    ];
    let levels = justifying_face(
        &glyphs,
        3,
        LinePasses {
            justification: vec![compile(&[insert_by_width(&[3, 6], 0, 100)], 7, 30, 5)],
            positioning: vec![
                compile(&[kern_by_width(&[1, 2, 3, 4], 0)], 7, 5, 0),
                compile(&[kern_by_width(&[2, 4], 1)], 7, 5, 0),
                compile(&[kern_by_width(&[2, 3, 4], 2)], 7, 5, 0),
            ],
            ..LinePasses::default()
        },
        &[vec![5]],
    );
    let plain = justifying_face(
        &[LineGlyph::of(' ', 250), LineGlyph::of('a', 500)],
        0,
        LinePasses::default(),
        &[vec![0]],
    );
    vec![
        (
            COMPILED.to_vec(),
            &["ae ae", "a a", "e e", "nop q", "\u{E6}a"],
            &[-100, -31, 100, 150, 299, 300, 1_000, 1_800, 2_000_000],
        ),
        (
            levels.build(),
            &["a b c", "abc cba", "acac", "b", "\u{627}\u{627} \u{627}"],
            &[-300, -100, -45, 60, 200, 333, 700, 1_501, 40_000],
        ),
        (
            plain.build(),
            &["a a", " a  a a ", "a"],
            &[-100, -7, 100, 1_001, 100_000],
        ),
    ]
}

/// The Graphite justification fingerprint and what its corpus made: every
/// run of [`graphite_justified_cases`] as [`fold_justified`] folds it, and
/// after a face's runs what the glyphs of each can take.
fn graphite_justified() -> (String, usize, usize, usize) {
    let mut digest = Digest::new();
    let mut all = Took::default();
    for case in graphite_justified_cases() {
        fold_justified(&mut digest, &case, &mut all);
        let (bytes, texts, _) = &case;
        let face = Sfnt::parse(bytes).expect("a face of the corpus is a valid sfnt");
        let shaper = Shaper::new(&face);
        for text in *texts {
            let paragraph = Paragraph::new(text, BaseDirection::Auto);
            for run in itemize(text, &paragraph) {
                for stretch in shaper.stretches(text, &run, &(0..text.len())) {
                    digest.byte(stretch.rank);
                    digest.bytes(&stretch.most.to_be_bytes());
                    digest.bytes(&stretch.weight.to_be_bytes());
                }
            }
        }
    }
    (digest.finish(), all.glyphs, all.inserted, all.widened)
}

/// Every `(font, text)` a fixture names.
fn cases(fixture: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = fixture;
    while let Some(at) = rest.find("class=\"expected\"") {
        rest = &rest[at..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        if let (Some(font), Some(render)) = (attribute(tag, "ft:font"), attribute(tag, "ft:render"))
        {
            out.push((font, render));
        }
        rest = &rest[end..];
    }
    out
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let at = tag.find(&needle)? + needle.len();
    let rest = &tag[at..];
    let end = rest.find('"')?;
    Some(unescape(&rest[..end]))
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("&#x") {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find(';') else {
            return out + &rest[at..];
        };
        let code = u32::from_str_radix(&rest[at + 3..at + end], 16).expect("a reference");
        out.push(char::from_u32(code).expect("a character"));
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out
}

/// The committed fingerprints.
///
/// Reproduced by the determinism CI legs on linux, windows, macos and
/// `wasm32-wasip1`. Two targets disagreeing here is a determinism bug and not
/// a reason to move these numbers.
///
/// `SHAPING` moved once, in the commit that finished what milestone 5 could
/// reach of the Universal Shaping Engine. Three things moved it and each is a
/// different Brahmic cluster coming back in a different order: the reordering
/// permutation is computed over the **glyphs** and no longer skipped where
/// substitution changed their number; the halant no longer moves the insertion
/// point, so a pre-base vowel goes in front of a whole conjunct; and a Brahmic
/// character with a canonical decomposition is decomposed before it is mapped.
/// Thirty-five text-rendering-tests cases across seven sections started passing
/// in the same commit, which is what says the new number is the better one.
/// `BIDI` did not move, which is the pair of facts that places the change in
/// the cluster model and not in UAX #9.
///
/// It moved a **second** time, and this one is a position rather than an
/// order: a Brahmic run no longer zeroes the advance a face gave a spacing
/// matra. Thirteen of `NotoSansKannada`'s fourteen `GDEF` marks are spacing
/// matras carrying real `hmtx` advances — U+0CC2 UU is 1526 units at 2048 per
/// em — and zeroing them stacked every glyph of a syllable at one x.
/// text-rendering-tests SHKNDA-3's expected positions are exactly the
/// cumulative `hmtx` sum with those advances intact, which is what says this
/// number is the better one: SHKNDA-3 went 0/31 to 30/31 and SHKNDA-2 4/16 to
/// 8/16 in the same commit, and SHKNDA-1 and SHBALI-2 became whole.
///
/// `BIDI` did not move again, for the same reason as before: the answer is in
/// the plan the run gets, not in how its levels resolve.
///
/// # The third move is not a behaviour change, and that is the point
///
/// It moved a third time because the **corpus grew**, not because shaping did.
/// Milestone 5's last three commits — the joiner deleted after `GSUB`, `rphf`
/// offered only where a base follows, the reph moved to the end of its
/// syllable — changed the shaper and moved this number **not at all**, because
/// no case here contained a joiner, a reph, or a syllable-final base and
/// halant. Three behaviours this file exists to pin were invisible to it.
///
/// A fingerprint that cannot see a behaviour cannot report that two targets
/// disagree about it, so SHKNDA-2 and SHKNDA-3 and their face joined the
/// corpus and the number moved once, deliberately, for that reason alone. The
/// glyph floor went 230 to 480 against a measured 493 in the same commit,
/// which is the other half of the claim: a corpus that grew and a floor that
/// did not would be a corpus that could quietly shrink back.
///
/// The general lesson, since this is the second shape of it in this
/// repository: ask what a check actually covers, not what its name says it
/// covers. Two tests named `..._on_every_target` had exactly one target for
/// the same class of reason.
const SHAPING: &str = "8500cbe3e9c6df39";
const BIDI: &str = "d77c9e938eb9c996";

/// The vertical fingerprint (FT-07b.8): [`vertical_cases`]' columns. A run's
/// output, recorded where Linux, Windows and `wasm32-wasip1` agree on it; a
/// move fails `vertical_shaping_is_stable_across_targets` alone, which prints
/// the value it computed.
const VERTICAL: &str = "6ae209a70fe0251c";

/// The AAT fingerprint (FT-07c.18): the `MORX` sections through their faces
/// and the synthetic AAT face's cases, [`aat`]'s corpus. A run's output,
/// recorded where Linux and `wasm32-wasip1` agree on it; a move fails
/// `aat_shaping_is_stable_across_targets` alone, which prints the value it
/// computed.
const AAT: &str = "14d7288d5f8473b5";

/// The Graphite fingerprint (FT-07d.15): [`graphite`]'s corpus, the vendored
/// faces and the synthetic ones `graphite.rs` assembles. A run's output,
/// recorded where Linux and `wasm32-wasip1` agree on it; a move fails
/// `graphite_shaping_is_stable_across_targets` alone, which prints the value
/// it computed.
const GRAPHITE: &str = "76a1a929bf2f00a2";

/// The variation fingerprint (FT-07a.6): [`varied_with`]'s corpus, the
/// variation corpus's texts through [`varied_face`] as it stands and at each
/// of its instances. A run's output, recorded where Linux and
/// `wasm32-wasip1` agree on it; a move fails
/// `varied_shaping_is_stable_across_targets` alone, which prints the value it
/// computed.
const VARIED: &str = "75415c749c5ed69b";

/// The variable column fingerprint (FT-07b.7): [`varied_columns`]' corpus, a
/// column through a face for each place its metrics come from, as it stands
/// and at each of the variation corpus's instances. A run's output, recorded
/// where Linux and `wasm32-wasip1` agree on it; a move fails
/// `varied_columns_are_stable_across_targets` alone, which prints the value
/// it computed.
const VARIED_COLUMNS: &str = "9223e3379a9d6f36";

/// The justification fingerprint (FT-07e.4): [`justified`]'s corpus, the
/// Latin face's runs justified by its `JSTF` and the Arabic face's elongated
/// by kashida, each to every width its case lists. A run's output, recorded
/// where Linux and `wasm32-wasip1` agree on it; a move fails
/// `justified_shaping_is_stable_across_targets` alone, which prints the
/// value it computed.
const JUSTIFIED: &str = "0ea78472873cc454";

/// The Graphite justification fingerprint (FT-07d.13):
/// [`graphite_justified`]'s corpus, runs justified by the levels their faces
/// state, by kashidas, kerning and a ligature undone, and by white space
/// where a face states none, each to every width its case lists. A run's
/// output, recorded where Linux and `wasm32-wasip1` agree on it; a move fails
/// `graphite_justification_is_stable_across_targets` alone, which prints the
/// value it computed.
const GRAPHITE_JUSTIFIED: &str = "7f476dd53212337c";

/// The least each corpus may produce before its fingerprint means anything.
///
/// `determinism.rs`'s `least_ink`, transposed: a corpus that shaped nothing
/// hashes perfectly stably on every target and proves nothing at all. The
/// shaping corpus's floor is the count it shapes to, so a corpus that drops
/// any of its cases, or a Hangul syllable no longer drawn as its jamo, falls
/// below it.
const LEAST_GLYPHS: usize = 953;
const LEAST_CHARACTERS: usize = 240;
/// The vertical corpus's floors: the glyphs its paragraphs shape to, and the
/// runs standing upright and sideways that their orientations cut them
/// into, each paragraph's cut counted once however its scripts split it.
const LEAST_VERTICAL_GLYPHS: usize = 48;
/// See [`LEAST_VERTICAL_GLYPHS`].
const LEAST_UPRIGHT_RUNS: usize = 16;
/// See [`LEAST_VERTICAL_GLYPHS`].
const LEAST_SIDEWAYS_RUNS: usize = 4;
/// The AAT corpus's floors: the glyphs its cases shape to, and the
/// synthetic face's glyphs its `kerx` and `trak` move off their advances.
const LEAST_AAT_GLYPHS: usize = 1_200;
/// See [`LEAST_AAT_GLYPHS`].
const LEAST_AAT_MOVED: usize = 30;
/// The Graphite corpus's floors: the glyphs its cases shape to, and the
/// glyphs the faces' descriptions change.
const LEAST_GRAPHITE_GLYPHS: usize = 64;
/// See [`LEAST_GRAPHITE_GLYPHS`].
const LEAST_GRAPHITE_CHANGED: usize = 40;
/// The variation corpus's floors: the glyphs its texts shape to at every
/// position, and the glyphs an instance moves off the face as it stands —
/// another glyph, advance or offset.
const LEAST_VARIED_GLYPHS: usize = 238;
/// See [`LEAST_VARIED_GLYPHS`].
const LEAST_VARIED_MOVED: usize = 191;
/// The variable column corpus's floors: the glyphs its columns shape to at
/// every position, and the glyphs an instance moves off the face as it
/// stands.
const LEAST_VARIED_COLUMN_GLYPHS: usize = 504;
/// See [`LEAST_VARIED_COLUMN_GLYPHS`].
const LEAST_VARIED_COLUMN_MOVED: usize = 252;
/// The justification corpus's floors: the glyphs its justified runs hold,
/// the extender glyphs kashida inserted, and the runs a `JSTF` priority took
/// width in.
const LEAST_JUSTIFIED_GLYPHS: usize = 2_716;
/// See [`LEAST_JUSTIFIED_GLYPHS`].
const LEAST_JUSTIFIED_INSERTED: usize = 568;
/// See [`LEAST_JUSTIFIED_GLYPHS`].
const LEAST_JUSTIFIED_PRIORITIES: usize = 39;
/// The Graphite justification corpus's floors: the glyphs its justified runs
/// hold, the kashidas its passes inserted, and the runs that took any width.
const LEAST_GRAPHITE_JUSTIFIED_GLYPHS: usize = 460;
/// See [`LEAST_GRAPHITE_JUSTIFIED_GLYPHS`].
const LEAST_GRAPHITE_JUSTIFIED_INSERTED: usize = 63;
/// See [`LEAST_GRAPHITE_JUSTIFIED_GLYPHS`].
const LEAST_GRAPHITE_JUSTIFIED_RUNS: usize = 97;

#[test]
fn shaping_is_stable_across_targets() {
    let (fingerprint, glyphs) = shaping();
    assert!(
        glyphs >= LEAST_GLYPHS,
        "the shaping corpus produced {glyphs} glyphs, fewer than the \
         {LEAST_GLYPHS} it is supposed to: it is measuring less than it \
         claims, and its fingerprint is not evidence about anything until \
         that is fixed"
    );
    assert_eq!(
        fingerprint, SHAPING,
        "shaping moved. If that was deliberate, update this constant in the \
         same commit and say what changed; if two targets disagree, the \
         constant is not the thing to change"
    );
}

#[test]
fn bidi_is_stable_across_targets() {
    let (fingerprint, characters) = bidi();
    assert!(
        characters >= LEAST_CHARACTERS,
        "the bidi corpus ordered {characters} characters, fewer than the \
         {LEAST_CHARACTERS} it is supposed to"
    );
    assert_eq!(
        fingerprint, BIDI,
        "level resolution moved. If that was deliberate, update this constant \
         in the same commit; if two targets disagree, it is a determinism bug"
    );
}

/// **Vertical shaping is stable across targets** (FT-07b.8): columns of mixed
/// orientation shaped through the faces [`vertical_cases`] builds hash to
/// [`VERTICAL`], after checking that they shaped what they claim — the glyphs
/// and the upright and sideways runs — since a column that stopped shaping
/// hashes as stably as one that shapes. [`SHAPING`] and [`BIDI`] are not
/// moved by it: a move in either is a finding.
#[test]
fn vertical_shaping_is_stable_across_targets() {
    let (fingerprint, glyphs, upright, sideways) = vertical();
    assert!(
        glyphs >= LEAST_VERTICAL_GLYPHS,
        "the vertical corpus produced {glyphs} glyphs, fewer than the \n         {LEAST_VERTICAL_GLYPHS} it is supposed to: it is measuring less than it \n         claims, and its fingerprint is not evidence about anything until that is \n         fixed"
    );
    assert!(
        upright >= LEAST_UPRIGHT_RUNS && sideways >= LEAST_SIDEWAYS_RUNS,
        "the vertical corpus stood {upright} runs upright and {sideways} sideways, \n         fewer than the {LEAST_UPRIGHT_RUNS} and {LEAST_SIDEWAYS_RUNS} its paragraphs' \n         orientations cut them into"
    );
    assert_eq!(
        fingerprint, VERTICAL,
        "vertical shaping moved. If that was deliberate, update this constant in \n         the same commit and say what changed; if two targets disagree, the \n         constant is not the thing to change"
    );
}

/// **AAT shaping is stable across targets** (FT-07c.18): the `MORX`
/// sections through their faces and the synthetic AAT face's texts — every
/// `kerx` format, `trak` at sizes listed, between and past either end, and
/// the chain under settings — shaped at a size hash to [`AAT`], after
/// checking that they shaped what they claim: the glyphs, and the synthetic
/// face's glyphs its tables moved, since a face that stopped being shaped
/// through its AAT tables hashes as stably as one that is.
#[test]
fn aat_shaping_is_stable_across_targets() {
    let (fingerprint, glyphs, moved) = aat();
    assert!(
        glyphs >= LEAST_AAT_GLYPHS,
        "the AAT corpus produced {glyphs} glyphs, fewer than the \
         {LEAST_AAT_GLYPHS} it is supposed to: it is measuring less than it \
         claims, and its fingerprint is not evidence about anything until that \
         is fixed"
    );
    assert!(
        moved >= LEAST_AAT_MOVED,
        "the synthetic AAT face's tables moved {moved} glyphs, fewer than the \
         {LEAST_AAT_MOVED} its kerning and tracking move"
    );
    assert_eq!(
        fingerprint, AAT,
        "AAT shaping moved. If that was deliberate, update this constant in \
         the same commit and say what changed; if two targets disagree, the \
         constant is not the thing to change"
    );
}

/// **Graphite shaping is stable across targets** (FT-07d.15): the vendored
/// Graphite faces and the synthetic ones `graphite.rs` assembles —
/// substitution, positioning, a compressed `Silf`, a bidi pass's mirroring
/// and collision avoidance, Awami Nastaliq through its every pass — shaped
/// through their descriptions hash to [`GRAPHITE`], after checking that they
/// shaped what they claim: the glyphs, and the glyphs the descriptions
/// changed, since a face that stopped taking its passes hashes as stably as
/// one that takes them.
#[test]
fn graphite_shaping_is_stable_across_targets() {
    let (fingerprint, glyphs, changed) = graphite();
    assert!(
        glyphs >= LEAST_GRAPHITE_GLYPHS,
        "the Graphite corpus produced {glyphs} glyphs, fewer than the \
         {LEAST_GRAPHITE_GLYPHS} it is supposed to: it is measuring less than \
         it claims, and its fingerprint is not evidence about anything until \
         that is fixed"
    );
    assert!(
        changed >= LEAST_GRAPHITE_CHANGED,
        "the Graphite descriptions changed {changed} glyphs, fewer than the \
         {LEAST_GRAPHITE_CHANGED} their passes change"
    );
    assert_eq!(
        fingerprint, GRAPHITE,
        "Graphite shaping moved. If that was deliberate, update this constant \
         in the same commit and say what changed; if two targets disagree, the \
         constant is not the thing to change"
    );
}

/// **A variable face's column is stable across targets** (FT-07b.7): a
/// column set through each face of [`variable_columns`] as it stands and at
/// each of [`VARIED_INSTANCES`] hashes to [`VARIED_COLUMNS`], after checking
/// that it shaped what it claims: the glyphs, and the glyphs the instances
/// moved, since a column standing on the default's metrics everywhere hashes
/// as stably as one that stands on its instance's. [`VERTICAL`] and
/// [`VARIED`] are not moved by it: a move in either is a finding.
#[test]
fn varied_columns_are_stable_across_targets() {
    let (fingerprint, glyphs, moved) = varied_columns();
    assert!(
        glyphs >= LEAST_VARIED_COLUMN_GLYPHS,
        "the variable column corpus produced {glyphs} glyphs, fewer than the \
         {LEAST_VARIED_COLUMN_GLYPHS} it is supposed to: it is measuring less \
         than it claims, and its fingerprint is not evidence about anything \
         until that is fixed"
    );
    assert!(
        moved >= LEAST_VARIED_COLUMN_MOVED,
        "the variable column corpus's instances moved {moved} glyphs, fewer \
         than the {LEAST_VARIED_COLUMN_MOVED} its deltas move"
    );
    assert_eq!(
        fingerprint, VARIED_COLUMNS,
        "a variable column moved. If that was deliberate, update this constant \
         in the same commit and say what changed; if two targets disagree, the \
         constant is not the thing to change"
    );
}

/// **Varied shaping is stable across targets** (FT-07a.6): the variation
/// corpus's texts shaped through [`varied_face`] — its `GSUB` and `GPOS`
/// feature variations, its `GDEF` deltas and its `HVAR` — as it stands and at
/// each of [`VARIED_INSTANCES`] hash to [`VARIED`], after checking that they
/// shaped what they claim: the glyphs, and the glyphs the instances moved,
/// since a face whose variations stopped applying hashes as stably as one
/// whose variations apply. Shaped again through one [`Plans`], built and then
/// read back across every instance, it hashes the same. [`SHAPING`] and
/// [`BIDI`] are not moved by it: a move in either is a finding.
#[test]
fn varied_shaping_is_stable_across_targets() {
    let (fingerprint, glyphs, moved) = varied();
    assert!(
        glyphs >= LEAST_VARIED_GLYPHS,
        "the variation corpus produced {glyphs} glyphs, fewer than the \
         {LEAST_VARIED_GLYPHS} it is supposed to: it is measuring less than it \
         claims, and its fingerprint is not evidence about anything until that \
         is fixed"
    );
    assert!(
        moved >= LEAST_VARIED_MOVED,
        "the variation corpus's instances moved {moved} glyphs, fewer than the \
         {LEAST_VARIED_MOVED} its feature variations, deltas and advances move"
    );
    let plans = Plans::new();
    let counted = (fingerprint.clone(), glyphs, moved);
    assert_eq!(varied_with(Some(&plans)), counted, "a Plans being built");
    assert!(
        plans.plans_built() > 0,
        "the corpus was not shaped through its Plans"
    );
    assert_eq!(varied_with(Some(&plans)), counted, "a kept Plans read back");
    assert_eq!(
        fingerprint, VARIED,
        "varied shaping moved. If that was deliberate, update this constant in \
         the same commit and say what changed; if two targets disagree, the \
         constant is not the thing to change"
    );
}

/// **Justified shaping is stable across targets** (FT-07e.4): the
/// justification corpus's runs justified through [`justified_cases`]' faces —
/// a `JSTF`'s priorities re-shaping a run, a `JstfMax` scaled to the width
/// left, and kashida inserting tatweels and listed extenders at the joins its
/// ranking puts first — hash to [`JUSTIFIED`], after checking that they
/// justified what they claim: the glyphs, the extenders inserted and the runs
/// a priority took width in, since a call that stopped justifying hashes as
/// stably as one that justifies. Justified twice in one process, it hashes
/// the same. [`SHAPING`] and [`BIDI`] are not moved by it: a move in either
/// is a finding.
#[test]
fn justified_shaping_is_stable_across_targets() {
    let (fingerprint, glyphs, inserted, prioritised) = justified();
    assert!(
        glyphs >= LEAST_JUSTIFIED_GLYPHS,
        "the justification corpus produced {glyphs} glyphs, fewer than the \
         {LEAST_JUSTIFIED_GLYPHS} it is supposed to: it is measuring less than \
         it claims, and its fingerprint is not evidence about anything until \
         that is fixed"
    );
    assert!(
        inserted >= LEAST_JUSTIFIED_INSERTED && prioritised >= LEAST_JUSTIFIED_PRIORITIES,
        "the justification corpus inserted {inserted} extenders and took width \
         by a priority in {prioritised} runs, fewer than the \
         {LEAST_JUSTIFIED_INSERTED} and {LEAST_JUSTIFIED_PRIORITIES} its \
         kashida and its priorities take"
    );
    assert_eq!(
        justified(),
        (fingerprint.clone(), glyphs, inserted, prioritised),
        "justified again"
    );
    assert_eq!(
        fingerprint, JUSTIFIED,
        "justified shaping moved. If that was deliberate, update this constant \
         in the same commit and say what changed; if two targets disagree, the \
         constant is not the thing to change"
    );
}

/// **Graphite justification is stable across targets** (FT-07d.13): the
/// Graphite justification corpus's runs justified through
/// [`graphite_justified_cases`]' faces — by the levels their glyphs state,
/// tried in their order, shared by weight and in steps, and by the white
/// space of a face that states none — hash to [`GRAPHITE_JUSTIFIED`], after
/// checking that they justified what they claim: the glyphs, the kashidas
/// inserted and the runs that took any width, since a routine that stopped
/// giving any hashes as stably as one that gives it. Justified twice in one
/// process, it hashes the same. [`GRAPHITE`] and [`JUSTIFIED`] are not moved
/// by it: a move in either is a finding.
#[test]
fn graphite_justification_is_stable_across_targets() {
    let (fingerprint, glyphs, inserted, widened) = graphite_justified();
    assert!(
        glyphs >= LEAST_GRAPHITE_JUSTIFIED_GLYPHS,
        "the Graphite justification corpus produced {glyphs} glyphs, fewer \
         than the {LEAST_GRAPHITE_JUSTIFIED_GLYPHS} it is supposed to: it is \
         measuring less than it claims, and its fingerprint is not evidence \
         about anything until that is fixed"
    );
    assert!(
        inserted >= LEAST_GRAPHITE_JUSTIFIED_INSERTED && widened >= LEAST_GRAPHITE_JUSTIFIED_RUNS,
        "the Graphite justification corpus inserted {inserted} kashidas and \
         took width in {widened} runs, fewer than the \
         {LEAST_GRAPHITE_JUSTIFIED_INSERTED} and \
         {LEAST_GRAPHITE_JUSTIFIED_RUNS} its faces' levels take"
    );
    assert_eq!(
        graphite_justified(),
        (fingerprint.clone(), glyphs, inserted, widened),
        "justified again"
    );
    assert_eq!(
        fingerprint, GRAPHITE_JUSTIFIED,
        "Graphite justification moved. If that was deliberate, update this \
         constant in the same commit and say what changed; if two targets \
         disagree, the constant is not the thing to change"
    );
}

/// The vertical corpus shaped twice in one process gives the answer it gave
/// once: nothing a column leaves behind reaches the next.
#[test]
fn vertical_shaping_twice_gives_the_same_answer() {
    assert_eq!(vertical(), vertical());
}

/// Nothing in the shaped output depends on how many times it was shaped.
///
/// A cheap check for the class of bug a fingerprint alone cannot see: state
/// left over between runs. Shaping the same corpus twice in one process has to
/// give the same answer as shaping it once.
///
/// It is also the kept plans' determinism check: the corpus is shaped again
/// through one [`Plans`] per face, which the first pass builds and the second
/// reads back, and both give the answer shaping with none gives — so a plan
/// or an index carried from one case to the next moves nothing.
#[test]
fn shaping_twice_gives_the_same_answer() {
    assert_eq!(shaping(), shaping());
    assert_eq!(bidi(), bidi());

    let kept: BTreeMap<String, Plans> = FIXTURES
        .iter()
        .flat_map(|fixture| cases(fixture))
        .map(|(font, _)| font)
        .filter(|font| face_bytes(font).is_some())
        .map(|font| (font, Plans::new()))
        .collect();
    let plain = shaping();
    assert_eq!(shaping_with(Some(&kept)), plain, "a Plans being built");
    let built: u64 = kept.values().map(Plans::plans_built).sum();
    assert!(built > 0, "no face was shaped through its Plans");
    assert_eq!(shaping_with(Some(&kept)), plain, "a kept Plans read back");
    assert_eq!(
        kept.values().map(Plans::plans_built).sum::<u64>(),
        built,
        "the second pass built a plan again"
    );
}
