//! What `paragraph_edit` drives: a page of the input's own content read as
//! paragraphs, which say other texts as the input has it, saved and read again.
//!
//! An input is a page's content up to its first zero byte, and past it what the
//! paragraphs are to say, read as `edits.rs` reads its edits: every byte means
//! something wherever it stands and one that is not there is a zero, so an input
//! cut or changed anywhere is an input.
//!
//! The target is one call to [`check`], which reads nothing but `std`, the facade
//! and what `edits.rs` has, so `crates/tinker-pdf/tests/fuzz_seeds.rs` includes
//! this file by path beside that one and replays the committed seeds on stable
//! through the run the target makes.

use std::sync::OnceLock;

use tinker_pdf::page_objects::{
    self, EditError, Edited, ObjectKind, PageObject, PageObjects, Paragraph, ParagraphEdit,
    WhichParagraph,
};
use tinker_pdf::{
    Document, DocumentBuilder, DocumentEditor, FontMetrics, FormXObject, Glyph, PageBuilder, Quad,
    Tag, WriteOptions,
};

use super::edits::typeface::{Face, Joining};
use super::edits::{digest, Choices};

/// The most of an input that is content.
const MAX_CONTENT: usize = 1 << 10;

/// The most of the content that is a form's as well.
const MAX_INSIDE: usize = 1 << 9;

/// The most lists of edits one input makes, each to the page the one before left.
const MAX_LISTS: usize = 3;

/// The most edits of a list.
const MAX_EDITS: usize = 3;

/// The most of a paragraph's text one edit reads, in characters.
const MAX_READ: usize = 1 << 8;

/// What the fonts of the page draw: letters that go from the left, from the right and
/// down a column, some of the second kind joined.
const LETTERS: &str = "nodesc אבג\u{628}\u{633}やま山、。";

/// What the face they are cut from draws beside those.
const OTHERS: &str = "ail-42(),.שת\u{645}\u{64E}かわ川「」ー";

/// What a face that is another's draws.
const ANOTHER: &str = "λπQ\u{301}";

/// What the texts are made of beside the words the page has: words the fonts show, ones
/// that need a glyph, another face or none; what ends a line, parts a word or stands
/// apart; and what has no glyph anywhere.
const WORDS: [&str; 20] = [
    " ",
    "nodes",
    "ascended",
    "-",
    "\n",
    "\u{AD}",
    "אבשת",
    "\u{628}\u{645}\u{633}",
    "42",
    "(dot)",
    "川、かわ",
    "「山」",
    "\u{3000}",
    "\t",
    "λ\u{301}",
    "Qπ",
    "\u{A0}",
    "\u{10FFFD}",
    "\u{202E}",
    "\r\n",
];

/// What one input came to.
pub struct Run {
    /// The document it makes, as it was built.
    pub built: Vec<u8>,
    /// The editor that made the edits.
    pub editor: DocumentEditor,
    /// The document saved with them.
    pub saved: Vec<u8>,
    /// Each list it asked for: what became of it, and the paragraphs it was of, as they
    /// were.
    pub lists: Vec<(Result<Edited, EditError>, Vec<Paragraph>)>,
}

/// A paragraph of `page`, or one past the last: by its place, or by some of its text.
fn which(choices: &mut Choices<'_>, page: &PageObjects) -> (WhichParagraph, Option<usize>) {
    let paragraphs = page.paragraphs();
    let at = choices.below(paragraphs.len() + 1);
    let own = paragraphs.get(at);
    match (choices.below(4), own) {
        (3, Some(own)) => {
            let letters = own.text.chars().skip(choices.below(MAX_READ));
            let held = letters.take(1 + choices.below(MAX_READ)).collect();
            (WhichParagraph::Holding(held), Some(at))
        }
        _ => (WhichParagraph::At(at), own.is_some().then_some(at)),
    }
}

/// A text made out of `old`: up to three times some of it kept, some left out and some
/// words put there, and then the rest or none of it.
fn text(choices: &mut Choices<'_>, old: &str) -> String {
    let mut old = old.chars();
    let mut text = String::new();
    for _ in 0..choices.below(4) {
        text.extend(old.by_ref().take(choices.below(MAX_READ)));
        old.by_ref().take(choices.below(16)).for_each(drop);
        for _ in 0..choices.below(5) {
            text.push_str(choices.pick(&WORDS));
        }
    }
    if choices.below(4) < 3 {
        text.extend(old);
    }
    text
}

/// Room beside `own`, the box of a paragraph: none; more of the same on the side its
/// lines go on to; the box with its corners elsewhere; or one that has no numbers.
fn area(choices: &mut Choices<'_>, own: Option<&Paragraph>) -> Option<Quad> {
    let own = own.map(|own| own.area);
    let mut own = own.unwrap_or(Quad {
        ul: (0.0, 200.0),
        ur: (200.0, 200.0),
        ll: (0.0, 0.0),
        lr: (200.0, 0.0),
    });
    let many = |choices: &mut Choices<'_>| 16.0 * choices.number();
    match choices.below(4) {
        0 => return None,
        1 => {
            // Down the page, and to the left for columns, which begin at the right.
            let (down, left) = (many(choices).abs(), many(choices).abs());
            for (corner, is_left) in [(&mut own.ll, true), (&mut own.lr, false)] {
                corner.1 -= down;
                corner.0 -= if is_left { left } else { 0.0 };
            }
            own.ul.0 -= left;
        }
        2 => {
            for corner in [&mut own.ul, &mut own.ur, &mut own.ll, &mut own.lr] {
                corner.0 += many(choices);
                corner.1 += many(choices);
            }
        }
        _ => own.lr = [(f64::NAN, 0.0), (f64::INFINITY, f64::MAX)][choices.below(2)],
    }
    Some(own)
}

/// The face the fonts are cut from, and one of another's.
fn faces() -> &'static [Vec<u8>; 2] {
    static FACES: OnceLock<[Vec<u8>; 2]> = OnceLock::new();
    FACES.get_or_init(|| {
        let whole = Face::new("Boxes", &[LETTERS, OTHERS].concat());
        let whole = whole.with_joining(Joining { script: *b"arab" });
        let another = Face::new("Others", ANOTHER).with_advance(700);
        [whole.build(), another.build()]
    })
}

/// The document of an input: `content` on its first page, over a font of one byte a code
/// and one of two, one that goes down a column, all cut to what [`LETTERS`] need, one that
/// embeds no program, a form with a paragraph and one that is `content` again; with
/// elements that claim its sequences 0 to 3, one of which states a text; and a second
/// page, which shows what the fonts have and draws both forms.
fn document(content: &[u8]) -> Vec<u8> {
    let [whole, _] = faces();
    let face = FontMetrics::from_bytes(whole.clone()).expect("the face reads");
    let glyphs = LETTERS.char_indices().map(|(at, letter)| Glyph {
        id: face.glyph_for_char(letter).expect("the face has it"),
        text: &LETTERS[at..at + letter.len_utf8()],
    });
    let glyphs: Vec<Glyph<'_>> = glyphs.collect();
    let mut builder = DocumentBuilder::new();
    let mut held = builder.add_embedded_font(b"F0", b"Boxes", whole);
    held &= builder.add_cid_font(b"C0", b"BoxesCid", whole);
    held &= builder.add_cid_font(b"V0", b"BoxesDown", whole);
    builder.add_base_font(b"H0", b"Helvetica");
    held &= builder.add_form(
        b"Fm0",
        &FormXObject {
            bbox: [0.0, 0.0, 60.0, 40.0],
            matrix: Some([2.0, 0.0, 0.0, 2.0, 50.0, 20.0]),
            group: None,
            content: b"BT /F0 8 Tf 5 25 Td 9 TL (nodes on) Tj T* (some code) Tj ET",
        },
    );
    held &= builder.add_form(
        b"Fm1",
        &FormXObject {
            bbox: [0.0, 0.0, 200.0, 200.0],
            matrix: Some([0.5, 0.0, 0.0, 0.5, 90.0, 10.0]),
            group: None,
            content: &content[..content.len().min(MAX_INSIDE)],
        },
    );
    builder.add_page(200.0, 200.0, |page| {
        // An element of nothing at all would be left out.
        let claimed = |page: &mut PageBuilder| page.raw(b"q Q");
        page.tagged(b"P", claimed);
        page.tagged_with(&Tag::new(b"P").actual_text("some nodes"), claimed);
        page.tagged_with(&Tag::new(b"H1").expansion("nodes"), claimed);
        page.tagged(b"Span", claimed);
        page.raw(content);
    });
    builder.add_page(200.0, 200.0, |page| {
        page.text(b"F0", 9.0, 5.0, 185.0, "nodesc ");
        held &= page.glyphs(b"C0", 9.0, 5.0, 170.0, &glyphs);
        held &= page.glyphs(b"V0", 9.0, 190.0, 185.0, &glyphs);
        page.raw(b"/Fm0 Do /Fm1 Do");
    });
    assert!(held, "the resources are registered");
    let mut built = builder.finish();
    // The builder has no font that goes down a column (9.7.5.2).
    let across = b"/Identity-H";
    let last = built.windows(across.len()).rposition(|at| at == across);
    let last = last.expect("a composite font") + across.len() - 1;
    built[last] = b'V';
    built
}

/// `objects` without the tags the names of their fonts begin with, which another subset of a
/// font has another of (9.6.4).
fn forget_tags(objects: &mut [PageObject]) {
    for object in objects {
        match &mut object.kind {
            ObjectKind::Text(run) => {
                let name = run.font.base_font.as_mut();
                let own = |name: &String| name.split_once('+').map(|(_, own)| own.to_owned());
                if let Some((name, own)) = name.and_then(|name| own(name).map(|own| (name, own))) {
                    *name = own;
                }
            }
            ObjectKind::Form { children, .. } => forget_tags(children),
            _ => {}
        }
    }
}

/// What the page of `editor` that no edit is of draws, digested: all of it but the tags of
/// its fonts, which may gain glyphs for the other.
fn beside(editor: &DocumentEditor) -> u64 {
    let page = page_objects::read(editor, 1).expect("the other page reads");
    let mut objects = page.objects().to_vec();
    forget_tags(&mut objects);
    let (clips, scopes) = (page.clips(), page.scopes());
    digest(format_args!("{objects:?} {clips:?} {scopes:?}"))
}

/// What `page` draws and what its paragraphs are, each digested.
fn reads(page: &PageObjects) -> [u64; 2] {
    let (objects, clips, scopes) = (page.objects(), page.clips(), page.scopes());
    let drawn = digest(format_args!("{objects:?} {clips:?} {scopes:?}"));
    [drawn, digest(format_args!("{:?}", page.paragraphs()))]
}

/// Holds the paragraphs of `page` to what any page's are, and that having each say what it
/// does leaves `editor` as it is.
fn stays(editor: &mut DocumentEditor, page: &PageObjects) {
    let mut own = Vec::new();
    for (at, paragraph) in page.paragraphs().iter().enumerate() {
        assert!(!paragraph.lines.is_empty(), "a paragraph has a line");
        let runs = paragraph.lines.iter().flat_map(|line| &line.runs);
        for run in runs {
            let object = page.object(&run.object).map(|object| &object.kind);
            let Some(ObjectKind::Text(shown)) = object else {
                panic!("{} shows no text", run.object);
            };
            assert!(run.glyphs.end <= shown.glyphs.len(), "{run:?}");
        }
        own.push(ParagraphEdit::new(at, &*paragraph.text));
    }
    let revision = editor.revision();
    let edited = page_objects::edit_paragraphs(editor, page, &own, &[]);
    let edited = edited.expect("what is said already needs no room");
    assert_eq!(edited, Edited::default());
    assert_eq!(
        editor.revision(),
        revision,
        "what is said already is no change"
    );
}

/// Reads, edits, saves and reads again what `data` makes, and holds each to what the
/// target asserts.
pub fn check(data: &[u8]) -> Run {
    let end = data.iter().position(|&byte| byte == 0);
    let (content, rest) = data.split_at(end.unwrap_or(data.len()));
    let mut choices = Choices(rest.get(1..).unwrap_or_default());
    let built = document(&content[..content.len().min(MAX_CONTENT)]);
    let document = Document::open(built.clone()).expect("a built document opens");
    let faces = faces()
        .each_ref()
        .map(|face| FontMetrics::from_bytes(face.clone()));
    let faces = faces.map(|face| face.expect("the face reads"));
    let mut editor = document.editor();
    let page = page_objects::read(&editor, 0).expect("a built page reads");
    stays(&mut editor, &page);
    drop(page);
    let other = beside(&editor);

    let mut lists = Vec::new();
    for _ in 0..MAX_LISTS {
        if choices.0.is_empty() {
            break;
        }
        let page = page_objects::read(&editor, 0).expect("an edited page reads");
        let at_hand = &faces[choices.below(faces.len() + 1)..];
        let mut of = Vec::new();
        let count = 1 + choices.below(MAX_EDITS);
        let list = (0..count).map(|_| {
            let (paragraph, at) = which(&mut choices, &page);
            let own = at.and_then(|at| page.paragraphs().get(at));
            of.extend(own.cloned());
            let text = text(&mut choices, own.map_or("", |own| &own.text));
            let mut edit = ParagraphEdit::new(0, text);
            edit.paragraph = paragraph;
            edit.area = area(&mut choices, own);
            edit
        });
        let list: Vec<ParagraphEdit> = list.collect();
        let revision = editor.revision();
        let made = page_objects::edit_paragraphs(&mut editor, &page, &list, at_hand);
        let wrote = made
            .as_ref()
            .is_ok_and(|edited| !edited.applied.written.is_empty());
        assert_eq!(
            editor.revision() != revision,
            wrote,
            "the editor is changed where a list says it wrote: {made:?} of {list:?}"
        );
        lists.push((made, of));
    }
    assert_eq!(
        beside(&editor),
        other,
        "the page not edited draws what it did"
    );

    let saved = editor.save(&WriteOptions::default());
    let again = Document::open(saved.clone()).expect("a saved document opens");
    assert_eq!(again.page_count(), 2);
    let mut reopened = again.editor();
    let page = page_objects::read(&editor, 0).expect("an edited page reads");
    let own = reads(&page);
    drop(page);
    let page = page_objects::read(&reopened, 0).expect("a saved page reads");
    assert_eq!(reads(&page), own, "a saved page reads as the editor has it");
    stays(&mut reopened, &page);
    Run {
        built,
        editor,
        saved,
        lists,
    }
}
