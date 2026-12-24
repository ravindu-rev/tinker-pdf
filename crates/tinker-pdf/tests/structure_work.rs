//! What reads a structure tree reads each value where it lies, rather than a
//! copy of it.
//!
//! An element may be named by any number of lists, and a class by any number of
//! elements (14.7.2, 14.7.6.2), so whatever is copied at a reading is copied as
//! often as it is named: a file of kilobytes asks for gigabytes that way. The
//! copy of a value that is thrown away is no step any tally counts, so this
//! binary installs `guard_support::Counting` as its global allocator, which
//! counts each allocation against the thread that made it, and holds what each
//! further reading allocates to a flat amount.

mod guard_support;
mod render_support;

use guard_support::{allocations_of, object, pdf, stream, Counting};
use tinker_pdf::Document;

#[global_allocator]
static COUNTING: Counting = Counting;

/// How many arrays [`long`] holds.
const ARRAYS: usize = 4_096;

/// How often an element is read beside once.
const FURTHER: usize = 32;

/// The most each further reading of one may allocate, an eighth of what a copy
/// of [`long`] does.
const FLAT: u64 = ARRAYS as u64 / 8;

/// A value whose every item is an allocation to whoever copies it.
fn long() -> String {
    format!("[{}]", "[0] ".repeat(ARRAYS))
}

/// What `read` allocates for each further time the document `written` gives for a count
/// names what it names, past the first.
#[track_caller]
fn each_further(
    label: &str,
    written: impl Fn(usize) -> Vec<u8>,
    read: impl Fn(&Document) -> usize,
) -> u64 {
    let [once, often] = [1, 1 + FURTHER].map(|times| {
        let document = Document::open(written(times)).expect("the document opens");
        let mut found = 0;
        let allocated = allocations_of(|| found = read(&document));
        assert_eq!(found, times, "{label}");
        allocated
    });
    often.saturating_sub(once) / FURTHER as u64
}

/// A document whose tree's root names one element `times` times, which has the entries
/// `element`.
fn named(times: usize, element: &str) -> Vec<u8> {
    pdf(&[
        object("<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>"),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>"),
        object(&format!(
            "<< /Type /StructTreeRoot /K [{}] >>",
            "5 0 R ".repeat(times)
        )),
        object(&format!("<< /P 4 0 R {element} >>")),
        object("<< /Type /Namespace /NS (http://example.com/ns) >>"),
    ])
}

/// **An element the tree names again is read again and nothing it holds is copied**: neither
/// a value the walk reads nor one beside it, in the element itself, in its attribute objects
/// and in the kids written within it.
#[test]
fn an_element_read_again_copies_no_value() {
    let long = long();
    let own = ["Type", "S", "T", "Lang", "Alt", "ActualText", "E", "ID"]
        .into_iter()
        .chain(["A", "AF", "C", "K", "NS", "Pg", "Spare"])
        .map(|key| match key {
            "S" => format!("/S {long}"),
            _ => format!("/S /P /{key} {long}"),
        });
    let attributes = [
        format!("/O {long}"),
        format!("/O /Table /Spare {long}"),
        format!("/O /Table /Scope {long}"),
        format!("/O /Table /RowSpan {long}"),
        format!("/O /Table /ColSpan {long}"),
        format!("/O /Table /Headers [{long}]"),
        format!("/O /List /ListNumbering {long}"),
        format!("/O /HTML-4.01 /start {long}"),
        format!("/O /NSO /NS 6 0 R /Spare {long}"),
    ];
    let attributes = attributes.iter().flat_map(|stated| {
        [
            format!("/A << {stated} >>"),
            format!("/A [<< {stated} >> 0]"),
        ]
    });
    let kids = [
        format!("/S /Span /Spare {long}"),
        format!("/Type /MCR /MCID {long}"),
        format!("/Type /MCR /MCID 0 /Spare {long}"),
        format!("/Type /MCR /MCID 0 /Stm {long} /StmOwn {long}"),
        format!("/Type /OBJR /Obj {long}"),
        format!("/Type /OBJR /Obj 3 0 R /Spare {long}"),
    ];
    let kids = kids
        .iter()
        .flat_map(|kid| [format!("/K << {kid} >>"), format!("/K [<< {kid} >>]")]);
    let within = attributes.chain(kids).map(|entry| format!("/S /P {entry}"));
    let elements = |document: &Document| {
        let tree = document.structure().expect("the document has a tree");
        tree.kids.len()
    };
    let copied = own.chain(within).filter_map(|element| {
        let label = element.replace(&long, "LONG");
        let each = each_further(&label, |times| named(times, &element), elements);
        (each >= FLAT).then(|| format!("{label}: {each} allocations at each reading"))
    });
    assert_eq!(copied.collect::<Vec<_>>(), Vec::<String>::new());
}

/// A document of `times` paragraphs of the class `/Long`, each of one word, whose class map
/// gives that the attributes `class`.
fn of_a_class(times: usize, class: &str) -> Vec<u8> {
    let shown = |at: usize| {
        let y = 990 - 20 * at;
        format!("/P << /MCID {at} >> BDC BT /F1 10 Tf 10 {y} Td (word) Tj ET EMC\n")
    };
    let content: String = (0..times).map(shown).collect();
    let paragraphs: Vec<String> = (0..times).map(|at| format!("{} 0 R", 7 + at)).collect();
    let paragraphs = paragraphs.join(" ");
    let mut objects = vec![
        object(
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R /MarkInfo << /Marked true >> >>",
        ),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 1000] /Contents 4 0 R \
             /StructParents 0 /Resources << /Font << /F1 5 0 R >> >> >>",
        ),
        stream("", content.as_bytes()),
        object("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"),
        object(&format!(
            "<< /Type /StructTreeRoot /K [{paragraphs}] /ClassMap << /Long {class} >> \
             /ParentTree << /Nums [0 [{paragraphs}]] >> >>"
        )),
    ];
    objects.extend(
        (0..times).map(|at| object(&format!("<< /S /P /P 6 0 R /Pg 3 0 R /C /Long /K {at} >>"))),
    );
    pdf(&objects)
}

/// **A class every paragraph names is read for the way its lines go without a copy of it**
/// (14.7.6.2, 14.8.5.4.2).
#[test]
fn a_class_read_again_copies_no_value() {
    let long = long();
    for class in [
        format!("<< /O /Layout /Spare {long} >>"),
        format!("<< /O /Layout /WritingMode {long} >>"),
        format!("[<< /O /Layout /Spare {long} >> << /O /Layout /WritingMode /LrTb >>]"),
        format!("<< /O {long} >>"),
        long.clone(),
    ] {
        let label = class.replace(&long, "LONG");
        let words = |document: &Document| {
            let page = document.page(0).expect("there is a page");
            page.text().plain_text().matches("word").count()
        };
        let each = each_further(&label, |times| of_a_class(times, &class), words);
        assert!(each < FLAT, "{label}: {each} allocations at each reading");
    }
}
