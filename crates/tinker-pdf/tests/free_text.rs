//! Free text in every font its `/DA` can ask for (12.5.6.6;
//! `docs/design/annotation-looks.md`, Text): a composite font, one the form's `/DR`
//! lacks, a symbolic one, and a character the font has no code for.
//!
//! Every face is built here, each of its glyphs a box of its own size at the pen, so
//! what a page shows says which glyph stands where. A font a file embeds is one of them,
//! and one it does not is drawn in the face a host lends, at the advances the standard
//! fonts are published with. The boxes are placed by what the test states: the advances
//! above, 12.5.6.6's box and the design's line.

mod embed_support;
mod epub_support;
mod look_support;
mod render_support;
mod type1_support;
mod written_support;

use std::sync::Arc;

use embed_support::Face;
use epub_support::typeface::{Face as Letters, Form, Joining};
use look_support::{
    along, edited, form_file, in_wedge, outside, stream_object, unlooked, Look, Point, ADVANCE,
    FIRST_OBJECT, WHITE,
};
use render_support::{symbol_box, symbol_face, symbol_glyph, to_unicode_body};
use tinker_pdf::{Document, FontMetrics, SimpleFontProvider};
use tinker_pdf_font::{Cff, Sfnt};
use written_support::authored;

/// The page, and the text's box on it, which has no border: the text is two units in.
const SHEET: (f64, f64) = (240.0, 80.0);
const RECT: &str = "/Rect [10 10 230 70] /BS << /W 0 >>";
const SIZE: f64 = 20.0;
const LEFT: f64 = 12.0;
/// 0.85 of the size below the top, and 1.15 of it below that.
const BASELINES: [f64; 2] = [51.0, 28.0];

/// A glyph as it is drawn: how far it takes the line and its box, in thousandths of an
/// em, or no box where it is blank.
type Shown = (f64, Option<[f64; 4]>);

/// A face of `chars`, the first 520 units wide and each after it 20 more, and a space
/// 300 wide with nothing in it.
fn boxes(name: &'static str, chars: &str) -> Face {
    let mut face = Face::covering(name, chars, 0);
    for (at, glyph) in face.glyphs.iter_mut().enumerate() {
        glyph.advance = 520 + 20 * at as u16;
        if glyph.ch == ' ' {
            (glyph.advance, glyph.width, glyph.height) = (300, 0, 0);
        }
    }
    face
}

/// `c` in `face`, taking the line `advance`, or as far as the face says.
fn shown(face: &Face, c: char, advance: Option<f64>) -> Shown {
    let glyph = face.glyphs.iter().find(|glyph| glyph.ch == c);
    let glyph = glyph.unwrap_or_else(|| panic!("{} has {c:?}", face.name));
    let ink =
        (glyph.width > 0).then(|| [0.0, 0.0, f64::from(glyph.width), f64::from(glyph.height)]);
    (advance.unwrap_or(f64::from(glyph.advance)), ink)
}

/// `text` in `face`, at its own advances.
fn line_of(face: &Face, text: &str) -> Vec<Shown> {
    text.chars().map(|c| shown(face, c, None)).collect()
}

/// The face the host lends for a font no file embeds.
fn lent() -> Face {
    boxes(
        "Lent",
        "ab\u{E9}its'\u{141}\u{3B1}\u{3B2}\u{2126}\u{2708}\u{4E2D}",
    )
}

/// A `/W` of `face`'s advances from the CID `first` on, or a `/Widths` of them.
fn widths(face: &Face) -> String {
    let widths: Vec<String> = face
        .glyphs
        .iter()
        .map(|glyph| glyph.advance.to_string())
        .collect();
    widths.join(" ")
}

/// A composite font: the objects of its dictionary, its descendant, its descriptor and
/// its program, and its `/ToUnicode` where it says something.
struct Composite<'a> {
    encoding: &'a str,
    system: &'a str,
    /// The descendant's `/Subtype`, the descriptor's key and the stream's entries.
    kind: [&'a str; 3],
    program: &'a [u8],
    widths: String,
    says: Vec<(u16, char)>,
}

const IDENTITY: &str = "/Registry (Adobe) /Ordering (Identity) /Supplement 0";
const TRUETYPE: [&str; 3] = ["CIDFontType2", "FontFile2", ""];
const CID_KEYED: [&str; 3] = ["CIDFontType0", "FontFile3", "/Subtype /CIDFontType0C"];

impl Composite<'_> {
    fn objects(&self) -> Vec<Vec<u8>> {
        let [subtype, key, entries] = self.kind;
        let to_unicode = if self.says.is_empty() {
            String::new()
        } else {
            format!("/ToUnicode {} 0 R", FIRST_OBJECT + 4)
        };
        let mut objects = vec![
            format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /Boxes /Encoding /{} \
                 /DescendantFonts [{} 0 R] {to_unicode} >>",
                self.encoding,
                FIRST_OBJECT + 1
            )
            .into_bytes(),
            format!(
                "<< /Type /Font /Subtype /{subtype} /BaseFont /Boxes /CIDSystemInfo << {} >> \
                 /FontDescriptor {} 0 R /DW 1000 /W [{}] >>",
                self.system,
                FIRST_OBJECT + 2,
                self.widths
            )
            .into_bytes(),
            descriptor(4, &format!("/{key} {} 0 R", FIRST_OBJECT + 3)),
            stream_object(entries, self.program),
        ];
        if !self.says.is_empty() {
            objects.push(stream_object("", to_unicode_body(&self.says).as_bytes()));
        }
        objects
    }
}

fn descriptor(flags: u32, program: &str) -> Vec<u8> {
    format!(
        "<< /Type /FontDescriptor /FontName /Boxes /Flags {flags} /FontBBox [0 0 1000 1000] \
         /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 {program} >>"
    )
    .into_bytes()
}

/// A simple font over `program`, a stream object: its dictionary, with `entries`, its
/// descriptor and it.
fn simple(subtype: &str, entries: &str, flags: u32, key: &str, program: Vec<u8>) -> Vec<Vec<u8>> {
    vec![
        format!(
            "<< /Type /Font /Subtype /{subtype} /BaseFont /Boxes {entries} \
             /FontDescriptor {} 0 R >>",
            FIRST_OBJECT + 1
        )
        .into_bytes(),
        descriptor(flags, &format!("/{key} {} 0 R", FIRST_OBJECT + 2)),
        program,
    ]
}

/// A free text, and what it is to look like.
struct Case {
    what: &'static str,
    /// The font its `/DA` names.
    font: &'static str,
    /// The objects of the font `/DR` holds as `/F1`, from [`FIRST_OBJECT`] on.
    objects: Vec<Vec<u8>>,
    contents: &'static str,
    /// Each line's text, and its glyphs from the left.
    lines: Vec<(&'static str, Vec<Shown>)>,
}

impl Case {
    fn of(
        what: &'static str,
        objects: Vec<Vec<u8>>,
        contents: &'static str,
        glyphs: Vec<Shown>,
    ) -> Self {
        Self {
            what,
            font: "F1",
            objects,
            contents,
            lines: vec![(contents, glyphs)],
        }
    }

    /// Where its boxes are, each line from [`LEFT`] along its baseline.
    fn boxes(&self) -> Vec<[f64; 4]> {
        let em = SIZE / 1000.0;
        let mut boxes = Vec::new();
        for ((_, line), baseline) in self.lines.iter().zip(BASELINES) {
            let mut pen = LEFT;
            for (advance, ink) in line {
                boxes.extend(ink.map(|[x0, y0, x1, y1]| {
                    [
                        pen + x0 * em,
                        baseline + y0 * em,
                        pen + x1 * em,
                        baseline + y1 * em,
                    ]
                }));
                pen += advance * em;
            }
        }
        boxes
    }
}

/// `contents` as a free text annotation in `/font`, the fonts of the form's `/DR`
/// `fonts` over `objects`; the page is drawn with the host's face where a font has none.
fn written(what: &str, fonts: &str, objects: &[Vec<u8>], font: &str, contents: &str) -> Document {
    let (document, added) = added(what, fonts, objects, font, contents);
    assert!(added, "{what}: the annotation has an appearance");
    document
}

/// [`written`], and whether the annotation was given an appearance.
fn added(
    what: &str,
    fonts: &str,
    objects: &[Vec<u8>],
    font: &str,
    contents: &str,
) -> (Document, bool) {
    let hex: String = contents
        .encode_utf16()
        .map(|unit| format!("{unit:04X}"))
        .collect();
    let mut objects = objects.to_vec();
    objects.push(
        format!(
            "<< /Type /Annot /Subtype /FreeText {RECT} /DA (/{font} {SIZE} Tf 0 g) \
             /Contents <FEFF{hex}> >>"
        )
        .into_bytes(),
    );
    let annotation = FIRST_OBJECT + objects.len() as u32 - 1;
    let mut has_appearance = false;
    let document = edited(what, form_file(SHEET, fonts, "", &objects), |editor| {
        let dict = unlooked(editor, annotation);
        let placed = editor
            .add_annotation(0, dict)
            .expect("the annotation is added");
        has_appearance = editor
            .get(placed)
            .and_then(|object| object.as_dict().cloned())
            .is_some_and(|dict| dict.contains_key(editor.intern(b"AP")));
    });
    let host = SimpleFontProvider::new(lent().truetype()).substituting_symbolic();
    (document.with_fonts(Arc::new(host)), has_appearance)
}

/// What the page's one annotation reads as, a line of it to a line.
fn read(document: &Document) -> String {
    let page = document.page(0).expect("the page");
    let text = page.annotation_text(0).expect("it is drawn").plain_text();
    text.trim_end_matches('\n').to_owned()
}

/// Holds a page to `boxes`: all of each is black, to half a pixel, and all the rest of
/// the page is white.
fn holds(look: &Look, boxes: &[[f64; 4]], what: &str) {
    let edge = 0.75 / Look::SCALE;
    let within = |(x, y): (f64, f64), more: f64| {
        boxes.iter().any(|[x0, y0, x1, y1]| {
            (x0 - more..x1 + more).contains(&x) && (y0 - more..y1 + more).contains(&y)
        })
    };
    for (at, colour) in look.pixels([0.0, 0.0, SHEET.0, SHEET.1]) {
        if within(at, -edge) {
            assert_eq!(colour, [0; 3], "{what}: ink at {at:?}\n{}", look.content);
        } else if !within(at, edge) {
            assert_eq!(colour, WHITE, "{what}: paper at {at:?}\n{}", look.content);
        }
    }
}

/// A font of a registered collection, over a program that says no character: Adobe-Japan1's
/// CID 3284 is this day and its 3722 this root.
fn collected() -> Case {
    let kanji = boxes("Kanji", "\u{65E5}\u{672C}");
    let program = kanji.cid_cff("Adobe", "Japan1", 6, &[3284, 3722]);
    Case::of(
        "a font of a registered collection",
        Composite {
            encoding: "UniJIS-UTF16-H",
            system: "/Registry (Adobe) /Ordering (Japan1) /Supplement 6",
            kind: CID_KEYED,
            program: &program,
            widths: "3284 [520] 3722 [540]".to_owned(),
            says: Vec::new(),
        }
        .objects(),
        "\u{672C}\u{65E5}",
        line_of(&kanji, "\u{672C}\u{65E5}"),
    )
}

/// The fonts a `/DR` holds: one that holds its glyphs behind codes a reader takes
/// apart, and one that has a byte for some of the text and a glyph for the rest.
fn cases() -> Vec<Case> {
    let face = boxes("Boxes", "abc ");
    let program = face.truetype();
    let identity = |says: Vec<(u16, char)>, encoding| Composite {
        encoding,
        system: IDENTITY,
        kind: TRUETYPE,
        program: &program,
        widths: format!("1 [{}]", widths(&face)),
        says,
    };
    let says = vec![(1, 'a'), (2, 'b'), (3, 'c'), (4, ' ')];
    let mut cases = vec![
        // Five words of three letters are 192 units long at this size and six 230.4: the
        // box is 216.
        Case {
            what: "a composite font",
            font: "F1",
            objects: identity(says, "Identity-H").objects(),
            contents: "abc cab bca acb bac cba",
            lines: vec![
                ("abc cab bca acb bac", line_of(&face, "abc cab bca acb bac")),
                ("cba", line_of(&face, "cba")),
            ],
        },
        Case::of(
            "a composite font that says no text",
            identity(Vec::new(), "Identity-H").objects(),
            "cab",
            line_of(&face, "cab"),
        ),
    ];

    // A bare CFF has no characters but those of its /ToUnicode.
    let keyed = face.cid_cff("Adobe", "Identity", 0, &[10, 11, 12, 13]);
    cases.push(Case::of(
        "a CID-keyed CFF",
        Composite {
            encoding: "Identity-H",
            system: IDENTITY,
            kind: CID_KEYED,
            program: &keyed,
            widths: format!("10 [{}]", widths(&face)),
            says: vec![(10, 'a'), (11, 'b'), (12, 'c')],
        }
        .objects(),
        "bca",
        line_of(&face, "bca"),
    ));
    // And one of a registered collection has the collection's, which its predefined CMap
    // says: a build without those is `a_collections_font_is_not_guessed_at`'s.
    if cfg!(feature = "cmap-predefined") {
        cases.push(collected());
    }

    // A simple font has a byte for what its encoding has a name for; what else its
    // program draws is reached by glyph.
    let mixed = boxes("Mixed", "a\u{416}\u{141}");
    let entries = "/Encoding /WinAnsiEncoding /FirstChar 97 /LastChar 97 /Widths [520]";
    cases.push(Case::of(
        "a glyph a TrueType font has no byte for",
        simple(
            "TrueType",
            entries,
            32,
            "FontFile2",
            stream_object("", &mixed.truetype()),
        ),
        "a\u{416}a",
        line_of(&mixed, "a\u{416}a"),
    ));
    // A bare CFF names its glyphs, this one a Cyrillic letter's.
    let named = boxes("Named", "a\u{416}").named('\u{416}', "uni0416");
    cases.push(Case::of(
        "a glyph a CFF font has no byte for",
        simple(
            "Type1",
            entries,
            32,
            "FontFile3",
            stream_object("/Subtype /Type1C", &named.cff()),
        ),
        "a\u{416}a",
        line_of(&named, "a\u{416}a"),
    ));
    let type1 = type1_support::program(
        &[
            (".notdef", type1_support::rect(500, 0, 0, 0, 0)),
            ("a", type1_support::rect(520, 40, 0, 400, 300)),
            ("Lslash", type1_support::rect(640, 60, 100, 500, 500)),
        ],
        &[],
        &[(97, "a")],
    );
    let (letter, stroked) = (
        (520.0, Some([40.0, 0.0, 440.0, 300.0])),
        (640.0, Some([60.0, 100.0, 560.0, 600.0])),
    );
    cases.push(Case::of(
        "a glyph a Type 1 font has no byte for",
        simple(
            "Type1",
            entries,
            32,
            "FontFile",
            type1_support::font_file(&type1),
        ),
        "a\u{141}a",
        vec![letter, stroked, letter],
    ));
    // What the program does not draw is in the standard face nearest to it, which is
    // published with an e acute 556 wide.
    cases.push(Case::of(
        "a glyph an embedded font lacks",
        simple(
            "TrueType",
            entries,
            32,
            "FontFile2",
            stream_object("", &mixed.truetype()),
        ),
        "a\u{E9}a",
        vec![
            shown(&mixed, 'a', None),
            shown(&lent(), '\u{E9}', Some(556.0)),
            shown(&mixed, 'a', None),
        ],
    ));

    // Hebrew reads from the right.
    let hebrew = boxes("Hebrew", "\u{5D0}\u{5D1}");
    cases.push(Case::of(
        "right-to-left letters a simple font has bytes for",
        simple(
            "TrueType",
            "/Encoding << /Type /Encoding /Differences [65 /uni05D0 /uni05D1] >> \
             /FirstChar 65 /LastChar 66 /Widths [520 540]",
            32,
            "FontFile2",
            stream_object("", &hebrew.truetype()),
        ),
        "\u{5D0}\u{5D1}\u{5D1}",
        line_of(&hebrew, "\u{5D1}\u{5D1}\u{5D0}"),
    ));
    // The mark is 540 wide over a letter 520 wide, so it is at the letter's end less half
    // of both.
    let accented = boxes("Accented", "e\u{301}");
    let (letter, (_, mark)) = (
        shown(&accented, 'e', None),
        shown(&accented, '\u{301}', None),
    );
    let mark = mark.map(|[x0, y0, x1, y1]| [x0 - 530.0, y0, x1 - 530.0, y1]);
    cases.push(Case::of(
        "a letter and the mark over it",
        simple(
            "TrueType",
            "/Encoding << /Type /Encoding /Differences [65 /e /uni0301] >> \
             /FirstChar 65 /LastChar 66 /Widths [520 540]",
            32,
            "FontFile2",
            stream_object("", &accented.truetype()),
        ),
        "ee\u{301}e",
        vec![letter, letter, (0.0, mark), letter],
    ));

    // A symbolic font's codes are its glyphs', and what is typed in one is its codes.
    let marks = symbol_face(
        true,
        &[(0x41, symbol_glyph("club")), (0x42, symbol_glyph("heart"))],
    );
    let marked = |name| {
        let ink = symbol_box(symbol_glyph(name)).map(f64::from);
        (900.0, Some(ink))
    };
    cases.push(Case::of(
        "an embedded symbolic font",
        simple(
            "TrueType",
            "/FirstChar 65 /LastChar 66 /Widths [900 900]",
            4,
            "FontFile2",
            stream_object("", &marks),
        ),
        "ABA",
        vec![marked("club"), marked("heart"), marked("club")],
    ));

    // A Type 3 font's glyph space is its own: hundredths of an em here.
    cases.push(Case::of(
        "a Type 3 font",
        vec![
            format!(
                "<< /Type /Font /Subtype /Type3 /FontMatrix [0.01 0 0 0.01 0 0] \
                 /FontBBox [0 0 100 100] /CharProcs << /a {} 0 R /b {} 0 R >> \
                 /Encoding << /Type /Encoding /Differences [97 /a /b] >> \
                 /FirstChar 97 /LastChar 98 /Widths [60 70] /Resources << >> >>",
                FIRST_OBJECT + 1,
                FIRST_OBJECT + 2
            )
            .into_bytes(),
            stream_object("", b"60 0 0 0 40 30 d1 0 0 40 30 re f"),
            stream_object("", b"70 0 0 0 50 60 d1 10 0 40 60 re f"),
        ],
        "ba",
        vec![
            (700.0, Some([100.0, 0.0, 500.0, 600.0])),
            (600.0, Some([0.0, 0.0, 400.0, 300.0])),
        ],
    ));

    // The standard fonts a reader has, at the advances they are published with, by the
    // name the /DA gives one or as what the text needs.
    let published = |text: &str, widths: &[f64]| -> Vec<Shown> {
        let lent = lent();
        text.chars()
            .zip(widths)
            .map(|(c, width)| shown(&lent, c, Some(*width)))
            .collect()
    };
    for (what, font, contents, drawn, widths) in [
        (
            "a font /DR lacks",
            "F9",
            "it's",
            "it's",
            &[222.0, 278.0, 191.0, 500.0][..],
        ),
        (
            "a standard font /DR lacks, by its usual name",
            "TiBI",
            "bits",
            "bits",
            &[500.0, 278.0, 278.0, 389.0],
        ),
        (
            "a letter WinAnsiEncoding lacks",
            "Helv",
            "a\u{141}b",
            "a\u{141}b",
            &[556.0, 556.0, 556.0],
        ),
        (
            "what is typed in Symbol",
            "Symb",
            "ab",
            "\u{3B1}\u{3B2}",
            &[631.0, 549.0],
        ),
    ] {
        cases.push(Case {
            what,
            font,
            objects: Vec::new(),
            contents,
            lines: vec![(contents, published(drawn, widths))],
        });
    }
    cases
}

/// **AN-03.1's exit test.** Free text in each kind of font a `/DA` can name, and with
/// characters that font has no code for, is given an appearance whose glyphs are where
/// the test lays them out, and which reads as it was written.
#[test]
fn free_text_in_every_font_case_draws() {
    for case in cases() {
        let fonts = if case.objects.is_empty() {
            String::new()
        } else {
            format!("/F1 {FIRST_OBJECT} 0 R")
        };
        let what = case.what;
        let document = written(what, &fonts, &case.objects, case.font, case.contents);
        let lines: Vec<&str> = case.lines.iter().map(|(line, _)| *line).collect();
        if read(&document) != lines.join("\n") {
            eprintln!("{}", Look::of(&document).content);
        }
        assert_eq!(read(&document), lines.join("\n"), "{what}");
        holds(&Look::of(&document), &case.boxes(), what);
    }
}

/// Letters that join are drawn joined, in the forms the font's program gives them and at
/// their advances, from the right.
#[test]
fn joined_letters_are_drawn_in_their_forms() {
    let (beh, teh, theh) = ('\u{628}', '\u{62A}', '\u{62B}');
    let face = Letters::new("Joined", "\u{628}\u{62A}\u{62B}")
        .with_advance(900)
        .with_joining(Joining { script: *b"arab" })
        .with_joined_advance(800);
    let objects = Composite {
        encoding: "Identity-H",
        system: IDENTITY,
        kind: TRUETYPE,
        program: &face.build(),
        widths: "1 3 900 4 12 800".to_owned(),
        says: vec![(1, beh), (2, teh), (3, theh)],
    }
    .objects();
    let word = "\u{628}\u{62A}\u{62B}";
    let document = written(
        "joined",
        &format!("/F1 {FIRST_OBJECT} 0 R"),
        &objects,
        "F1",
        word,
    );
    assert_eq!(read(&document), word);

    let look = Look::of(&document);
    let forms = [
        (theh, Form::Final),
        (teh, Form::Medial),
        (beh, Form::Initial),
    ];
    let codes = forms.map(|(c, form)| {
        let glyph = face.form_glyph(c, form).expect("the face has the form");
        format!("<{glyph:04X}>")
    });
    assert!(
        look.content.contains(&codes.concat()),
        "{codes:?} in\n{}",
        look.content
    );
    let glyph = (800.0, Some([0.0, 0.0, 700.0, 700.0]));
    let case = Case::of("joined", Vec::new(), word, vec![glyph; 3]);
    holds(&look, &case.boxes(), "joined");
}

/// A font that writes columns writes the text down one from the top, the middle of each
/// glyph on the column's, which is half a line in from the right, and 1000 units after
/// the last (9.7.4.3's defaults).
#[test]
fn a_vertical_font_writes_a_column() {
    let face = boxes("Column", "abc");
    let objects = Composite {
        encoding: "Identity-V",
        system: IDENTITY,
        kind: TRUETYPE,
        program: &face.truetype(),
        widths: format!("1 [{}]", widths(&face)),
        says: vec![(1, 'a'), (2, 'b'), (3, 'c')],
    }
    .objects();
    let fonts = format!("/F1 {FIRST_OBJECT} 0 R");
    let document = written("a column", &fonts, &objects, "F1", "ba");
    assert_eq!(read(&document), "ba");
    let (middle, top, em) = (228.0 - 11.5, 68.0, SIZE / 1000.0);
    let boxes: Vec<[f64; 4]> = line_of(&face, "ba")
        .iter()
        .enumerate()
        .filter_map(|(at, (advance, ink))| {
            let [_, _, width, height] = (*ink)?;
            let x = middle - advance / 2.0 * em;
            let y = top - (at as f64 * 1000.0 + 880.0) * em;
            Some([x, y, x + width * em, y + height * em])
        })
        .collect();
    holds(&Look::of(&document), &boxes, "a column");
}

/// The program the page's one free text embeds for itself, and the glyph of it that the
/// text's one two-byte code draws: the one of that CID in a CID-keyed program, and in
/// any other the one the code is.
fn embedded(document: &Document, look: &Look) -> Option<(FontMetrics, u16)> {
    let cos = document.cos();
    let programs: Vec<Vec<u8>> = (1..cos.max_object_number() + 1)
        .filter_map(|num| {
            let descriptor = cos.get(tinker_pdf_cos::ObjRef { num, gen: 0 }).ok()?;
            let program = descriptor.as_dict()?;
            let program = [b"FontFile2".as_slice(), b"FontFile3"]
                .into_iter()
                .find_map(|key| program.get_ref(cos.intern(key)))?;
            cos.stream_decoded(program).ok()
        })
        .collect();
    let [_test_face, program] = programs.as_slice() else {
        return None;
    };
    let code = look.content.split('<').find_map(|rest| {
        let (code, _) = rest.split_once('>')?;
        u16::from_str_radix(code, 16)
            .ok()
            .filter(|_| code.len() == 4)
    });
    let code = code.expect("a two-byte code");
    let outlines = Sfnt::parse(program).and_then(|face| face.table(u32::from_be_bytes(*b"CFF ")));
    let keyed = Cff::parse(outlines.unwrap_or(program)).filter(Cff::is_cid);
    let glyph = match keyed {
        Some(cff) => cff
            .gid_for_cid(u32::from(code))
            .expect("the program has the CID"),
        None => code,
    };
    let face = FontMetrics::from_bytes(program.clone()).expect("a font program");
    Some((face, glyph))
}

/// A build without the predefined CMaps does not know what a registered collection's font
/// has for a character, and guesses nothing: the text is in a face the build carries, or
/// has no appearance.
#[cfg(not(feature = "cmap-predefined"))]
#[test]
fn a_collections_font_is_not_guessed_at() {
    let case = collected();
    let fonts = format!("/F1 {FIRST_OBJECT} 0 R");
    let (document, has_appearance) =
        added(case.what, &fonts, &case.objects, case.font, case.contents);
    assert_eq!(has_appearance, cfg!(feature = "cjk-fonts"), "{}", case.what);
    if has_appearance {
        assert_eq!(read(&document), case.contents);
    }
}

/// A character no text font has is drawn in Symbol, in ZapfDingbats or in a font of a
/// registered collection, which a file does not embed; and in a build that carries a
/// face with it, in that one, embedded.
#[test]
fn what_no_text_font_has_is_in_a_symbol_a_dingbat_or_a_regions_font() {
    let em = SIZE / 1000.0;
    let (text, regions) = (cfg!(feature = "bundled-fonts"), cfg!(feature = "cjk-fonts"));
    // The character, the one a reader looks for in the face it has for the font the
    // default build names, its advance in that font, and whether this build carries a
    // face that is sure to have it. Symbol's Omega is the ohm sign in the glyph list.
    let mut characters = vec![
        ('\u{3A9}', '\u{2126}', 768.0, text),
        ('\u{2708}', '\u{2708}', 791.0, false),
    ];
    // A collection's font is written through a predefined CMap: a build with neither
    // those nor a face is `what_nothing_draws_has_no_appearance`'s.
    if regions || cfg!(feature = "cmap-predefined") {
        characters.push(('\u{4E2D}', '\u{4E2D}', 1000.0, regions));
    }
    for (c, looked_for, advance, carried) in characters {
        let contents = format!("a{c}a");
        let what = contents.as_str();
        let document = written(what, "", &[], "Helv", what);
        assert_eq!(read(&document), what);
        let look = Look::of(&document);
        let own = embedded(&document, &look);
        if carried {
            assert!(own.is_some(), "{what}: this build has a face to embed");
        } else if cfg!(not(any(
            feature = "bundled-fonts",
            feature = "fallback-fonts"
        ))) {
            assert!(own.is_none(), "{what}: this build has no face to embed");
        }

        let (advance, ink) = match own {
            Some((face, glyph)) => {
                let ink = face.glyph_box_at(glyph, SIZE).expect("its glyph");
                let advance = face.advance_at(glyph, SIZE).expect("its advance");
                (advance, [ink.x0, ink.y0, ink.x1, ink.y1])
            }
            None => {
                let (_, ink) = shown(&lent(), looked_for, None);
                (advance * em, ink.expect("a box").map(|v| v * em))
            }
        };
        // The letters beside it are where it leaves them.
        let (_, letter) = shown(&lent(), 'a', None);
        let [_, _, width, height] = letter.expect("a box").map(|v| v * em);
        let from = LEFT + 556.0 * em;
        let to = from + advance;
        for x in [LEFT, to] {
            let drawn = look
                .drawn_in([x - 0.1, 20.0, x + width + 0.1, 80.0], WHITE)
                .expect("the letter");
            let want = [x, BASELINES[0], x + width, BASELINES[0] + height];
            assert!(
                drawn.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.3),
                "{what}: {drawn:?} for {want:?}"
            );
        }
        let want = [
            from + ink[0],
            BASELINES[0] + ink[1],
            from + ink[2],
            BASELINES[0] + ink[3],
        ];
        let drawn = look
            .drawn_in([LEFT + width + 0.3, 20.0, to - 0.3, 80.0], WHITE)
            .expect("it is drawn");
        assert!(
            drawn.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.4),
            "{what}: {drawn:?} for {want:?}"
        );
    }
}

/// What no font at hand draws leaves the annotation with no appearance, rather than one
/// that shows something else: a letter of an alphabet the standard fonts do not have,
/// in a build that carries no face with it; letters that join where nothing has a
/// program to join them with; and an ideograph in a build with neither a face that has it
/// nor the predefined CMaps, which a registered collection's font is written through.
#[test]
fn what_nothing_draws_has_no_appearance() {
    let scripts = cfg!(feature = "fallback-scripts");
    let ideographs = cfg!(any(feature = "cjk-fonts", feature = "cmap-predefined"));
    for (contents, drawn) in [
        ("\u{416}", cfg!(feature = "bundled-fonts") || scripts),
        ("\u{628}\u{62A}", scripts),
        ("a\u{E000}", false),
        ("a\u{4E2D}a", ideographs),
    ] {
        let (document, has_appearance) = added(contents, "", &[], "Helv", contents);
        assert_eq!(has_appearance, drawn, "{contents:?}");
        if drawn {
            assert_eq!(read(&document), contents);
        }
    }
}

/// The file this test builds is one it may be held to.
#[test]
fn the_files_the_cases_edit_are_sound() {
    for case in cases() {
        let fonts = if case.objects.is_empty() {
            String::new()
        } else {
            format!("/F1 {FIRST_OBJECT} 0 R")
        };
        authored(case.what, &form_file(SHEET, &fonts, "", &case.objects)[..]);
    }
}

/// A free text of `A`s in the tests' face, and what 12.5.6.6 and the design make of it:
/// its box is `/Rect` less `/RD`, [`Note::BOX`].
#[derive(Clone)]
struct Note {
    /// `/IT`.
    intent: &'static str,
    /// The entries of its border, and the width they give it.
    border: (&'static str, f64),
    /// `/C`.
    ground: Option<[f64; 3]>,
    /// `/Contents`, and how many letters each line of it has.
    text: (&'static str, &'static [usize]),
    /// `/Q`.
    quadding: u8,
    /// `/CL`, `/LE` and `/IC`.
    callout: Vec<Point>,
    ending: &'static str,
    interior: Option<[f64; 3]>,
}

impl Note {
    const SHEET: Point = (130.0, 110.0);
    const BOX: [f64; 4] = [55.0, 50.0, 121.0, 103.0];
    const SIZE: f64 = 12.0;
    const INK: [f64; 3] = [0.1, 0.3, 0.7];

    fn of(intent: &'static str) -> Self {
        Self {
            intent,
            border: ("/BS << /W 2 >>", 2.0),
            ground: None,
            text: ("AAAAAA\\nA\\nAAA", &[6, 1, 3]),
            quadding: 0,
            callout: Vec::new(),
            ending: "None",
            interior: None,
        }
    }

    fn entries(&self) -> String {
        let colour = |key: &str, colour: Option<[f64; 3]>| {
            colour.map_or(String::new(), |[r, g, b]| format!("/{key} [{r} {g} {b}]"))
        };
        let callout = if self.callout.is_empty() {
            String::new()
        } else {
            let points: Vec<String> = self
                .callout
                .iter()
                .map(|(x, y)| format!("{x} {y}"))
                .collect();
            format!("/CL [{}] /LE /{}", points.join(" "), self.ending)
        };
        let [r, g, b] = Self::INK;
        format!(
            "/IT /{} {} {} /DA (/Cv {} Tf {r} {g} {b} rg) /Contents ({}) /Q {} {callout} {}",
            self.intent,
            self.border.0,
            colour("C", self.ground),
            Self::SIZE,
            self.text.0,
            self.quadding,
            colour("IC", self.interior),
        )
    }

    /// Whether a point is on the line of the ending at the callout's first point, and
    /// whether it is in what is filled of it. Table 176 has the shapes, and each is
    /// six times the line's width across, and no less than six units.
    fn ending_at(&self, at: Point) -> (bool, bool) {
        let (line, half) = (self.border.1 / 2.0, 3.0 * self.border.1.max(1.0));
        let (start, next) = (self.callout[0], self.callout[1]);
        let length = (next.0 - start.0).hypot(next.1 - start.1);
        // Along the callout, and across it a quarter turn counter-clockwise.
        let u = ((next.0 - start.0) / length, (next.1 - start.1) / length);
        let point = |ahead: f64, aside: f64| {
            (
                start.0 + half * (ahead * u.0 - aside * u.1),
                start.1 + half * (ahead * u.1 + aside * u.0),
            )
        };
        let closed = |corners: &[Point]| {
            let out = outside(corners, at);
            (out.abs() <= line, out <= 0.0)
        };
        let open = |points: &[Point]| (along(points, at, line), false);
        // An arrowhead has sides twice as long as its foot is from the point, cut at
        // thirty degrees to the line.
        let spread = 2.0 * 30f64.to_radians().tan();
        match self.ending {
            "None" => (false, false),
            "Square" => closed(&[
                point(1.0, 1.0),
                point(1.0, -1.0),
                point(-1.0, -1.0),
                point(-1.0, 1.0),
            ]),
            "Diamond" => closed(&[
                point(1.0, 0.0),
                point(0.0, 1.0),
                point(-1.0, 0.0),
                point(0.0, -1.0),
            ]),
            "Circle" => {
                let out = (at.0 - start.0).hypot(at.1 - start.1) - half;
                (out.abs() <= line, out <= 0.0)
            }
            "OpenArrow" => open(&[point(2.0, spread), start, point(2.0, -spread)]),
            "ClosedArrow" => closed(&[point(2.0, spread), start, point(2.0, -spread)]),
            "ROpenArrow" => open(&[point(-2.0, spread), start, point(-2.0, -spread)]),
            "RClosedArrow" => closed(&[point(-2.0, spread), start, point(-2.0, -spread)]),
            "Butt" => open(&[point(0.0, 1.0), point(0.0, -1.0)]),
            "Slash" => {
                // Thirty degrees clockwise of the line's perpendicular.
                let (sin, cos) = 30f64.to_radians().sin_cos();
                open(&[point(sin, cos), point(-sin, -cos)])
            }
            other => panic!("Table 176 has no {other}"),
        }
    }

    /// What the page shows at each point, or `None` where two lines are over each other,
    /// whose edges are drawn one at a time.
    fn shown(&self, at: Point) -> Option<[f64; 3]> {
        let width = self.border.1;
        let [x0, y0, x1, y1] = Self::BOX;
        let within =
            |by: f64| (x0 + by..=x1 - by).contains(&at.0) && (y0 + by..=y1 - by).contains(&at.1);
        let mut lines = vec![within(0.0) && !within(width)];
        if self.intent == "FreeTextCallout" {
            let (is_line, is_in) = self.ending_at(at);
            let filled = self.interior.filter(|_| is_in && !is_line);
            if filled.is_some() {
                return filled;
            }
            lines.extend([is_line, along(&self.callout, at, width / 2.0)]);
        }
        match lines.iter().filter(|is_on| **is_on).count() {
            0 if !within(0.0) => return Some([1.0; 3]),
            0 => {}
            1 => return Some(Self::INK),
            _ => return None,
        }

        // The text is two units in from the border.
        let edge = width + 2.0;
        let room = x1 - x0 - 2.0 * edge;
        let em = Self::SIZE;
        for (row, &letters) in self.text.1.iter().enumerate() {
            let baseline = y1 - edge - (0.85 + 1.15 * row as f64) * em;
            let left = room - letters as f64 * ADVANCE * em;
            let from = x0 + edge + left * f64::from(self.quadding) / 2.0;
            let cell = ((at.0 - from) / (ADVANCE * em)).floor();
            let pen = from + cell * ADVANCE * em;
            let is_letter = cell >= 0.0 && cell < letters as f64;
            if is_letter && in_wedge(((at.0 - pen) / em, (at.1 - baseline) / em)) {
                return Some(Self::INK);
            }
        }
        Some(self.ground.unwrap_or([1.0; 3]))
    }

    /// Draws it on a page of its own and reads every pixel that no edge goes near.
    fn is_drawn(&self) {
        let entries = self.entries();
        let annotation = format!(
            "<< /Type /Annot /Subtype /FreeText /Rect [5 5 125 105] /RD [50 2 4 45] \
             {entries} >>"
        );
        let look = Look::alone(Self::SHEET, &[], &annotation);
        let read = look.shows(|at| self.shown(at), &entries);
        assert!(read[0] > 100_000 && read[1] > 500, "{entries}: {read:?}");
    }
}

/// **Callouts, quadding and the typewriter's intent** (12.5.6.6 Table 174): a callout's
/// line runs from the point it is about, by way of its knee where it has one, to where it
/// says, as wide as the border, with each of Table 176's endings at that point; each of
/// `/Q`'s three has every line of the text at the left, in the middle or at the right of
/// the box, whatever the lines are long; and what is typed on the page is its letters
/// and nothing else, unless its dictionary has a border or a ground. Every pixel of each
/// page is held to what this file works out from the entries.
#[test]
fn callouts_quadding_and_typewriter() {
    let knee = vec![(20.0, 22.0), (32.0, 78.0), (55.0, 78.0)];
    let straight = vec![(24.0, 26.0), (55.0, 60.0)];
    let filled = Some([1.0, 0.8, 0.2]);
    for (ending, callout, interior, border) in [
        ("None", &knee, filled, ("/BS << /W 3 >>", 3.0)),
        ("Square", &knee, filled, ("/BS << /W 1 >>", 1.0)),
        ("Circle", &straight, filled, ("/Border [0 0 2]", 2.0)),
        ("Diamond", &knee, None, ("", 1.0)),
        ("OpenArrow", &straight, filled, ("/BS << /W 2 >>", 2.0)),
        ("ClosedArrow", &knee, filled, ("/BS << /W 2 >>", 2.0)),
        ("ROpenArrow", &knee, None, ("/BS << /W 2 >>", 2.0)),
        ("RClosedArrow", &straight, None, ("/BS << /W 1.5 >>", 1.5)),
        ("Butt", &straight, filled, ("/BS << /W 2 >>", 2.0)),
        ("Slash", &knee, None, ("/BS << /W 2 >>", 2.0)),
    ] {
        Note {
            callout: callout.clone(),
            ending,
            interior,
            border,
            ..Note::of("FreeTextCallout")
        }
        .is_drawn();
    }

    // Lines the box is too narrow for two of, nine letters being more than its 58
    // units, and lines the text says.
    let wrapped = ("AAAAA AAAA AAAAAA", &[5, 4, 6][..]);
    for (quadding, text) in [
        (0, wrapped),
        (1, wrapped),
        (2, wrapped),
        (1, Note::of("FreeText").text),
        (2, Note::of("FreeText").text),
    ] {
        Note {
            quadding,
            text,
            ..Note::of("FreeText")
        }
        .is_drawn();
    }

    // Typed on the page: the callout its entries ask for is not drawn, and a border and
    // a ground are where they do.
    let bare = Note {
        border: ("", 0.0),
        callout: knee.clone(),
        ending: "ClosedArrow",
        interior: filled,
        ..Note::of("FreeTextTypeWriter")
    };
    for note in [
        bare.clone(),
        Note {
            intent: "FreeTextTypewriter",
            quadding: 1,
            ..bare.clone()
        },
        Note {
            ground: Some([0.9, 0.95, 0.8]),
            quadding: 2,
            ..bare.clone()
        },
        Note {
            border: ("/Border [0 0 1.5]", 1.5),
            ..bare
        },
    ] {
        note.is_drawn();
    }
}
