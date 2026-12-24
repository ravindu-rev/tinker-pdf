use super::*;
use tinker_pdf_cos::CosDocument;

/// A document whose page is object 3, with `annots` as its `/Annots`, and whose objects
/// from 10 on are `objects`.
fn page(annots: &str, objects: &[&str]) -> CosDocument {
    let mut file = format!(
        "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Annots [{annots}] >>\nendobj\n"
    );
    for (num, object) in (10..).zip(objects) {
        file.push_str(&format!("{num} 0 obj\n{object}\nendobj\n"));
    }
    file.push_str("trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n");
    CosDocument::open(file.into_bytes()).expect("it opens")
}

const PAGE: ObjRef = ObjRef { num: 3, gen: 0 };

/// A comment: its place in its page's list, the place in the review of the one it answers,
/// how many are above it, the places of its subordinates and those of the notes that change
/// its state.
type Told = (usize, Option<usize>, usize, Vec<usize>, Vec<usize>);

/// Every comment of the page of `annots` and `objects`, in thread order.
fn comments(annots: &str, objects: &[&str]) -> Vec<Told> {
    let doc = page(annots, objects);
    let review = read_from(&doc, 0, [PAGE]);
    assert_eq!(review.unread, None);
    let comments = review.comments.into_iter().map(|comment| {
        let group = comment.group.iter().map(|one| one.index).collect();
        let changes = comment.changes.iter().map(|one| one.index).collect();
        (
            comment.index,
            comment.answers,
            comment.depth,
            group,
            changes,
        )
    });
    comments.collect()
}

/// Table 171 and Table 172: seven states of two models, the first of each what it is where
/// the note names none, and none for what neither model has.
#[test]
fn a_state_is_one_of_its_model() {
    let table = [
        ("Marked", &["Unmarked", "Marked"][..]),
        (
            "Review",
            &["None", "Accepted", "Rejected", "Cancelled", "Completed"],
        ),
    ];
    let mut known = Vec::new();
    for (model, states) in table {
        let first = State::from_entries(None, Some(model)).expect("the default");
        assert_eq!(first.name(), states[0]);
        for name in states {
            let state = State::from_entries(Some(name), Some(model)).expect("a state");
            assert_eq!((state.name(), state.model().name()), (*name, model));
            assert_eq!(state.model().default_state(), first);
            assert_eq!(State::from_entries(Some(name), None), Some(state));
            for (other, _) in table.iter().filter(|(other, _)| *other != model) {
                assert_eq!(State::from_entries(Some(name), Some(other)), None);
            }
            known.push(state);
        }
    }
    assert_eq!(known, State::ALL);
    let unknown = [
        (None, None),
        (Some("Accepted"), Some("Approval")),
        (Some("accepted"), Some("Review")),
        (Some("Deferred"), None),
        (Some(""), Some("Review")),
        (None, Some("")),
    ];
    for (state, model) in unknown {
        assert_eq!(
            State::from_entries(state, model),
            None,
            "{state:?} {model:?}"
        );
    }
}

/// The rule of [`StateChange::is_latest`], over the dates of one user's notes in the order
/// of the list: the latest date, the last of those that are the same, and a note without a
/// date by its place.
#[test]
fn the_latest_change_is_by_date_and_then_by_place() {
    let latest = |days: &[Option<u8>]| {
        let mut changes: Vec<StateChange> = (days.iter().enumerate())
            .map(|(index, day)| StateChange {
                user: Some("A".into()),
                state: State::Accepted,
                date: day.map(|day| Date {
                    year: 2026,
                    month: 3,
                    day,
                    ..Date::default()
                }),
                is_latest: false,
                index,
                note: None,
            })
            .collect();
        mark_the_latest(&mut changes);
        let latest: Vec<usize> = (changes.iter().enumerate())
            .filter(|(_, change)| change.is_latest)
            .map(|(place, _)| place)
            .collect();
        let [one] = latest[..] else {
            panic!("one is the latest, and not {latest:?}");
        };
        one
    };
    for (days, expected) in [
        (&[Some(1)][..], 0),
        (&[None], 0),
        (&[Some(1), Some(2), Some(3)], 2),
        (&[Some(3), Some(2), Some(1)], 0),
        (&[Some(1), Some(3), Some(2)], 1),
        (&[Some(2), Some(2)], 1),
        (&[Some(2), Some(1), Some(2)], 2),
        (&[None, None], 1),
        (&[Some(3), None], 1),
        (&[None, Some(1)], 1),
        // One without a date does not make an earlier date than one met a later one.
        (&[Some(3), None, Some(1)], 1),
        (&[Some(1), None, Some(3)], 2),
        (&[Some(1), None, Some(1)], 2),
        (&[Some(3), Some(1), None, Some(2)], 2),
    ] {
        assert_eq!(latest(days), expected, "{days:?}");
    }
}

/// Dates are moments, and users and models are each their own.
#[test]
fn each_user_and_model_has_a_latest_change() {
    let at = |text: &str| parse_date(text);
    let change = |user: Option<&str>, state, date| StateChange {
        user: user.map(str::to_owned),
        state,
        date,
        is_latest: true,
        index: 0,
        note: None,
    };
    let mut changes = [
        // Nine in the morning two hours east of Greenwich is before eight there.
        change(Some("A"), State::Accepted, at("D:20260301080000Z")),
        change(Some("A"), State::Rejected, at("D:20260301090000+02'00")),
        change(Some("A"), State::Marked, at("D:20260201")),
        change(Some("B"), State::Rejected, at("D:20260101")),
        change(None, State::Completed, None),
        change(Some("a"), State::None, None),
    ];
    mark_the_latest(&mut changes);
    let latest = changes.map(|change| change.is_latest);
    assert_eq!(latest, [true, false, true, true, true, true]);
}

/// A reply is a comment under the one it answers, wherever the page lists it; a subordinate
/// and a note that says a state are parts of the comment they lead to, and what answers
/// either answers that comment.
#[test]
fn what_answers_a_part_of_a_comment_answers_the_comment() {
    let accepted = |to: u32| format!("<< /Subtype /Text /IRT {to} 0 R /State (Accepted) >>");
    let (first, second) = (accepted(10), accepted(13));
    let objects = [
        "<< /Subtype /Highlight >>",                     // 10
        "<< /Subtype /Text /IRT 10 0 R >>",              // 11, a reply
        "<< /Subtype /Square /IRT 10 0 R /RT /Group >>", // 12, a subordinate
        &first,                                          // 13, a state
        &second,                                         // 14, the next one
        "<< /Subtype /Text /IRT 12 0 R >>",              // 15, to the subordinate
        "<< /Subtype /Text /IRT 14 0 R /RT /R >>",       // 16, to the state
        "<< /Subtype /Text /IRT 11 0 R >>",              // 17, to the reply
        "<< /Subtype /Circle /IRT 12 0 R /RT /Group >>", // 18, of the group by another
        "<< /Subtype /Link >>",                          // 19
        "<< /Subtype /Popup /Parent 10 0 R >>",          // 20
    ];
    let all = "17 0 R 10 0 R 20 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 18 0 R 19 0 R";
    let expected = [
        (1, None, 0, vec![4, 9], vec![5, 6]),
        (3, Some(0), 1, vec![], vec![]),
        (0, Some(1), 2, vec![], vec![]),
        (7, Some(0), 1, vec![], vec![]),
        (8, Some(0), 1, vec![], vec![]),
    ];
    assert_eq!(comments(all, &objects), expected);
}

/// What answers nothing on its page is a comment of its own, a note that says a state too,
/// and so is a note with a state that neither model has, where it answers.
#[test]
fn a_note_that_changes_nothing_is_a_comment() {
    let read = |note: &str| comments("10 0 R 11 0 R", &["<< /Subtype /Text >>", note]);
    let alone = (0, None, 0, vec![], vec![]);
    for note in [
        "<< /Subtype /Text /IRT 30 0 R /State (Accepted) /StateModel (Review) >>",
        "<< /Subtype /Text /State (Accepted) /StateModel (Review) >>",
    ] {
        assert_eq!(
            read(note),
            [alone.clone(), (1, None, 0, vec![], vec![])],
            "{note}"
        );
    }
    for note in [
        "<< /Subtype /Text /IRT 10 0 R /State (High) /StateModel (Priority) >>",
        "<< /Subtype /Text /IRT 10 0 R /State (Marked) /StateModel (Review) >>",
        "<< /Subtype /Square /IRT 10 0 R /State (Accepted) /StateModel (Review) >>",
        "<< /Subtype /Text /IRT 10 0 R /State /Accepted >>",
    ] {
        assert_eq!(
            read(note),
            [alone.clone(), (1, Some(0), 1, vec![], vec![])],
            "{note}"
        );
    }
    let of_it = [(0, None, 0, vec![], vec![1])];
    for note in [
        "<< /Subtype /Text /IRT 10 0 R /State (Accepted) >>",
        "<< /Subtype /Text /IRT 10 0 R /StateModel (Marked) >>",
        "<< /Subtype /Text /IRT 10 0 R /State (Completed) /StateModel (Review) /RT /Group >>",
    ] {
        assert_eq!(read(note), of_it, "{note}");
    }
}

/// An annotation that a page lists twice is one comment, and annotations that answer each
/// other in a ring are a thread that the first of them begins.
#[test]
fn a_thread_has_each_annotation_once() {
    let note = "<< /Subtype /Text >>";
    let reply = "<< /Subtype /Text /IRT 10 0 R >>";
    let expected = [
        (0, None, 0, vec![], vec![]),
        (1, Some(0), 1, vec![], vec![]),
    ];
    assert_eq!(
        comments("10 0 R 11 0 R 10 0 R 11 0 R", &[note, reply]),
        expected
    );
    // Whichever is listed first begins the ring, and the other is what it says it is.
    let ring = ["<< /Subtype /Text /IRT 11 0 R >>", reply];
    let grouped = ["<< /Subtype /Text /IRT 11 0 R /RT /Group >>", reply];
    for annots in ["10 0 R 11 0 R", "11 0 R 10 0 R"] {
        assert_eq!(comments(annots, &ring), expected, "{annots}");
    }
    assert_eq!(comments("10 0 R 11 0 R", &grouped), expected);
    let group = [(0, None, 0, vec![1], vec![])];
    assert_eq!(comments("11 0 R 10 0 R", &grouped), group);
}

/// A thread of any depth is read, each comment under the one before it.
#[test]
fn a_long_thread_is_read() {
    const LONG: usize = 3_000;
    let mut file = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec();
    let listed: String = (0..LONG)
        .rev()
        .map(|at| format!("{} 0 R ", 10 + at))
        .collect();
    file.extend(
        format!(
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /Annots [{listed}] >>\nendobj\n"
        )
        .bytes(),
    );
    for at in 0..LONG {
        let to = if at == 0 { 9 } else { 9 + at };
        file.extend(
            format!(
                "{} 0 obj\n<< /Subtype /Text /IRT {to} 0 R >>\nendobj\n",
                10 + at
            )
            .bytes(),
        );
    }
    file.extend(b"trailer\n<< /Root 1 0 R >>\n%%EOF\n");
    let doc = CosDocument::open(file).expect("it opens");
    let review = read_from(&doc, 0, [PAGE]);
    assert_eq!(review.comments.len(), LONG);
    for (at, comment) in review.comments.iter().enumerate() {
        assert_eq!((comment.depth, comment.answers), (at, at.checked_sub(1)));
        assert_eq!(comment.index, LONG - 1 - at);
    }
    assert_eq!(
        review.threads().map(<[Comment]>::len).collect::<Vec<_>>(),
        [LONG]
    );
}

/// A review holds what [`MAX_ANNOTATION_BYTES`] does for, and says which page it did not
/// read: a page is read whole or not at all.
#[test]
fn a_page_that_the_budget_does_not_do_for_is_not_read() {
    assert!(size_of::<Comment>() <= EACH, "{}", size_of::<Comment>());
    let text = "x".repeat(100);
    let note = format!("<< /Subtype /Text /Contents ({text}) >>");
    let accepted = format!("<< /Subtype /Text /IRT 10 0 R /T ({text}) /State (Accepted) >>");
    let grouped = format!("<< /Subtype /Square /IRT 10 0 R /RT /Group /Subj ({text}) >>");
    let doc = page(
        "10 0 R 11 0 R 12 0 R 13 0 R",
        &[&note, &accepted, &grouped, "null"],
    );
    // The icon's name is text too, and the state of the note is not kept.
    let one = 4 * LISTED + 3 * EACH + 3 * 100;
    let enough = (one..one + 100)
        .find(|budget| read_within(&doc, 0, [PAGE], *budget).unread.is_none())
        .expect("what one page takes is what it says and its annotations");
    for (budget, unread, read) in [
        (0, Some(0), 0),
        (enough - 1, Some(0), 0),
        (enough, Some(1), 1),
        (2 * enough - 1, Some(1), 1),
        (2 * enough, None, 2),
    ] {
        let review = read_within(&doc, 0, [PAGE, PAGE], budget);
        assert_eq!(
            (review.unread, review.comments.len()),
            (unread, read),
            "{budget}"
        );
        for (page, comment) in review.comments.iter().enumerate() {
            assert_eq!((comment.page as usize, comment.group.len()), (page, 1));
            assert_eq!(comment.changes.len(), 1);
        }
    }
    // A page is counted from the one that was asked for.
    let review = read_within(&doc, 7, [PAGE], enough);
    assert_eq!(review.comments[0].page, 7);
}
