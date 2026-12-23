//! The committed seeds of the `page_objects` and `paragraph_edit` fuzz targets, replayed on
//! stable through the runs the targets make (`fuzz/src/edits.rs`,
//! `fuzz/src/paragraphs.rs`), each file they save held to the validate-on-save helper.

#[path = "../../../fuzz/src/edits.rs"]
mod edits;
#[path = "../../../fuzz/src/paragraphs.rs"]
mod paragraphs;
mod written_support;
use tinker_pdf::page_objects::{EditError, FaceWarning, Paragraph};
use tinker_pdf::{Alignment, DocumentEditor, WritingMode};
use written_support::Handed;

/// The committed seeds of `target`, by name.
fn seeds(target: &str) -> Vec<(String, Vec<u8>)> {
    let corpus = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fuzz/corpus");
    let mut seeds: Vec<(String, Vec<u8>)> = std::fs::read_dir(format!("{corpus}/{target}"))
        .expect("the committed corpus")
        .map(|entry| entry.expect("an entry").path())
        .map(|path| {
            let bytes = std::fs::read(&path).expect("a seed");
            (path.display().to_string(), bytes)
        })
        .collect();
    seeds.sort();
    assert!(seeds.len() >= 16, "{target}: {} seeds", seeds.len());
    seeds
}

/// The document `editor` saved of `built` is one a reader can hold to the standard.
fn is_sound(name: &str, built: &[u8], editor: &DocumentEditor, saved: &[u8]) {
    let handed = Handed::from(saved).with_copies(editor.copies());
    written_support::rewritten(name, built, handed);
}

/// Every seed holds to what the target asserts, and the document it saves is one
/// a reader can hold to the standard.
#[test]
fn every_seed_holds() {
    for (name, seed) in &seeds("page_objects") {
        let run = edits::check(seed);
        is_sound(name, &run.built, &run.editor, &run.saved);
    }
    for (name, seed) in &seeds("paragraph_edit") {
        let run = paragraphs::check(seed);
        is_sound(name, &run.built, &run.editor, &run.saved);
    }
}

/// Runs `check` over every beginning of the seeds of `target`.
fn each_beginning(target: &str, check: impl Fn(&[u8])) {
    for (_, seed) in seeds(target) {
        for end in 0..seed.len() {
            check(&seed[..end]);
        }
    }
}

/// Runs it over every seed of `target` with a byte of it changed.
fn each_change(target: &str, check: impl Fn(&[u8])) {
    for (_, seed) in seeds(target) {
        for at in 0..seed.len() {
            let mut changed = seed.clone();
            changed[at] ^= 0x15;
            check(&changed);
        }
    }
}

/// So does every beginning of one, which is what an input cut short asks for.
#[test]
fn every_beginning_of_a_seed_holds() {
    each_beginning("page_objects", |data| drop(edits::check(data)));
}

/// So does every seed with a byte of it changed, the damage a mutation does
/// first.
#[test]
fn every_seed_holds_with_a_byte_changed() {
    each_change("page_objects", |data| drop(edits::check(data)));
}

/// So does every beginning of one that edits paragraphs.
#[test]
fn every_beginning_of_a_paragraph_seed_holds() {
    each_beginning("paragraph_edit", |data| drop(paragraphs::check(data)));
}

/// And so does every one of those with a byte of it changed.
#[test]
fn every_paragraph_seed_holds_with_a_byte_changed() {
    each_change("paragraph_edit", |data| drop(paragraphs::check(data)));
}

/// The seeds make what the target is for: every kind of edit, to what the page
/// draws and to what a form on it does, and a list that is refused.
#[test]
fn the_seeds_make_every_edit() {
    let edits: Vec<(&str, bool, bool)> = seeds("page_objects")
        .iter()
        .flat_map(|(_, seed)| edits::check(seed).edits)
        .collect();
    for kind in [
        "remove",
        "matrix",
        "fill",
        "stroke",
        "blend",
        "dash",
        "text",
        "font",
        "move",
        "copy",
        "operators",
    ] {
        for inside in [false, true] {
            assert!(
                edits.contains(&(kind, inside, true)),
                "{kind}, inside a form: {inside}"
            );
        }
    }
    assert!(edits.iter().any(|&(_, _, made)| !made), "a list is refused");
}

/// A kind of paragraph, by what it is called and what makes one of it.
type Kind = (&'static str, fn(&Paragraph) -> bool);

/// Every kind there is.
const KINDS: [Kind; 8] = [
    ("an element's", |own| own.element.is_some()),
    ("no element's", |own| own.element.is_none()),
    ("one from the right", |own| own.rtl),
    ("one down a column", |own| {
        own.wmode == WritingMode::Vertical
    }),
    ("a justified one", |own| own.alignment == Alignment::Justify),
    ("one of several lines", |own| own.lines.len() > 1),
    ("a form's", |own| {
        own.lines[0].runs[0].object.path().len() > 1
    }),
    ("one that is stated", |own| {
        let mut runs = own.lines.iter().flat_map(|line| &line.runs);
        runs.any(|run| run.stated.is_some())
    }),
];

/// The seeds of paragraphs make what that target is for: texts for paragraphs of every
/// kind, in the font they had, in another and in none, and lists refused for want of room
/// and of a paragraph.
#[test]
fn the_seeds_edit_every_kind_of_paragraph() {
    let seeds = seeds("paragraph_edit").into_iter();
    let lists = seeds.flat_map(|(_, seed)| paragraphs::check(&seed).lists);
    let lists: Vec<_> = lists.collect();
    for (kind, is_one) in KINDS {
        let mut of = lists.iter().filter(|(_, of)| of.iter().any(is_one));
        let wrote = of.any(|(made, _)| {
            let written = made.as_ref().map(|made| made.applied.written.len());
            written.is_ok_and(|written| written > 0)
        });
        assert!(wrote, "{kind} is edited");
    }
    let made = lists.iter().filter_map(|(made, _)| made.as_ref().ok());
    let told: Vec<&FaceWarning> = made.flat_map(|made| &made.warnings).collect();
    let told = |is: fn(&FaceWarning) -> bool| told.iter().any(|told| is(told));
    assert!(told(|told| matches!(told, FaceWarning::Fallback { .. })));
    assert!(told(|told| matches!(told, FaceWarning::NotDrawn { .. })));
    let refused = |is: fn(&EditError) -> bool| {
        let mut refused = lists.iter().filter_map(|(made, _)| made.as_ref().err());
        refused.any(is)
    };
    assert!(refused(|why| matches!(why, EditError::Overflow { .. })));
    assert!(refused(|why| matches!(why, EditError::CutByClip { .. })));
    assert!(refused(|why| matches!(why, EditError::NoCode { .. })));
    assert!(refused(|why| matches!(
        why,
        EditError::NoSuchParagraph { .. }
    )));
    assert!(refused(|why| matches!(
        why,
        EditError::NotOneParagraph { .. }
    )));
}
