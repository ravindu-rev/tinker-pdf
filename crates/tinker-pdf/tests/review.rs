//! The comments of a document (`tinker_pdf::review`): the threads they stand in, the
//! states reviewers have given them, and where a page shows what answers another
//! annotation (ISO 32000-1 12.5.6.2 and 12.5.6.3).
//!
//! A page's comments are said in a few lines, one a comment, indented by how deep it is in
//! its thread: what it says, who says it, the state each user has it in and how many
//! subordinates its group has.

mod look_support;
mod render_support;
mod written_support;

use look_support::{pdf_file, stream_object};
use tinker_pdf::annotate::{self, AnnotateError, Fault};
use tinker_pdf::review::{self, Comment, Filter, Review, SortBy, SortKey, State, StateModel};
use tinker_pdf::write::{append, AppendOptions};
use tinker_pdf::{
    Annotation, AnnotationKind, AnnotationPayload, Date, Document, FlattenPolicy, NotDrawn,
    RenderOptions, RenderPartError, StampPlacement, SvgOptions, Usage,
};
use tinker_pdf_cos::{DocumentEditor, ObjRef, Object, WriteMode, WriteOptions};

const fn object(num: u32) -> ObjRef {
    ObjRef { num, gen: 0 }
}

/// The lines that say `review`.
fn told(review: &Review) -> Vec<String> {
    let line = |comment: &Comment| {
        let indent = "  ".repeat(comment.depth);
        let said = comment.annotation.contents.as_deref().unwrap_or("-");
        let mut line = format!("{indent}{said} ({})", comment.author().unwrap_or("-"));
        for change in comment.states() {
            let user = change.user.as_deref().unwrap_or("-");
            line.push_str(&format!(" [{user}: {}]", change.state.name()));
        }
        if !comment.group.is_empty() {
            line.push_str(&format!(" +{}", comment.group.len()));
        }
        line
    };
    review.comments.iter().map(line).collect()
}

/// Two pages of comments, as programs that write them do: threads, a group, states that
/// were set again and again, a note without a date, and what answers nothing.
fn threads() -> Vec<u8> {
    let annots = |of: std::ops::RangeInclusive<u32>| {
        of.map(|num| format!("{num} 0 R"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let page = |annots: String| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> \
             /Annots [{annots}] >>"
        )
    };
    let note = |author: &str, said: &str, more: &str| {
        format!(
            "<< /Type /Annot /Subtype /Text /Rect [10 170 30 190] /F 4 /T ({author}) \
             /Contents ({said}) {more} >>"
        )
    };
    let state = |user: &str, to: u32, state: &str, model: &str, date: &str| {
        let more = format!("/IRT {to} 0 R /State ({state}) /StateModel ({model}) {date}");
        note(user, state, &more)
    };
    let square =
        |more: &str| format!("<< /Type /Annot /Subtype /Square /Rect [40 40 80 80] /F 4 {more} >>");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_owned(),
        page(annots(6..=19)),
        page(String::new()),
        page(annots(20..=23)),
        // The first page: a thread, whose first comment is the primary of a group.
        square("/T (Ada) /Contents (Is this the right figure?)"), // 6
        note("Ben", "It is not.", "/IRT 6 0 R"),                  // 7
        square("/T (Eve) /Contents (Of no account) /IRT 6 0 R /RT /Group"), // 8
        note("Ada", "Then please change it.", "/IRT 7 0 R /RT /R"), // 9
        // What Ben says of the first: accepted, then rejected by a note that is listed
        // later and dated earlier, then completed on the last day of them.
        state("Ben", 6, "Accepted", "Review", "/M (D:20260304100000Z)"), // 10
        state(
            "Ben",
            10,
            "Rejected",
            "Review",
            "/M (D:20260304110000+02'00)",
        ), // 11
        state("Ben", 11, "Completed", "Review", "/M (D:20260304100000Z)"), // 12
        // And Cyd, who marked it and took that back on a day nobody wrote down.
        state("Cyd", 6, "Marked", "Marked", "/M (D:20260301)"), // 13
        state("Cyd", 13, "Unmarked", "Marked", ""),             // 14
        state(
            "Cyd",
            6,
            "Rejected",
            "Review",
            "/M (yesterday) /CreationDate (D:20260302)",
        ), // 15
        // One says it of the reply, and one of a state, which is of the comment too.
        state("Ada", 7, "Accepted", "Review", "/M (D:20260305)"), // 16
        note("Cyd", "I will do it.", "/IRT 15 0 R"),              // 17
        // Another thread, and a group again.
        note("Eve", "And this one?", ""), // 18
        square("/Contents (Of no account) /IRT 18 0 R /RT /Group"), // 19
        // The third page: replies to what is not there.
        note("Ada", "An answer to nothing", "/IRT 99 0 R /RT /R"), // 20
        note("Ben", "To the other page", "/IRT 6 0 R"),            // 21
        state("Ben", 99, "Accepted", "Review", "/M (D:20260301)"), // 22
        note("Eve", "To that", "/IRT 21 0 R"),                     // 23
    ];
    pdf_file(&objects.map(String::into_bytes))
}

const FIRST: [&str; 6] = [
    "Is this the right figure? (Ada) [Ben: Completed] [Cyd: Unmarked] [Cyd: Rejected] +1",
    "  It is not. (Ben) [Ada: Accepted]",
    "    Then please change it. (Ada)",
    "  I will do it. (Cyd)",
    "And this one? (Eve) +1",
    "An answer to nothing (Ada)",
];

const ALONE: [&str; 3] = [
    "To the other page (Ben)",
    "  To that (Eve)",
    "Accepted (Ben)",
];

fn day(day: u8) -> Date {
    Date {
        year: 2026,
        month: 3,
        day,
        hour: 9,
        utc_offset_minutes: Some(0),
        ..Date::default()
    }
}

/// What `editor` has, saved both ways, held as a save of `file` is, and opened again.
fn saved(what: &str, file: &[u8], editor: &DocumentEditor) -> [Document; 2] {
    [WriteMode::Rewrite, WriteMode::Incremental].map(|mode| {
        let saved = editor.save(&WriteOptions {
            mode,
            ..WriteOptions::default()
        });
        written_support::rewritten(&format!("{what}, {mode:?}"), file, &saved)
    })
}

/// **Threads and states read back as they were written**, each user's latest state the one
/// that is told: out of a file whose threads and states are known, through a save, through
/// the changes a review makes over an editor, and out of the file that makes. A comment
/// stands where its thread has it, whatever order the page lists them in.
#[test]
fn threads_and_states_round_trip() {
    let file = threads();
    let document = Document::open(file.clone()).expect("the fixture opens");
    let mut known: Vec<&str> = FIRST.to_vec();
    known.extend([ALONE[0], ALONE[1], ALONE[2]]);
    let review = review::of(&document);
    assert_eq!(told(&review), known);
    assert_eq!(review.unread, None);

    // Where each is, and what it answers.
    let places: Vec<(u32, usize, Option<usize>)> = (review.comments.iter())
        .map(|comment| (comment.page, comment.index, comment.answers))
        .collect();
    let expected = [
        (0, 0, None),
        (0, 1, Some(0)),
        (0, 3, Some(1)),
        (0, 11, Some(0)),
        (0, 12, None),
        (2, 0, None),
        (2, 1, None),
        (2, 3, Some(6)),
        (2, 2, None),
    ];
    assert_eq!(places, expected);
    let threads: Vec<usize> = review.threads().map(<[Comment]>::len).collect();
    assert_eq!(threads, [4, 1, 1, 2, 1]);
    let replies: Vec<usize> = review.replies(0).map(|reply| reply.index).collect();
    assert_eq!(replies, [1, 11]);
    assert_eq!(review.replies(4).count() + review.replies(99).count(), 0);

    // What is a part of a comment leads to it, and says who, what and when.
    let first = &review.comments[0];
    assert_eq!(first.annotation.kind, AnnotationKind::Square);
    assert_eq!(first.group[0].index, 2);
    assert_eq!(first.group[0].annotation.reference, Some(object(8)));
    for (part, comment) in [(6, 0), (8, 0), (14, 0), (7, 1), (16, 1), (22, 8)] {
        assert_eq!(review.find(object(part)), Some(comment), "object {part}");
    }
    assert_eq!(review.find(object(5)), None);
    let changes: Vec<(usize, State, Option<Date>)> = (first.changes.iter())
        .map(|change| (change.index, change.state, change.date))
        .collect();
    let at = |text: &str| tinker_pdf_cos::parse_date(text);
    let expected = [
        (4, State::Accepted, at("D:20260304100000Z")),
        (5, State::Rejected, at("D:20260304110000+02'00")),
        (6, State::Completed, at("D:20260304100000Z")),
        (7, State::Marked, at("D:20260301")),
        (8, State::Unmarked, None),
        (9, State::Rejected, at("D:20260302")),
    ];
    assert_eq!(changes, expected);
    let of = |user: &str| [StateModel::Review, StateModel::Marked].map(|m| first.state_of(user, m));
    assert_eq!(of("Ben"), [State::Completed, State::Unmarked]);
    assert_eq!(of("Cyd"), [State::Rejected, State::Unmarked]);
    assert_eq!(of("Nobody"), [State::None, State::Unmarked]);

    // Page by page, and over an editor, as in one.
    let mut by_page = Vec::new();
    for page in document.pages() {
        let of_page = review::of_page(&page);
        let over = review::over_page(&document.editor(), page.index());
        assert_eq!(over.as_ref(), Some(&of_page), "page {}", page.index());
        by_page.extend(told(&of_page));
    }
    assert_eq!(by_page, known);
    assert_eq!(review::over(&document.editor()), review);
    assert_eq!(review::over_page(&document.editor(), 3), None);

    // A review goes on: replies, a group, and states set anew.
    let mut editor = document.editor();
    let first = object(6);
    let mut reply = Annotation::reply(first, "It is done.");
    reply.title = Some("Ben".into());
    let reply = annotate::add(&mut editor, 0, &reply).expect("a reply");
    let mut circle = Annotation::circle((100.0, 100.0, 140.0, 140.0));
    (circle.in_reply_to, circle.reply_type) = (Some(first), Some("Group".into()));
    let circle = annotate::add(&mut editor, 0, &circle).expect("another of its group");
    let mut set = |comment: ObjRef, user: &str, state: State, on: u8| {
        review::set_state(&mut editor, comment, user, state, day(on)).expect("a state is set")
    };
    set(first, "Ben", State::Rejected, 7);
    // Of a group it is the whole that has a state, whichever of it was meant.
    set(circle, "Dan", State::Cancelled, 7);
    set(reply, "Ada", State::Marked, 7);
    set(object(18), "Ben", State::Accepted, 1);
    let last = set(object(18), "Ben", State::Completed, 1);
    let expected = [
        "Is this the right figure? (Ada) [Cyd: Unmarked] [Cyd: Rejected] [Ben: Rejected] \
         [Dan: Cancelled] +2",
        FIRST[1],
        FIRST[2],
        FIRST[3],
        "  It is done. (Ben) [Ada: Marked]",
        "And this one? (Eve) [Ben: Completed] +1",
        FIRST[5],
        ALONE[0],
        ALONE[1],
        ALONE[2],
    ];
    let over = review::over(&editor);
    assert_eq!(told(&over), expected);
    for saved in saved("a review", &file, &editor) {
        assert_eq!(review::of(&saved), over);
        // The note as 12.5.6.3 has it: in reply to the one before of this user.
        let editor = saved.editor();
        let note = annotate::read(&editor, last).expect("the note");
        assert_eq!(note.title.as_deref(), Some("Ben"));
        assert_eq!(note.modified.as_deref(), Some("D:20260301090000Z"));
        assert_eq!(note.contents.as_deref(), Some("Completed"));
        let AnnotationPayload::Text {
            state, state_model, ..
        } = &note.payload
        else {
            panic!("a text annotation");
        };
        let says = (state.as_deref(), state_model.as_deref());
        assert_eq!(says, (Some("Completed"), Some("Review")));
        let before = note
            .in_reply_to
            .and_then(|before| annotate::read(&editor, before));
        let before = before.expect("the state before");
        assert_eq!(before.contents.as_deref(), Some("Accepted"));
        assert_eq!(before.in_reply_to, Some(object(18)));
    }
}

/// A comment that its page holds in place has a state set by a note that names it, and so
/// has the next state of a note that is held in place.
#[test]
fn a_comment_that_is_held_in_place_has_states() {
    let file = pdf_file(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Resources << >> /Annots [\
          << /Type /Annot /Subtype /Circle /Rect [10 10 40 40] /Contents (Here) >> 4 0 R \
          << /Type /Annot /Subtype /Text /Rect [9 9 9 9] /T (Ada) /IRT 4 0 R \
          /State (Accepted) /StateModel (Review) >>] >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Square /Rect [50 50 90 90] /Contents (There) >>".to_vec(),
    ]);
    let document = Document::open(file.clone()).expect("the fixture opens");
    let mut editor = document.editor();
    let here = review::over(&editor).comments[0].index;
    let here = annotate::reference_of(&mut editor, 0, here).expect("the circle");
    for comment in [here, object(4)] {
        review::set_state(&mut editor, comment, "Ada", State::Completed, day(1)).expect("set");
    }
    let expected = ["Here (-) [Ada: Completed]", "There (-) [Ada: Completed]"];
    assert_eq!(told(&review::over(&editor)), expected);
    for saved in saved("held in place", &file, &editor) {
        assert_eq!(told(&review::of(&saved)), expected);
        // Two notes were added, and the one that stood in the page is an object now.
        assert_eq!(saved.page(0).expect("the page").annotations().len(), 5);
    }
}

/// What cannot be set is refused by its entry, and nothing is written.
#[test]
fn a_state_that_cannot_be_set_is_refused() {
    let file = pdf_file(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Resources << >> \
          /Annots [4 0 R 5 0 R 6 0 R] >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Link /Rect [10 10 30 30] /A << /S /URI /URI (x:y) >> >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Text /Rect [10 30 10 30] /IRT 4 0 R /T (Ada) \
          /State (Accepted) /StateModel (Review) /M (D:20260305) >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] >>".to_vec(),
    ]);
    let document = Document::open(file).expect("the fixture opens");
    let mut editor = document.editor();
    let before = review::over(&editor);
    let invalid = |key, fault| AnnotateError::Invalid { key, fault };
    let thirteenth = Date {
        month: 13,
        year: 2027,
        ..day(1)
    };
    for (comment, user, date, expected) in [
        (3, "Ada", day(9), AnnotateError::NoAnnotation),
        (7, "Ada", day(9), AnnotateError::NoAnnotation),
        (99, "Ada", day(9), AnnotateError::NoAnnotation),
        (5, "Ada", day(9), invalid("IRT", Fault::NotAllowed)),
        (6, "Ada", day(9), invalid("IRT", Fault::NotAllowed)),
        (4, "", day(9), invalid("T", Fault::Missing)),
        (4, "Ada", day(4), invalid("M", Fault::OutOfRange)),
        (4, "Ada", thirteenth, invalid("M", Fault::NotAllowed)),
    ] {
        let set = review::set_state(&mut editor, object(comment), user, State::Rejected, date);
        assert_eq!(set, Err(expected), "object {comment}, {user:?}, {date:?}");
        assert!(!editor.is_dirty(), "object {comment}, {user:?}, {date:?}");
    }
    assert_eq!(review::over(&editor), before);
    // An earlier day than another user's, or than the same user's by the other model, is
    // no earlier than this one's.
    for (user, state) in [("Ben", State::Rejected), ("Ada", State::Marked)] {
        review::set_state(&mut editor, object(4), user, state, day(1)).expect("it is set");
    }
}

/// The colours of the annotations of [`shown_and_answering`], each its look's.
const LOOKS: [(&str, [u8; 3], bool); 8] = [
    // What the annotation is, its colour, and whether the page shows it.
    ("a comment", [255, 0, 0], true),
    ("a reply", [0, 255, 0], false),
    ("a reply by its /RT", [0, 0, 255], false),
    ("a subordinate", [255, 255, 0], true),
    ("a reply to the subordinate", [0, 255, 255], false),
    ("an answer to nothing", [255, 0, 255], true),
    ("an answer to a link", [128, 0, 0], true),
    ("a state", [0, 128, 0], false),
];

/// A page of annotations that each have a look of one colour, twenty units wide, in a row
/// from the left: the first a comment, and the others what answers it, or something else.
fn shown_and_answering() -> Vec<u8> {
    let entries = [
        "",
        "/IRT 4 0 R",
        "/IRT 4 0 R /RT /R",
        "/IRT 4 0 R /RT /Group",
        "/IRT 7 0 R /RT /R",
        "/IRT 99 0 R /RT /R",
        "/IRT 12 0 R",
        "/IRT 4 0 R /T (Ada) /State (Accepted) /StateModel (Review)",
    ];
    let count = LOOKS.len() as u32;
    let annots: String = (4..=4 + count).map(|num| format!("{num} 0 R ")).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 20] /Resources << >> \
             /Annots [{annots}] >>"
        )
        .into_bytes(),
    ];
    for (at, entries) in (0u32..).zip(entries) {
        let subtype = if entries.contains("/State") {
            "Text"
        } else {
            "Square"
        };
        let (left, look) = (20 * at, 5 + count + at);
        objects.push(
            format!(
                "<< /Type /Annot /Subtype /{subtype} /F 4 /Rect [{left} 0 {} 20] \
                 /AP << /N {look} 0 R >> {entries} >>",
                left + 20
            )
            .into_bytes(),
        );
    }
    objects.push(
        b"<< /Type /Annot /Subtype /Link /F 4 /Rect [0 0 5 5] /A << /S /URI /URI (x:y) >> >>"
            .to_vec(),
    );
    for (what, colour, _) in LOOKS {
        let colour = colour
            .map(|part| (f64::from(part) / 255.0).to_string())
            .join(" ");
        let content = format!("{colour} rg 0 0 20 20 re f % {what}");
        let entries = "/Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << >>";
        objects.push(stream_object(entries, content.as_bytes()));
    }
    pdf_file(&objects)
}

/// The colour of the middle of each of [`LOOKS`] on the first page of `document`.
fn colours(document: &Document, options: &RenderOptions) -> Vec<[u8; 3]> {
    let drawn = document.page(0).expect("the page").render(options);
    let middle = |at: usize| {
        let at = 10 * drawn.stride + (20 * at + 10) * drawn.components();
        [drawn.data[at], drawn.data[at + 1], drawn.data[at + 2]]
    };
    (0..LOOKS.len()).map(middle).collect()
}

/// **A reply is shown in its thread alone** (Table 170), whatever look it has: no render of
/// its page draws it, on a screen or in a print, nor does a page that is drawn on another,
/// one written as SVG or one that is flattened, and whoever asks for it by itself is told
/// that it is a reply. A comment, a subordinate of its group, and what answers nothing on
/// its page are drawn as ever; and a reply is, once what it answers has gone.
#[test]
fn a_reply_is_drawn_in_its_thread_alone() {
    const PAPER: [u8; 3] = [255, 255, 255];
    let file = shown_and_answering();
    let document = Document::open(file.clone()).expect("the fixture opens");
    let page = document.page(0).expect("the page");
    let shown = LOOKS.map(|(_, colour, is_shown)| if is_shown { colour } else { PAPER });
    let at = |usage| RenderOptions {
        usage,
        ..RenderOptions::at_dpi(72.0)
    };
    for usage in [
        None,
        Some(Usage::View),
        Some(Usage::Print),
        Some(Usage::Export),
    ] {
        assert_eq!(colours(&document, &at(usage)), shown, "{usage:?}");
    }
    let list = page.display_list().render(&at(None));
    assert_eq!(list.data, page.render(&at(None)).data, "a display list");
    let svg = page.to_svg(&SvgOptions::default()).markup;
    for (index, (what, colour, is_shown)) in LOOKS.iter().enumerate() {
        let alone = page.render_annotation(index, &at(None));
        let text = page.annotation_text(index).map(|_| ());
        if *is_shown {
            let alone = alone.expect(what);
            assert_eq!(alone.data[..3], colour[..], "{what}");
            assert_eq!(text, Ok(()), "{what}");
        } else {
            let why = NotDrawn::Reply;
            let refused = RenderPartError::AnnotationNotDrawn { index, why };
            assert_eq!(alone.map(|_| ()), Err(refused.clone()), "{what}");
            assert_eq!(text, Err(refused), "{what}");
        }
        let [r, g, b] = colour;
        let written = svg.contains(&format!("#{r:02x}{g:02x}{b:02x}"));
        assert_eq!(written, *is_shown, "{what}, as SVG");
    }

    // The page drawn on a page of another document.
    let mut other = tinker_pdf::DocumentBuilder::new();
    other.add_page(160.0, 20.0, |_| {});
    let other = other.finish();
    let mut editor = Document::open(other.clone()).expect("it opens").editor();
    let placed = editor.import_shown_pages(document.cos(), &[0]);
    let placed = placed.expect("the page as a form")[0];
    editor
        .stamp(0, placed, StampPlacement::Over)
        .expect("it is stamped");
    for placed in saved("a page of comments, placed", &other, &editor) {
        assert_eq!(colours(&placed, &at(None)), shown, "placed");
    }

    // Flattened: what is seen is content, what replied to it has gone with it, and what is
    // left are the link and nothing else.
    let mut editor = document.editor();
    let done = editor
        .flatten(&[0], FlattenPolicy::default())
        .expect("a page");
    assert_eq!((done.painted, done.taken, done.kept.len()), (4, 4, 1));
    for flattened in saved("a page of comments, flattened", &file, &editor) {
        assert_eq!(colours(&flattened, &at(None)), shown, "flattened");
        let left = flattened.page(0).expect("the page").annotations();
        let kinds: Vec<_> = left.iter().map(|one| one.kind.clone()).collect();
        assert_eq!(kinds, [AnnotationKind::Link]);
    }

    // The comment alone taken off the page: two replies and the state answer nothing now,
    // and so does the subordinate. What was redrawn of the page is what a render of it is.
    let mut editor = document.editor();
    let mut dict = (editor.get(object(3)))
        .and_then(|page| page.as_dict().cloned())
        .expect("the page");
    let annots = editor.intern(b"Annots");
    let mut left = dict.get_array(annots).expect("its annotations").to_vec();
    assert_eq!(left.remove(0), Object::Ref(object(4)));
    dict.insert(annots, Object::Array(left));
    editor.put(object(3), Object::Dict(dict));
    let appended = append(&document, &editor, &AppendOptions::default()).expect("an update");
    let mut expected = LOOKS.map(|(_, colour, _)| colour);
    (expected[0], expected[4]) = (PAPER, PAPER);
    let mut redrawn = page.render(&at(None));
    let patch = appended
        .patch(0, &mut redrawn, &at(None))
        .expect("the page");
    let whole = appended
        .document
        .page(0)
        .expect("the page")
        .render(&at(None));
    assert_eq!(colours(&appended.document, &at(None)), expected);
    assert!(redrawn.data == whole.data, "redrawn by {patch:?}");
}

/// Comments to choose from, each saying the letter it is called by, on three pages, and what
/// is a part of them.
fn comments_to_choose_from() -> Vec<u8> {
    let comment = |subtype: &str, said: char, more: &str| {
        format!(
            "<< /Type /Annot /Subtype /{subtype} /Rect [10 10 30 30] /Contents ({said}) {more} >>"
        )
    };
    let state = |user: &str, to: u32, state: &str, model: &str, day: &str| {
        format!(
            "<< /Type /Annot /Subtype /Text /Rect [10 30 10 30] /T ({user}) /IRT {to} 0 R \
             /State ({state}) /StateModel ({model}) /M (D:202603{day}) >>"
        )
    };
    let page = |annots: &str| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Annots [{annots}] >>")
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_owned(),
        page("6 0 R 7 0 R 8 0 R 13 0 R 14 0 R 15 0 R 16 0 R"),
        page("9 0 R 17 0 R 10 0 R 18 0 R 19 0 R"),
        page("11 0 R 12 0 R 20 0 R 21 0 R 22 0 R 23 0 R"),
        comment("Text", 'a', "/T (Ada) /M (D:20260304100000Z)"), // 6
        comment("Text", 'b', "/T (Ben) /M (D:20260305) /IRT 6 0 R"), // 7
        comment("Square", 'c', "/T (Cyd)"),                      // 8
        comment("Caret", 'd', "/T (Ada) /M (D:20260304120000+02'00)"), // 9
        comment("Text", 'e', "/M (last week) /CreationDate (D:20260301)"), // 10
        comment("Highlight", 'f', "/T (ada) /M (D:2026030409)"), // 11
        comment("Ink", 'g', "/T (Ben) /M (D:20260306)"),         // 12
        state("Ben", 6, "Accepted", "Review", "05"),             // 13
        state("Ben", 13, "Rejected", "Review", "06"),            // 14
        state("Cyd", 6, "Marked", "Marked", "07"),               // 15
        state("Ada", 8, "Completed", "Review", "05"),            // 16
        // One of the group of `d`, which is a caret.
        comment("StrikeOut", '-', "/T (Nobody) /IRT 9 0 R /RT /Group"), // 17
        state("Ben", 9, "None", "Review", "05"),                        // 18
        state("Cyd", 10, "Accepted", "Review", "05"),                   // 19
        state("Ada", 12, "Rejected", "Review", "08"),                   // 20
        state("Ben", 12, "Accepted", "Review", "07"),                   // 21
        state("Ada", 12, "Marked", "Marked", "07"),                     // 22
        state("Ada", 22, "Unmarked", "Marked", "08"),                   // 23
    ];
    pdf_file(&objects.map(String::into_bytes))
}

/// **Comments are chosen and put in order** by who made them, when, what they are, the state
/// they are in and their page. Each row asks for some, in an order, and has the letters of
/// those it is to get.
#[test]
fn comments_filter_and_sort() {
    let document = Document::open(comments_to_choose_from()).expect("the fixture opens");
    let review = review::of(&document);
    let all = Filter::default;
    let by = |names: &[&str]| Filter {
        authors: names.iter().map(|name| (*name).to_owned()).collect(),
        ..all()
    };
    let between = |from: Option<&str>, until: Option<&str>| {
        let date = |text: &str| tinker_pdf_cos::parse_date(text).expect("a date");
        Filter {
            from: from.map(date),
            until: until.map(date),
            ..all()
        }
    };
    let of = |kinds: &[AnnotationKind]| Filter {
        kinds: kinds.to_vec(),
        ..all()
    };
    let in_state = |states: &[State], user: Option<&str>| Filter {
        states: states.to_vec(),
        user: user.map(str::to_owned),
        ..all()
    };
    let on = |pages: &[u32]| Filter {
        pages: pages.to_vec(),
        ..all()
    };
    let replies = |replies: bool| Filter {
        replies: Some(replies),
        ..all()
    };
    let (up, down) = (SortBy::ascending, SortBy::descending);
    let (reviewed, marked) = (StateModel::Review, StateModel::Marked);
    let ten = "D:20260304110000+01'00";
    let table: Vec<(Filter, Vec<SortBy>, &str)> = vec![
        (all(), vec![], "abcdefg"),
        (by(&["Ada"]), vec![], "ad"),
        (by(&["Ben", "Ada", "Zoe"]), vec![], "abdg"),
        (by(&["ada"]), vec![], "f"),
        (by(&[""]), vec![], "e"),
        (between(Some(ten), None), vec![], "abdg"),
        (between(None, Some(ten)), vec![], "adef"),
        (between(Some(ten), Some(ten)), vec![], "ad"),
        (between(Some("D:2027"), None), vec![], ""),
        (of(&[AnnotationKind::Text]), vec![], "abe"),
        (of(&[AnnotationKind::StrikeOut]), vec![], "d"),
        (
            of(&[AnnotationKind::Ink, AnnotationKind::Highlight]),
            vec![],
            "fg",
        ),
        (in_state(&[State::Rejected], None), vec![], "ag"),
        (in_state(&[State::Accepted], None), vec![], "eg"),
        (
            in_state(&[State::Accepted, State::Completed], None),
            vec![],
            "ceg",
        ),
        (in_state(&[State::None], None), vec![], "bdf"),
        (in_state(&[State::Marked], None), vec![], "a"),
        (in_state(&[State::Unmarked], None), vec![], "bcdefg"),
        (in_state(&[State::Cancelled], None), vec![], ""),
        (in_state(&[State::Accepted], Some("Ben")), vec![], "g"),
        (in_state(&[State::None], Some("Ben")), vec![], "bcdef"),
        (in_state(&[State::Rejected], Some("Nobody")), vec![], ""),
        (on(&[1]), vec![], "de"),
        (on(&[2, 0, 7]), vec![], "abcfg"),
        (replies(true), vec![], "b"),
        (replies(false), vec![], "acdefg"),
        (all(), vec![up(SortKey::Page)], "abcdefg"),
        (all(), vec![down(SortKey::Page)], "fgdeabc"),
        (all(), vec![up(SortKey::Author)], "adbgcfe"),
        (all(), vec![down(SortKey::Author)], "fcbgade"),
        (all(), vec![up(SortKey::Date)], "efadbgc"),
        (all(), vec![down(SortKey::Date)], "gbadfec"),
        (all(), vec![up(SortKey::Subtype)], "dfgcabe"),
        (all(), vec![up(SortKey::State(reviewed))], "bdfeagc"),
        (all(), vec![down(SortKey::State(reviewed))], "cagebdf"),
        (all(), vec![up(SortKey::State(marked))], "bcdefga"),
        (
            all(),
            vec![up(SortKey::Author), down(SortKey::Date)],
            "adgbcfe",
        ),
        (
            all(),
            vec![down(SortKey::State(marked)), down(SortKey::Page)],
            "afgdebc",
        ),
        (
            Filter {
                pages: vec![0, 1],
                replies: Some(false),
                ..by(&["Ada", "Ben"])
            },
            vec![down(SortKey::Page), up(SortKey::Date)],
            "da",
        ),
        (
            in_state(&[State::Rejected], None),
            vec![down(SortKey::Date)],
            "ga",
        ),
    ];
    for (filter, order, expected) in &table {
        let chosen = review.select(filter, order).into_iter();
        let said = chosen.map(|place| {
            let comment = review.comments.get(place).expect("a place in the review");
            assert!(filter.admits(comment), "{filter:?}");
            comment.annotation.contents.clone().expect("a letter")
        });
        assert_eq!(said.collect::<String>(), *expected, "{filter:?}\n{order:?}");
    }
}
