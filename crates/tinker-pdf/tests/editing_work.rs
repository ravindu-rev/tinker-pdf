//! What an editor is asked or given many times costs each time what that is, and
//! not what the document holds.
//!
//! What fills a form names one field as often as it likes, a caller asks for the
//! page of each annotation it has, and any number of annotations refer to one
//! colour, one border or one dash (12.5.2). What is gone through or copied for
//! each is so as often as there are of them, so a file of kilobytes asks for
//! minutes that way. No tally counts such a step, so this binary installs
//! `guard_support::Counting` as its global allocator, which counts each
//! allocation against the thread that made it, and holds what each further one
//! allocates to a flat amount.

mod guard_support;
mod render_support;

use guard_support::{allocations_of, object, pdf, Counting};
use tinker_pdf::form_data::{apply, FieldData, FormData};
use tinker_pdf::{Document, FieldValue, ObjRef, Object, PixelRegion, RenderOptions};

#[global_allocator]
static COUNTING: Counting = Counting;

/// How many fields, annotations or numbers there are beside what is asked for.
const HELD: usize = 4_096;

/// How often something is asked or given beside once.
const FURTHER: usize = 32;

/// The most that each further one may allocate, an eighth of what one allocation for
/// each that is [`HELD`] comes to.
const FLAT: u64 = HELD as u64 / 8;

/// What `run` allocates for each further time it is told of, past the first.
#[track_caller]
fn each_further(label: &str, run: impl Fn(usize) -> u64) {
    let [once, often] = [1, 1 + FURTHER].map(run);
    let each = often.saturating_sub(once) / FURTHER as u64;
    assert!(each < FLAT, "{label}: {each} allocations for each further");
}

/// A form of [`HELD`] fields for a text.
fn form() -> Vec<u8> {
    let fields: Vec<String> = (0..HELD).map(|at| format!("{} 0 R", 4 + at)).collect();
    let fields = fields.join(" ");
    let mut objects = vec![
        object(&format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] \
             /DA (/Helv 9 Tf 0 g) /DR << /Font << /Helv \
             << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >> >>"
        )),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(&format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [{fields}] >>"
        )),
    ];
    objects.extend((0..HELD).map(|at| {
        object(&format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (f{at}) /P 3 0 R /Rect [10 10 90 30] >>"
        ))
    }));
    pdf(&objects)
}

/// **A value for a field that has another is given to it without the form being read
/// again**, and draws nothing: the field is drawn for the last.
#[test]
fn a_field_named_again_is_not_looked_for_again() {
    let document = Document::open(form()).expect("the document opens");
    let given = |values: Vec<FieldData>| {
        let data = FormData {
            fields: values,
            ..FormData::default()
        };
        let mut editor = document.editor();
        let allocated = allocations_of(|| {
            assert_eq!(apply(&mut editor, &data), Ok(Vec::new()));
        });
        let last = data.fields.last().map(|field| &field.value);
        assert_eq!(Some(&editor.fields()[7].value), last);
        allocated
    };
    each_further("a text", |times| {
        given(
            (0..times)
                .map(|at| FieldData {
                    name: "f7".to_owned(),
                    value: FieldValue::Text(format!("text {at}")),
                })
                .collect(),
        )
    });
}

/// **The annotations of a full page are asked for one by one, and its list is gone through
/// for the first of them**: here for ones whose `/P` names it, though another page has them.
#[test]
fn an_annotation_asked_for_after_another_goes_through_no_page_again() {
    let others = 1 + FURTHER;
    let first = 5;
    let listed = |from: usize, count: usize| -> String {
        (from..from + count)
            .map(|num| format!("{num} 0 R "))
            .collect()
    };
    let mut objects = vec![
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>"),
        object(&format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Annots [{}] >>",
            listed(first, HELD)
        )),
        object(&format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Annots [{}] >>",
            listed(first + HELD, others)
        )),
    ];
    let annotation = object("<< /Type /Annot /Subtype /Square /P 3 0 R /Rect [1 1 9 9] >>");
    objects.extend(vec![annotation; HELD + others]);
    let document = Document::open(pdf(&objects)).expect("the document opens");

    let [full, other] = [3, 4].map(|num| ObjRef::new(num, 0));
    let numbered = |at: usize| ObjRef::new(u32::try_from(first + at).expect("few"), 0);
    let asked = |times: usize, from: usize, page: ObjRef| {
        let mut editor = document.editor();
        // Each is one that was edited, which a look at it takes a copy of.
        for at in 0..HELD + others {
            let Some(Object::Dict(dict)) = editor.get(numbered(at)) else {
                panic!("an annotation");
            };
            assert!(editor.put_dict_stated(numbered(at), dict));
        }
        allocations_of(|| {
            for at in from..from + times {
                assert_eq!(editor.page_of_annotation(numbered(at)), Some(page));
            }
        })
    };
    each_further("one of the page", |times| asked(times, HELD - others, full));
    each_further("one of another", |times| asked(times, HELD, other));
}

/// **A look reads what it is made by where that lies, and nothing of an array that is longer
/// than its table has it**, however many annotations share one.
#[test]
fn a_look_copies_nothing_that_annotations_share() {
    let numbers = format!("[{}]", "0 ".repeat(HELD));
    let long = format!("[{}]", "[0] ".repeat(HELD));
    let of_a_square = [
        ("/C 5 0 R", numbers.clone()),
        ("/IC 5 0 R", numbers.clone()),
        ("/RD 5 0 R", numbers.clone()),
        ("/BS 5 0 R", format!("<< /S /D /D {numbers} >>")),
        ("/BS 5 0 R", format!("<< /W 1 /Spare {long} >>")),
        ("/BE 5 0 R", format!("<< /S /C /I 1 /Spare {long} >>")),
        ("/Border 5 0 R", format!("[0 0 1 {numbers}]")),
        ("/Border [0 0 1 5 0 R]", numbers.clone()),
    ];
    let of_a_line = [("/L 5 0 R", numbers.clone())];
    let of_a_box = [("/CL 5 0 R /DA (/Helv 9 Tf 0 g) /Contents (a)", numbers)];
    let of_a_screen = [
        ("/MK 5 0 R", format!("<< /BG [1 0 0] /Spare {long} >>")),
        ("/3DD 5 0 R", format!("<< /Type /3D /VA {long} >>")),
    ];
    let cases = of_a_square.iter().map(|case| ("Square", case));
    let cases = cases.chain(of_a_line.iter().map(|case| ("Line", case)));
    let cases = cases.chain(of_a_box.iter().map(|case| ("FreeText", case)));
    let screens = of_a_screen.iter().zip(["Screen", "3D"]);
    let cases = cases.chain(screens.map(|(case, subtype)| (subtype, case)));
    for (subtype, (entries, shared)) in cases {
        each_further(&format!("{subtype} {entries}"), |times| {
            let kids: String = (0..times).map(|at| format!("{} 0 R ", 6 + at)).collect();
            let mut objects = vec![
                object("<< /Type /Catalog /Pages 2 0 R >>"),
                object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
                object("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Annots 4 0 R >>"),
                object(&format!("[{kids}]")),
                object(shared),
            ];
            let annotation = format!(
                "<< /Type /Annot /Subtype /{subtype} /F 4 /Rect [10 10 90 90] {entries} >>"
            );
            objects.extend(vec![object(&annotation); times]);
            let document = Document::open(pdf(&objects)).expect("the document opens");
            let page = document.page(0).expect("a page");
            let options = RenderOptions {
                region: Some(PixelRegion::new(0, 0, 1, 1)),
                ..RenderOptions::default()
            };
            allocations_of(|| drop(page.render(&options)))
        });
    }
}
