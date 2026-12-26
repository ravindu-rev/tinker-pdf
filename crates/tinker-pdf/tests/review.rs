//! The comments of a document (`tinker_pdf::review`): the threads they stand in, the
//! states reviewers have given them, and where a page shows what answers another
//! annotation (ISO 32000-1 12.5.6.2 and 12.5.6.3).
//!
//! A page's comments are said in a few lines, one a comment, indented by how deep it is in
//! its thread: what it says, who says it, the state each user has it in and how many
//! subordinates its group has.

mod look_support;
mod pdfa_support;
mod render_support;
mod written_support;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use look_support::{pdf_file, stream_object};
use tinker_pdf::annotate::{self, AnnotateError, Fault};
use tinker_pdf::review::{
    self, Comment, Filter, MigrateError, Migrated, MigratedComment, Review, SortBy, SortKey, State,
    StateChange, StateModel, Subordinate, Summary, SummaryError,
};
use tinker_pdf::typeset::{TextFont, TextStyle};
use tinker_pdf::write::{append, AppendOptions};
use tinker_pdf::{
    Action, Annotation, AnnotationKind, AnnotationPayload, ArchivalLevel, ArchivalPart,
    ArchivalProfile, CompareError, ComparedDocument, Date, DestKind, Destination, DeviceSpace,
    Document, DocumentBuilder, DocumentError, Encryption, FlattenPolicy, LabelStyle, NotDrawn,
    PageLabelRange, ReadingDirection, RenderOptions, RenderPartError, StampPlacement, StructKid,
    SvgOptions, Usage, ViewerPreferences,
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
        page(annots(20..=23)).replacen("/Page ", "/Page /Rotate 90 ", 1),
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

    // The first of them as a host makes it.
    let read = review::over(&editor).comments.remove(0);
    let mut own = Comment::new(0, read.index, read.annotation.clone());
    let mut change = StateChange::new(State::Completed, read.changes[0].index);
    change.user = Some("Ada".to_owned());
    (change.date, change.note) = (Some(day(1)), read.changes[0].note);
    own.changes.push(change);
    assert_eq!(own, read);
    let subordinate = Subordinate::new(4, read.annotation.clone());
    assert_eq!(
        (subordinate.index, subordinate.annotation),
        (4, read.annotation)
    );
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

/// How large the pages of a summary are here, and how much of them is left free.
const SIZE: (f64, f64) = (320.0, 400.0);
const MARGIN: f64 = 30.0;

/// A committed face, whole.
fn face() -> TextFont {
    let path = "../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf";
    let path = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    TextFont::new(std::fs::read(path).expect("a committed face")).expect("a face")
}

/// A summary in the face, small, on pages of the size.
fn summary() -> Summary {
    let mut summary = Summary::new(&TextStyle::new(&face(), 8.0));
    summary.heading = Some(("Comments".into(), TextStyle::new(&face(), 14.0)));
    summary.size = Some(SIZE);
    summary.margins = [MARGIN; 4];
    summary
}

/// What page `index` says, line by line, each with where it is.
fn lines(document: &Document, index: u32) -> Vec<(String, (f64, f64, f64, f64))> {
    let text = document.page(index).expect("the page").text();
    let lines = text.lines().into_iter().map(|line| {
        let drawn = line.chars.iter().filter(|c| !c.inserted);
        let bounds = drawn.map(|c| c.quad.bounds());
        let around = bounds.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
        (
            line.text.trim_end().to_owned(),
            around.expect("a line of something"),
        )
    });
    lines.collect()
}

/// A link: the lines that are in it, one after the other, and where it goes, the page and
/// what of it is at the upper left corner of the window.
type Linked = (String, u32, (Option<f64>, Option<f64>));

/// The links of page `index` from its top, and what it says outside of them.
fn linked(document: &Document, index: u32) -> (Vec<Linked>, Vec<String>) {
    let mut lines = lines(document, index);
    let links = document.page(index).expect("the page").links();
    let links = links.iter().map(|link| {
        let rect = &link.rect;
        let inside = |(x0, y0, x1, y1): (f64, f64, f64, f64)| {
            let near = 0.01;
            x0 > rect.x0 - near && x1 < rect.x1 + near && y0 > rect.y0 - near && y1 < rect.y1 + near
        };
        let mut said = Vec::new();
        lines.retain(|(line, at)| {
            let of_it = inside(*at);
            said.extend(of_it.then(|| line.clone()));
            !of_it
        });
        let Some(Action::GoTo(Destination::Explicit {
            page_index: Some(page),
            kind: DestKind::Xyz { left, top, .. },
            ..
        })) = link.target
        else {
            panic!("{said:?} goes to {:?}", link.target);
        };
        (said.join(" / "), page, (left, top))
    });
    let links = links.collect();
    (links, lines.into_iter().map(|(line, _)| line).collect())
}

/// **A summary has every comment once, and each goes to its place**: with its page, who made
/// it, what it is, what it says and the states it is in, the replies to it under it. Its
/// link goes to the corner of what begins the thread, on the page the summary names, which
/// is where that is once the pages of the summary are in the document, before it or after.
#[test]
fn the_summary_lists_every_comment_once() {
    let file = threads();
    let document = Document::open(file.clone()).expect("the fixture opens");
    let count = review::of(&document).comments.len();
    // What each says, its page, and the corner of what begins its thread, as the page is
    // shown: the last is turned by a quarter.
    let (square, note, turned) = ((40.0, 80.0), (10.0, 190.0), (10.0, 170.0));
    let listed = [
        (
            "Ada, Square / Is this the right figure? / Ben: Completed; Cyd: Rejected",
            0,
            square,
        ),
        ("Ben / It is not. / Ada: Accepted", 0, square),
        ("Ada / Then please change it.", 0, square),
        ("Cyd / I will do it.", 0, square),
        ("Eve, Text / And this one?", 0, note),
        ("Ada, Text / An answer to nothing", 2, turned),
        ("Ben, Text / To the other page", 2, turned),
        ("Eve / To that", 2, turned),
        ("Ben, 2026-03-01 00:00, Text / Accepted", 2, turned),
    ];
    assert_eq!(listed.len(), count);
    for index in [0, 1, 3] {
        let mut editor = document.editor();
        let inserted = summary().insert(&mut editor, index).expect("comments");
        assert_eq!(inserted.comments, count);
        assert_eq!((inserted.missing, inserted.unread), (vec![], None));
        let pages = inserted.pages;
        assert_eq!(pages, index..index + 1);
        let expected: Vec<Linked> = listed
            .iter()
            .map(|(said, page, (left, top))| {
                let page = page + if *page >= index { 1 } else { 0 };
                let said = format!("Page {}, {said}", page + 1);
                (said, page, (Some(*left), Some(*top)))
            })
            .collect();
        for saved in saved("a summary", &file, &editor) {
            assert_eq!(saved.page_count(), 4);
            let (links, others) = linked(&saved, index);
            assert_eq!(links, expected, "before page {index}");
            assert_eq!(
                others,
                ["Comments"],
                "nothing but the heading is no comment"
            );
            // The comments are those there were, and a reply is further in than what it
            // answers.
            assert_eq!(review::of(&saved).comments.len(), count);
            let starts = saved.page(index).expect("the summary").links();
            let starts: Vec<f64> = starts.iter().map(|link| link.rect.x0 - MARGIN).collect();
            assert_eq!(starts, [0.0, 18.0, 36.0, 18.0, 0.0, 0.0, 0.0, 18.0, 0.0]);
        }
    }
}

/// The threads a summary has are those the filter admits a comment of, whole, in the order
/// that is asked for; and what a page, a kind and a state are called is the caller's to say.
#[test]
fn a_summary_is_of_the_threads_and_in_the_order_asked_for() {
    let document = Document::open(comments_to_choose_from()).expect("the fixture opens");
    let listed = |change: &dyn Fn(&mut Summary)| {
        let mut summary = summary();
        summary.heading = None;
        change(&mut summary);
        let mut editor = document.editor();
        let inserted = summary.insert(&mut editor, 3).expect("comments");
        let made = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
        let (links, others) = linked(&made, 3);
        assert_eq!((links.len(), others.len()), (inserted.comments, 0));
        links.into_iter().map(|(said, ..)| said).collect::<Vec<_>>()
    };
    let by_ben = |summary: &mut Summary| {
        summary.filter.authors = vec!["Ben".into()];
        summary.order = vec![SortBy::descending(SortKey::Date)];
    };
    let ink = "Page 3, Ben, 2026-03-06 00:00, Ink / g / Ada: Rejected; Ben: Accepted";
    let thread = [
        "Page 1, Ada, 2026-03-04 10:00Z, Text / a / Ben: Rejected; Cyd: Marked",
        "Page 1, Ben, 2026-03-05 00:00 / b",
    ];
    assert_eq!(listed(&by_ben), [ink, thread[0], thread[1]]);

    let in_german = |summary: &mut Summary| {
        by_ben(summary);
        summary.filter.replies = Some(false);
        summary.page = "S. {}".into();
        summary.kinds = vec![(AnnotationKind::Ink, "Skizze".into())];
        summary.states = vec![
            (State::Rejected, "abgelehnt".into()),
            (State::Accepted, "angenommen".into()),
        ];
    };
    let ink = "S. 3, Ben, 2026-03-06 00:00, Skizze / g / Ada: abgelehnt; Ben: angenommen";
    assert_eq!(listed(&in_german), [ink]);
    // A group says once what it is, by its primary, and a time in its own zone.
    let caret = |summary: &mut Summary| summary.filter.kinds = vec![AnnotationKind::StrikeOut];
    let caret = listed(&caret);
    assert_eq!(caret, ["Page 2, Ada, 2026-03-04 12:00+02:00, Caret / d"]);
}

/// A comment that a page has no more room for starts the next, and one longer than a page
/// goes on over as many as it takes, a link on each; and the number a page is called by is
/// the one it has when they are all in the document, or its label.
#[test]
fn a_long_summary_goes_on_from_page_to_page() {
    let mut builder = DocumentBuilder::new();
    for _ in 0..9 {
        builder.add_page(SIZE.0, SIZE.1, |_| {});
    }
    let file = builder.finish();
    let plain = Document::open(file.clone()).expect("a built document opens");
    let mut editor = plain.editor();
    let words = |count: usize| vec!["words"; count].join(" ");
    let long = format!("{}\n{}", words(700), words(700));
    for page in 0..9u32 {
        let said = if page == 4 { long.clone() } else { words(60) };
        let note = Annotation::text((40.0, 300.0, 60.0, 320.0), &said);
        annotate::add(&mut editor, page, &note).expect("a note");
    }
    let [reviewed, _] = saved("nine pages of comments", &file, &editor);
    for labelled in [false, true] {
        let mut editor = reviewed.editor();
        if labelled {
            let range = PageLabelRange {
                first_page: 0,
                style: LabelStyle::RomanLower,
                prefix: None,
                start: 1,
            };
            editor.set_page_labels(&[range]).expect("writable");
        }
        let inserted = summary().insert(&mut editor, 2).expect("comments");
        let count = inserted.pages.len();
        assert!(count > 3, "{count} pages");
        let [made, _] = saved("a long summary", reviewed.cos().bytes(), &editor);
        assert_eq!(made.page_count() as usize, 9 + count);

        // The parts of one comment, put together.
        let mut comments: Vec<(u32, Vec<String>, usize)> = Vec::new();
        for page in inserted.pages {
            let (links, others) = linked(&made, page);
            assert_eq!(others.len(), usize::from(page == 2), "{others:?}");
            for (said, to, _) in links {
                let said = said.split(" / ").map(str::to_owned);
                match comments.last_mut().filter(|(last, ..)| *last == to) {
                    Some((_, all, parts)) => {
                        all.extend(said);
                        *parts += 1;
                    }
                    None => comments.push((to, said.collect(), 1)),
                }
            }
        }
        assert_eq!(comments.len(), 9);
        let labels = made.page_labels();
        for (place, (to, said, parts)) in (0u32..).zip(&comments) {
            let page = if place < 2 {
                place
            } else {
                place + count as u32
            };
            assert_eq!(*to, page);
            let called = match labels.get(page as usize) {
                Some(label) => label.clone(),
                None => (page + 1).to_string(),
            };
            let (about, said) = said.split_first().expect("what is said of it");
            assert_eq!(*about, format!("Page {called}, Text"));
            let expected = if place == 4 { words(1400) } else { words(60) };
            assert_eq!(said.join(" "), expected);
            assert_eq!(*parts > 1, place == 4, "{parts} parts of {place}");
        }
    }
}

/// Read from the right, the comments start at the right, and the replies as far in from
/// there.
#[test]
fn a_summary_of_a_right_to_left_document_is_mirrored() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(SIZE.0, SIZE.1, |_| {});
    let file = builder.finish();
    let document = Document::open(file.clone()).expect("a built document opens");
    let mut editor = document.editor();
    let preferences = ViewerPreferences {
        direction: Some(ReadingDirection::RightToLeft),
        ..ViewerPreferences::default()
    };
    assert!(editor.set_viewer_preferences(&preferences));
    let note = Annotation::text((40.0, 300.0, 60.0, 320.0), "שלום");
    let note = annotate::add(&mut editor, 0, &note).expect("a note");
    annotate::add(&mut editor, 0, &Annotation::reply(note, "תודה")).expect("a reply");
    let mut summary = summary();
    (summary.heading, summary.page) = (None, "{}".into());
    summary.insert(&mut editor, 1).expect("comments");
    let [made, _] = saved("a summary from the right", &file, &editor);
    let ends = lines(&made, 1);
    let ends: Vec<(&str, f64)> = ends
        .iter()
        .map(|(said, (_, _, right, _))| (said.as_str(), SIZE.0 - MARGIN - right))
        .collect();
    for ((said, end), (expected, start)) in
        ends.iter()
            .zip([("1, Text", 0.0), ("שלום", 0.0), ("1", 18.0), ("תודה", 18.0)])
    {
        assert_eq!(*said, expected);
        assert!((end - start).abs() < 0.5, "{said} ends at {end}");
    }
    assert_eq!(ends.len(), 4);
}

/// The summary of a tagged document is in its structure, where it is read, and breaks none
/// of the rules that kept: a list in which the replies to a comment are one of their own.
#[test]
fn a_summary_is_tagged_in_a_tagged_document() {
    let mut builder = DocumentBuilder::new();
    builder.set_language("en");
    builder.add_base_font(b"F", b"Helvetica");
    for page in 0..2 {
        builder.add_page(SIZE.0, SIZE.1, |drawn| {
            drawn.tagged(b"P", |drawn| {
                drawn.text(b"F", 12.0, 40.0, 40.0, &format!("Page {page}"));
            });
        });
    }
    let file = builder.finish();
    let document = Document::open(file.clone()).expect("a built document opens");
    let mut editor = document.editor();
    let mut add = |page: u32, comment: Annotation| {
        annotate::add(&mut editor, page, &comment).expect("a comment")
    };
    let first = add(0, Annotation::text((40.0, 300.0, 60.0, 320.0), "First"));
    let reply = add(0, Annotation::reply(first, "Reply"));
    add(0, Annotation::reply(reply, "To that"));
    add(0, Annotation::reply(first, "Another"));
    add(1, Annotation::text((40.0, 300.0, 60.0, 320.0), "Second"));
    let kinds = |document: &Document| {
        let findings = document.validate_pdfua().findings.into_iter();
        let kinds = findings.map(|finding| format!("{:?}", finding.kind));
        kinds.collect::<Vec<_>>()
    };
    let [reviewed, _] = saved("a tagged document of comments", &file, &editor);

    summary().insert(&mut editor, 1).expect("comments");
    let [made, _] = saved("a tagged summary", &file, &editor);
    assert_eq!(kinds(&made), kinds(&reviewed));
    let tree = made.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    let read = tree.text_for_page(1, &made.page(1).expect("the summary").text());
    assert_eq!((read.orphans, read.warnings.len()), (0, 0));
    let mut order = Vec::new();
    outline_of(&tree.kids, &mut order);
    let expected = "Document( P L( Caption LI( LBody( P( Link+ ) L( LI( LBody( P( Link+ ) \
                    L( LI( LBody( P( Link+ ) ) ) ) ) ) LI( LBody( P( Link+ ) ) ) ) ) ) \
                    LI( LBody( P( Link+ ) ) ) ) P )";
    assert_eq!(order.join(" "), expected);
}

/// Each element of the tree, those in it between a pair of brackets, a `+` after one that
/// holds an annotation.
fn outline_of(kids: &[StructKid], out: &mut Vec<String>) {
    for kid in kids {
        let StructKid::Element(element) = kid else {
            continue;
        };
        let mut kids = element.kids.iter();
        let annotated = kids.any(|kid| matches!(kid, StructKid::Object(_)));
        let mut inside = Vec::new();
        outline_of(&element.kids, &mut inside);
        let mark = if annotated { "+" } else { "" };
        let open = if inside.is_empty() { "" } else { "(" };
        out.push(format!("{}{mark}{open}", element.standard_type));
        if !inside.is_empty() {
            out.extend(inside);
            out.push(")".to_owned());
        }
    }
}

/// A summary drawn into a document that claims to be PDF/A leaves it one.
#[test]
fn a_summary_keeps_an_archival_claim() {
    let mut builder = DocumentBuilder::archival(ArchivalProfile {
        part: ArchivalPart::Two,
        level: Some(ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "Custom".to_owned(),
        language: None,
    });
    builder.add_page(SIZE.0, SIZE.1, |page| page.raw(b"0 0 1 rg 9 9 9 9 re f"));
    let file = builder.finish_archival().expect("nothing is refused");
    let document = Document::open(file.clone()).expect("a built document opens");
    let mut editor = document.editor();
    let mut note = Annotation::square((40.0, 300.0, 60.0, 320.0));
    note.colour = Some(vec![0.0, 0.0, 1.0]);
    annotate::add(&mut editor, 0, &note).expect("a square");
    summary().insert(&mut editor, 1).expect("a comment");
    for made in saved("an archival summary", &file, &editor) {
        let verdict = made.validate_pdfa();
        assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
    }
}

/// What cannot be made is refused by name, and changes nothing.
#[test]
fn a_summary_that_cannot_be_made_is_refused() {
    let document = Document::open(comments_to_choose_from()).expect("the fixture opens");
    let refused = |summary: &Summary, index: u32| {
        let mut editor = document.editor();
        let refusal = summary.insert(&mut editor, index).expect_err("refused");
        assert!(!editor.is_dirty(), "{refusal}");
        refusal
    };
    let none = refused(&summary(), 4);
    assert!(
        matches!(none, SummaryError::NoSuchPlace { index: 4, pages: 3 }),
        "{none}"
    );
    let mut of_nobody = summary();
    of_nobody.filter.authors = vec!["Nobody".into()];
    assert!(matches!(refused(&of_nobody, 0), SummaryError::NoComments));
    for (size, margin, indent) in [
        ((320.0, 60.0), 30.0, 18.0),
        ((62.0, 400.0), 30.0, 18.0),
        ((320.0, 400.0), f64::NAN, 18.0),
        ((320.0, 400.0), 30.0, f64::INFINITY),
    ] {
        let mut small = summary();
        (small.size, small.margins, small.indent) = (Some(size), [margin; 4], indent);
        assert!(
            matches!(refused(&small, 0), SummaryError::NoRoom),
            "{size:?}"
        );
    }
}

// ---- comments brought into a newer version ----------------------------------

/// Four sides: the left one, the bottom, the right one and the top.
type Sides = (f64, f64, f64, f64);

/// A quadrilateral as `/QuadPoints` has it.
type Corners = [f64; 8];

/// Where the words of a document are, each word being there once: its page, which line of
/// that it is on, and its sides.
type Stands = BTreeMap<String, (u32, usize, Sides)>;

fn round(a: Sides, b: Sides) -> Sides {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

fn stands(document: &Document) -> Stands {
    let mut out = Stands::new();
    for index in 0..document.page_count() {
        let text = document.page(index).expect("the page").text();
        for (number, line) in text.lines().into_iter().enumerate() {
            let words = line.chars.split(|c| c.text.trim().is_empty());
            for word in words.filter(|word| !word.is_empty()) {
                let said: String = word.iter().map(|c| c.text.as_str()).collect();
                let sides = word.iter().map(|c| c.quad.bounds()).reduce(round);
                let sides = sides.expect("a word has a letter");
                let twice = out.insert(said, (index, number, sides));
                assert_eq!(twice, None, "a word is there once");
            }
        }
    }
    out
}

/// The sides of `words`, which follow one another, line by line.
fn line_by_line<'w>(stands: &Stands, words: impl IntoIterator<Item = &'w String>) -> Vec<Sides> {
    let mut out: Vec<((u32, usize), Sides)> = Vec::new();
    for word in words {
        let (page, line, sides) = stands[word];
        match out.last_mut() {
            Some((at, around)) if *at == (page, line) => *around = round(*around, sides),
            _ => out.push(((page, line), sides)),
        }
    }
    out.into_iter().map(|(_, sides)| sides).collect()
}

fn corners((x0, y0, x1, y1): Sides) -> Corners {
    [x0, y1, x1, y1, x0, y0, x1, y0]
}

fn widened((x0, y0, x1, y1): Sides, by: f64) -> Sides {
    (x0 - by, y0 - by, x1 + by, y1 + by)
}

fn by((x0, y0, x1, y1): Sides, (across, up): (f64, f64)) -> Sides {
    (x0 + across, y0 + up, x1 + across, y1 + up)
}

fn middle((x0, y0, x1, y1): Sides) -> (f64, f64) {
    ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
}

/// Whether two are one, but for what a file's numbers and the text's are rounded to.
fn alike(a: Sides, b: Sides) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 0.02;
    near(a.0, b.0) && near(a.1, b.1) && near(a.2, b.2) && near(a.3, b.3)
}

/// The sides of the quadrilaterals `annotation` is over.
fn over(annotation: &Annotation) -> Vec<Sides> {
    let quads = match &annotation.payload {
        AnnotationPayload::TextMarkup { quads, .. } => quads,
        AnnotationPayload::Redact { quads, .. } => quads,
        other => panic!("{other:?} is over no text"),
    };
    let sides = |quad: &Corners| {
        let points = quad.chunks_exact(2).map(|p| (p[0], p[1], p[0], p[1]));
        points.reduce(round).expect("four corners")
    };
    quads.iter().map(sides).collect()
}

/// A word of three syllables, another for each number below 125 000.
fn word(number: usize) -> String {
    let syllable = |n: usize| {
        let (c, v) = (n % 10, n / 10 % 5);
        ["b", "d", "f", "g", "k", "l", "m", "n", "r", "s"][c].to_owned()
            + ["a", "e", "i", "o", "u"][v]
    };
    syllable(number % 50) + &syllable(number / 50 % 50) + &syllable(number / 2_500 % 50)
}

/// How a text is set: the most characters of a line and the most lines of a page, and how
/// large it is.
#[derive(Clone, Copy, Debug)]
struct Setting {
    width: usize,
    lines: usize,
    size: f64,
}

/// `paragraphs` set on pages.
fn set(paragraphs: &[Vec<String>], setting: Setting) -> Vec<u8> {
    const TOP: f64 = 720.0;
    let leading = setting.size * 1.25;
    let mut pages: Vec<Vec<(f64, String)>> = vec![Vec::new()];
    let mut y = TOP;
    for paragraph in paragraphs {
        let mut lines: Vec<String> = Vec::new();
        for word in paragraph {
            match lines.last_mut() {
                Some(line) if line.len() + word.len() < setting.width => {
                    line.push(' ');
                    line.push_str(word);
                }
                _ => lines.push(word.clone()),
            }
        }
        for line in lines {
            if pages.last().expect("a page").len() == setting.lines {
                pages.push(Vec::new());
                y = TOP;
            }
            pages.last_mut().expect("a page").push((y, line));
            y -= leading;
        }
        y -= leading * 0.7;
    }
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for lines in &pages {
        builder.add_page(612.0, 792.0, |page| {
            for (y, line) in lines {
                page.text(b"F1", setting.size, 72.0, *y, line);
            }
        });
    }
    builder.finish()
}

/// A paragraph after what was done to it: at its ninth word nothing, a word put in the place
/// of that, two put in after it, or it and the next taken out.
fn edited(paragraph: &[String], number: usize) -> Vec<String> {
    let new = |at: usize| word(50_000 + 10 * number + at);
    let mut words = paragraph.to_vec();
    match number % 4 {
        0 => words[8] = new(0),
        1 => drop(words.splice(9..9, [new(0), new(1)])),
        2 => drop(words.drain(8..10)),
        _ => {}
    }
    words
}

/// What `marked` of the words `old` are in `new`: those that are there, what was put in
/// between two of them, and what is in the place of others; and whether all of them are
/// there.
fn kept(old: &[String], new: &[String], marked: &Range<usize>) -> (Vec<String>, bool) {
    // The words that both have, counted from one in each, and an end at each side.
    let both = old.iter().enumerate().filter_map(|(at, word)| {
        let there = new.iter().position(|other| other == word)?;
        Some((at + 1, there + 1))
    });
    let mut all = vec![(0, 0)];
    all.extend(both);
    all.push((old.len() + 1, new.len() + 1));

    let is_marked = |at: usize| at > 0 && marked.contains(&(at - 1));
    let mut places = BTreeSet::new();
    for pair in all.windows(2) {
        let [(was, is), (next, then)] = [pair[0], pair[1]];
        places.extend(is_marked(was).then_some(is));
        let mut gone = was + 1..next;
        let of_it = match gone.is_empty() {
            true => is_marked(was) && is_marked(next),
            false => gone.all(is_marked),
        };
        if of_it {
            places.extend(is + 1..then);
        }
    }
    let whole = marked.clone().all(|at| new.contains(&old[at]));
    let words = places.into_iter().map(|at| new[at - 1].clone());
    (words.collect(), whole)
}

/// The comment that says `contents`.
fn saying<'r>(review: &'r Review, contents: &str) -> Option<&'r Comment> {
    let mut comments = review.comments.iter();
    comments.find(|comment| comment.annotation.contents.as_deref() == Some(contents))
}

/// **Each comment is on its text in the new version, wherever that went, and one whose text
/// is gone is said to be and is nowhere.** The versions are generated: paragraphs of a
/// sentence each, its words nowhere else, of which the second version has some moved, some
/// taken out, one put in and words of others changed, set in lines of the same width and of
/// others, on as many pages and on more. Every paragraph has comments on some of its words, and where those are
/// in the second version is told by its own text.
#[test]
fn comments_follow_their_text() {
    let sentence = |from: usize, words: usize| -> Vec<String> {
        let end = |at: usize| if at + 1 == words { "." } else { "" };
        (0..words).map(|at| word(from + at) + end(at)).collect()
    };
    let text: Vec<Vec<String>> = (0..14).map(|at| sentence(30 * at, 30)).collect();
    // The fifth and the thirteenth are taken out; the sixth, the eleventh and the ninth stand
    // before some that they came after.
    let order = [0, 1, 5, 2, 3, 6, 10, 7, 9, 11, 8, 13];
    let mut new: Vec<Vec<String>> = order.map(|at| edited(&text[at], at)).to_vec();
    new.insert(4, sentence(60_000, 25));

    let setting = |width, lines, size| Setting { width, lines, size };
    let pairs = [
        [setting(62, 24, 11.0), setting(62, 24, 11.0)],
        [setting(62, 24, 11.0), setting(41, 30, 11.0)],
        [setting(48, 40, 10.0), setting(70, 17, 9.0)],
    ];
    for [was_set, is_set] in pairs {
        let old = written_support::authored("the old version", set(&text, was_set));
        let was = stands(&old);
        let mut editor = old.editor();
        let mut marks = Vec::new();
        for (number, paragraph) in text.iter().enumerate() {
            for marked in [3..6, 7..11, 8..9, 8..10, 20..28] {
                // A comment is on one page.
                let page = was[&paragraph[marked.start]].0;
                let on_it = |at: &usize| was[&paragraph[*at]].0 == page;
                let marked = marked.start..marked.clone().take_while(on_it).last().unwrap() + 1;
                let quads = line_by_line(&was, &paragraph[marked.clone()]);
                let quads: Vec<Corners> = quads.into_iter().map(corners).collect();
                let mut markup = match marks.len() % 4 {
                    0 => Annotation::highlight(&quads),
                    1 => Annotation::underline(&quads),
                    2 => Annotation::squiggly(&quads),
                    _ => Annotation::strike_out(&quads),
                };
                let said = format!("{number}: {marked:?}");
                markup.contents = Some(said.clone());
                markup.title = Some("Ada".into());
                markup.colour = Some(vec![1.0, 0.8, 0.0]);
                markup.unique_name = (marks.len() % 2 == 0).then(|| format!("mark {said}"));
                annotate::add(&mut editor, page, &markup).expect("it is added");
                marks.push((number, marked, said, markup));
            }
        }
        let [old, _] = saved("the old version", old.cos().bytes(), &editor);

        let file = set(&new, is_set);
        let version = written_support::authored("the new version", file.clone());
        let is = stands(&version);
        let mut editor = version.editor();
        let migration = review::migrate(&old, &mut editor).expect("both can be read");
        assert_eq!((migration.unread, &migration.warnings[..]), (None, &[][..]));
        assert_eq!(migration.comments.len(), marks.len());
        // Nothing asks for another look than it has.
        for page in 0..editor.page_count() {
            assert_eq!(annotate::refresh(&mut editor, page), Ok(Vec::new()));
        }
        let after =
            saved("the comments in the new version", &file, &editor).map(|d| review::of(&d));

        let mut placed = 0;
        for (number, marked, said, markup) in &marks {
            let context = format!("{was_set:?} to {is_set:?}, {said}");
            let became = migration
                .comments
                .iter()
                .find(|migrated| migrated.comment.annotation.contents.as_ref() == Some(said));
            let became = &became.expect("every comment is reported").became;
            let there = order.iter().position(|at| at == number);
            let paragraph = there.map(|_| edited(&text[*number], *number));
            let (words, whole) = kept(&text[*number], &paragraph.unwrap_or_default(), marked);
            // The page that has the most of them, the first of those that have as many.
            let page_of = |word: &String| is[word].0;
            let on = |page: u32| words.iter().filter(move |word| page_of(word) == page);
            let page = (0..editor.page_count())
                .rev()
                .max_by_key(|page| on(*page).count());
            let page = page.filter(|page| on(*page).count() > 0);
            let Some(page) = page else {
                assert_eq!(*became, Migrated::Deleted, "{context}");
                for review in &after {
                    assert_eq!(saying(review, said), None, "{context}");
                }
                continue;
            };
            placed += 1;
            let whole = whole && on(page).count() == words.len();
            let Migrated::Placed {
                page: there,
                whole: all,
                ..
            } = became
            else {
                panic!("{context}: {became:?}");
            };
            assert_eq!((*there, *all), (page, whole), "{context}");
            for review in &after {
                let comment = saying(review, said).expect("the comment is there");
                let annotation = &comment.annotation;
                assert_eq!(comment.page, page, "{context}");
                assert_eq!(annotation.kind, markup.kind, "{context}");
                assert_eq!(annotation.title, markup.title, "{context}");
                assert_eq!(annotation.colour, markup.colour, "{context}");
                assert_eq!(annotation.unique_name, markup.unique_name, "{context}");
                assert!(annotation.has_appearance, "{context}");
                let (over, expected) = (over(annotation), line_by_line(&is, on(page)));
                let mut pairs = over.iter().zip(&expected);
                let are_one = over.len() == expected.len() && pairs.all(|(a, b)| alike(*a, *b));
                assert!(are_one, "{context}: {over:?} is not {expected:?}");
            }
        }
        // Two paragraphs are gone, and with the words of three others two comments each.
        assert_eq!(marks.len() - placed, 2 * 5 + 3 * 2);
        for review in &after {
            assert_eq!(review.comments.len(), placed);
        }
    }
}

/// A page of lines of text, each where it starts.
type Lines<'t> = &'t [(f64, f64, &'t str)];

/// A document of pages of text, 11 points large, each with what else is drawn on it.
fn typed(pages: &[(Lines<'_>, &str)]) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for (lines, drawn) in pages {
        builder.add_page(612.0, 792.0, |page| {
            for (x, y, line) in *lines {
                page.text(b"F1", 11.0, *x, *y, line);
            }
            page.raw(drawn.as_bytes());
        });
    }
    builder.finish()
}

const DRAFT: Lines<'static> = &[
    (72.0, 700.0, "alpha bravo charlie delta echo"),
    (72.0, 686.0, "foxtrot golf hotel india juliet"),
    (72.0, 672.0, "kilo lima mike november oscar"),
    (72.0, 620.0, "papa quebec romeo sierra tango"),
    (72.0, 606.0, "uniform victor whiskey xray yankee"),
];

/// [`DRAFT`] a page further on, in shorter lines elsewhere, the second paragraph gone.
const NEXT: [Lines<'static>; 2] = [
    &[
        (72.0, 700.0, "amber beryl coral dolomite emerald"),
        (72.0, 686.0, "feldspar garnet hematite iolite jasper"),
    ],
    &[
        (120.0, 500.0, "alpha bravo charlie"),
        (120.0, 486.0, "delta echo foxtrot golf"),
        (120.0, 472.0, "hotel india juliet kilo"),
        (120.0, 458.0, "lima mike november oscar"),
    ],
];

/// How far the word `word` goes from the one version to the other.
fn shift([was, is]: &[Stands; 2], word: &str) -> (f64, f64) {
    let ((_, _, was), (_, _, is)) = (was[word], is[word]);
    (is.0 - was.0, is.1 - was.1)
}

/// **Every kind of comment goes with the text it is on or by**: a shape is drawn round its
/// words as it was, though they are set in other lines, and what else is on a word, points at
/// one or stands beside its line goes as that does. What is on the paragraph that is gone, or
/// beside it, is nowhere.
#[test]
fn comments_of_every_kind_go_with_their_text() {
    let old = written_support::authored("a draft", typed(&[(DRAFT, "")]));
    let new = typed(&[(NEXT[0], ""), (NEXT[1], "")]);
    let version = written_support::authored("the next draft", new.clone());
    let where_words = [stands(&old), stands(&version)];
    let was = |word: &str| where_words[0][word].2;
    let both = |a: &str, b: &str, version: usize| {
        let words = &where_words[version];
        round(words[a].2, words[b].2)
    };
    let shift = |word: &str| shift(&where_words, word);
    let look = "0 0 0 rg /Helv 9 Tf";

    let mut comments: Vec<(&str, Annotation, Sides)> = Vec::new();
    let mut comment = |name: &'static str, annotation: Annotation, is: Sides| {
        comments.push((name, annotation, is));
    };
    // Beside the second line, as far from the paragraph as before.
    let line = was("foxtrot");
    let beside = (line.0 - 40.0, line.1 - 4.0, line.0 - 20.0, line.1 + 16.0);
    let along = (120.0 - 72.0, shift("foxtrot").1);
    comment("beside", Annotation::text(beside, ""), by(beside, along));
    // On a word, and as large as an icon is.
    let (x, y) = middle(was("mike"));
    let on = (x - 9.0, y - 9.0, x + 9.0, y + 9.0);
    comment("on a word", Annotation::text(on, ""), by(on, shift("mike")));
    // Round two words, which come to stand on two lines, and round one.
    let two = widened(both("golf", "hotel", 0), 3.0);
    let now = widened(both("golf", "hotel", 1), 3.0);
    comment("round two", Annotation::square(two), now);
    let two = widened(both("kilo", "lima", 0), 2.0);
    let now = widened(both("kilo", "lima", 1), 2.0);
    comment("round two others", Annotation::circle(two), now);
    let one = widened(was("november"), 3.0);
    comment(
        "round one",
        Annotation::square(one),
        by(one, shift("november")),
    );
    let one = widened(was("juliet"), 1.0);
    let cut = Annotation::redact_rect(one);
    comment("to be cut", cut, by(one, shift("juliet")));
    // Pointing at a word, from elsewhere.
    let tip = middle(was("delta"));
    let note = (400.0, 640.0, 500.0, 670.0);
    let line = [tip, (380.0, 655.0), (400.0, 655.0)];
    let callout = Annotation::callout(note, "Which?", look, &line);
    let all = (tip.0 - 6.0, note.1, note.2, tip.1 + 6.0);
    comment("a callout", callout, by(all, shift("delta")));
    let tip = middle(was("oscar"));
    let mut arrow = Annotation::line((300.0, 560.0), tip);
    *arrow.endings_mut().expect("a line has endings") = ("None".into(), "OpenArrow".into());
    let all = (tip.0, 560.0, 300.0, tip.1);
    comment("an arrow", arrow, by(all, shift("oscar")));
    // Drawn over and about words.
    let ring = widened(was("bravo"), 2.0);
    let (x0, y0, x1, y1) = ring;
    let scrawl = Annotation::ink(&[vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]]);
    comment("a scrawl", scrawl, by(ring, shift("bravo")));
    let ring = widened(was("alpha"), 2.0);
    let (x0, y0, x1, y1) = ring;
    let ring_of = Annotation::polygon(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]);
    comment("a ring", ring_of, by(ring, shift("alpha")));
    let (x, y) = middle(was("india"));
    let across = (x - 60.0, y - 20.0, x + 60.0, y + 20.0);
    let stamp = Annotation::stamp(across, "Draft");
    comment("a stamp", stamp, by(across, shift("india")));
    let cut = Annotation::redact(&[corners(was("echo"))]);
    comment("words to be cut", cut, by(was("echo"), shift("echo")));

    // On the paragraph that the next draft has not, and beside it.
    let gone = was("quebec");
    let mark = Annotation::highlight(&[corners(gone)]);
    comment("on what is gone", mark, gone);
    let square = Annotation::square(widened(gone, 3.0));
    comment("round what is gone", square, gone);
    let beside = (30.0, gone.1, 50.0, gone.1 + 20.0);
    comment("beside what is gone", Annotation::text(beside, ""), gone);

    let mut editor = old.editor();
    for (name, annotation, _) in &mut comments {
        annotation.subject = Some((*name).to_owned());
        if annotation.colour.is_none() {
            annotation.colour = Some(vec![0.0, 0.0, 1.0]);
        }
        annotate::add(&mut editor, 0, annotation).expect(name);
    }
    let [old, _] = saved("a draft with comments", old.cos().bytes(), &editor);
    let mut editor = version.editor();
    let migration = review::migrate(&old, &mut editor).expect("both can be read");
    let after = saved("the comments in the next draft", &new, &editor).map(|d| review::of(&d));

    let mut placed = 0;
    for (migrated, (name, annotation, expected)) in migration.comments.iter().zip(&comments) {
        assert_eq!(migrated.comment.annotation.subject.as_deref(), Some(*name));
        let there = |review: &Review| {
            let mut comments = review.comments.iter();
            let there = comments.find(|c| c.annotation.subject.as_deref() == Some(*name));
            there.map(|comment| (comment.page, comment.annotation.clone()))
        };
        if name.ends_with("gone") {
            assert_eq!(migrated.became, Migrated::Deleted, "{name}");
            assert!(after.iter().all(|review| there(review).is_none()), "{name}");
            continue;
        }
        placed += 1;
        assert!(
            matches!(
                migrated.became,
                Migrated::Placed {
                    page: 1,
                    whole: true,
                    ..
                }
            ),
            "{name}: {:?}",
            migrated.became
        );
        for review in &after {
            let (page, is) = there(review).expect(name);
            assert_eq!((page, &is.kind), (1, &annotation.kind), "{name}");
            // What its points place has a rectangle with some to spare round them.
            let sides = match &is.payload {
                AnnotationPayload::Line { line, .. } => {
                    let ((x0, y0), (x1, y1)) = line.expect("two ends");
                    round((x0, y0, x0, y0), (x1, y1, x1, y1))
                }
                AnnotationPayload::Polygon { vertices, .. } => points(vertices),
                AnnotationPayload::Ink { strokes, .. } => points(&strokes[0]),
                AnnotationPayload::Redact { quads, .. } if !quads.is_empty() => over(&is)[0],
                AnnotationPayload::FreeText { callout, .. } => {
                    let (x, y) = callout[0];
                    let tip = middle(where_words[1]["delta"].2);
                    assert!(alike((x, y, x, y), (tip.0, tip.1, tip.0, tip.1)), "{name}");
                    let (across, up) = shift("delta");
                    let was = migrated.comment.annotation.rect;
                    assert!(
                        alike(is.rect, by(was, (across, up))),
                        "{name}: {:?}",
                        is.rect
                    );
                    continue;
                }
                _ => is.rect,
            };
            assert!(
                alike(sides, *expected),
                "{name}: {sides:?} is not {expected:?}"
            );
        }
    }
    assert_eq!(placed, comments.len() - 3);
    assert!(after.iter().all(|review| review.comments.len() == placed));
}

fn points(points: &[(f64, f64)]) -> Sides {
    let points = points.iter().map(|(x, y)| (*x, *y, *x, *y));
    points.reduce(round).expect("a point")
}

/// **A thread stays together**: a comment comes with the subordinates of its group, each
/// markup of those over its own words, with its window, the replies to it, what answers
/// those, and the states users have set it to, as [`threads_and_states_round_trip`] has them
/// read. One of a group whose own words are gone is left behind, and what answered it
/// answers the comment.
#[test]
fn a_thread_is_brought_whole() {
    let old = written_support::authored("a draft", typed(&[(DRAFT, "")]));
    let new = typed(&[(NEXT[0], ""), (NEXT[1], "")]);
    let version = written_support::authored("the next draft", new.clone());
    let where_words = [stands(&old), stands(&version)];
    let was = |word: &str| where_words[0][word].2;
    let is = |word: &str| where_words[1][word].2;

    // "India" is to be another word: struck out, with a caret after it. And "romeo", which
    // the next draft has not.
    let mut editor = old.editor();
    let (_, y0, x1, _) = was("india");
    let place = (x1 - 2.0, y0 - 3.0, x1 + 4.0, y0 + 4.0);
    let mut caret = Annotation::caret(place);
    caret.contents = Some("indigo".into());
    caret.title = Some("Ada".into());
    caret.colour = Some(vec![0.0, 0.0, 1.0]);
    let caret = annotate::add(&mut editor, 0, &caret).expect("the caret");
    let mut parts = Vec::new();
    for word in ["india", "romeo"] {
        let mut strike = Annotation::strike_out(&[corners(was(word))]);
        strike.in_reply_to = Some(caret);
        strike.reply_type = Some("Group".into());
        parts.push(annotate::add(&mut editor, 0, &strike).expect("one of its group"));
    }
    let window = (400.0, 600.0, 580.0, 700.0);
    let window = Annotation::popup_window(caret, window);
    annotate::add(&mut editor, 0, &window).expect("its window");
    let mut reply = Annotation::reply(caret, "Why?");
    reply.title = Some("Ben".into());
    let reply = annotate::add(&mut editor, 0, &reply).expect("a reply");
    let mut answer = Annotation::reply(reply, "It reads better.");
    answer.title = Some("Ada".into());
    annotate::add(&mut editor, 0, &answer).expect("a reply to that");
    review::set_state(&mut editor, caret, "Ben", State::Accepted, day(4)).expect("a state");
    review::set_state(&mut editor, caret, "Ben", State::Completed, day(5)).expect("another");
    review::set_state(&mut editor, reply, "Ada", State::Marked, day(6)).expect("of the reply");
    let mut last = Annotation::reply(parts[1], "And this one?");
    last.title = Some("Cyd".into());
    annotate::add(&mut editor, 0, &last).expect("a reply to one of the group");
    let [old, _] = saved("a draft with a thread", old.cos().bytes(), &editor);
    let said = [
        "indigo (Ada) [Ben: Completed] +2",
        "  Why? (Ben) [Ada: Marked]",
        "    It reads better. (Ada)",
        "  And this one? (Cyd)",
    ];
    assert_eq!(told(&review::of(&old)), said);

    let mut editor = version.editor();
    let migration = review::migrate(&old, &mut editor).expect("both can be read");
    assert!(migration.comments.iter().all(|migrated| matches!(
        migrated.became,
        Migrated::Placed {
            page: 1,
            whole: false,
            ..
        }
    )));
    let shift = shift(&where_words, "india");
    for document in saved("the thread in the next draft", &new, &editor) {
        let review = review::of(&document);
        let mut expected = said;
        expected[0] = "indigo (Ada) [Ben: Completed] +1";
        assert_eq!(told(&review), expected);
        let comment = &review.comments[0];
        assert!(alike(comment.annotation.rect, by(place, shift)));
        let struck = over(&comment.group[0].annotation);
        assert!(
            struck.len() == 1 && alike(struck[0], is("india")),
            "{struck:?}"
        );
        let page = document.page(1).expect("the page").annotations();
        let window = page.iter().find(|one| one.kind == AnnotationKind::Popup);
        let window = window.expect("the window came with it");
        assert_eq!(window.parent, comment.annotation.reference);
        assert_eq!(comment.annotation.popup, window.reference);
        assert!(alike(window.rect, by((400.0, 600.0, 580.0, 700.0), shift)));
        // Each with the notes of its states: what a page lists is the thread, and no more.
        assert_eq!(page.len(), 2 + 1 + 3 + 3);
        assert_eq!(comment.changes.len(), 2);
    }
}

/// On a page without text a comment keeps its place, on the page that is as far among such
/// pages between those whose text is known. Where the new version has more of them, or
/// fewer, there is no saying which it is.
#[test]
fn a_comment_on_a_page_without_text_keeps_its_place() {
    const FIRST: Lines<'static> = &[(72.0, 700.0, "alpha bravo charlie delta echo")];
    const LAST: Lines<'static> = &[(72.0, 700.0, "foxtrot golf hotel india juliet")];
    const MORE: Lines<'static> = &[(72.0, 700.0, "kilo lima mike november oscar")];
    let drawn = ["1 0 0 rg 99 99 99 99 re f", "0 1 0 rg 99 99 99 99 re f"];
    let place = (100.0, 100.0, 200.0, 160.0);
    let versions = [
        // As it was, and with a page of text before the drawings.
        (
            vec![(FIRST, ""), (&[], drawn[0]), (&[], drawn[1]), (LAST, "")],
            Some(2),
        ),
        (
            vec![
                (FIRST, ""),
                (MORE, ""),
                (&[], drawn[0]),
                (&[], drawn[1]),
                (LAST, ""),
            ],
            Some(3),
        ),
        // The drawings moved behind the last page, and one of them gone.
        (
            vec![(FIRST, ""), (LAST, ""), (&[], drawn[0]), (&[], drawn[1])],
            None,
        ),
        (vec![(FIRST, ""), (&[], drawn[1]), (LAST, "")], None),
        // No text at all: as many drawings, and one more.
        (vec![(&[] as Lines<'_>, drawn[0]), (&[], drawn[1])], Some(1)),
        (
            vec![
                (&[] as Lines<'_>, drawn[0]),
                (&[], drawn[1]),
                (&[], drawn[0]),
            ],
            None,
        ),
    ];
    let old = written_support::authored("drawings", typed(&versions[0].0));
    let mut editor = old.editor();
    let mut square = Annotation::square(place);
    square.colour = Some(vec![0.0, 0.0, 1.0]);
    annotate::add(&mut editor, 2, &square).expect("on the second drawing");
    let [old, _] = saved("drawings with a comment", old.cos().bytes(), &editor);
    for (pages, there) in &versions {
        let file = typed(pages);
        let mut editor = Document::open(file.clone()).expect("a version").editor();
        let migration = review::migrate(&old, &mut editor).expect("both can be read");
        let [migrated] = &migration.comments[..] else {
            panic!("one comment");
        };
        let Some(there) = *there else {
            assert_eq!(migrated.became, Migrated::NoText);
            assert!(!editor.is_dirty());
            continue;
        };
        assert!(
            matches!(migrated.became, Migrated::Placed { page, whole: true, .. } if page == there),
            "{:?}",
            migrated.became
        );
        for document in saved("a drawing with its comment", &file, &editor) {
            let review = review::of(&document);
            assert_eq!(review.comments.len(), 1);
            let comment = &review.comments[0];
            assert_eq!((comment.page, comment.annotation.rect), (there, place));
        }
    }
}

/// A drawing is the one with the title that it alone has, wherever its page went and however
/// many others were put in, and what every page has says nothing. A comment on one whose
/// title is gone is nowhere; one on the title itself is on the one that is in its place, and is
/// said not to have its text.
#[test]
fn a_drawing_is_known_by_its_title() {
    let sheets = |titles: &[&str]| {
        let head = (72.0, 750.0, "Harbour office, sheet one");
        let lines: Vec<_> = titles.iter().map(|t| [head, (72.0, 60.0, *t)]).collect();
        let drawn = "1 0 0 rg 99 99 99 99 re f";
        let pages = lines.iter().map(|lines| (&lines[..], drawn));
        typed(&pages.collect::<Vec<_>>())
    };
    let titles = ["Elevation north", "Elevation south", "Elevation west"];
    let old = written_support::authored("three sheets", sheets(&titles));
    let place = (300.0, 400.0, 360.0, 440.0);
    let mut editor = old.editor();
    for (page, title) in (0..).zip(titles) {
        let mut square = Annotation::square(place);
        square.contents = Some(title.into());
        annotate::add(&mut editor, page, &square).expect("on a drawing");
        let text = old.page(page).expect("a sheet").text();
        let lines = text.lines();
        let line = lines.iter().find(|line| line.text.trim() == title);
        let line = line
            .expect("its title")
            .chars
            .iter()
            .map(|c| c.quad.bounds());
        let quads = [corners(line.reduce(round).expect("a letter"))];
        let mut mark = Annotation::highlight(&quads);
        mark.contents = Some(format!("on {title}"));
        annotate::add(&mut editor, page, &mark).expect("on a title");
    }
    let [old, _] = saved("three sheets with comments", old.cos().bytes(), &editor);

    let new = ["Section east", "Elevation west", "Plan", "Elevation north"];
    let new = sheets(&new);
    let mut editor = Document::open(new.clone()).expect("a version").editor();
    let migration = review::migrate(&old, &mut editor).expect("both can be read");
    let became = |migrated: &MigratedComment| match migrated.became {
        Migrated::Placed { page, whole, .. } => Some((page, whole)),
        Migrated::Deleted => None,
        ref other => panic!("{other:?}"),
    };
    let became: Vec<_> = migration.comments.iter().map(became).collect();
    let (north, west) = (Some((3, true)), Some((1, true)));
    let instead = Some((0, false));
    assert_eq!(became, [north, north, None, instead, west, west]);
    for document in saved("sheets with their comments", &new, &editor) {
        let review = review::of(&document);
        assert_eq!(review.comments.len(), 5);
        assert!(saying(&review, "Elevation south").is_none());
        for (title, page) in [("Elevation north", 3), ("Elevation west", 1)] {
            let comment = saying(&review, title).expect("it is there");
            assert_eq!((comment.page, comment.annotation.rect), (page, place));
            let mark = saying(&review, &format!("on {title}")).expect("it is there");
            assert_eq!((mark.page, over(&mark.annotation).len()), (page, 1));
        }
    }
}

/// What stands beside a paragraph that is written anew stands beside what is written there
/// now, at the line that is as far into it, and is said not to have all of its text.
#[test]
fn a_comment_beside_text_that_is_written_anew_stays_there() {
    let old = written_support::authored("a draft", typed(&[(DRAFT, "")]));
    let was = &stands(&old)["uniform"].2;
    let beside = (was.0 - 40.0, was.1 - 4.0, was.0 - 20.0, was.1 + 16.0);
    let mut editor = old.editor();
    let note = Annotation::text(beside, "Is this so?");
    annotate::add(&mut editor, 0, &note).expect("beside the second paragraph");
    let [old, _] = saved("a draft with a note", old.cos().bytes(), &editor);

    let mut lines: Vec<(f64, f64, &str)> = DRAFT[..3].to_vec();
    lines.push((72.0, 600.0, NEXT[0][0].2));
    lines.push((72.0, 586.0, NEXT[0][1].2));
    let new = typed(&[(&lines, "")]);
    let version = written_support::authored("a paragraph written anew", new.clone());
    let is = &stands(&version)["feldspar"].2;
    let mut editor = version.editor();
    let migration = review::migrate(&old, &mut editor).expect("both can be read");
    let [migrated] = &migration.comments[..] else {
        panic!("one comment");
    };
    let became = &migrated.became;
    let is_there = matches!(became, Migrated::Placed { page: 0, whole, .. } if !whole);
    assert!(is_there, "{became:?}");
    for document in saved("a note beside a new paragraph", &new, &editor) {
        let review = review::of(&document);
        let place = review.comments[0].annotation.rect;
        let expected = by(beside, (is.0 - was.0, is.1 - was.1));
        assert!(alike(place, expected), "{place:?} {expected:?}");
    }
}

/// Lines that run another way in the new version have what is on them turned with them: a
/// markup, a shape, what is drawn. An icon stands upright beside them.
#[test]
fn a_comment_turns_with_its_text() {
    let line = "alpha bravo charlie delta echo";
    let old = written_support::authored("a draft", typed(&[(&[(72.0, 700.0, line)], "")]));
    // Up the page, from (300, 100).
    let turned = format!("BT /F1 11 Tf 0 1 -1 0 300 100 Tm ({line}) Tj ET");
    let new = typed(&[(NEXT[0], ""), (&[(72.0, 700.0, "")], &turned)]);
    let version = written_support::authored("a turned draft", new.clone());
    let where_words = [stands(&old), stands(&version)];
    let was = |word: &str| where_words[0][word].2;
    // Where a point of the old page is now.
    let (x, y) = (300.0, 100.0);
    let now = |(px, py): (f64, f64)| (x - (py - 700.0), y + (px - 72.0));
    let turned = |sides: Sides| {
        let (a, b) = (now((sides.0, sides.1)), now((sides.2, sides.3)));
        round((a.0, a.1, a.0, a.1), (b.0, b.1, b.0, b.1))
    };
    assert!(alike(turned(was("delta")), where_words[1]["delta"].2));

    let mut editor = old.editor();
    let ring = widened(was("delta"), 3.0);
    let icon = (20.0, 695.0, 40.0, 715.0);
    let arrow = Annotation::line((300.0, 650.0), middle(was("echo")));
    let comments = [
        Annotation::highlight(&[corners(was("bravo"))]),
        Annotation::square(ring),
        Annotation::text(icon, "Where?"),
        arrow,
    ];
    for mut comment in comments {
        comment.colour = Some(vec![0.0, 0.0, 1.0]);
        if let Some(endings) = comment.endings_mut() {
            endings.1 = "ClosedArrow".into();
        }
        annotate::add(&mut editor, 0, &comment).expect("it is added");
    }
    let [old, _] = saved("a draft with comments", old.cos().bytes(), &editor);
    let mut editor = version.editor();
    review::migrate(&old, &mut editor).expect("both can be read");
    for document in saved("comments turned", &new, &editor) {
        let review = review::of(&document);
        let [mark, square, icon_now, arrow] = &review.comments[..] else {
            panic!("four comments");
        };
        assert!(review.comments.iter().all(|comment| comment.page == 1));
        assert!(alike(over(&mark.annotation)[0], turned(was("bravo"))));
        assert!(alike(square.annotation.rect, turned(ring)));
        let (x, y) = now(middle(icon));
        assert!(alike(
            icon_now.annotation.rect,
            (x - 10.0, y - 10.0, x + 10.0, y + 10.0)
        ));
        let AnnotationPayload::Line {
            line: Some((from, to)),
            ..
        } = &arrow.annotation.payload
        else {
            panic!("a line");
        };
        let (start, tip) = (now((300.0, 650.0)), middle(where_words[1]["echo"].2));
        assert!(alike(
            (from.0, from.1, to.0, to.1),
            (start.0, start.1, tip.0, tip.1)
        ));
    }
}

/// A markup of a part of a word is over that part of it, however large the new version sets
/// it, and one of a word in the place of which there is another is over that.
#[test]
fn a_part_of_a_word_and_a_word_put_right() {
    let old = [(72.0, 700.0, "alpha november oscar recieve papa quebec")];
    let old = written_support::authored("a draft", typed(&[(&old, "")]));
    // The left sides of the letters of "november", the right side of the last of them, and
    // how low and how high the word is.
    let letters = |document: &Document| {
        let text = document.page(0).expect("the page").text();
        let lines = text.lines();
        let line = lines.first().expect("a line");
        let at = line.text.find("november").expect("the word");
        let word = &line.chars[at..at + 8];
        let (_, y0, right, y1) = word[7].quad.bounds();
        let mut sides: Vec<f64> = word.iter().map(|c| c.quad.bounds().0).collect();
        sides.push(right);
        (sides, y0, y1)
    };
    let mut editor = old.editor();
    let (sides, y0, y1) = letters(&old);
    // The first five letters, and then all but a sliver of the last, which is the word.
    let parts = [(0, 5, 0.0), (3, 8, 0.0), (0, 8, 1.0)];
    for (from, to, short) in parts {
        let mark = Annotation::highlight(&[corners((sides[from], y0, sides[to] - short, y1))]);
        annotate::add(&mut editor, 0, &mark).expect("a part is marked");
    }
    let wrong = stands(&old)["recieve"].2;
    let mark = Annotation::squiggly(&[corners(wrong)]);
    annotate::add(&mut editor, 0, &mark).expect("the misspelt word is marked");
    let [old, _] = saved("a draft with parts marked", old.cos().bytes(), &editor);

    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        let line = "alpha november oscar receive papa quebec";
        page.text(b"F1", 17.0, 90.0, 400.0, line);
    });
    let new = builder.finish();
    let version = written_support::authored("a larger draft", new.clone());
    let mut editor = version.editor();
    let migration = review::migrate(&old, &mut editor).expect("both can be read");
    let whole: Vec<bool> = migration
        .comments
        .iter()
        .map(|migrated| matches!(migrated.became, Migrated::Placed { whole: true, .. }))
        .collect();
    assert_eq!(whole, [true, true, true, false]);
    let (sides, y0, y1) = letters(&version);
    for document in saved("parts of a larger word", &new, &editor) {
        let review = review::of(&document);
        let marked = review.comments.iter().zip(parts);
        for (comment, (from, to, _)) in marked {
            let over = over(&comment.annotation);
            let expected = (sides[from], y0, sides[to], y1);
            assert!(
                over.len() == 1 && alike(over[0], expected),
                "{over:?} {expected:?}"
            );
        }
        let over = over(&review.comments[3].annotation);
        assert!(alike(over[0], stands(&version)["receive"].2), "{over:?}");
    }
}

/// **Comments that are there are not brought again**: a second time nothing is changed, for
/// those with a name and for those without. A reply that was made since comes to the comment
/// where it now is, and so does a state.
#[test]
fn comments_that_are_there_are_left() {
    let old = written_support::authored("a draft", typed(&[(DRAFT, "")]));
    let new = typed(&[(NEXT[0], ""), (NEXT[1], "")]);
    let where_words = [
        stands(&old),
        stands(&Document::open(new.clone()).expect("it opens")),
    ];
    let was = |word: &str| corners(where_words[0][word].2);
    let mut editor = old.editor();
    let mut refs = Vec::new();
    // Two that say the same, one with a name, and one on two lines.
    for (words, name) in [
        (&["golf"][..], None),
        (&["kilo"], None),
        (&["mike"], Some("one")),
    ] {
        let quads: Vec<Corners> = words.iter().map(|word| was(word)).collect();
        let mut mark = Annotation::highlight(&quads);
        mark.contents = Some("See above.".into());
        mark.unique_name = name.map(str::to_owned);
        refs.push(annotate::add(&mut editor, 0, &mark).expect("a mark"));
    }
    let two = [was("echo"), was("foxtrot")];
    refs.push(annotate::add(&mut editor, 0, &Annotation::underline(&two)).expect("a mark"));
    let mut reply = Annotation::reply(refs[0], "Above what?");
    reply.title = Some("Ben".into());
    annotate::add(&mut editor, 0, &reply).expect("a reply");
    let before = saved("a draft with comments", old.cos().bytes(), &editor);

    let mut version = Document::open(new.clone()).expect("it opens").editor();
    let first = review::migrate(&before[0], &mut version).expect("both can be read");
    let is_placed = |migrated: &review::MigratedComment| {
        matches!(migrated.became, Migrated::Placed { whole: true, .. })
    };
    assert!(first.comments.len() == 5 && first.comments.iter().all(is_placed));
    let [brought, _] = saved("the comments in the next draft", &new, &version);

    // Again: into what they were brought into, and into the draft they are of.
    for there in [&brought, &before[0]] {
        let mut editor = there.editor();
        let again = review::migrate(&before[0], &mut editor).expect("both can be read");
        for migrated in &again.comments {
            let Migrated::There { annotation, .. } = migrated.became else {
                panic!("{migrated:?}");
            };
            let is = annotation
                .and_then(|is| annotate::read(&editor, is))
                .expect("it is there");
            assert_eq!(is.contents, migrated.comment.annotation.contents);
        }
        assert!(!editor.is_dirty(), "nothing was changed");
    }

    // What was said since.
    let mut editor = before[0].editor();
    let marks = review::over(&editor);
    let refs: Vec<ObjRef> = marks
        .comments
        .iter()
        .filter_map(|c| c.annotation.reference)
        .collect();
    let mut since = Annotation::reply(refs[1], "The table.");
    since.title = Some("Ada".into());
    annotate::add(&mut editor, 0, &since).expect("a reply to the reply");
    review::set_state(&mut editor, refs[0], "Ben", State::Completed, day(7)).expect("a state");
    let [later, _] = saved("more is said", before[0].cos().bytes(), &editor);
    assert_eq!(
        told(&review::of(&later))[..3],
        [
            "See above. (-) [Ben: Completed]",
            "  Above what? (Ben)",
            "    The table. (Ada)"
        ]
    );
    let mut editor = brought.editor();
    let more = review::migrate(&later, &mut editor).expect("both can be read");
    let placed: Vec<bool> = more.comments.iter().map(is_placed).collect();
    assert_eq!(placed, [false, false, true, false, false, false]);
    for document in saved("what was said since", brought.cos().bytes(), &editor) {
        assert_eq!(told(&review::of(&document)), told(&review::of(&later)));
    }
}

/// A comment on a layer is on the new version's layer of that name, and brings its own where
/// there is none.
#[test]
fn a_comment_stays_on_its_layer() {
    let draft = |layers: &[(&str, bool)]| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for (name, visible) in layers {
            builder.add_layer(name, *visible).expect("a layer");
        }
        builder.add_page(300.0, 300.0, |page| {
            page.text(b"F1", 11.0, 30.0, 200.0, "alpha bravo charlie delta");
        });
        builder.finish()
    };
    let old = written_support::authored("layers", draft(&[("Notes", true), ("Hidden", false)]));
    let places = stands(&old);
    let mut editor = old.editor();
    for (layer, word) in old.layers().iter().zip(["bravo", "delta"]) {
        let mut mark = Annotation::highlight(&[corners(places[word].2)]);
        mark.optional_content = Some(tinker_pdf::Linked::Object(layer.reference));
        mark.contents = Some(layer.name.clone());
        annotate::add(&mut editor, 0, &mark).expect("a mark on a layer");
    }
    let [old, _] = saved("comments on layers", old.cos().bytes(), &editor);

    let new = draft(&[("Other", true), ("Notes", false)]);
    let mut editor = Document::open(new.clone()).expect("it opens").editor();
    review::migrate(&old, &mut editor).expect("both can be read");
    for document in saved("layers in the next draft", &new, &editor) {
        let layers = document.layers();
        let named: Vec<(&str, bool)> = layers.iter().map(|l| (&*l.name, l.visible)).collect();
        assert_eq!(
            named,
            [("Other", true), ("Notes", false), ("Hidden", false)]
        );
        for comment in review::of(&document).comments {
            let on = layers.iter().find(|layer| {
                Some(tinker_pdf::Linked::Object(layer.reference))
                    == comment.annotation.optional_content
            });
            let on = on.map(|layer| layer.name.clone());
            assert_eq!(on, comment.annotation.contents);
        }
    }
}

/// What cannot be brought is reported, and nothing of it is left: a comment made for a view
/// of a 3D annotation, and one with no look to turn where its text is turned.
#[test]
fn a_comment_that_cannot_be_brought_is_reported() {
    let content = "BT /F1 11 Tf 30 200 Td (alpha bravo charlie delta) Tj ET";
    let page = |annots: &str| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> /Annots [{annots}] >>"
        )
    };
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
    let mut objects: Vec<Vec<u8>> = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
        page("6 0 R 7 0 R 8 0 R 9 0 R 10 0 R"),
    ]
    .map(String::into_bytes)
    .to_vec();
    objects.push(stream_object("", content.as_bytes()));
    let rest = [
        font,
        // An artwork, a comment on a view of it and one on the text.
        "<< /Type /Annot /Subtype /3D /Rect [100 20 200 90] /3DD 11 0 R /NM (artwork) >>",
        "<< /Type /Annot /Subtype /Square /Rect [110 30 130 50] /C [0 0 1] /F 4 \
         /ExData << /Type /ExData /Subtype /Markup3D /3DA 6 0 R /3DV << /Type /3DView \
         /XN (front) >> >> >>",
        // A shape whose colour is none, with a reply.
        "<< /Type /Annot /Subtype /Square /Rect [28 195 60 215] /C /Blue /F 4 \
         /Contents (Not blue) /RC 12 0 R >>",
        "<< /Type /Annot /Subtype /Text /Rect [0 0 0 0] /IRT 8 0 R /Contents (Then what?) >>",
        "<< /Type /Annot /Subtype /Highlight /Rect [28 195 60 215] /C [1 1 0] /F 4 \
         /QuadPoints [30 210 57 210 30 198 57 198] /Contents (Good) >>",
    ];
    objects.extend(rest.map(|object| object.as_bytes().to_vec()));
    objects.push(stream_object("/Type /3D /Subtype /U3D", b"no artwork"));
    objects.push(stream_object("", b"<body><p>Not blue</p></body>"));
    let old = Document::open(pdf_file(&objects)).expect("the fixture opens");

    let turned = "BT /F1 11 Tf 0 1 -1 0 200 30 Tm (alpha bravo charlie delta) Tj ET";
    objects[2] = page("").into_bytes();
    objects[3] = stream_object("", turned.as_bytes());
    objects.truncate(5);
    let new = pdf_file(&objects);
    let mut editor = Document::open(new.clone()).expect("it opens").editor();
    let migration = review::migrate(&old, &mut editor).expect("both can be read");
    let became: Vec<&Migrated> = migration.comments.iter().map(|m| &m.became).collect();
    let no_look = AnnotateError::Invalid {
        key: "AP",
        fault: Fault::Missing,
    };
    let refused = Migrated::Refused(no_look);
    let [artwork, square, reply, Migrated::Placed { whole: true, .. }] = became[..] else {
        panic!("{became:?}");
    };
    assert_eq!(
        [artwork, square, reply],
        [&Migrated::Artwork, &refused, &refused]
    );
    for document in saved("what can be brought", &new, &editor) {
        assert_eq!(told(&review::of(&document)), ["Good (-)"]);
        // The highlight, and the look drawn for it: nothing of what was not brought.
        let text = String::from_utf8_lossy(document.cos().bytes()).into_owned();
        assert!(
            !text.contains("Then what?") && !text.contains("<body>"),
            "{text}"
        );
    }
}

/// Versions that cannot be read are not compared, and nothing is changed; and where there is
/// no comment, there is nothing to compare.
#[test]
fn versions_that_cannot_be_read_are_refused() {
    let open = typed(&[(DRAFT, "")]);
    let document = Document::open(open.clone()).expect("it opens");
    let options = WriteOptions {
        encryption: Some(Encryption {
            user_password: "one".to_owned(),
            owner_password: "two".to_owned(),
            permissions: -4,
            entropy: [0x31; 48],
        }),
        ..WriteOptions::default()
    };
    let locked = Document::open(document.editor().save(&options)).expect("it opens");
    let unreadable = |document| {
        let error = DocumentError::PasswordRequired;
        Err(MigrateError::Compare(CompareError::Unreadable {
            document,
            error,
        }))
    };
    let mut editor = document.editor();
    let refused = review::migrate(&locked, &mut editor);
    assert_eq!(refused, unreadable(ComparedDocument::Old));
    assert!(!editor.is_dirty());
    let refused = review::migrate(&document, &mut locked.editor());
    assert_eq!(refused, unreadable(ComparedDocument::New));

    let nothing = review::migrate(&document, &mut editor).expect("both can be read");
    assert_eq!(nothing, review::Migration::default());
}
