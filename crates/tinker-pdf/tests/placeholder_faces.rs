//! Values the font of their placeholder cannot show all of
//! (`docs/design/page-objects.md`, "A character the run's font lacks"): each reads
//! back as it was given, is drawn by the first face at hand that has its
//! characters, and stands where the shaper has it in that face, spaced, scaled and
//! turned as its run is; and what is written for it is the glyphs it shows.

use std::sync::LazyLock;

use tinker_pdf::page_objects::{
    self, EditError, FaceWarning, ObjectId, Placeholder, PlaceholderAlign, Replaced,
};
use tinker_pdf::shaping::{at_size, place};
use tinker_pdf::{
    Document, DocumentBuilder, DocumentEditor, FontMetrics, FormXObject, Glyph, WriteOptions,
};
use tinker_pdf_cos::{ObjRef, Resolve};
use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::bidi::{BaseDirection, Paragraph};
use tinker_pdf_shape::shape::itemize;
use tinker_pdf_shape::Shaper;

mod content_grammar_support;
mod embed_support;
mod render_support;
mod text_edit_support;
mod written_support;
use embed_support::Face;
use text_edit_support::{
    builder, down, draws_as, fonts, fonts_of, in_glyphs, open, page_in, page_of, read, saved,
    shown, text, tight, width, Shown, SANS, WHOLE,
};

/// Liberation Serif and its bold: none of the runs here is set in either.
const SERIF: &[u8] =
    include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");
const SERIF_BOLD: &[u8] =
    include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Bold.ttf");

/// Noto Sans Arabic, unpacked.
static ARABIC: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let packed: &[u8] = include_bytes!(
        "../../tinker-pdf-font-fallback-scripts/data/noto/NotoSansArabic-Regular.woff2"
    );
    tinker_pdf_font::woff::decode(packed, 1 << 22).expect("the face unpacks")
});

const GREEK: &str = "\u{391}\u{3B8}\u{3AE}\u{3BD}\u{3B1}";

/// Letters that join.
const JOINED: &str = "\u{627}\u{644}\u{633}\u{644}\u{627}\u{645}";

fn metrics(face: &[u8]) -> FontMetrics {
    FontMetrics::from_bytes(face.to_vec()).expect("the face reads")
}

/// `text` of the run numbered `run`, shown in `face`.
fn shown_in(run: usize, text: &str, face: &str) -> FaceWarning {
    FaceWarning::Fallback {
        object: ObjectId::from(run),
        text: text.into(),
        face: face.into(),
    }
}

/// `text` of the run numbered `run`, which no face at hand draws.
fn not_drawn(run: usize, text: &str) -> FaceWarning {
    FaceWarning::NotDrawn {
        object: ObjectId::from(run),
        text: text.into(),
    }
}

/// Page 0 of `bytes` with `placeholders` replaced, `faces` at hand, saved; and what
/// was replaced.
#[track_caller]
fn replaced(
    label: &str,
    bytes: &[u8],
    placeholders: &[Placeholder],
    faces: &[FontMetrics],
) -> (Document, Replaced) {
    let mut editor = open(bytes).editor();
    let page = read(&editor, 0);
    let made = page_objects::replace_placeholders(&mut editor, &page, placeholders, faces);
    let made = made.unwrap_or_else(|refused| panic!("{label}: {refused}"));
    (saved(label, &editor), made)
}

/// `of` without which run shows each: what it says, in which font and where.
fn stand(of: &[Shown]) -> Vec<Shown> {
    let of = of.iter().map(|glyph| Shown {
        object: ObjectId::from(0),
        ..glyph.clone()
    });
    of.collect()
}

/// Asserts that the glyphs `is` are those `was` is of and stand where they did.
#[track_caller]
fn still(label: &str, is: &[Shown], was: &[Shown]) {
    assert_eq!(is.len(), was.len(), "{label}");
    for (is, was) in is.iter().zip(was) {
        assert_eq!((&is.text, &is.font), (&was.text, &was.font), "{label}");
        let near = |is: (f64, f64), was: (f64, f64)| {
            (is.0 - was.0).abs() < 1e-9 && (is.1 - was.1).abs() < 1e-9
        };
        let stands = near(is.at, was.at) && near(is.to, was.to);
        assert!(stands, "{label}: {is:?}, {was:?}");
    }
}

/// A glyph as the shaper has it: its id, what it stands for, and where along the
/// line and how far off it, in ems.
type Laid = (u16, String, f64, f64);

/// `text` in `face`, shaped at `size` and drawn left to right, `apart` how many ems
/// part each glyph from the next; and how long it is.
fn laid(face: &[u8], text: &str, size: f64, apart: impl Fn(usize) -> f64) -> (Vec<Laid>, f64) {
    let sfnt = Sfnt::parse(face).expect("the face reads");
    let paragraph = Paragraph::new(text, BaseDirection::Auto);
    let runs = itemize(text, &paragraph);
    let [run] = &runs[..] else {
        panic!("{text:?} is of one script and direction");
    };
    let shaped = at_size(Shaper::new(&sfnt), size).shape(text, run);
    let em = f64::from(shaped.units_per_em());
    let glyphs = place(text, &shaped, 1.0);
    let advances = shaped.glyphs().iter().map(|g| f64::from(g.x_advance) / em);
    let mut pen = 0.0;
    let glyphs = glyphs.into_iter().zip(advances).map(|(glyph, advance)| {
        let offset = glyph.x - pen;
        pen += advance;
        // A space is shown by the run's own font, which has one.
        let own = (glyph.text == " ").then(|| width(&SANS, ' '));
        (glyph, offset, own.unwrap_or(advance))
    });
    let mut glyphs: Vec<_> = glyphs.collect();
    if !shaped.direction().is_forward() {
        glyphs.reverse();
    }
    let last = glyphs.len() - 1;
    let mut pen = 0.0;
    let laid = glyphs.into_iter().enumerate();
    let laid = laid.map(|(at, (glyph, offset, advance))| {
        let x = pen + offset;
        pen += advance + if at < last { apart(at) } else { 0.0 };
        (glyph.id, glyph.text, x, glyph.rise)
    });
    (laid.collect(), pen)
}

/// The operators that show `glyphs` in `/name`, a composite font over the face they
/// are of, at 16 points from `(x, y)` on.
fn drawn(
    builder: &mut DocumentBuilder,
    name: &[u8],
    (x, y): (f64, f64),
    glyphs: &[Laid],
) -> Vec<u8> {
    let placed = glyphs.iter().map(|(id, text, x, rise)| {
        let glyph = Glyph { id: *id, text };
        let (x, rise) = (x * 16.0, rise * 16.0);
        tinker_pdf_cos::build::PlacedGlyph { glyph, x, rise }
    });
    let placed: Vec<_> = placed.collect();
    let mut out = Vec::new();
    let matrix = [1.0, 0.0, 0.0, 1.0, x, y];
    assert!(builder.glyph_run(&mut out, name, 16.0, matrix, &placed));
    out
}

/// The glyphs a composite font's embedded program has something of, by their ids;
/// `None` for any other font.
fn embedded(editor: &DocumentEditor, font: ObjRef) -> Option<Vec<u16>> {
    let dict = editor.get(font)?;
    let key = |name: &[u8]| editor.intern(name);
    let descendants = editor.resolve_key(dict.as_dict()?, key(b"DescendantFonts"));
    let descendant = editor.resolve(descendants.as_array()?.first()?);
    let descriptor = editor.resolve_key(descendant.as_dict()?, key(b"FontDescriptor"));
    let descriptor = descriptor.as_dict()?.clone();
    let programs = [&b"FontFile2"[..], b"FontFile3"];
    let program = programs.iter().find_map(|k| descriptor.get_ref(key(k)))?;
    Some(outlined(
        &Resolve::stream_decoded(editor, program).expect("the program"),
    ))
}

/// The glyphs `program` has something of, by their ids.
fn outlined(program: &[u8]) -> Vec<u16> {
    let sfnt = Sfnt::parse(program).expect("an sfnt");
    let outlined = |id: &u16| {
        let outline = tinker_pdf_font::glyf::outline(&sfnt, *id);
        outline.is_some_and(|outline| !outline.segments.is_empty())
    };
    let glyphs = 1..sfnt.glyph_count().expect("a glyph count");
    glyphs.filter(outlined).collect()
}

/// The glyphs a program cut from `face` to `ids` has something of: those, and the
/// ones they are put together from.
fn cut(face: &[u8], ids: impl IntoIterator<Item = u16>) -> Vec<u16> {
    let ids = ids.into_iter().collect();
    outlined(&tinker_pdf_font::subset(face, &ids).expect("the face is cut"))
}

/// **A character the placeholder's font lacks is shown in another face, and reads
/// back** (ED-03.3): a Greek value and an Arabic one, of a page set in a subset of a
/// few Latin letters. In faces handed over each is drawn as the shaper has it there,
/// and what is embedded is the glyphs shown and no other; with none at hand, it is
/// shown in one the build carries, or is there to be read under its characters'
/// names. What becomes of each is told, and nothing beside it moves.
#[test]
fn replacements_fall_back_for_missing_glyphs() {
    let lines = [
        ("To ", "%greek%", " now", 300.0),
        ("And ", "%arabic%", " then", 260.0),
    ];
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"LiberationSans", WHOLE));
    builder.add_page(400.0, 400.0, |page| {
        for (before, find, after, y) in lines {
            let line = [before, find, after].concat();
            page.text(b"F0", 16.0, 40.0, y, &line);
        }
    });
    let bytes = builder.finish();
    written_support::authored("a page with placeholders", &bytes);
    let values = [
        Placeholder::new("%greek%", GREEK),
        Placeholder::new("%arabic%", JOINED),
    ];
    // What the build has for the look of the run, and then for the script.
    let carried = if cfg!(feature = "bundled-fonts") {
        shown_in(0, GREEK, "LiberationSans")
    } else if cfg!(feature = "fallback-scripts") {
        shown_in(0, GREEK, "NotoSans-Regular")
    } else {
        not_drawn(0, GREEK)
    };
    let named = match cfg!(feature = "fallback-scripts") {
        true => shown_in(1, JOINED, "NotoSansArabic-Regular"),
        false => not_drawn(1, JOINED),
    };
    let handed = [metrics(SERIF), metrics(&ARABIC)];
    let arabic = shown_in(1, JOINED, "NotoSansArabic-Regular");
    for (label, faces, warnings) in [
        (
            "faces handed over",
            &handed[..],
            [shown_in(0, GREEK, "LiberationSerif"), arabic],
        ),
        ("none handed over", &[], [carried, named]),
    ] {
        let (is, made) = replaced(label, &bytes, &values, faces);
        assert_eq!([made.count(0), made.count(1)], [1, 1], "{label}");
        assert_eq!(made.warnings, warnings, "{label}");
        let reads = text(&is, 0);
        for line in [format!("To {GREEK} now"), format!("And {JOINED} then")] {
            assert!(reads.contains(&line), "{label}: {line}\n{reads}");
        }
        let (was, is) = (shown(&open(&bytes), 0), shown(&is, 0));
        for (before, find, after, y) in lines {
            let on = |of: &[Shown]| -> Vec<Shown> {
                let on = of.iter().filter(|glyph| (glyph.at.1 - y).abs() < 12.0);
                on.cloned().collect()
            };
            let (was, is) = (on(&was), on(&is));
            assert_eq!(was.len(), before.len() + find.len() + after.len());
            let ends = |of: &[Shown]| [&of[..before.len()], &of[of.len() - after.len()..]].concat();
            still(label, &ends(&is), &ends(&was));
        }
    }

    // The page drawn is one with each value written where its placeholder began.
    let (is, made) = replaced("drawn", &bytes, &values, &handed);
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"LiberationSans", WHOLE));
    assert!(builder.add_cid_font(b"C0", b"LiberationSerif", SERIF));
    assert!(builder.add_cid_font(b"C1", b"NotoSansArabic", &ARABIC));
    let mut contents = Vec::new();
    let mut ids = Vec::new();
    let faces: [(&[u8], &[u8], &str); 2] = [(b"C0", SERIF, GREEK), (b"C1", &ARABIC, JOINED)];
    for ((before, _, _, y), (name, face, value)) in lines.into_iter().zip(faces) {
        let begins = 40.0 + before.chars().map(|c| width(WHOLE, c) * 16.0).sum::<f64>();
        let (glyphs, _) = laid(face, value, 16.0, |_| 0.0);
        contents.push(drawn(&mut builder, name, (begins, y), &glyphs));
        ids.push(Some(cut(face, glyphs.iter().map(|(id, ..)| *id))));
    }
    builder.add_page(400.0, 400.0, |page| {
        for (before, find, after, y) in lines {
            page.text(b"F0", 16.0, 40.0, y, before);
            let until = [before, find].concat();
            let until = until.chars().map(|c| width(WHOLE, c) * 16.0).sum::<f64>();
            page.text(b"F0", 16.0, 40.0 + until, y, after);
        }
        for content in &contents {
            page.raw(content);
        }
    });
    draws_as("drawn", &is, &builder.finish());

    // One font of each face, with the glyphs shown and no other.
    let editor = is.editor();
    let named = fonts(&editor, 0);
    let added = named.iter().filter(|(name, _)| name != b"F0");
    let holds: Vec<_> = added.map(|(_, font)| embedded(&editor, *font)).collect();
    assert_eq!(holds, ids);
    assert_eq!(made.applied.written.len(), 4, "{:?}", made.applied.written);
}

/// **A value in another face stands as one in the run's own would**: from where it
/// is held to on, each glyph after the last by what the shaper has it advance and
/// the spacing in force, which nothing takes a mark or a joined letter apart by;
/// scaled and turned as the run is. What comes after it stays where it stood.
#[test]
fn a_value_in_another_face_is_spaced_as_its_run_is() {
    use PlaceholderAlign::{Center, Left, Right};
    const WIDE: &str = "{wide value}";
    /// A value and the face it is in, and which of its glyphs, drawn from the left,
    /// the spacing between letters follows, and that of a word.
    type Case = (
        &'static [u8],
        &'static str,
        &'static [bool],
        &'static [bool],
    );
    let faces = [metrics(SERIF), metrics(&ARABIC)];
    let cases: [Case; 4] = [
        (SERIF, GREEK, &[true; 5], &[false; 5]),
        (SERIF, "\u{3B1} \u{3B2}", &[true; 3], &[false, true, false]),
        // Meem, which the alef before it does not join, and that alef, a lam and a
        // seen.
        (
            &ARABIC,
            "\u{633}\u{644}\u{627}\u{645}",
            &[true, false, false, false],
            &[false; 4],
        ),
        // Two marks and the letter they stand on.
        (&ARABIC, "\u{628}\u{651}\u{64E}", &[false; 3], &[false; 3]),
    ];
    for (state, letter, word, scale) in [
        ("", 0.0, 0.0, 1.0),
        ("0.7 Tc 3.1 Tw", 0.7, 3.1, 1.0),
        ("83 Tz -0.4 Tc 4 Ts", -0.4, 0.0, 0.83),
    ] {
        for matrix in [
            [1.0, 0.0, 0.0, 1.0, 60.0, 200.0],
            [0.8, 0.6, -0.6, 0.8, 60.0, 60.0],
            [-1.5, 0.0, 0.0, 1.5, 380.0, 200.0],
        ] {
            let [a, b, c, d, e, f] = matrix;
            let (unit, turned) = (a * a + b * b, a * d - b * c);
            let along = |(x, y): (f64, f64)| ((x - e) * a + (y - f) * b) / unit / scale / 17.0;
            let across = |(x, y): (f64, f64)| ((y - f) * a - (x - e) * b) / turned / 17.0;
            let place = matrix.map(|number| number.to_string()).join(" ");
            let shows = format!("BT /F0 17 Tf {state} {place} Tm (ab{WIDE} on) Tj ( it) Tj ET");
            let bytes = page_of(&[&shows]);
            let was = shown(&open(&bytes), 0);
            let ems = |text: &str| -> f64 {
                let each = text.chars().map(|c| {
                    let word = if c == ' ' { word } else { 0.0 };
                    width(&SANS, c) + (letter + word) / 17.0
                });
                each.sum()
            };
            for (face, value, letters, words) in cases {
                let spacing = |at: usize| {
                    let given = |by: &[bool], spacing| if by[at] { spacing } else { 0.0 };
                    (given(letters, letter) + given(words, word)) / 17.0
                };
                let (glyphs, wide) = laid(face, value, 17.0, spacing);
                let left = ems(WIDE) - letter / 17.0 - wide;
                for (align, before) in [(Left, 0.0), (Center, 0.5), (Right, 1.0)] {
                    let label = format!("{state:?} {matrix:?}, {value:?} {align:?}");
                    let placeholder = Placeholder::new(WIDE, value).aligned(align);
                    let (is, _) = replaced(&label, &bytes, &[placeholder], &faces);
                    assert!(tight(&text(&is, 0)).contains(&tight(value)), "{label}");
                    let is = shown(&is, 0);
                    let set = &is[2..2 + glyphs.len()];
                    let begins = ems("ab") + before * left;
                    for (is, (_, says, x, rise)) in set.iter().zip(&glyphs) {
                        assert_eq!(&is.text, says, "{label}");
                        // A box begins 0.2 of an em below the baseline.
                        let raised = across(was[0].at) + 0.2;
                        let stands = (along(is.at), across(is.at) + 0.2 - raised);
                        let off = [stands.0 - begins - x, stands.1 - rise];
                        let near = off.iter().all(|off| off.abs() < 2e-6);
                        assert!(near, "{label}: {says:?} {stands:?}, off by {off:?}");
                    }
                    let rest = [&is[..2], &is[2 + glyphs.len()..]].concat();
                    let after = 2 + WIDE.len();
                    still(&label, &rest, &[&was[..2], &was[after..]].concat());
                }
            }
        }
    }
}

/// **One font is made of a face, however many runs show it**: on the page and in a
/// form, whose resources name the same object; and a face as heavy as the run comes
/// before one that is not.
#[test]
fn a_face_makes_one_font() {
    let mut builder = builder();
    assert!(builder.add_form(
        b"Fm0",
        &FormXObject {
            bbox: [0.0, 0.0, 300.0, 40.0],
            matrix: None,
            group: None,
            content: b"BT /F0 12 Tf 5 10 Td (By {by}) Tj ET",
        }
    ));
    builder.add_page(400.0, 400.0, |page| {
        page.raw(b"BT /F0 12 Tf 20 300 Td (A {one} and {two}) Tj ET\n");
        page.raw(b"BT /F1 12 Tf 20 200 Td (A {bold} one) Tj ET\n");
        assert!(page.form(b"Fm0"));
    });
    let bytes = builder.finish();
    let values = [
        Placeholder::new("{one}", "\u{3B1}, b, \u{3B2}"),
        Placeholder::new("{two}", "\u{3B2} \u{3B3}"),
        Placeholder::new("{by}", "\u{3B4}"),
        Placeholder::new("{bold}", "\u{3B5}"),
    ];
    let faces = [metrics(SERIF), metrics(SERIF_BOLD)];
    let (is, made) = replaced("one font", &bytes, &values, &faces);
    let in_form = FaceWarning::Fallback {
        object: ObjectId::from(2).child(0),
        text: "\u{3B4}".into(),
        face: "LiberationSerif".into(),
    };
    let warnings = [
        shown_in(0, "\u{3B1}", "LiberationSerif"),
        shown_in(0, "\u{3B2}", "LiberationSerif"),
        shown_in(0, "\u{3B2} \u{3B3}", "LiberationSerif"),
        shown_in(1, "\u{3B5}", "LiberationSerif-Bold"),
        in_form,
    ];
    assert_eq!(made.warnings, warnings);
    let reads = tight(&text(&is, 0));
    for says in [
        "A\u{3B1},b,\u{3B2}and\u{3B2}\u{3B3}",
        "A\u{3B5}one",
        "By\u{3B4}",
    ] {
        assert!(reads.contains(says), "{says}: {reads}");
    }

    let editor = is.editor();
    let added = |fonts: Vec<(Vec<u8>, ObjRef)>| -> Vec<ObjRef> {
        let own: [&[u8]; 3] = [b"F0", b"F1", b"C0"];
        let added = fonts
            .into_iter()
            .filter(|(name, _)| !own.contains(&&**name));
        added.map(|(_, font)| font).collect()
    };
    let on_page = added(fonts(&editor, 0));
    let glyphs = |face: &[u8], text: &str| {
        let sfnt = Sfnt::parse(face).expect("the face reads");
        let ids = text
            .chars()
            .map(|c| sfnt.glyph_for_char(c).expect("a glyph"));
        Some(cut(face, ids))
    };
    let holds: Vec<_> = on_page
        .iter()
        .map(|font| embedded(&editor, *font))
        .collect();
    let greek = glyphs(SERIF, "\u{3B1}\u{3B2}\u{3B3}\u{3B4}");
    assert_eq!(holds, [greek, glyphs(SERIF_BOLD, "\u{3B5}")]);
    let page = editor.page_ref(0).expect("the page");
    let resources = editor.page_resources(page).expect("its resources");
    let forms = editor.resolve_key(&resources, editor.intern(b"XObject"));
    let form = forms
        .as_dict()
        .and_then(|forms| forms.get(editor.intern(b"Fm0")).cloned());
    let form = editor.resolve(&form.expect("the form"));
    let form = &form.as_stream().expect("a stream").dict;
    let resources = editor.resolve_key(form, editor.intern(b"Resources"));
    let in_form = added(fonts_of(
        &editor,
        resources.as_dict().expect("its resources"),
    ));
    assert_eq!(in_form, on_page[..1]);
}

/// **A value goes down a column in the face that draws it** (9.7.4.3): each glyph
/// in the middle of the column, and the next as far down as its face has it, the rest
/// of the column where it stood. A character no face draws is refused there, since a font
/// of names writes along a line alone.
#[test]
fn a_value_goes_down_a_column_in_another_face() {
    // Letters of a face with no vertical metrics of its own.
    let kana = Face::covering("Kana", "\u{3042}\u{3044}\u{3046}", 1000).truetype();
    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        assert!(page.glyphs(b"C0", 20.0, 200.0, 360.0, &in_glyphs("ab{x}cd")));
    });
    let bytes = down(&builder.finish());
    let was = shown(&open(&bytes), 0);
    let faces = [metrics(&kana)];
    let values = [Placeholder::new("{x}", "\u{3044}a\u{3042}\u{3046}")];
    let (is, made) = replaced("down", &bytes, &values, &faces);
    let warnings = [
        shown_in(0, "\u{3044}", "Kana"),
        shown_in(0, "\u{3042}\u{3046}", "Kana"),
    ];
    assert_eq!(made.warnings, warnings);
    assert_eq!(tight(&text(&is, 0)), "ab\u{3044}a\u{3042}\u{3046}cd");
    let is = shown(&is, 0);
    let rest = |of: &[Shown], until: usize| stand(&[&of[..2], &of[until..]].concat());
    assert_eq!(rest(&is, 6), rest(&was, 5));
    let sfnt = Sfnt::parse(&kana).expect("the face reads");
    let mut columns = Shaper::new(&sfnt).column_metrics();
    let down = f64::from(columns.of(1).advance) / 1000.0;
    // Each a letter an em wide, but for one of the run's own.
    let glyphs = [
        (200.0, down),
        (was[0].at.0, 1.0),
        (200.0, down),
        (200.0, down),
    ];
    let mut at = was[2].at.1;
    for (glyph, (middle, down)) in is[2..6].iter().zip(glyphs) {
        let near = (glyph.at.0 - middle).abs() < 1e-4 && (glyph.at.1 - at).abs() < 1e-4;
        assert!(near, "{glyph:?} is not at {middle}, {at}");
        at -= down * 20.0;
    }

    let nothing = Placeholder::new("{x}", "a\u{10FFFD}");
    let mut editor = open(&bytes).editor();
    let page = read(&editor, 0);
    let refused = page_objects::replace_placeholders(&mut editor, &page, &[nothing], &faces);
    let Err(EditError::NoCode { character, .. }) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(character, '\u{10FFFD}');
    assert!(!editor.is_dirty());
}

/// A value is as large as the letters beside it in a font whose procedures draw them
/// at some other size than it is selected at, and its own stand as far apart as its face
/// has them: here ten units high at a size of 1, and as a face has them at the size it is
/// shown at.
#[test]
fn a_value_is_as_large_as_letters_drawn_by_procedures() {
    // Their widths are a sans serif's.
    let widths = |times: f64| {
        let widths = (32..=125).map(|c| width(&SANS, char::from(c)) * times);
        widths
            .map(|width| format!("{width:.3} "))
            .collect::<String>()
    };
    let procedures: String = (32..=125).map(|c| format!("/g{c} 11 0 R ")).collect();
    let names: String = (32..=125).map(|c| format!("/g{c} ")).collect();
    let says = "begincmap 1 begincodespacerange <00> <ff> endcodespacerange \
        1 beginbfrange <20> <7d> <0020> endbfrange endcmap";
    // Pairs that are kerned.
    let kerned = "\u{3A4}\u{3B1}\u{3A4}\u{3BF}\u{391}\u{3A5}";
    for (matrix, wide, size, value) in [
        ("0.1 0 0 0.1 0 0", 100.0, 1, GREEK),
        ("0.1 0 0 0.1 0 0", 100.0, 1, kerned),
        ("0.01 0 0 0.01 0 0", 100.0, 10, GREEK),
        ("0.01 0 0 0.01 0 0", 100.0, 10, kerned),
    ] {
        let font = format!(
            "/Subtype /Type3 /FontBBox [0 0 100 100] /FontMatrix [{matrix}] \
             /CharProcs << {procedures} >> /Encoding << /Differences [32 {names}] >> \
             /FirstChar 32 /LastChar 125 /Widths [{}] /ToUnicode 12 0 R",
            widths(wide)
        );
        let shows = format!("/T0 {size} Tf 0 Tc (A {{x}} b) Tj");
        let streams = ["500 0 d0 0 0 40 70 re f", says];
        let bytes = page_in(&font, &streams, &shows);
        let values = [Placeholder::new("{x}", value)];
        let label = format!("{value} at {size}");
        let mut editor = open(&bytes).editor();
        let page = read(&editor, 0);
        let faces = [metrics(WHOLE)];
        let made = page_objects::replace_placeholders(&mut editor, &page, &values, &faces);
        assert_eq!(made.expect("it is replaced").count(0), 1, "{label}");
        let is = open(&editor.save(&WriteOptions::default()));
        content_grammar_support::holds(&label, &is, 0);
        assert_eq!(tight(&text(&is, 0)), format!("A{value}b"), "{label}");
        let is = shown(&is, 0);
        let (glyphs, _) = laid(WHOLE, value, 10.0, |_| 0.0);
        let begins = 60.0 + (width(&SANS, 'A') + width(&SANS, ' ')) * 10.0;
        for (is, (_, says, x, _)) in is[2..].iter().zip(&glyphs) {
            assert_eq!(&is.text, says, "{label}");
            // Beside the sum of widths a font states to a thousandth.
            let off = is.at.0 - begins - x * 10.0;
            assert!(off.abs() < 1e-1, "{label}: {is:?} is off by {off}");
            let high = is.at.1 - 300.0;
            assert!(
                (high + 2.0).abs() < 1e-1,
                "{label}: {is:?} begins {high} up"
            );
        }
    }
}

/// Every script reads back as it was typed from the glyphs a face shapes it to:
/// ones of several characters, ones drawn before the letter they are read after,
/// marks, and a line of two directions.
#[test]
fn every_script_reads_back() {
    macro_rules! noto {
        ($name:literal) => {
            include_bytes!(concat!(
                "../../tinker-pdf-font-fallback-scripts/data/noto/NotoSans",
                $name,
                "-Regular.woff2"
            ))
        };
    }
    let cases: [(&[u8], &str); 8] = [
        // A conjunct, a vowel sign drawn first and one drawn above.
        (
            noto!("Devanagari"),
            "\u{915}\u{94D}\u{937}\u{924}\u{94D}\u{930}\u{93F}\u{92F}\u{947}",
        ),
        // A vowel sign of two parts, either side of its letter.
        (noto!("Tamil"), "\u{B95}\u{BCA}\u{B9F}\u{BC1}"),
        (noto!("Thai"), "\u{E19}\u{E49}\u{E33}\u{E43}\u{E2A}"),
        (noto!("Khmer"), "\u{1781}\u{17D2}\u{1798}\u{17C2}\u{179A}"),
        (
            noto!("Hebrew"),
            "\u{5E9}\u{5C1}\u{5B8}\u{5DC}\u{5D5}\u{5B9}\u{5DD}",
        ),
        (
            noto!("Arabic"),
            "\u{645}\u{62D}\u{645}\u{651}\u{64E}\u{62F}",
        ),
        (noto!("Hebrew"), "\u{5DB}\u{5DF} ab 42 (\u{5DC}\u{5D0})"),
        (noto!("Georgian"), "\u{10D0}\u{10D1}-c"),
    ];
    let bytes = page_of(&["BT /F0 12 Tf 60 300 Td ({the place of a value}) Tj ET"]);
    for (face, value) in cases {
        let values = [Placeholder::new("{the place of a value}", value)];
        let (is, made) = replaced(value, &bytes, &values, &[metrics(face)]);
        assert_eq!(made.count(0), 1, "{value}");
        let told = made
            .warnings
            .iter()
            .all(|told| matches!(told, FaceWarning::Fallback { .. }));
        assert!(told, "{value}: {:?}", made.warnings);
        assert_eq!(text(&is, 0).trim(), value);
    }
}

/// **A face whose licence keeps it out of a document is passed over**, and one whose
/// licence keeps it whole goes in whole (9.9.1): the next that has the character
/// draws it.
#[test]
fn a_face_goes_in_as_its_licence_has_it() {
    let bytes = page_of(&["BT /F0 12 Tf 20 300 Td (A {x}) Tj ET"]);
    let face = |name, bits| {
        let face = Face::covering(name, "\u{3B1}\u{3B2}\u{3B3}", 600);
        metrics(&face.with_fs_type(bits).truetype())
    };
    // Restricted licence embedding, and outlines not to be embedded at all.
    let faces = [
        face("Kept", 0x0002),
        face("Pictures", 0x0200),
        face("Whole", 0x0100),
    ];
    let values = [Placeholder::new("{x}", "\u{3B2}")];
    let holds = |faces: &[FontMetrics]| {
        let (is, made) = replaced("a licence", &bytes, &values, faces);
        let editor = is.editor();
        let (_, added) = *fonts(&editor, 0).last().expect("a font");
        (made.warnings, embedded(&editor, added))
    };
    assert_eq!(
        holds(&faces),
        (vec![shown_in(0, "\u{3B2}", "Whole")], Some(vec![1, 2, 3]))
    );
    let free = [face("Kept", 0x0002), face("Cut", 0x0008)];
    assert_eq!(
        holds(&free),
        (vec![shown_in(0, "\u{3B2}", "Cut")], Some(vec![2]))
    );
}

/// What is not to be seen (9.3.6) needs no face: it reads back by its characters'
/// names, and nothing is told of it. So does what no face draws, however many
/// characters it has and whatever plane they are of; that is told.
#[test]
fn a_font_of_names_says_what_no_face_draws() {
    let unseen = page_of(&["BT 3 Tr /F0 12 Tf 20 300 Td (A {x} b) Tj ET"]);
    let values = [Placeholder::new("{x}", GREEK)];
    let (is, made) = replaced("unseen", &unseen, &values, &[metrics(WHOLE)]);
    assert_eq!(made.warnings, []);
    assert_eq!(tight(&text(&is, 0)), format!("A{GREEK}b"));
    let editor = is.editor();
    let (_, added) = *fonts(&editor, 0).last().expect("a font");
    assert_eq!(embedded(&editor, added), None);

    // More of them than a font has codes, in a plane of private use.
    let many: String = (0..500)
        .filter_map(|n| char::from_u32(0x10_F000 + n))
        .collect();
    let seen = page_of(&["BT /F0 1 Tf 20 300 Td (A {x} b) Tj ET"]);
    let values = [Placeholder::new("{x}", &*many)];
    let (is, made) = replaced("seen", &seen, &values, &[metrics(WHOLE)]);
    assert_eq!(made.warnings, [not_drawn(0, &many)]);
    assert_eq!(tight(&text(&is, 0)), format!("A{many}b"));
    assert_eq!(made.applied.written.len(), 5, "{:?}", made.applied.written);
}

/// **White space asks no face for a glyph**: what the run's font has no code for is
/// its space, as far on as the character is wide, and in a font without a space it is a
/// standard font's, which draws nothing. Down a column, where no such font goes, it is a
/// step to what comes next. Between two words of another face it is a space of that.
#[test]
fn white_space_asks_no_face_for_a_glyph() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(400.0, 100.0, |page| {
        page.text(b"F1", 20.0, 20.0, 60.0, "Sum: {the whole of the sum} net");
    });
    let bytes = builder.finish();
    let faces = [metrics(SERIF)];
    let value = "1\u{2009}000\u{A0}kg\u{3000}\u{3B1}\u{2009}\u{3B2} \u{3B3}";
    let values = [Placeholder::new("{the whole of the sum}", value)];
    let (is, made) = replaced("spaces of several widths", &bytes, &values, &faces);
    let greek = "\u{3B1}\u{2009}\u{3B2} \u{3B3}";
    assert_eq!(made.warnings, [shown_in(0, greek, "LiberationSerif")]);
    assert_eq!(text(&is, 0), format!("Sum: {value} net\n"));
    // Where each glyph of the value begins, in ems from where the one before it does.
    let glyphs = shown(&is, 0);
    let begun: Vec<f64> = glyphs[5..].iter().map(|glyph| glyph.at.0).collect();
    let digit = 0.556;
    let steps = [digit, 0.2, digit, digit, digit, 0.278, 0.5, digit, 1.0];
    for (at, ems) in steps.into_iter().enumerate() {
        let step = (begun[at + 1] - begun[at]) / 20.0;
        assert!((step - ems).abs() < 1e-9, "{at}: {step} and not {ems}");
    }

    // A face with no space in it.
    let unspaced = Face::covering("Unspaced", "Sayher{}", 600).truetype();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"C0", b"Unspaced", &unspaced));
    builder.add_page(400.0, 100.0, |page| {
        let face = Sfnt::parse(&unspaced).expect("the face reads");
        let line = "Say{}here";
        let glyphs = line.char_indices().map(|(at, c)| Glyph {
            id: face.glyph_for_char(c).expect("a glyph for it"),
            text: &line[at..=at],
        });
        let glyphs: Vec<Glyph<'_>> = glyphs.collect();
        assert!(page.glyphs(b"C0", 20.0, 20.0, 60.0, &glyphs));
    });
    let bytes = builder.finish();
    let values = [Placeholder::new("{}", " a ")];
    let (is, made) = replaced("no space to show", &bytes, &values, &faces);
    assert_eq!(made.warnings, []);
    assert_eq!(text(&is, 0), "Say a here\n");
    let glyphs = shown(&is, 0);
    let own = |glyph: &Shown| glyph.font == b"C0" && glyph.text != " ";
    assert_eq!(glyphs.iter().filter(|glyph| !own(glyph)).count(), 2);
    // As wide as Helvetica's.
    let gap = (glyphs[4].at.0 - glyphs[2].to.0) / 20.0;
    assert!((gap - 0.278).abs() < 1e-9, "{gap}");

    let (is, made) = replaced("no space in a column", &down(&bytes), &values, &faces);
    assert_eq!(made.warnings, []);
    let glyphs = shown(&is, 0);
    let says: String = glyphs.iter().map(|glyph| &*glyph.text).collect();
    assert_eq!(says, "Sayahere");
    let gap = (glyphs[2].to.1 - glyphs[3].at.1) / 20.0;
    assert!((gap - 0.25).abs() < 1e-9, "{gap}");
}
