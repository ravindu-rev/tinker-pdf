//! Milestone 7 of `docs/design/shaping.md`: shaped runs into a document.
//!
//! Its exit criterion is a round trip — *"Arabic string built into a PDF, text
//! extraction returns the original string"* — and the reason that is the right
//! criterion rather than a picture is that it is the one property shaping can
//! silently destroy. After `GSUB` has run there is nothing left of the text but
//! the cluster on each glyph, and a producer that gets the clusters wrong
//! writes a document that **draws correctly and extracts wrongly**: the page
//! looks right, the words are unsearchable, and a screen reader reads
//! something else.
//!
//! # The faces are synthesised, and one of them ligates
//!
//! `epub_support::typeface` builds a face with a real `cmap`, `hmtx` and
//! `glyf` from a string of the characters it covers, and — since milestone 7 —
//! an optional `GSUB` with one ligature. That last one is what makes the round
//! trip say something: without a ligature every glyph stands for one character
//! and the mapping is the identity, which is a test that would pass with the
//! cluster logic deleted.

mod epub_support;

use epub_support::typeface::{Aat, Face, Ligature, VariableKern};
use tinker_pdf::shaping::{at_instance, place, write_run, Run};
use tinker_pdf::{FontCoordinate, FontInstance, TextOptions};
use tinker_pdf_cos::build::DocumentBuilder;
use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_shape::{Plans, Shaper};

mod written_support;
use written_support::authored;

/// `سلام` — four Arabic letters, of which the middle two are the lam-alef
/// pair every Arabic face joins.
const SALAM: &str = "\u{633}\u{644}\u{627}\u{645}";

/// A face covering that word, with lam and alef joined into one glyph under
/// `rlig`/`arab` — which is what a real Arabic face does to lam-alef and is
/// the one required ligature of the script.
fn arabic_face() -> Face {
    Face::new("Fixture Arabic", SALAM).with_ligature(Ligature {
        first: '\u{644}',
        second: '\u{627}',
        script: *b"arab",
        feature: *b"rlig",
    })
}

/// One page, one run, shaped and written.
fn document(face: &Face, text: &str, direction: BaseDirection) -> Vec<u8> {
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(
        builder.add_cid_font(b"C0", b"Fixture", &program),
        "the fixture face registers as a composite font"
    );
    let sfnt = Sfnt::parse(&program).expect("the fixture face is a valid sfnt");
    let mut content = Vec::new();
    assert!(
        write_run(
            &mut builder,
            &mut content,
            &Run {
                font: b"C0",
                shaper: Shaper::new(&sfnt),
                size: 12.0,
                matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 40.0],
                text,
                direction,
                colour: None,
            },
        ),
        "the run was written"
    );
    builder.add_page(200.0, 80.0, |page| {
        page.raw(&content);
    });
    builder.finish()
}

/// P-26.4: the runs one document build writes in one face share the face's
/// plans. Five runs through shapers made with one `Plans` write the bytes
/// five runs with none write, and a second build of the same runs builds no
/// plan or index the first did not.
#[test]
fn runs_written_in_one_face_share_its_plans() {
    let face = arabic_face();
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("the fixture face is a valid sfnt");
    let write = |shaper: Shaper<'_>| -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Fixture", &program));
        let mut content = Vec::new();
        for line in 0..5u8 {
            assert!(
                write_run(
                    &mut builder,
                    &mut content,
                    &Run {
                        font: b"C0",
                        shaper,
                        size: 12.0,
                        matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 20.0 + 14.0 * f64::from(line)],
                        text: SALAM,
                        direction: BaseDirection::RightToLeft,
                        colour: None,
                    },
                ),
                "run {line} was written"
            );
        }
        content
    };
    let plans = Plans::new();
    let plain = write(Shaper::new(&sfnt));
    assert_eq!(
        write(Shaper::new(&sfnt).with_plans(&plans)),
        plain,
        "a kept Plans changed what was written"
    );
    let built = (plans.plans_built(), plans.indexes_built());
    assert!(
        built.0 > 0 && built.1 > 0,
        "the face's rlig was planned and indexed"
    );
    assert_eq!(write(Shaper::new(&sfnt).with_plans(&plans)), plain);
    assert_eq!(
        (plans.plans_built(), plans.indexes_built()),
        built,
        "a second build in the same face built again"
    );
}

/// **A character drawn by several glyphs reads as typed whatever their numbers**
/// (FT-02.10): a Tamil vowel sign of two parts, one either side of its letter, in a
/// face of so few glyphs that the code of the part `/ToUnicode` has no text for is
/// that of a character of one byte.
#[test]
fn a_glyph_of_nothing_with_a_low_number_reads_as_nothing() {
    let typed = "\u{B95}\u{BCA}\u{B95}";
    // Glyphs for the letters that come before its parts, so that the codes of these
    // are of a character a font may show.
    let letters: String = ('A'..='z')
        .chain(['\u{B95}', '\u{BC6}', '\u{BBE}'])
        .collect();
    for covers in ["\u{B95}\u{BC6}\u{BBE}", &*letters] {
        let bytes = document(&Face::new("Few", covers), typed, BaseDirection::LeftToRight);
        let document = authored("a vowel sign of two parts", bytes);
        let page = document.page(0).expect("a page");
        assert_eq!(page.text().plain_text().trim(), typed, "{covers}");
    }
}

/// The criterion, in one assertion.
#[test]
fn an_arabic_string_built_through_the_builder_extracts_back_to_itself() {
    let bytes = document(&arabic_face(), SALAM, BaseDirection::RightToLeft);
    let document = authored("an Arabic run", bytes);
    let page = document.page(0).expect("a page");
    let text = page.text().plain_text();
    assert!(
        text.contains(SALAM),
        "the run did not extract back to the string it was built from: {text:?}"
    );
}

/// And the ligature is really there, so the assertion above is not the
/// identity mapping passing itself off as a round trip.
#[test]
fn the_ligature_that_makes_the_round_trip_mean_something() {
    let face = arabic_face();
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    let shaper = Shaper::new(&sfnt);
    let (_, runs) = shaper.shape_text(SALAM, BaseDirection::RightToLeft);
    let glyphs: Vec<_> = runs.iter().flat_map(|run| run.glyphs()).copied().collect();
    assert_eq!(
        glyphs.len(),
        3,
        "four characters should have shaped to three glyphs: {glyphs:?}"
    );
    assert_eq!(
        glyphs[1].glyph,
        face.ligature_glyph()
            .expect("the face has a ligature glyph"),
        "lam and alef did not join: {glyphs:?}"
    );

    // The ligature's cluster is the first byte of the two characters it
    // replaced, and `place` therefore hands it both of them.
    let placed: Vec<_> = runs
        .iter()
        .flat_map(|run| place(SALAM, run, 12.0))
        .collect();
    assert_eq!(placed.len(), 3);
    assert_eq!(placed[0].text, "\u{633}", "seen stands for itself");
    assert_eq!(
        placed[1].text, "\u{644}\u{627}",
        "the ligature stands for both characters it replaced"
    );
    assert_eq!(placed[2].text, "\u{645}", "meem stands for itself");
}

/// A decomposition is the other direction, and the rule that has to hold for
/// it is the one that is easy to get wrong: several glyphs share one cluster,
/// and only the **first** may claim the text.
///
/// There is no decomposing fixture face here, so the rule is asserted on the
/// projection directly, with a run this repository's own shaper produced.
#[test]
fn glyphs_that_share_a_cluster_do_not_each_claim_its_text() {
    let face = Face::new("Fixture Plain", "abc");
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    let shaper = Shaper::new(&sfnt);
    let (_, runs) = shaper.shape_text("abc", BaseDirection::LeftToRight);
    let placed: Vec<_> = runs
        .iter()
        .flat_map(|run| place("abc", run, 10.0))
        .collect();
    // No `GSUB` at all, so this is the identity: three glyphs, three clusters,
    // three characters, each claimed once.
    assert_eq!(
        placed.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
        vec!["a", "b", "c"]
    );
    // And the pen advanced by the face's own advance each time: 500 units of
    // a 1000-unit em at ten points is five points.
    assert_eq!(
        placed.iter().map(|p| p.x).collect::<Vec<_>>(),
        vec![0.0, 5.0, 10.0]
    );
    let joined: String = placed.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(
        joined, "abc",
        "the text a run stands for is its own text, once"
    );
}

/// The validate-on-save helper, on the output: the strict validator finds
/// nothing in a document built from a shaped run.
#[test]
fn the_document_a_shaped_run_produced_is_structurally_clean() {
    authored(
        "a document built from a shaped run",
        document(&arabic_face(), SALAM, BaseDirection::RightToLeft),
    );
}

/// FT-08.7: Balinese `KA ULU TALING` — `SHBALI-1/14`'s text — whose pre-base
/// vowel, typed after a whole cluster, is a broken cluster of its own.
const BROKEN: &str = "\u{1B13}\u{1B36}\u{1B3E}";

/// The span an inserted glyph is drawn in: one whose replacement text is
/// empty (ISO 32000-2 14.9.4).
const SILENT: &[u8] = b"/Span <</ActualText ()>> BDC";

/// The content stream `write_run` writes for `text` in `face`.
fn written(face: &Face, text: &str) -> Vec<u8> {
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"C0", b"Fixture", &program));
    let mut content = Vec::new();
    assert!(
        write_run(
            &mut builder,
            &mut content,
            &Run {
                font: b"C0",
                shaper: Shaper::new(&sfnt),
                size: 12.0,
                matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 40.0],
                text,
                direction: BaseDirection::LeftToRight,
                colour: None,
            },
        ),
        "the run was written"
    );
    content
}

/// How many times `needle` occurs in `haystack`.
fn occurrences(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|window| *window == needle)
        .count()
}

/// Where `needle` first occurs in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
        .unwrap_or_else(|| panic!("no {:?}", String::from_utf8_lossy(needle)))
}

/// A broken cluster is drawn on the face's dotted circle and extracts as it
/// was typed: the circle is among the glyphs written, standing for no text,
/// and the vowel it stands under keeps its own, so the page's text is the
/// three characters typed and no U+25CC.
#[test]
fn a_broken_cluster_round_trips_without_its_dotted_circle() {
    let face = Face::new("Fixture Balinese", "\u{1B13}\u{1B36}\u{1B3E}\u{25CC}");
    let circle = face.glyph_of('\u{25CC}').expect("the face maps U+25CC");
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    let (_, runs) = Shaper::new(&sfnt).shape_text(BROKEN, BaseDirection::LeftToRight);
    let placed: Vec<_> = runs
        .iter()
        .flat_map(|run| place(BROKEN, run, 12.0))
        .collect();
    let drawn: Vec<(u16, &str)> = placed
        .iter()
        .map(|glyph| (glyph.id, glyph.text.as_str()))
        .collect();
    assert_eq!(
        drawn.iter().filter(|(id, _)| *id == circle).count(),
        1,
        "the broken cluster was not drawn on one circle: {drawn:?}"
    );
    assert!(
        drawn.contains(&(circle, "")),
        "the circle claimed text of its own: {drawn:?}"
    );
    assert_eq!(
        drawn.iter().map(|(_, text)| *text).collect::<String>(),
        BROKEN,
        "the glyphs do not stand for the text typed, once: {drawn:?}"
    );
    // The circle is drawn inside a span that states nothing, once.
    let content = written(&face, BROKEN);
    assert_eq!(occurrences(&content, SILENT), 1);
    assert_eq!(occurrences(&content, b"EMC"), 1);

    let bytes = document(&face, BROKEN, BaseDirection::LeftToRight);
    let document = authored("a broken Balinese cluster", bytes);
    let text = document.page(0).expect("a page").text().plain_text();
    assert!(
        text.contains(BROKEN),
        "the run did not extract back to the string it was built from: {text:?}"
    );
    assert!(
        !text.contains('\u{25CC}'),
        "the inserted circle reached the extracted text: {text:?}"
    );
}

/// The same text in a face that does not map U+25CC is drawn as it stands:
/// three glyphs, each standing for its own character.
#[test]
fn a_broken_cluster_in_a_face_without_a_dotted_circle_is_drawn_as_typed() {
    let face = Face::new("Fixture Balinese", BROKEN);
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    let (_, runs) = Shaper::new(&sfnt).shape_text(BROKEN, BaseDirection::LeftToRight);
    let placed: Vec<_> = runs
        .iter()
        .flat_map(|run| place(BROKEN, run, 12.0))
        .collect();
    assert_eq!(
        placed
            .iter()
            .map(|glyph| glyph.text.as_str())
            .collect::<Vec<_>>(),
        ["\u{1B13}", "\u{1B36}", "\u{1B3E}"]
    );
    assert!(placed.iter().all(|glyph| !glyph.inserted));
    // No glyph inserted, no span: the run is one text object, as it was.
    let content = written(&face, BROKEN);
    assert_eq!(occurrences(&content, b"BDC"), 0);
    assert_eq!(occurrences(&content, b"BT"), 1);
    let text = authored(
        "a broken Balinese cluster without a circle",
        document(&face, BROKEN, BaseDirection::LeftToRight),
    )
    .page(0)
    .expect("a page")
    .text()
    .plain_text();
    assert!(text.contains(BROKEN), "{text:?}");
}

/// A typed U+25CC maps the circle's glyph to the character in `/ToUnicode`,
/// and a circle the shaper inserts in the same face still reads as nothing:
/// `◌ULU ULU` — a typed circle bearing a vowel sign, a space, and the same
/// vowel sign with no base — extracts as typed, with one U+25CC.
#[test]
fn a_typed_dotted_circle_beside_an_inserted_one_extracts_once() {
    const TYPED: &str = "\u{25CC}\u{1B36} \u{1B36}";
    let face = Face::new("Fixture Balinese", "\u{1B36}\u{25CC} ");
    let circle = face.glyph_of('\u{25CC}').expect("the face maps U+25CC");
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    let (_, runs) = Shaper::new(&sfnt).shape_text(TYPED, BaseDirection::LeftToRight);
    let placed: Vec<_> = runs
        .iter()
        .flat_map(|run| place(TYPED, run, 12.0))
        .collect();
    assert_eq!(
        placed
            .iter()
            .filter(|glyph| glyph.id == circle)
            .map(|glyph| (glyph.text.as_str(), glyph.inserted))
            .collect::<Vec<_>>(),
        [("\u{25CC}", false), ("", true)],
        "one typed circle and one inserted"
    );
    assert_eq!(occurrences(&written(&face, TYPED), SILENT), 1);
    let text = authored(
        "a typed dotted circle beside an inserted one",
        document(&face, TYPED, BaseDirection::LeftToRight),
    )
    .page(0)
    .expect("a page")
    .text()
    .plain_text();
    assert!(text.contains(TYPED), "{text:?}");
    assert_eq!(text.matches('\u{25CC}').count(), 1, "{text:?}");
}

/// FT-08.15: a precomposed Hangul syllable the face has no glyph for, whose
/// conjoining jamo it has every glyph for, is drawn as those jamo — the
/// Unicode Standard's §3.12 worked example, U+D4DB as U+1111 U+1171 U+11B6 —
/// each with the syllable's cluster, so the first stands for the syllable and
/// the page extracts it as typed; a face that covers the syllable keeps it
/// whole.
#[test]
fn a_syllable_the_face_cannot_draw_is_drawn_as_its_jamo() {
    const SYLLABLE: &str = "\u{D4DB}";
    const JAMO: [char; 3] = ['\u{1111}', '\u{1171}', '\u{11B6}'];
    let drawn = |face: &Face| -> Vec<(u16, String)> {
        let program = face.build();
        let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
        let (_, runs) = Shaper::new(&sfnt).shape_text(SYLLABLE, BaseDirection::LeftToRight);
        runs.iter()
            .flat_map(|run| place(SYLLABLE, run, 12.0))
            .map(|glyph| (glyph.id, glyph.text))
            .collect()
    };
    let extracted = |face: &Face, name: &str| -> String {
        authored(name, document(face, SYLLABLE, BaseDirection::LeftToRight))
            .page(0)
            .expect("a page")
            .text()
            .plain_text()
    };

    let jamo = Face::new("Fixture Hangul Jamo", &JAMO.iter().collect::<String>());
    let glyphs: Vec<u16> = JAMO
        .iter()
        .map(|c| jamo.glyph_of(*c).expect("the face maps each jamo"))
        .collect();
    assert_eq!(
        drawn(&jamo),
        [
            (glyphs[0], SYLLABLE.to_string()),
            (glyphs[1], String::new()),
            (glyphs[2], String::new())
        ],
        "the syllable was not drawn as its jamo, the first standing for it"
    );
    let text = extracted(&jamo, "a Hangul syllable drawn as its jamo");
    assert!(text.contains(SYLLABLE), "{text:?}");
    assert!(!JAMO.iter().any(|c| text.contains(*c)), "{text:?}");

    let whole = Face::new(
        "Fixture Hangul",
        &[SYLLABLE.to_string(), JAMO.iter().collect()].concat(),
    );
    let syllable = whole
        .glyph_of('\u{D4DB}')
        .expect("the face maps the syllable");
    assert_eq!(drawn(&whole), [(syllable, SYLLABLE.to_string())]);
    let text = extracted(&whole, "a Hangul syllable drawn whole");
    assert!(text.contains(SYLLABLE), "{text:?}");
}

// ---- a character that reads otherwise (FT-02.10) ------------------------------

/// The span a character whose glyphs read otherwise is drawn inside, opened:
/// its replacement text follows (ISO 32000-2 14.9.4).
const STATED: &[u8] = b"/Span <</ActualText ";

/// The content stream `write_run` writes for `text` in `face`, in the
/// paragraph direction `direction`.
fn written_in(face: &Face, text: &str, direction: BaseDirection) -> Vec<u8> {
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"C0", b"Fixture", &program));
    let mut content = Vec::new();
    assert!(
        write_run(
            &mut builder,
            &mut content,
            &Run {
                font: b"C0",
                shaper: Shaper::new(&sfnt),
                size: 12.0,
                matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 40.0],
                text,
                direction,
                colour: None,
            },
        ),
        "the run was written"
    );
    content
}

/// The first page's text, every line, as `Page::text` reads it.
fn read_back(label: &str, bytes: Vec<u8>) -> String {
    authored(label, bytes)
        .page(0)
        .expect("a page")
        .text()
        .lines()
        .iter()
        .map(|line| line.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

/// **A glyph another character's text claimed first is drawn inside a span
/// stating its own**: a face drawing `b` with `a`'s glyph, as a face drawing
/// several letters from one form does, maps the glyph to `a` in `/ToUnicode`,
/// the first text it is drawn with — so `b`, drawn with it after, would read
/// `a`. It is written inside `/Span <</ActualText (b)>>`, the one span the
/// run holds, inside the line's one text object, and the line reads as
/// typed.
#[test]
fn a_cluster_whose_glyph_another_claims_extracts_as_typed() {
    const TYPED: &str = "a b a";
    let face = Face::new("Fixture Shared", "a ").with_shared('b', 'a');
    assert_eq!(face.glyph_of('b'), face.glyph_of('a'), "one glyph for both");
    let content = written_in(&face, TYPED, BaseDirection::LeftToRight);
    assert_eq!(occurrences(&content, STATED), 1, "one character stated");
    assert_eq!(
        occurrences(&content, b"/Span <</ActualText (b)>> BDC"),
        1,
        "the span states `b`"
    );
    assert_eq!(occurrences(&content, b"EMC"), 1);
    // In the line's one text object, the span inside it.
    assert_eq!(occurrences(&content, b"BT "), 1, "one text object");
    let (bt, bdc, emc, et) = (
        find(&content, b"BT "),
        find(&content, STATED),
        find(&content, b"EMC"),
        find(&content, b"ET\n"),
    );
    assert!(bt < bdc && bdc < emc && emc < et, "the span is inside it");
    let text = read_back(
        "a glyph another character claimed",
        document(&face, TYPED, BaseDirection::LeftToRight),
    );
    assert_eq!(text, TYPED);
    // A face with a glyph of each writes the run as it always did.
    let own = Face::new("Fixture Own", "ab ");
    assert_eq!(
        occurrences(&written_in(&own, TYPED, BaseDirection::LeftToRight), b"BDC"),
        0
    );
}

/// **A joiner the shaper draws no glyph for is stated with its character**:
/// U+200D is default-ignorable and deleted after `GSUB`, so it stands on the
/// glyph of the letter before it, and no glyph is mapped to it in
/// `/ToUnicode`. The letter it follows is written inside a span stating the
/// letter and the joiner; the same letter with none is not, and the line
/// reads as typed.
#[test]
fn a_zero_width_joiner_extracts_as_typed() {
    const TYPED: &str = "a a\u{200D}b";
    let face = Face::new("Fixture Joiner", "ab ");
    let content = written_in(&face, TYPED, BaseDirection::LeftToRight);
    assert_eq!(occurrences(&content, STATED), 1, "one character stated");
    assert_eq!(occurrences(&content, b"EMC"), 1);
    assert_eq!(occurrences(&content, b"BT "), 1, "one text object");
    let text = read_back(
        "a zero width joiner",
        document(&face, TYPED, BaseDirection::LeftToRight),
    );
    assert_eq!(text, TYPED);
}

/// **Marks a right-to-left run draws in another order than typed are stated
/// with their letter**: `שָׁ` — shin, qamats, shin dot — is drawn from its
/// last glyph to its first, so its two marks stand before the letter in the
/// order the other way round, and a reader reads a letter's marks in the
/// order drawn. The letter is written inside a span stating it as typed, and
/// reads so; a letter with one mark, `בָ`, which no order changes, is
/// written as it was, with no span, and reads as typed too.
#[test]
fn marks_drawn_out_of_typed_order_extract_as_typed() {
    const TYPED: &str = "\u{5E9}\u{5B8}\u{5C1}";
    const ONE_MARK: &str = "\u{5D1}\u{5B8}";
    let face = Face::new("Fixture Hebrew", "\u{5E9}\u{5D1}\u{5B8}\u{5C1}");
    let content = written_in(&face, TYPED, BaseDirection::RightToLeft);
    assert_eq!(occurrences(&content, STATED), 1, "the letter stated");
    assert_eq!(occurrences(&content, b"EMC"), 1);
    assert_eq!(occurrences(&content, b"BT "), 1, "one text object");
    let text = read_back(
        "marks drawn out of typed order",
        document(&face, TYPED, BaseDirection::RightToLeft),
    );
    assert_eq!(text, TYPED);
    let content = written_in(&face, ONE_MARK, BaseDirection::RightToLeft);
    assert_eq!(occurrences(&content, b"BDC"), 0, "one mark, in its order");
    let text = read_back(
        "a letter with one mark",
        document(&face, ONE_MARK, BaseDirection::RightToLeft),
    );
    assert_eq!(text, ONE_MARK);
}

// ---- a variable face at an instance (FT-07a.5) --------------------------------

/// A variable face of `A`, `C` and `V`, every glyph 500 units of a
/// 1000-unit em, `A` kerned before `V` by −50 at the default weight and by
/// −50 − 200 at the heaviest: its weight axis runs 100 to 900 about 400.
fn variable_face() -> Face {
    Face::new("Fixture Variable", "ACV").with_variable_kern(VariableKern {
        first: 'A',
        second: 'V',
        script: *b"DFLT",
        feature: *b"kern",
        x_advance: -50,
        delta: -200,
    })
}

/// Every glyph a document's first page draws, as (text, left, right), in
/// the order its content stream draws them.
fn drawn_glyphs(document: &tinker_pdf::Document) -> Vec<(String, f64, f64)> {
    let page = document.page(0).expect("a page");
    let text = page.text_with(&TextOptions {
        content_order: true,
        ..Default::default()
    });
    text.lines()
        .iter()
        .flat_map(|line| line.chars.iter())
        .map(|c| {
            let (left, _, right, _) = c.quad.bounds();
            (c.text.clone(), left, right)
        })
        .collect()
}

/// **A run at an instance is drawn where it was shaped** (FT-07a.5).
///
/// `shaping::at_instance` writes the static instance at a weight of 650 —
/// half the weight axis's way from its default to its heaviest, so
/// coordinates of one half, `0x2000` in 2.14 — and gives its coordinates; a
/// run in it shaped there is kerned by the instance's `GPOS` and `GDEF`, whose
/// variation data the instancer copies unapplied. Worked from the face: the
/// pair kerns by −50 + (−200 × ½) = −150 units there, so at 12 points from
/// x = 20 the pen moves 350/1000 × 12 = 4.2 points past `A`: `V` starts at
/// 24.2 and `C` at 30.2, each glyph's box its own 6 points wide, and the line
/// ends at 36.2 — the width the shaper measured. The
/// same holds of the variable face registered with `add_cid_font_at`, which
/// embeds that instance, shaped at the same coordinates: its advances there
/// are the instance's `hmtx`.
#[test]
fn a_run_at_an_instance_is_drawn_where_it_was_shaped() {
    let program = variable_face().build();
    let instance = FontInstance::User(vec![FontCoordinate::new(*b"wght", 650.0)]);
    let instanced = at_instance(&program, &instance).expect("the face has an instance at 650");
    assert_eq!(instanced.coordinates, vec![0x2000], "half the way to 900");
    assert_ne!(instanced.program, program, "the instance is a static face");
    let expected = [("A", 20.0, 26.0), ("V", 24.2, 30.2), ("C", 30.2, 36.2)];

    for (label, shaped) in [
        ("a run in a static instance", &instanced.program),
        (
            "a run in a variable face registered at its instance",
            &program,
        ),
    ] {
        let mut builder = DocumentBuilder::new();
        let registered = if shaped == &program {
            builder.add_cid_font_at(b"C0", b"Fixture", &program, &instance)
        } else {
            builder.add_cid_font(b"C0", b"Fixture", shaped)
        };
        assert!(registered, "{label}: the face registers");
        let sfnt = Sfnt::parse(shaped).expect("a valid sfnt");
        let shaper = Shaper::new(&sfnt).with_coordinates(&instanced.coordinates);
        let (_, runs) = shaper.shape_text("AVC", BaseDirection::LeftToRight);
        let measured: f64 = runs
            .iter()
            .map(|run| f64::from(run.advance()) * 12.0 / 1000.0)
            .sum();
        assert!(
            (measured - 16.2).abs() < 1e-9,
            "{label}: measured {measured}"
        );
        let mut content = Vec::new();
        assert!(
            write_run(
                &mut builder,
                &mut content,
                &Run {
                    font: b"C0",
                    shaper,
                    size: 12.0,
                    matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 40.0],
                    text: "AVC",
                    direction: BaseDirection::LeftToRight,
                    colour: None,
                },
            ),
            "{label}: the run was written"
        );
        builder.add_page(200.0, 80.0, |page| {
            page.raw(&content);
        });
        let drawn = drawn_glyphs(&authored(label, builder.finish()));
        assert_eq!(drawn.len(), expected.len(), "{label}: {drawn:?}");
        for ((text, left, right), (want, from, to)) in drawn.iter().zip(expected) {
            assert_eq!(text, want, "{label}: {drawn:?}");
            assert!(
                (left - from).abs() < 0.01 && (right - to).abs() < 0.01,
                "{label}: {text:?} is drawn from {left} to {right}, not from {from} to \
                 {to}: the run was not shaped at its instance: {drawn:?}"
            );
        }
        let width = drawn[2].2 - drawn[0].1;
        assert!(
            (width - measured).abs() < 0.01,
            "{label}: the line is drawn {width} wide and was measured {measured}"
        );
    }
}

/// The AAT fixture (FT-07c.16): `A`, `C`, `V`, `f` and `i`, every glyph 500
/// units of a 1000-unit em, shaped through its AAT tables alone — its `morx`
/// forms `f` and `i` into one glyph, its `kerx` draws `A` 200 units nearer
/// `V`, and its `trak`'s normal track adds 60 units to every glyph at 12
/// points and 20 at 24.
fn aat_face() -> Face {
    Face::new("Fixture AAT", "ACVfi").with_aat(Aat {
        ligature: ('f', 'i'),
        kern: ('A', 'V', -200),
        track: vec![(12, 60), (24, 20)],
    })
}

/// **A built AAT run is tracked at its size and extracts as typed**
/// (FT-07c.16).
///
/// `shaping::write_run` shapes the run at the size it draws it at, so the
/// face's `trak` reaches the page. Worked from the face: at 12 points every
/// glyph is 60 units wider, so from x = 20 `A` advances (500 − 200 + 60) ×
/// 12 / 1000 = 4.32 points to `V` at 24.32, and `V` and the `fi` ligature
/// each (500 + 60) × 0.012 = 6.72, putting the ligature at 31.04 and `C` at
/// 37.76; at 24 points the track is 20, so `V` is at 20 + 320 × 0.024 =
/// 27.68, the ligature at 40.16 and `C` at 52.64. The measured run ends where
/// the drawn one does, and the page reads `AVfiC`.
#[test]
fn a_built_aat_run_is_tracked_at_its_size_and_extracts_as_typed() {
    let face = aat_face();
    let program = face.build();
    let ligature = face
        .ligature_glyph()
        .expect("the face has a ligature glyph");
    for (size, expected) in [
        (12.0, [20.0, 24.32, 31.04, 37.76]),
        (24.0, [20.0, 27.68, 40.16, 52.64]),
    ] {
        let label = format!("an AAT run at {size} points");
        let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
        let shaper = Shaper::new(&sfnt);
        let tracked = tinker_pdf::shaping::at_size(shaper, size);
        let (_, runs) = tracked.shape_text("AVfiC", BaseDirection::LeftToRight);
        let glyphs: Vec<u16> = runs
            .iter()
            .flat_map(|run| run.glyphs().iter().map(|glyph| glyph.glyph))
            .collect();
        assert_eq!(
            glyphs.len(),
            4,
            "{label}: f and i are one glyph: {glyphs:?}"
        );
        assert_eq!(glyphs[2], ligature, "{label}: {glyphs:?}");
        let measured: f64 = runs
            .iter()
            .map(|run| f64::from(run.advance()) * size / 1000.0)
            .sum();

        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Fixture", &program));
        let mut content = Vec::new();
        assert!(
            write_run(
                &mut builder,
                &mut content,
                &Run {
                    font: b"C0",
                    shaper,
                    size,
                    matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 40.0],
                    text: "AVfiC",
                    direction: BaseDirection::LeftToRight,
                    colour: None,
                },
            ),
            "{label}: the run was written"
        );
        builder.add_page(200.0, 80.0, |page| {
            page.raw(&content);
        });
        let document = authored(&label, builder.finish());
        let text = document.page(0).expect("a page").text().plain_text();
        assert!(text.contains("AVfiC"), "{label}: read back {text:?}");
        let drawn = drawn_glyphs(&document);
        let left_of = |wanted: &str| {
            drawn
                .iter()
                .find(|(text, _, _)| text.starts_with(wanted))
                .map(|(_, left, _)| *left)
                .unwrap_or_else(|| panic!("{label}: no {wanted:?} in {drawn:?}"))
        };
        for (glyph, at) in ["A", "V", "f", "C"].into_iter().zip(expected) {
            let left = left_of(glyph);
            assert!(
                (left - at).abs() < 0.01,
                "{label}: {glyph:?} is drawn at {left}, not {at}: the run was not \
                 tracked at its size: {drawn:?}"
            );
        }
        let end = expected[3] + (500.0 + if size == 12.0 { 60.0 } else { 20.0 }) * size / 1000.0;
        assert!(
            (20.0 + measured - end).abs() < 0.01,
            "{label}: measured {measured} and drawn to {end}"
        );
    }
}
