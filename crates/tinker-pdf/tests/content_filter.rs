//! ED-04.1: a filter over the operators of a page's content, on the facade.
//!
//! That redaction cuts a page on the same pipeline is `src/redact.rs`'s own
//! tests; that a filter which changes nothing leaves the content of every
//! fingerprint fixture as it is, `determinism.rs`'s.

use tinker_pdf::content_filter::{
    self, filter_parts, ContentEdit, ContentEdits, ContentFilter, ContentOperation, FilterError,
    FilteredPart, Pass, Token,
};
use tinker_pdf::{Document, DocumentBuilder, DocumentEditor, ObjRef, RenderOptions, WriteMode};
use tinker_pdf_cos::{CosDocument, WriteOptions};

mod written_support;
use written_support::{authored, rewritten};

/// A filter from a closure.
struct Told<F>(bool, F);

impl<F: FnMut(&ContentOperation<'_>, &mut ContentEdits<'_>)> ContentFilter for Told<F> {
    fn reads_state(&self) -> bool {
        self.0
    }

    fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
        (self.1)(operation, edits);
    }
}

/// The filter that does what `says` says, handed the state where `reads_state`.
fn told<F>(reads_state: bool, says: F) -> Told<F>
where
    F: FnMut(&ContentOperation<'_>, &mut ContentEdits<'_>),
{
    Told(reads_state, says)
}

/// Draws every line twice as wide.
fn wider(operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
    if let (b"w", [Token::Number(width)]) = (operation.operator(), operation.operands()) {
        edits.write(&[Token::Number(width * 2.0)], b"w");
    }
}

/// An editor of [`file`]'s document.
fn document(pages: &[&str], objects: &[(u32, String)]) -> DocumentEditor {
    let document = CosDocument::open(file(pages, objects)).expect("it opens");
    DocumentEditor::new(std::sync::Arc::new(document))
}

/// A document of `objects` whose pages are the first of them, objects 3 and on,
/// each its entries.
fn file(pages: &[&str], objects: &[(u32, String)]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len()).map(|n| format!("{} 0 R", 3 + n)).collect();
    let (count, kids) = (pages.len(), kids.join(" "));
    let mut file = String::from("%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    file += &format!(
        "2 0 obj\n<< /Type /Pages /Count {count} /Kids [{kids}] /MediaBox [0 0 99 99] >>\nendobj\n"
    );
    for (n, page) in pages.iter().enumerate() {
        let num = 3 + n;
        file += &format!("{num} 0 obj\n<< /Type /Page /Parent 2 0 R {page} >>\nendobj\n");
    }
    for (num, object) in objects {
        file += &format!("{num} 0 obj\n{object}\nendobj\n");
    }
    file += "trailer\n<< /Size 200 /Root 1 0 R >>\n%%EOF\n";
    file.into_bytes()
}

fn stream(entries: &str, content: &str) -> String {
    let length = content.len();
    format!("<< {entries} /Length {length} >>\nstream\n{content}\nendstream")
}

fn at(num: u32) -> ObjRef {
    ObjRef::new(num, 0)
}

/// The streams page `index` names, each with its content.
fn contents(editor: &DocumentEditor, index: u32) -> Vec<(u32, String)> {
    let page = editor.page_ref(index).expect("a page");
    let named = editor.page_contents(page).into_iter();
    named
        .map(|part| {
            let bytes = editor.stream_bytes(part).expect("it decodes");
            (part.num, String::from_utf8(bytes).expect("ASCII"))
        })
        .collect()
}

/// Every PDF in the repository's fixtures and in the render target's corpus
/// that opens without a password, by its path.
fn committed_documents() -> Vec<(String, Document)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
    let mut paths: Vec<std::path::PathBuf> = ["testdata", "fuzz/corpus/render_page"]
        .iter()
        .flat_map(|directory| std::fs::read_dir(format!("{root}{directory}")).expect("committed"))
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    let opened = paths.into_iter().filter_map(|path| {
        let document = Document::open(std::fs::read(&path).expect("it reads")).ok()?;
        let locked = document.is_encrypted() && document.authenticate("").is_err();
        (!locked).then(|| (path.display().to_string(), document))
    });
    opened.collect()
}

/// **A filter that changes nothing writes nothing**, whichever way it has the
/// content read and whether or not it says so, and leaves an untouched editor
/// untouched.
#[test]
fn a_filter_that_changes_nothing_writes_nothing() {
    let mut operators = 0;
    for (path, document) in committed_documents() {
        for reads_state in [true, false] {
            let mut editor = document.editor();
            let mut pass = Pass::new(&mut editor);
            for index in 0..document.page_count() {
                let mut nothing = told(reads_state, |_, _| {});
                let applied = pass.page(index, &mut nothing).expect("a page");
                assert!(applied.written.is_empty(), "{path}, page {index}");
                let mut keeps = told(reads_state, |operation, edits| {
                    assert_eq!(operation.state().is_some(), reads_state);
                    operators += 1;
                    edits.keep();
                });
                let applied = pass.page(index, &mut keeps).expect("a page");
                assert!(applied.written.is_empty(), "{path}, page {index}");
            }
            assert!(!editor.is_dirty(), "{path}");
        }
    }
    assert!(operators > 0, "the pages draw something");
}

/// Every operator is handed over once, in order, the state it is run in with it,
/// and what a form draws is not among them.
#[test]
fn a_filter_hears_each_operator_and_the_state_before_it() {
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
    let resources = format!(
        "/Resources << /XObject << /X 20 0 R >> /Font << /F {font} >> \
         /ColorSpace << /CS [/Indexed /DeviceRGB 1 <FF000000FF00>] >> >>"
    );
    let content = "2 0 0 3 10 20 cm /CS cs 1 sc 0.5 w q /X Do 4 w Q \
                   BT /F 12 Tf 2 Tr 3 4 Td (a) Tj ET 1 2";
    let page = format!("{resources} /Contents 10 0 R");
    let mut editor = document(
        &[&page],
        &[
            (10, stream("", content)),
            (
                20,
                stream("/Subtype /Form /BBox [0 0 9 9]", "7 w 0 0 5 5 re f"),
            ),
        ],
    );
    let mut heard = Vec::new();
    let mut listens = told(true, |operation, _| {
        let state = operation.state().expect("it asked");
        match operation.operator() {
            b"Do" => {
                assert_eq!(state.matrix(), [2.0, 0.0, 0.0, 3.0, 10.0, 20.0]);
                assert_eq!(state.fill().light, [0, 255, 0]);
                assert_eq!(state.fill().space.as_deref(), Some(&b"CS"[..]));
                assert_eq!(state.stroke().light, [0, 0, 0]);
                assert_eq!(state.line().width, 0.5);
                assert_eq!(operation.operands(), [Token::Name(b"X".to_vec())]);
            }
            b"w" if state.line().width != 1.0 => assert_eq!(state.line().width, 0.5),
            b"Tj" => {
                assert_eq!(state.font(), Some(&b"F"[..]));
                assert_eq!(state.font_size(), 12.0);
                assert_eq!(state.text_matrix(), [1.0, 0.0, 0.0, 1.0, 3.0, 4.0]);
                assert_eq!(state.line_matrix(), state.text_matrix());
                assert!(state.render_mode().fills() && state.render_mode().strokes());
                assert_eq!(state.line().width, 0.5, "restored");
                assert_eq!(operation.written(), b" (a) Tj");
            }
            b"" => assert_eq!(operation.operands().len(), 2),
            _ => {}
        }
        heard.push(String::from_utf8_lossy(operation.operator()).into_owned());
    });
    content_filter::page(&mut editor, 0, &mut listens).expect("a page");
    let expected = "cm cs sc w q Do w Q BT Tf Tr Td Tj ET ";
    assert_eq!(heard.join(" "), expected);
}

/// Of the streams of a page the ones that change are written, and one another
/// page draws is copied: once, for as many pages as it comes to the same for.
#[test]
fn only_what_changes_is_written_and_what_is_shared_is_copied() {
    let pages = [
        "/Contents [10 0 R 11 0 R]",
        "/Contents [10 0 R 12 0 R]",
        "/Contents [10 0 R 13 0 R]",
        "/Contents 14 0 R",
        "",
    ];
    let objects = [
        (10, stream("", "1 w 0 0 m")),
        (11, stream("/Kept 5.50", "9 9 l S 2 w")),
        (12, stream("", "8 8 l S")),
        (13, stream("", "7 7 l S")),
        (14, stream("", "0 0 m 1 1 l S")),
    ];
    let mut editor = document(&pages, &objects);
    let applied = content_filter::page(&mut editor, 1, &mut told(false, wider)).expect("a page");
    let shared = &contents(&editor, 1)[0];
    assert!(shared.0 > 14, "a copy");
    assert_eq!(shared.1, "2 w\n 0 0 m");
    assert_eq!(
        applied.written,
        [at(shared.0), at(4)],
        "and the page that names it"
    );
    assert_eq!(contents(&editor, 0)[0], (10, "1 w 0 0 m".to_string()));
    assert_eq!(contents(&editor, 1)[1], (12, "8 8 l S".to_string()));

    // One pass over them all makes one copy, which every page then draws.
    let mut editor = document(&pages, &objects);
    let mut pass = Pass::new(&mut editor);
    let mut written = Vec::new();
    for index in 0..5 {
        let applied = pass.page(index, &mut told(false, wider)).expect("a page");
        written.push(applied.written);
    }
    let copy = contents(&editor, 0)[0].0;
    assert!(copy > 14);
    assert_eq!(
        written,
        [
            vec![at(copy), at(11), at(3)],
            vec![at(4)],
            vec![at(5)],
            vec![],
            vec![],
        ]
    );
    for index in 0..3 {
        assert_eq!(
            contents(&editor, index)[0],
            (copy, "2 w\n 0 0 m".to_string())
        );
    }
    assert_eq!(contents(&editor, 0)[1].1, "9 9 l S\n4 w\n");
    let kept = editor.get(at(11)).expect("it is there");
    assert!(kept
        .as_dict()
        .expect("its entries")
        .contains_key(editor.intern(b"Kept")));

    // What is written across the streams' joint stands in the one it begins in,
    // and a page that draws nothing is given a stream to draw it.
    let mut editor = document(
        &["/Contents [10 0 R 11 0 R]", ""],
        &[(10, stream("", "0 g 3 ")), (11, stream("", " w 1 g"))],
    );
    content_filter::page(&mut editor, 0, &mut told(false, wider)).expect("a page");
    let texts: Vec<String> = contents(&editor, 0)
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert_eq!(texts, ["0 g\n6 w\n", " 1 g"]);
    let mut draws = told(false, |operation, edits| {
        if operation.operator().is_empty() {
            edits.write(&[], b"f");
        }
    });
    content_filter::page(&mut editor, 1, &mut draws).expect("a page");
    assert_eq!(contents(&editor, 1)[0].1, "f\n");
}

/// A stream that is no page's own is filtered where it is, its entries kept as
/// the file states them, in the state it makes and with its own names.
#[test]
fn a_form_is_filtered_where_it_is() {
    let form = stream(
        "/Subtype /Form /BBox [0 0 9 9.123456789] /Resources << /ColorSpace << /CS /DeviceRGB >> >>",
        "/CS cs 0 1 0 sc 5 5 2 2 re f",
    );
    let pages = ["/Contents 10 0 R", "/Contents 10 0 R"];
    let objects = [
        (10, stream("", "/X Do")),
        (20, form),
        (21, "<< /No /Stream >>".into()),
    ];
    let mut editor = document(&pages, &objects);
    let mut greens = 0;
    let mut strokes = told(true, |operation, edits| {
        let state = operation.state().expect("it asked");
        if operation.operator() == b"f" && state.fill().light == [0, 255, 0] {
            greens += 1;
            edits.write(&[], b"B");
        }
    });
    let mut pass = Pass::new(&mut editor);
    let applied = pass.stream(at(20), &mut strokes).expect("a form");
    assert_eq!(applied.written, [at(20)]);
    let mut nothing = told(false, |_, _| {});
    assert!(pass
        .stream(at(20), &mut nothing)
        .expect("a form")
        .written
        .is_empty());
    for num in [21, 150] {
        let refused = pass.stream(at(num), &mut nothing).expect_err("no stream");
        assert_eq!(refused, FilterError::NoSuchStream { stream: at(num) });
    }
    assert_eq!(greens, 1);
    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    let input = file(&pages, &objects);
    let appended = String::from_utf8_lossy(&saved[input.len()..]).into_owned();
    assert!(appended.contains("9.123456789"), "{appended}");
    let back = rewritten("a filtered form", &input, saved);
    let content = back.cos().stream_decoded(at(20)).expect("it decodes");
    assert_eq!(content, b"/CS cs 0 1 0 sc 5 5 2 2 re\nB\n");
}

/// Past the last page there is nothing to filter, and a filter may not write
/// more than an edit may beside what it stands for.
#[test]
fn what_cannot_be_filtered_is_refused() {
    let mut editor = document(&["/Contents 10 0 R"], &[(10, stream("", "f f"))]);
    let mut much = told(false, |_, edits| {
        edits.write_bytes(&vec![b' '; 48 << 20]);
    });
    let refused = content_filter::page(&mut editor, 1, &mut much).expect_err("one page");
    assert_eq!(refused, FilterError::NoSuchPage { page: 1, pages: 1 });
    assert_eq!(
        refused.to_string(),
        "there is no page 1: the document has 1"
    );
    for refused in [
        content_filter::page(&mut editor, 0, &mut much).expect_err("too much"),
        Pass::new(&mut editor)
            .stream(at(10), &mut much)
            .expect_err("too much"),
    ] {
        assert!(matches!(refused, FilterError::TooLarge { bytes } if bytes > 64 << 20));
    }
    assert!(!editor.is_dirty());
}

/// What a filter wrote is what the saved document draws.
#[test]
fn a_filtered_page_draws_what_was_written() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(30.0, 30.0, |page| page.raw(b"1 0 0 rg 0 0 30 30 re f"));
    let document = Document::open(builder.finish()).expect("it opens");
    let mut editor = document.editor();
    let mut blue = told(false, |operation, edits| {
        if operation.operator() == b"rg" {
            let blue = [0.0, 0.0, 1.0].map(Token::Number);
            edits.write(&blue, b"rg");
        }
    });
    content_filter::page(&mut editor, 0, &mut blue).expect("a page");
    let saved = authored("a filtered page", editor.save(&WriteOptions::default()));
    let drawn = saved
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    let blue = |pixel: &[u8]| pixel == [0, 0, 255];
    assert!(drawn.data.chunks_exact(3).all(blue), "{:?}", drawn.format);
}

/// **A filter that is a function is handed what a filter is, and does what it says**: each
/// operation of each part with its place, the operands and the bytes it is written by, the
/// state before it where that is asked for; and what it answers is written as a
/// [`ContentFilter`] writes it, one that was marked taken back from a later one, whole or but
/// for what was written for it.
#[test]
fn a_function_filters_as_a_filter_does() {
    let form = stream("/Subtype /Form /BBox [0 0 9 9]", "0 1 0 rg 1 1 2 2 re f");
    let pages = ["/Contents 10 0 R", "/Contents 11 0 R"];
    let objects = [
        (10, stream("", "q 3 w 1 0 0 rg 0 0 5 5 re f Q")),
        (11, stream("", "/Not /A /Word (a) 0 0 5 5 re f")),
        (20, form),
    ];
    let parts = [
        FilteredPart::Page(0),
        FilteredPart::Page(7),
        FilteredPart::Stream(at(20)),
    ];

    // What it is handed is what a filter is.
    for reads_state in [false, true] {
        let mut heard = Vec::new();
        let mut hears = told(reads_state, |operation, _| {
            let state = operation.state();
            heard.push((
                operation.operator().to_vec(),
                operation.operands().to_vec(),
                operation.written().to_vec(),
                operation.is_complete(),
                state.map(|state| {
                    let sizes = (state.font_size(), state.leading(), state.horizontal_scale());
                    let line = state.line();
                    (state.matrix(), state.fill().light, line.width, sizes)
                }),
            ));
        });
        let mut editor = document(&pages, &objects);
        let mut pass = Pass::new(&mut editor);
        pass.page(0, &mut hears).expect("a page");
        pass.stream(at(20), &mut hears).expect("a form");

        let mut editor = document(&pages, &objects);
        let mut steps = Vec::new();
        let mut places = Vec::new();
        let applied = filter_parts(&mut editor, &parts, reads_state, |part, step| {
            places.push((part, step.number));
            steps.push((
                step.operator,
                step.operands,
                step.written,
                step.is_complete,
                step.state.map(|state| {
                    let sizes = (state.font_size, state.leading, state.horizontal_scale);
                    (state.matrix, state.fill.light, state.line.width, sizes)
                }),
            ));
            Vec::new()
        });
        assert_eq!(steps, heard);
        let first = heard.iter().position(|(operator, ..)| operator.is_empty());
        let first = first.expect("the end of the page") + 1;
        let expected = (0..first).map(|number| (0, number));
        let expected = expected.chain((0..heard.len() - first).map(|number| (2, number)));
        assert_eq!(places, expected.collect::<Vec<_>>());
        let [Ok(page), Err(refused), Ok(stream)] = &applied[..] else {
            panic!("{applied:?}");
        };
        assert!(page.written.is_empty() && stream.written.is_empty());
        assert!(
            matches!(refused, FilterError::NoSuchPage { .. }),
            "{refused:?}"
        );
        assert_eq!(
            contents(&editor, 0),
            [(10, "q 3 w 1 0 0 rg 0 0 5 5 re f Q".into())]
        );
    }

    // And what it answers is done.
    let red = Token::Number(1.0);
    let write = |operands: &[Token], operator: &[u8]| ContentEdit::Write {
        operands: operands.to_vec(),
        operator: operator.to_vec(),
    };
    let mut editor = document(&pages, &objects);
    let applied = filter_parts(&mut editor, &parts[..1], false, |_, step| {
        match step.operator.as_slice() {
            // Written over, and what was written taken back by the fill, which has it back.
            b"w" => vec![write(&[Token::Number(9.0)], b"w"), ContentEdit::Mark],
            b"rg" => vec![
                ContentEdit::Keep,
                write(&[red.clone(), red.clone(), red.clone()], b"RG"),
                ContentEdit::Mark,
            ],
            b"f" => vec![
                ContentEdit::TakeBack {
                    number: 1,
                    is_written_alone: false,
                },
                ContentEdit::TakeBack {
                    number: 2,
                    is_written_alone: true,
                },
                // One that was never marked, and one that was taken back already.
                ContentEdit::TakeBack {
                    number: 0,
                    is_written_alone: false,
                },
                ContentEdit::TakeBack {
                    number: 1,
                    is_written_alone: false,
                },
                ContentEdit::Remove,
                ContentEdit::WriteBytes(b"B".to_vec()),
            ],
            b"Q" => vec![ContentEdit::WriteFirst {
                operands: vec![Token::Number(4.0)],
                operator: b"M".to_vec(),
            }],
            _ => Vec::new(),
        }
    });
    assert!(applied[0].is_ok(), "{applied:?}");
    let written = contents(&editor, 0).remove(0).1;
    let words: Vec<&str> = written.split_whitespace().collect();
    // What is written first stands before the first of the stream.
    assert_eq!(words.join(" "), "4 M q 1 0 0 rg 0 0 5 5 re B Q");
}
