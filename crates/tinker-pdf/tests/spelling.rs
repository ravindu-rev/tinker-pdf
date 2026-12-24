//! Spell checking (`tinker_pdf::spelling`): which words of what people have typed into a
//! document a dictionary of the host's does not know.
//!
//! A text of a fixture has its misspelled words in brackets, as in `a [mispelled] word`, so
//! that each says by itself what is to be found in it, and where.

mod look_support;
mod render_support;
mod written_support;

use std::ops::Range;

use look_support::{pdf_file, stream_object};
use tinker_pdf::spelling::{self, Dictionary, Place, Spelling};
use tinker_pdf::{annotate, Annotation, AnnotationText, Document, ObjRef, WriteMode, WriteOptions};

/// The dictionary of a host: some words of German and some of English, of which a few are
/// spelled in one way in Britain and in another in America.
struct Words;

impl Dictionary for Words {
    fn knows(&self, word: &str, language: Option<&str>) -> bool {
        const GERMAN: &[&str] = &["die", "Lieferung", "kommt", "am", "Freitag"];
        const ENGLISH: &[&str] = &[
            "a", "all", "and", "at", "by", "can't", "come", "driver", "e.g.", "Friday", "goods",
            "in", "is", "it", "known", "left", "main", "O'Brien", "of", "office", "on", "please",
            "receive", "ring", "see", "the", "they", "to", "Tom", "well", "with",
        ];
        const BRITISH: &[&str] = &["colour", "grey"];
        const AMERICAN: &[&str] = &["color", "gray"];
        let lists: &[&[&str]] = match language {
            Some("de") => &[GERMAN],
            Some("en-US") => &[ENGLISH, AMERICAN],
            Some("en-GB") => &[ENGLISH, BRITISH],
            other => panic!("a text in {other:?}"),
        };
        lists.iter().any(|list| list.contains(&word))
    }
}

/// `text` without its brackets, and where what was in them is.
fn planted(text: &str) -> (String, Vec<Range<usize>>) {
    let (mut plain, mut words) = (String::new(), Vec::new());
    for part in text.split('[') {
        let (word, rest) = part.split_once(']').unwrap_or(("", part));
        if !word.is_empty() {
            words.push(plain.len()..plain.len() + word.len());
        }
        plain.push_str(word);
        plain.push_str(rest);
    }
    (plain, words)
}

/// `text` as a string of a file, in UTF-16.
fn string(text: &str) -> String {
    let units = text.encode_utf16().map(|unit| format!("{unit:04X}"));
    format!("<FEFF{}>", units.collect::<String>())
}

const fn object(num: u32) -> ObjRef {
    ObjRef { num, gen: 0 }
}

/// The fields of a form, each its name, what its dictionary has beside its value, and that.
const FIELDS: &[(&str, &str, &str)] = &[
    ("request", "/FT /Tx", "Please [recieve] the goods by Friday."),
    (
        "notes",
        "/FT /Tx /Ff 4096",
        "THE COLOUR IS [GRAY].\rRing O\u{2019}Brien [adn] Tom\u{2014}they [ca\u{2019}nt] \
         come (e.g. on [friday]).\r\rThe 3rd [ofice] is well-[knwon]; well-known. See \
         www.example.invalid/pgae",
    ),
    // One that is read and not typed is as much a part of the form.
    ("remark", "/FT /Tx /Ff 1", "All [godos] left"),
    ("american", "/FT /Tx /Lang (en-US)", "The [colour] is gray"),
    (
        "german",
        "/FT /Tx /Lang (de)",
        "Die [Leiferung] kommt am Freitag, \u{1B}enGB\u{1B}at the office, \u{1B}de\u{1B}am [Friday]",
    ),
    ("right", "/FT /Tx", "All of it is well"),
    ("nothing", "/FT /Tx", ""),
    // What is typed into a combo box is a text, and what it offers is the form's.
    ("typed", "/FT /Ch /Ff 393216 /Opt [(Gerat)]", "[Teh] main office"),
    ("chosen", "/FT /Ch /Ff 393216 /Opt [(Gerat)]", "Gerat"),
    ("exported", "/FT /Ch /Ff 393216 /Opt [[(Gerat) (The office)]]", "Gerat"),
    ("offered", "/FT /Ch /Ff 131072 /Opt [(Gerat)]", "Gerat"),
    ("listed", "/FT /Ch /Opt [(Gerat)]", "Gerat"),
    // What is no text, and what is not to be checked.
    ("password", "/FT /Tx /Ff 8192", "Gerat"),
    ("file", "/FT /Tx /Ff 1048576", "gerat.txt"),
    ("unchecked", "/FT /Tx /Ff 4194304", "Gerat"),
    ("unchecked choice", "/FT /Ch /Ff 4587520", "Gerat"),
];

/// The value of a field that is drawn in two places, and the one of a field that has it in a
/// stream.
const SHARED: &str = "The [goosd]";
const LONG: &str = "Ring the office.\nTom is [tehre]";

/// Where the first field of a form is among the objects of its file.
const FIRST_FIELD: u32 = 5;

/// A form of [`FIELDS`], and after them of `shared` and of `long`, the fields of [`SHARED`] and
/// of [`LONG`].
fn form() -> Vec<u8> {
    let widget = "/Type /Annot /Subtype /Widget /Rect [10 10 90 30] /F 4 /P 3 0 R";
    let mut objects: Vec<Vec<u8>> = Vec::new();
    for (name, kind, value) in FIELDS {
        let value = match planted(value).0 {
            value if value.is_empty() => String::new(),
            value => format!("/V {}", string(&value)),
        };
        let field = format!("<< {widget} /T ({name}) {kind} {value} >>");
        objects.push(field.into_bytes());
    }
    let next = FIRST_FIELD + objects.len() as u32;
    let field = format!(
        "<< /T (shared) /FT /Tx /V ({}) /Kids [{} 0 R {} 0 R] >>",
        planted(SHARED).0,
        next + 1,
        next + 2,
    );
    objects.push(field.into_bytes());
    for _ in 0..2 {
        objects.push(format!("<< {widget} /Parent {next} 0 R >>").into_bytes());
    }
    let long = format!(
        "<< {widget} /T (long) /FT /Tx /Ff 4096 /V {} 0 R >>",
        next + 4
    );
    objects.push(long.into_bytes());
    objects.push(stream_object("", planted(LONG).0.as_bytes()));

    let fields: Vec<String> = (FIRST_FIELD..=next)
        .chain([next + 3])
        .map(reference)
        .collect();
    let widgets = (FIRST_FIELD..next)
        .chain(next + 1..=next + 3)
        .map(reference);
    let widgets: Vec<String> = widgets.collect();
    let mut bodies = vec![
        b"<< /Type /Catalog /Pages 2 0 R /Lang (en-GB) /AcroForm 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
             /Annots [{}] >>",
            widgets.join(" ")
        )
        .into_bytes(),
        format!(
            "<< /Fields [{}] /DA (/F1 9 Tf 0 g) /DR << /Font << /F1 << /Type /Font \
             /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>",
            fields.join(" ")
        )
        .into_bytes(),
    ];
    bodies.extend(objects);
    pdf_file(&bodies)
}

fn reference(num: u32) -> String {
    format!("{num} 0 R")
}

/// A text with words in it that are misspelled: where it is, what it says, and where they are.
type Found = (Place, String, Vec<Range<usize>>);

fn found(spelling: &Spelling) -> Vec<Found> {
    let texts = spelling.texts.iter();
    texts
        .map(|text| (text.place.clone(), text.text.clone(), text.words.clone()))
        .collect()
}

/// What is to be found in the form where the value of a field is what `now` says, and
/// otherwise the one that the form has.
fn expected(now: &[(&str, &str)]) -> Vec<Found> {
    let fields = FIELDS.iter().map(|(name, _, value)| (*name, *value));
    let fields = fields.chain([("shared", SHARED), ("long", LONG)]);
    let shared = FIRST_FIELD + FIELDS.len() as u32;
    let mut out = Vec::new();
    for (field, (name, value)) in (FIRST_FIELD..).zip(fields) {
        let changed = now.iter().find(|(changed, _)| *changed == name);
        let (text, words) = planted(changed.map_or(value, |(_, value)| value));
        // Those of one field are after it, and any other is its own widget.
        let widgets = match name {
            "shared" => vec![object(shared + 1), object(shared + 2)],
            "long" => vec![object(shared + 3)],
            _ => vec![object(field)],
        };
        if !words.is_empty() {
            let name = name.to_owned();
            out.push((Place::Field { name, widgets }, text, words));
        }
    }
    out
}

/// **The words that are found are those that were planted, and no others**: in the value of
/// every field that is typed, wherever the file has it, by the dictionary of its language; and
/// over an editor in what it has them say.
#[test]
fn fields_flag_exactly_the_planted_misspellings() {
    let file = form();
    let document = Document::open(file.clone()).expect("the form opens");
    let spelling = spelling::of(&document, &Words);
    assert_eq!(found(&spelling), expected(&[]));

    let mut editor = document.editor();
    assert_eq!(spelling::over(&editor, &Words), spelling);
    let now = [
        ("request", "Please receive the goods."),
        ("right", "All of it is [wel]"),
        ("typed", "Gerat"),
        ("shared", "They [recieve] the goods"),
    ];
    for (name, value) in now {
        assert!(editor.set_field_value(name, &planted(value).0), "{name}");
    }
    let edited = spelling::over(&editor, &Words);
    assert_eq!(found(&edited), expected(&now));
    assert_eq!(
        spelling::of(&document, &Words),
        spelling,
        "the file is as it was"
    );

    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    written_support::rewritten("a form that was spell checked", &file, &saved);
    let saved = Document::open(saved).expect("the saved form opens");
    assert_eq!(spelling::of(&saved, &Words), edited);
}

/// The comments of a file of two pages, each the page that it is on, which of its annotations it
/// is, and what its `/Contents` and its rich text say, where it has them.
type Said = (u32, usize, Option<&'static str>, Option<&'static str>);
const COMMENTS: &[Said] = &[
    (0, 0, Some("Please [chekc] the grey goods."), None),
    // The reply to it is after it, wherever the page lists it.
    (
        0,
        5,
        Some("They left on Friday"),
        Some("They left on [Firday]\n"),
    ),
    (0, 1, Some("Die [Leiferung] kommt am Freitag"), None),
    (0, 7, Some("All known to [Tmo]"), None),
    // One word in two elements, in a text that is a stream; and one that is no XML.
    (
        1,
        0,
        Some("The [goosd] in the office"),
        Some("The [goosd]\nin the [offcie]\n"),
    ),
    (1, 1, None, Some("Ring at the [offiec] & see Tom")),
];

/// A file of two pages with [`COMMENTS`], and with words that no comment says.
fn commented() -> Vec<u8> {
    let text = |text: &str| string(&planted(text).0);
    let annotation = |subtype: &str, entries: String| {
        format!("<< /Type /Annot /Subtype /{subtype} /Rect [10 10 90 30] {entries} >>")
    };
    let contents = |which: usize| {
        let said = COMMENTS[which].2.expect("it has some");
        format!("/Contents {}", text(said))
    };
    let first = 5;
    let of_the_first_page = [
        annotation("Text", contents(0)),
        annotation(
            "Highlight",
            contents(2) + " /Lang (de) /QuadPoints [10 30 90 30 10 10 90 10]",
        ),
        // A window's text is its comment's, a link's says what it is to those who do not see
        // it, and what a state is said with is no comment.
        annotation("Popup", format!("/Parent {first} 0 R /Contents (Gerat)")),
        annotation("Link", "/Contents (Gerat)".to_owned()),
        annotation(
            "Text",
            format!(
                "/IRT {first} 0 R /T (Tom) /State (Accepted) /StateModel (Review) \
                 /Contents (Gerat)"
            ),
        ),
        annotation(
            "Text",
            format!(
                "/IRT {first} 0 R {} /RC (<body><p>They left on <i>Fir</i>day</p></body>)",
                contents(1)
            ),
        ),
        // One of a group says what the group's first says.
        annotation(
            "Square",
            format!("/IRT {} 0 R /RT /Group /Contents (Gerat)", first + 7),
        ),
        // One that is hidden is a comment as any other.
        annotation("Circle", contents(3) + " /F 2"),
    ];
    let second = first + of_the_first_page.len() as u32;
    let styled = "<?xml version=\"1.0\"?><html><head><style>p { color: red }</style></head><body>\
                  <p>The <b>goo</b><i>sd</i></p><p>in the offcie</p></body></html>";
    let of_the_second_page = [
        annotation(
            "FreeText",
            format!("{} /DA (/F1 9 Tf 0 g) /RC {} 0 R", contents(4), second + 2),
        ),
        annotation("Stamp", "/RC (<b>Ring at the offiec & see Tom)".to_owned()),
    ];
    let page = |from: u32, many: usize| {
        let annotations: Vec<String> = (from..).take(many).map(reference).collect();
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Annots [{}] >>",
            annotations.join(" ")
        )
        .into_bytes()
    };
    let mut bodies = vec![
        b"<< /Type /Catalog /Pages 2 0 R /Lang (en-GB) >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_vec(),
        page(first, of_the_first_page.len()),
        page(second, of_the_second_page.len()),
    ];
    let annotations = of_the_first_page.into_iter().chain(of_the_second_page);
    bodies.extend(annotations.map(String::into_bytes));
    let stream = [&[0xEF, 0xBB, 0xBF], styled.as_bytes()].concat();
    bodies.push(stream_object("", &stream));
    pdf_file(&bodies)
}

/// What is to be found in the comments of the pages from `from` on.
fn expected_in_comments(from: u32) -> Vec<Found> {
    let mut out = Vec::new();
    for (page, index, contents, rich) in COMMENTS.iter().filter(|said| said.0 >= from) {
        for (of, said) in [
            (AnnotationText::Contents, contents),
            (AnnotationText::RichText, rich),
        ] {
            let (text, words) = planted(said.unwrap_or_default());
            let place = Place::Comment {
                page: *page,
                index: *index,
                text: of,
            };
            if !words.is_empty() {
                out.push((place, text, words));
            }
        }
    }
    out
}

/// **What comments say is checked as what fields are filled with is**: the `/Contents` and the
/// rich text of each, wherever the file has it, and nothing of what is no comment; of a
/// document, of a page of it, and over an editor.
#[test]
fn comments_flag_exactly_the_planted_misspellings() {
    let file = commented();
    let document = Document::open(file.clone()).expect("the file opens");
    let spelling = spelling::of(&document, &Words);
    assert_eq!(found(&spelling), expected_in_comments(0));
    assert_eq!(spelling.unread, None);
    let page = document.page(1).expect("its second page");
    let of_a_page = spelling::of_page(&page, &Words);
    assert_eq!(found(&of_a_page), expected_in_comments(1));

    let mut editor = document.editor();
    assert_eq!(spelling::over(&editor, &Words), spelling);
    assert_eq!(spelling::over_page(&editor, 1, &Words), Some(of_a_page));
    assert_eq!(spelling::over_page(&editor, 2, &Words), None);
    let (text, words) = planted("Tom is [tehre] at 3");
    let note = Annotation::text((40.0, 40.0, 60.0, 60.0), &text);
    annotate::add(&mut editor, 1, &note).expect("it is added");
    let place = Place::Comment {
        page: 1,
        index: 2,
        text: AnnotationText::Contents,
    };
    let now = [expected_in_comments(0), vec![(place, text, words)]].concat();
    let edited = spelling::over(&editor, &Words);
    assert_eq!(found(&edited), now);
    assert_eq!(
        spelling::of(&document, &Words),
        spelling,
        "the file is as it was"
    );

    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    written_support::rewritten("comments that were spell checked", &file, &saved);
    let saved = Document::open(saved).expect("the saved file opens");
    assert_eq!(spelling::of(&saved, &Words), edited);
}
