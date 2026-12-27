use super::*;
use crate::appearance::{ButtonFace, FieldBorder, FieldBorderStyle, FieldLook};
use crate::build::{DocumentBuilder, FormXObject};
use crate::dest::{ActionTarget, DestKind, FieldSelection};
use crate::form;
use crate::object::PdfString;
use crate::pages::{self, Rect};
use crate::resolve::Resolve;
use crate::warn::{Warning, WarningKind};
use crate::write::{WriteMode, WriteOptions};
use crate::written_support::{authored, rewritten};

fn document(pages: usize) -> Arc<CosDocument> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    for i in 0..pages {
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, &format!("page {i}"));
        });
    }
    Arc::new(authored("pages of text", builder.finish()))
}

/// The edits saved with `mode`, held as a save of the bytes the editor was
/// opened over, and read again from the saved bytes.
#[track_caller]
fn reopen(editor: &DocumentEditor, mode: WriteMode) -> CosDocument {
    let bytes = editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    });
    rewritten(
        &format!("an edit saved as {mode:?}"),
        editor.document().bytes(),
        &bytes,
    );
    CosDocument::open(bytes).expect("the saved document opens")
}

/// The shape of `pdfjs/test/pdfs/bug1980958.pdf`, transcribed.
///
/// 219 bytes, four objects, and the last of them numbered `2147483647` —
/// `i32::MAX`, which is legal: 7.3.10 puts no ceiling on an object number
/// beyond the ten-digit field of a cross-reference entry. There is no
/// `startxref` and no `trailer`, so the file opens through the rescan
/// ladder with a synthesised root, and it renders its 10 x 10 page in
/// under two seconds.
///
/// The bytes are hand-written here rather than read from the corpus,
/// because the corpus is fetched and this test has to run without it.
fn numbered_to_the_ceiling() -> Arc<CosDocument> {
    let text = concat!(
        "%PDF-1.7\n",
        "1 0 obj <</Type /Catalog /Pages 2 0 R>>\nendobj\n",
        "2 0 obj <</Type /Pages /Kids [3 0 R] /Count 1>>\nendobj\n",
        "3 0 obj <</Type /Page /Parent 2 0 R /MediaBox [0 0 10 10]>>\nendobj\n",
        "\n2147483647 0 obj <</Root 1 0 R>>\nendobj\n",
    );
    let doc = CosDocument::open(text.as_bytes().to_vec()).expect("it opens");
    assert_eq!(doc.max_object_number(), 2_147_483_647, "the premise");
    Arc::new(doc)
}

/// **A rewrite costs what the document holds, not what its numbering
/// allows.**
///
/// This document holds four objects. Walking `1..=max_object_number()` to
/// find them is two thousand million lookups, which is not a hang in the
/// sense of a loop that never ends — it is a loop over the numbers the
/// file *could* have used instead of the four it did. The corpus runner
/// reads the difference as a slow file and the fuzzers prove no crash
/// rather than progress, so nothing in the suite covered it until this.
///
/// Asserted on the *size of the output* rather than on a clock. A dense
/// implementation cannot produce a small file: it would have to write
/// two thousand million cross-reference entries before it could write the
/// trailer. So this measures work done, and stays true on a fast machine
/// and a slow one — the discipline `bounds_ledger.rs` states by banning
/// `Instant::now` from itself.
#[test]
fn a_rewrite_carries_the_objects_the_document_has() {
    let editor = DocumentEditor::new(numbered_to_the_ceiling());
    let bytes = editor.save(&WriteOptions::default());
    rewritten(
        "four objects numbered to the ceiling, rewritten",
        editor.document().bytes(),
        &bytes,
    );
    assert!(
        bytes.len() < 2048,
        "a four-object rewrite is {} bytes",
        bytes.len()
    );

    let saved = CosDocument::open(bytes).expect("the rewrite reopens");
    assert_eq!(pages::count(&saved), 1, "and it is still the same page");
}

/// The same, on the path that writes a cross-reference **stream**.
///
/// A separate test because `WriteOptions::default()` has `object_streams`
/// off, so the classic table is what the test above exercises — and the
/// classic table has been written in subsections, and therefore sparse,
/// since it was written. The stream form was the dense one, and 7.5.8.2's
/// `/Index` is the same subsection device under another name.
#[test]
fn a_packed_rewrite_carries_the_objects_the_document_has() {
    let editor = DocumentEditor::new(numbered_to_the_ceiling());
    let bytes = editor.save(&WriteOptions {
        object_streams: true,
        compress: true,
        ..WriteOptions::default()
    });
    rewritten(
        "four objects numbered to the ceiling, rewritten packed",
        editor.document().bytes(),
        &bytes,
    );
    assert!(
        bytes.len() < 2048,
        "a four-object rewrite is {} bytes",
        bytes.len()
    );

    let saved = CosDocument::open(bytes).expect("the rewrite reopens");
    assert_eq!(pages::count(&saved), 1, "and it is still the same page");
}

/// **A rewrite has none of the containers of the file it came from.** An object stream
/// and a cross-reference stream are how that file was written (7.5.7, 7.5.8), and every
/// object that lay in one lies there as it was before an edit: carried along, what was
/// changed or deleted is still in the new file for whoever decodes its streams.
#[test]
fn a_rewrite_leaves_the_containers_of_its_file_behind() {
    let packed = WriteOptions {
        object_streams: true,
        compress: true,
        ..WriteOptions::default()
    };
    let mut editor = DocumentEditor::new(document(2));
    let _ = editor.set_title("The secret plan");
    let forgotten = editor.allocate();
    let words = PdfString::literal(b"a secret note".to_vec());
    editor.put(forgotten, Object::String(words));
    let source = Arc::new(authored("a packed document", editor.save(&packed)));

    let streams = |doc: &CosDocument, kind: &[u8]| -> Vec<Vec<u8>> {
        let numbers = doc.xref().iter().map(|(num, _)| ObjRef::new(num, 0));
        numbers
            .filter(|r| {
                let object = doc.get(*r).expect("it reads");
                let kind_of = |dict: &Dict| dict.get_name(Name::TYPE);
                let is = object.as_stream().and_then(|stream| kind_of(&stream.dict));
                is.and_then(|name| doc.name_bytes(name)).as_deref() == Some(kind)
            })
            .map(|r| doc.stream_decoded(r).expect("it decodes"))
            .collect()
    };
    let says = |stream: &[u8]| stream.windows(6).any(|at| at == b"secret");
    let containers = streams(&source, b"ObjStm");
    assert!(containers.iter().any(|one| says(one)), "the premise");

    let mut editor = DocumentEditor::new(Arc::clone(&source));
    let _ = editor.set_title("The plan");
    editor.delete(forgotten);
    let linearized = WriteOptions {
        linearize: true,
        ..WriteOptions::default()
    };
    // How many of either there are is the layout's own: one of each at most.
    for (what, options, most) in [
        ("a rewrite", WriteOptions::default(), 0),
        ("a packed rewrite", packed, 1),
        ("a linearized rewrite", linearized, 0),
    ] {
        let bytes = editor.save(&options);
        rewritten(what, source.bytes(), &bytes);
        let saved = CosDocument::open(bytes).expect("it opens");
        assert_eq!(pages::count(&saved), 2, "{what}");
        assert_eq!(streams(&saved, b"ObjStm").len(), most, "{what}");
        for kind in [&b"ObjStm"[..], b"XRef"] {
            let kept = streams(&saved, kind);
            assert!(kept.len() <= 1, "{what}");
            assert!(!kept.iter().any(|one| says(one)), "{what}");
        }
    }
    // An update is appended to the file, which it leaves as it is.
    let saved = reopen(&editor, WriteMode::Incremental);
    assert_eq!(streams(&saved, b"ObjStm"), containers);
    assert_eq!(pages::count(&saved), 2);

    // Nor does an edit that puts every stream back bring them along. One that it adds is the
    // document's, whatever it says it is.
    let mut editor = DocumentEditor::new(Arc::clone(&source));
    for (num, _) in source.xref().iter() {
        let r = ObjRef::new(num, 0);
        let object = source.get(r).expect("it reads");
        if let Some(stream) = object.as_stream() {
            let dict = stream.dict.clone();
            let data = source.stream_raw(r).expect("its bytes");
            editor.put_stream(r, StreamData { dict, data });
        }
    }
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(editor.intern(b"XRef")));
    let (added, data) = (editor.allocate(), b"what an edit adds".to_vec());
    editor.put_stream(added, StreamData { dict, data });
    let saved = reopen(&editor, WriteMode::Rewrite);
    assert!(streams(&saved, b"ObjStm").is_empty());
    assert_eq!(streams(&saved, b"XRef"), [b"what an edit adds"]);
}

#[test]
fn an_untouched_editor_is_not_dirty() {
    let editor = DocumentEditor::new(document(2));
    assert!(!editor.is_dirty());
    assert_eq!(editor.page_refs().len(), 2);
}

#[test]
fn deleting_a_page_removes_it() {
    let mut editor = DocumentEditor::new(document(3));
    assert!(editor.delete_page(1));
    assert!(editor.is_dirty());

    let saved = reopen(&editor, WriteMode::Incremental);
    assert_eq!(pages::count(&saved), 2);
    crate::removed_support::none_is_left("a page deleted", &saved);

    // The page that remains in the middle is the one that was third.
    let text = pages::content_bytes(&saved, &pages::collect(&saved)[1]);
    assert!(String::from_utf8_lossy(&text).contains("page 2"));
}

#[test]
fn moving_a_page_reorders_it() {
    let mut editor = DocumentEditor::new(document(3));
    assert!(editor.move_page(2, 0));

    let saved = reopen(&editor, WriteMode::Incremental);
    let first = pages::content_bytes(&saved, &pages::collect(&saved)[0]);
    assert!(
        String::from_utf8_lossy(&first).contains("page 2"),
        "the last page is now first"
    );
    assert_eq!(pages::count(&saved), 3, "and none were lost");
}

#[test]
fn rotating_a_page_accumulates_and_normalizes() {
    let mut editor = DocumentEditor::new(document(1));
    assert!(editor.rotate_page(0, 90));
    assert!(editor.rotate_page(0, 90));

    let saved = reopen(&editor, WriteMode::Incremental);
    assert_eq!(pages::collect(&saved)[0].rotation, 180);

    // And a further turn wraps rather than growing.
    let mut editor = DocumentEditor::new(Arc::new(saved));
    assert!(editor.rotate_page(0, 270));
    let saved = reopen(&editor, WriteMode::Incremental);
    assert_eq!(pages::collect(&saved)[0].rotation, 90);
}

/// A turn is taken on top of the rotation a page is seen in, whether that is the page's
/// own or the tree's above it (7.7.3.4), stated in place or as an object of its own, and
/// no other page turns with it.
#[test]
fn a_page_is_turned_from_the_rotation_it_inherits() {
    for (tree, own, turned) in [
        (Some(90), None, 180),
        (Some(270), None, 0),
        (Some(90), Some(180), 270),
        (Some(90), Some(0), 90),
        (None, Some(180), 270),
        (None, None, 90),
    ] {
        for apart in [false, true] {
            let mut editor = DocumentEditor::new(document(2));
            let page = editor.page_refs()[0];
            let parent = editor.get(page).and_then(|page| {
                let page = page.as_dict()?;
                page.get_ref(Name::PARENT)
            });
            for (node, stated) in [(parent.expect("its parent"), tree), (page, own)] {
                let Some(stated) = stated.map(|turn| Object::Int(i64::from(turn))) else {
                    continue;
                };
                let Some(Object::Dict(mut dict)) = editor.get(node) else {
                    panic!("a node of the tree is a dictionary");
                };
                let stated = if apart {
                    let object = editor.allocate();
                    editor.put(object, stated);
                    Object::Ref(object)
                } else {
                    stated
                };
                dict.insert(editor.intern(b"Rotate"), stated);
                editor.put(node, Object::Dict(dict));
            }
            let what = format!("{own:?} under {tree:?}, apart: {apart}");
            let saved = reopen(&editor, WriteMode::Rewrite);
            let seen = own.or(tree).unwrap_or(0);
            assert_eq!(pages::collect(&saved)[0].rotation, seen, "{what}");

            let mut editor = DocumentEditor::new(Arc::new(saved));
            assert_eq!(editor.page_rotation(0), Some(seen), "{what}");
            assert!(editor.rotate_page(0, 90));
            assert_eq!(editor.page_rotation(0), Some(turned), "{what}");
            assert_eq!(editor.page_rotation(2), None, "there are two pages");
            let saved = reopen(&editor, WriteMode::Incremental);
            let pages = pages::collect(&saved);
            assert_eq!(pages[0].rotation, turned, "{what}");
            assert_eq!(pages[1].rotation, tree.unwrap_or(0), "{what}");
        }
    }
}

/// **A `/Rotate` the document chose cannot overflow a turn** (ruling 1).
///
/// The existing value was added to the caller's before either was reduced,
/// so a page stating `/Rotate 9223372036854775807` panicked in a debug build
/// on any positive turn and wrapped in a release one. A turn is still taken
/// on top of what the page reads as: `i64::MAX` reads as 0 (7 rounds down),
/// so a quarter more is 90, and `i64::MIN` reads as 0 too (352 rounds up).
/// The caller's turn is a multiple of 90 now (the next test), so its ends
/// are the largest and smallest multiples an `i64` holds, which are whole
/// turns: `i64::MAX - 7` and `i64::MIN + 8`.
#[test]
fn a_rotate_near_the_ends_of_an_integer_turns_without_overflowing() {
    for (stated, by, expected) in [
        (i64::MAX, 90, 90),
        (i64::MIN, -90, 270),
        (90, i64::MAX - 7, 90),
        (i64::MAX, i64::MIN + 8, 0),
        (i64::MIN, i64::MAX - 7, 0),
    ] {
        let mut editor = DocumentEditor::new(document(1));
        let page = editor.page_refs()[0];
        let Some(Object::Dict(mut dict)) = editor.get(page) else {
            panic!("the page is a dictionary");
        };
        dict.insert(editor.intern(b"Rotate"), Object::Int(stated));
        editor.put(page, Object::Dict(dict));
        let saved = reopen(&editor, WriteMode::Rewrite);

        let mut editor = DocumentEditor::new(Arc::new(saved));
        assert!(editor.rotate_page(0, by));
        let saved = reopen(&editor, WriteMode::Rewrite);
        assert_eq!(
            pages::collect(&saved)[0].rotation,
            expected,
            "/Rotate {stated} turned by {by}"
        );
    }
}

/// **A turn that is not a quarter is refused, and changes nothing.**
///
/// 7.7.3.3 makes `/Rotate` a multiple of 90, and this method's contract has
/// always been a quarter-turn multiple; anything else used to be rounded to
/// the nearest quarter — 45 became 90 — on every surface but the CLI, which
/// refused it on its own (ruling 11). Now the facade refuses for all of them.
#[test]
fn a_turn_that_is_not_a_quarter_is_refused_and_changes_nothing() {
    let mut editor = DocumentEditor::new(document(1));
    assert!(editor.rotate_page(0, 90));
    for by in [45, 1, -89, 135, i64::MAX, i64::MIN] {
        assert!(!editor.rotate_page(0, by), "a turn of {by} is refused");
    }
    let saved = reopen(&editor, WriteMode::Rewrite);
    assert_eq!(
        pages::collect(&saved)[0].rotation,
        90,
        "only the quarter turn was taken"
    );
}

/// **A crop box reaches the file as the rectangle the caller stated.**
///
/// Read back through `pages::collect`, which clips a crop box to the media
/// box — so a rectangle inside the page comes back untouched and this test
/// says the writer put it there rather than that the reader invented it.
#[test]
fn a_crop_box_is_written_as_the_rectangle_it_was_given() {
    let mut editor = DocumentEditor::new(document(1));
    assert!(editor.set_crop_box(0, 10.0, 20.0, 90.0, 80.0));

    let saved = reopen(&editor, WriteMode::Incremental);
    let crop = pages::collect(&saved)[0].crop_box;
    assert!((crop.x0 - 10.0).abs() < 1e-9, "{crop:?}");
    assert!((crop.y0 - 20.0).abs() < 1e-9, "{crop:?}");
    assert!((crop.x1 - 90.0).abs() < 1e-9, "{crop:?}");
    assert!((crop.y1 - 80.0).abs() < 1e-9, "{crop:?}");
}

/// **Corners in any order are the same rectangle**, and a degenerate one is
/// refused rather than written.
///
/// 7.9.5 wants two distinct corners and says nothing about which is which,
/// so a caller passing the top-right first is not making a mistake. A
/// caller passing the same corner twice is: a crop box of no area is a page
/// no viewer can show, and writing it would put the refusal off until
/// somebody opened the file.
#[test]
fn a_crop_box_normalizes_its_corners_and_refuses_a_degenerate_one() {
    let mut editor = DocumentEditor::new(document(1));
    assert!(editor.set_crop_box(0, 90.0, 80.0, 10.0, 20.0));
    let saved = reopen(&editor, WriteMode::Incremental);
    let crop = pages::collect(&saved)[0].crop_box;
    assert!(crop.x0 < crop.x1 && crop.y0 < crop.y1, "{crop:?}");
    assert!((crop.x0 - 10.0).abs() < 1e-9, "{crop:?}");

    let mut editor = DocumentEditor::new(document(1));
    assert!(!editor.set_crop_box(0, 10.0, 20.0, 10.0, 80.0), "no width");
    assert!(!editor.set_crop_box(0, 10.0, 20.0, 90.0, 20.0), "no height");
    assert!(
        !editor.set_crop_box(0, f64::NAN, 0.0, 1.0, 1.0),
        "not a number"
    );
    assert!(!editor.set_crop_box(9, 0.0, 0.0, 1.0, 1.0), "no such page");
    assert!(
        !editor.is_dirty(),
        "a refused crop box changes nothing at all"
    );
}

#[test]
fn out_of_range_page_operations_are_refused() {
    let mut editor = DocumentEditor::new(document(2));
    assert!(!editor.delete_page(9));
    assert!(!editor.move_page(0, 9));
    assert!(!editor.move_page(9, 0));
    assert!(!editor.rotate_page(9, 90));
    assert!(!editor.append_content(9, b"0 0 1 1 re f"));
    assert!(!editor.is_dirty(), "a refused edit changes nothing");
}

/// 7.5.5 Table 15: `/Prev` names the previous cross-reference *section*.
/// Naming the end of the file instead leaves every object the update did
/// not carry unreachable — and the reader hides it, because a document it
/// cannot walk falls to the repair scanner and finds the objects anyway.
/// So the assertion is on the **ladder level**, not on the content: every
/// page-operation test in this file reads correctly either way.
#[test]
fn an_incremental_save_chains_to_the_table_it_updates() {
    let mut editor = DocumentEditor::new(document(3));
    assert!(editor.delete_page(1));

    let saved = reopen(&editor, WriteMode::Incremental);
    assert_eq!(
        saved.ladder_level(),
        crate::LadderLevel::Trust,
        "the update was walked, not rescanned: {:?}",
        saved.warnings()
    );
    assert!(saved.warnings().is_empty(), "{:?}", saved.warnings());
    assert_eq!(saved.revisions().len(), 2, "two revisions, chained");
    assert_eq!(pages::count(&saved), 2);
    crate::removed_support::none_is_left("a page deleted", &saved);
}

#[test]
fn an_incremental_save_keeps_the_original_bytes() {
    let doc = document(2);
    let original = doc.bytes().to_vec();

    let mut editor = DocumentEditor::new(doc);
    editor.rotate_page(0, 90);
    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    rewritten("a page turned by an update", &original, &saved);

    assert!(
        saved.starts_with(&original),
        "the signable prefix must survive an edit"
    );
}

/// **An update section is written without copying the original.** The
/// section [`DocumentEditor::save_update`] writes copies no byte of the
/// document, and the whole save copies the document once, to put the section
/// after it; the two are one file — the document's bytes, then the section —
/// whose update reopens to the edit, so every offset the section states is
/// counted from the document's start. A document that does not end in a
/// newline gets one at the head of its section, and one that does gets none.
/// An editor that changed nothing writes a section too: the free head, the
/// trailer and its chain.
#[test]
fn an_update_section_is_written_without_copying_the_original() {
    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let mut bare = document(3).bytes().to_vec();
    while matches!(bare.last(), Some(b'\n' | b'\r')) {
        bare.pop();
    }
    let ended = [&bare[..], b"\n"].concat();
    for bytes in [ended, bare] {
        let doc = Arc::new(CosDocument::open(bytes.clone()).expect("it opens"));
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        assert!(editor.rotate_page(1, 90));
        let note = editor.allocate();
        editor.put(note, Object::Int(7));

        let _ = crate::write::count::take();
        let section = editor.save_update(&options);
        assert_eq!(
            crate::write::count::take(),
            0,
            "the section copies nothing of the document"
        );
        assert_eq!(
            section.first() == Some(&b'\n'),
            !bytes.ends_with(b"\n"),
            "a newline first exactly when the document does not end in one"
        );

        let whole = editor.save(&options);
        assert_eq!(
            crate::write::count::take(),
            bytes.len() as u64,
            "the whole save copies the document once"
        );
        assert!(
            whole == [&bytes[..], &section[..]].concat(),
            "the save is the document's bytes and then the section"
        );
        rewritten("a page turned and a number added", &bytes, &whole);

        let saved = CosDocument::open(whole).expect("the update reopens");
        assert_eq!(
            saved.ladder_level(),
            crate::LadderLevel::Trust,
            "every offset the section states is where its object is: {:?}",
            saved.warnings()
        );
        assert!(saved.warnings().is_empty(), "{:?}", saved.warnings());
        assert_eq!(saved.revisions().len(), 2, "chained to the document");
        assert_eq!(saved.get(note).ok().as_deref(), Some(&Object::Int(7)));
        assert_eq!(pages::collect(&saved)[1].rotation, 90);
    }

    let doc = document(1);
    let editor = DocumentEditor::new(Arc::clone(&doc));
    let _ = crate::write::count::take();
    let section = editor.save_update(&options);
    assert_eq!(crate::write::count::take(), 0);
    let whole = editor.save(&options);
    authored("an update that changed nothing", &whole);
    assert!(whole == [doc.bytes(), &section[..]].concat());
}

/// `changed_numbers` names exactly the objects the update section writes:
/// what was put, written as a stream and deleted, and the page-tree nodes a
/// page move rewrites, ascending — each one a row of the section's table,
/// which states nothing else but object zero's free head. An untouched
/// editor's section writes no object and names none.
#[test]
fn the_changed_numbers_are_the_sections_objects() {
    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let doc = document(3);
    assert!(DocumentEditor::new(Arc::clone(&doc))
        .changed_numbers()
        .is_empty());

    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let note = editor.allocate();
    editor.put(note, Object::Int(7));
    let image = editor.allocate();
    editor.put_stream(
        image,
        StreamData {
            dict: Dict::new(),
            data: b"bytes".to_vec(),
        },
    );
    let pages = pages::collect(&doc);
    let gone = pages::contents(&doc, &pages[2])
        .first()
        .copied()
        .expect("page 3 draws");
    editor.delete(gone);
    assert!(editor.move_page(0, 2));
    let changed = editor.changed_numbers();
    assert!(
        changed.windows(2).all(|pair| pair[0] < pair[1]),
        "ascending, each once: {changed:?}"
    );
    for num in [note.num, image.num, gone.num] {
        assert!(changed.contains(&num), "{num} is written: {changed:?}");
    }
    for page in &pages {
        assert!(
            changed.contains(&page.reference.num),
            "a moved tree rewrites every page's /Parent: {changed:?}"
        );
    }

    // The reopen reads the section's rows and nothing else
    // (`a_reopen_parses_only_what_changed`), so the numbers it touches are
    // the rows the section states.
    let section = editor.save_update(&options);
    // The save is the document's bytes and then the section, held before the
    // count starts so the door's own reading touches nothing it counts.
    rewritten(
        "three pages, an update that moves, deletes and adds",
        doc.bytes(),
        [doc.bytes(), &section[..]].concat(),
    );
    let _ = crate::doc::count::take();
    let reopened = CosDocument::reopen(&doc, section).expect("it reopens");
    let mut rows = crate::doc::count::take();
    assert_eq!(reopened.full_open, None);
    assert!(rows.remove(&0), "the free head's row is read");
    assert_eq!(
        rows.into_iter().collect::<Vec<_>>(),
        changed,
        "the section's rows are the changed numbers"
    );
}

#[test]
fn appended_content_does_not_disturb_what_was_there() {
    let mut editor = DocumentEditor::new(document(1));
    assert!(editor.append_content(0, b"1 0 0 rg 10 10 50 20 re f"));

    let saved = reopen(&editor, WriteMode::Incremental);
    let content = pages::content_bytes(&saved, &pages::collect(&saved)[0]);
    let text = String::from_utf8_lossy(&content);

    assert!(text.contains("page 0"), "the original drawing survives");
    assert!(text.contains("1 0 0 rg"), "and the addition is present");
    assert!(
        text.matches('q').count() >= 2,
        "each part is bracketed so neither can disturb the other"
    );
}

/// A page whose `/Contents` array is an object of its own keeps what it draws:
/// what is appended to it goes after the streams the array names, and an array
/// an edit has put is read as one the file holds is.
#[test]
fn appended_content_keeps_what_an_indirect_array_draws() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(doc.clone());
    let page = editor.page_ref(0).expect("the page");
    let [drawn] = editor.page_contents(page)[..] else {
        panic!("one stream");
    };
    let array = editor.allocate();
    editor.put(array, Object::Array(vec![Object::Ref(drawn)]));
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("a page is a dictionary");
    };
    dict.insert(Name::CONTENTS, Object::Ref(array));
    editor.put(page, Object::Dict(dict));
    assert_eq!(editor.page_contents(page), [drawn], "as the edit has it");

    let saved = reopen(&editor, WriteMode::Rewrite);
    assert_eq!(
        pages::contents(&saved, &pages::collect(&saved)[0]),
        [drawn],
        "and as the file does"
    );
    let mut editor = DocumentEditor::new(Arc::new(saved));
    assert!(editor.append_content(0, b"1 0 0 rg 10 10 50 20 re f"));
    let saved = reopen(&editor, WriteMode::Incremental);
    let content = pages::content_bytes(&saved, &pages::collect(&saved)[0]);
    let text = String::from_utf8_lossy(&content);
    assert!(text.contains("page 0"), "the original drawing survives");
    assert!(text.contains("1 0 0 rg"), "and the addition is present");

    assert!(
        editor.page_contents(drawn).is_empty(),
        "a stream is no page"
    );
    let gone = ObjRef::new(9999, 0);
    assert!(editor.page_contents(gone).is_empty());
}

/// A page with more content than is read is left as it is by what has to know
/// all of that, and by what would be drawn after it and not be seen.
#[test]
fn a_page_with_more_content_than_is_read_is_left_as_it_is() {
    let mut editor = DocumentEditor::new(document(2));
    let page = editor.page_ref(0).expect("the page");
    let form = FormXObject {
        bbox: [0.0, 0.0, 9.0, 9.0],
        matrix: None,
        group: None,
        content: b"0 0 9 9 re f",
    };
    let form = editor.add_form(&form, Dict::new()).expect("a form");
    let (over, under) = (StampPlacement::Over, StampPlacement::Under);
    let name = editor.stamp(0, form, over).expect("a page");

    // A mebibyte of white space, named six hundred times.
    let blank = editor.allocate();
    let data = vec![b' '; 1 << 20];
    let dict = Dict::new();
    editor.put_stream(blank, StreamData { dict, data });
    let mut parts = editor.page_contents(page);
    parts.extend(std::iter::repeat_n(blank, 600));
    let parts = parts.into_iter().map(Object::Ref).collect();
    let mut look = Dict::new();
    look.insert(editor.intern(b"N"), Object::Ref(form));
    let mut square = Dict::new();
    square.insert(Name::SUBTYPE, Object::Name(editor.intern(b"Square")));
    let corners = [10, 10, 19, 19].map(Object::Int);
    square.insert(editor.intern(b"Rect"), Object::Array(corners.to_vec()));
    square.insert(editor.intern(b"AP"), Object::Dict(look));
    let square = Object::Array(vec![Object::Dict(square)]);
    let has = |editor: &DocumentEditor| match editor.get(page) {
        Some(Object::Dict(page)) => page,
        other => panic!("a page is a dictionary: {other:?}"),
    };
    let mut had = has(&editor);
    had.insert(Name::CONTENTS, Object::Array(parts));
    had.insert(editor.intern(b"Annots"), square.clone());
    editor.put(page, Object::Dict(had));
    let had = has(&editor);

    assert_eq!(editor.stamp(0, form, over), None);
    assert_eq!(editor.unstamp(0, &name), None);
    assert_eq!(editor.restamp(0, &name, form, None), None);
    assert!(!editor.append_content(0, b"0 0 9 9 re f"));
    let done = editor.flatten(&[0], FlattenPolicy::default());
    let done = done.expect("the page is there");
    let kept = KeptAnnotation {
        page: 0,
        index: 0,
        why: WhyKept::Unread,
    };
    assert_eq!((done.painted, done.kept), (0, vec![kept]));
    assert_eq!(has(&editor), had);

    // What is drawn before it is seen, and so is what is drawn on another page.
    assert!(editor.stamp(0, form, under).is_some());
    let other = editor.page_ref(1).expect("the other page");
    let Some(Object::Dict(mut dict)) = editor.get(other) else {
        panic!("a page is a dictionary");
    };
    dict.insert(editor.intern(b"Annots"), square);
    editor.put(other, Object::Dict(dict));
    let done = editor.flatten(&[0, 1], FlattenPolicy::default());
    let done = done.expect("the pages are there");
    assert_eq!((done.painted, done.kept), (1, vec![kept]));

    let warnings = editor.document().warnings();
    let told = |warning: &&Warning| warning.kind == WarningKind::ContentTruncated;
    let told: Vec<_> = warnings.iter().filter(told).collect();
    assert_eq!(told.len(), 1, "once, however often it is read");
    assert_eq!(told[0].object, Some(page));
}

/// A page's resources are its own, or those of the nearest node above it that
/// has any (7.7.3.4), as the editor has every node on the way: one it put,
/// one it deleted, and a tree that goes round in a ring, which ends.
#[test]
fn a_pages_resources_are_the_nearest_nodes_that_has_any() {
    let mut editor = DocumentEditor::new(document(1));
    let page = editor.page_ref(0).expect("the page");
    let nodes = [editor.allocate(), editor.allocate()];
    let shared = editor.allocate();
    let saying = |editor: &DocumentEditor, says: i64| {
        let mut resources = Dict::new();
        resources.insert(editor.intern(b"Says"), Object::Int(says));
        Object::Dict(resources)
    };
    let node = |resources: Option<Object>, parent: Option<ObjRef>| {
        let mut dict = Dict::new();
        if let Some(resources) = resources {
            dict.insert(Name::RESOURCES, resources);
        }
        if let Some(parent) = parent {
            dict.insert(Name::PARENT, Object::Ref(parent));
        }
        Object::Dict(dict)
    };
    let says = |editor: &DocumentEditor| {
        let resources = editor.page_resources(page).expect("a dictionary");
        resources.get_int(editor.intern(b"Says"))
    };

    editor.put(page, node(None, Some(nodes[0])));
    editor.put(nodes[0], node(None, Some(nodes[1])));
    editor.put(shared, saying(&editor, 2));
    editor.put(nodes[1], node(Some(Object::Ref(shared)), None));
    assert_eq!(says(&editor), Some(2), "past one that has none");
    editor.put(nodes[0], node(Some(saying(&editor, 1)), Some(nodes[1])));
    assert_eq!(says(&editor), Some(1), "the nearer");
    editor.put(page, node(Some(saying(&editor, 0)), Some(nodes[0])));
    assert_eq!(says(&editor), Some(0), "its own");
    // A null is no entry (7.3.7), as the reader of a document has it.
    editor.put(page, node(Some(Object::Null), Some(nodes[0])));
    assert_eq!(says(&editor), Some(1), "past a null");

    editor.put(page, node(None, Some(nodes[0])));
    editor.delete(nodes[0]);
    assert_eq!(says(&editor), None, "nothing is above a deleted node");
    editor.put(nodes[0], node(None, Some(page)));
    assert_eq!(says(&editor), None, "a ring");
    assert_eq!(editor.page_resources(shared), Some(Dict::new()), "no page");
    let number = editor.allocate();
    editor.put(number, Object::Int(1));
    assert_eq!(editor.page_resources(number), None);
}

/// A number that an object was put under is not handed out for another: one past those in
/// use, and the last there is, after which there are none.
#[test]
fn a_number_something_was_put_under_is_not_handed_out() {
    let mut editor = DocumentEditor::new(document(1));
    let next = editor.upcoming().num;
    let at = |num| ObjRef::new(num, 0);
    editor.put(at(next + 5), Object::Int(1));
    assert_eq!(editor.allocate(), at(next + 6));
    editor.put(at(next), Object::Int(2));
    editor.put(at(u32::MAX), Object::Int(3));
    assert_eq!(editor.allocate(), at(next + 7));
    editor.put_stream(
        at(next + 9),
        StreamData {
            dict: Dict::new(),
            data: Vec::new(),
        },
    );
    assert_eq!(editor.allocate(), at(next + 10));

    // A document that has the last number has those before it to give.
    let bytes = editor.save(&WriteOptions::default());
    let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));
    assert_eq!(doc.max_object_number(), u32::MAX, "the premise");
    for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
        let mut editor = DocumentEditor::new(doc.clone());
        let added: Vec<ObjRef> = (0..3).map(|_| editor.allocate()).collect();
        for (value, r) in (10..).zip(&added) {
            editor.put(*r, Object::Int(value));
        }
        let options = WriteOptions {
            mode,
            ..WriteOptions::default()
        };
        let saved = CosDocument::open(editor.save(&options)).expect("it opens");
        let read = |r: ObjRef| saved.get(r).ok().and_then(|object| object.as_int());
        let values: Vec<Option<i64>> = added.iter().map(|r| read(*r)).collect();
        assert_eq!(values, [Some(10), Some(11), Some(12)], "{mode:?}");
        assert_eq!(read(at(u32::MAX)), Some(3), "{mode:?}");
        assert_eq!(read(at(next + 5)), Some(1), "{mode:?}");
        assert_eq!(pages::count(&saved), 1, "{mode:?}");
    }
}

/// An editor's revision is new after every change to what it holds and after a
/// rollback, the same while nothing changes, and never another editor's.
#[test]
fn a_revision_is_one_state_of_one_editor() {
    let doc = document(3);
    let mut editor = DocumentEditor::new(doc.clone());
    let mut other = DocumentEditor::new(doc);
    assert_eq!((editor.revision(), other.revision()), (0, 0), "untouched");

    let mut seen = vec![0];
    let mut new = |editor: &DocumentEditor, what: &str| {
        let revision = editor.revision();
        assert!(!seen.contains(&revision), "{what}");
        assert_eq!(revision, editor.revision(), "{what}, asked twice");
        seen.push(revision);
    };
    let next = editor.upcoming();
    assert_eq!(editor.upcoming(), next, "asked, not handed out");
    let object = editor.allocate();
    assert_eq!((object, editor.upcoming().num), (next, next.num + 1));
    assert_eq!(editor.revision(), 0, "a number handed out is no change");
    let before = editor.checkpoint();
    editor.put(object, Object::Null);
    new(&editor, "an object");
    other.put(object, Object::Null);
    new(&other, "the same in another editor");
    let dict = Dict::new();
    editor.put_stream(
        object,
        StreamData {
            dict,
            data: Vec::new(),
        },
    );
    new(&editor, "a stream");
    editor.delete(object);
    new(&editor, "a deletion");
    assert!(editor.move_page(0, 2));
    new(&editor, "the page order");
    editor.restore(&before);
    new(&editor, "a rollback");
    assert!(!editor.delete_page(9));
    let _ = (
        editor.page_refs(),
        editor.page_count(),
        editor.view().is_ok(),
    );
    assert_eq!(
        Some(&editor.revision()),
        seen.last(),
        "reading is no change"
    );
}

#[test]
fn annotations_reach_the_page() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(doc.clone());

    let rect = Rect {
        x0: 10.0,
        y0: 10.0,
        x1: 60.0,
        y1: 30.0,
    };
    let note = annot::text_note(&doc, rect, "a remark", false);
    assert!(editor.add_annotation(0, note).is_some());

    let saved = reopen(&editor, WriteMode::Incremental);
    let page = pages::collect(&saved)[0].reference;
    let object = saved.get(page).expect("the page loads");
    let annots = object
        .as_dict()
        .and_then(|d| d.get_array(saved.intern(b"Annots")))
        .map(<[Object]>::to_vec)
        .unwrap_or_default();

    assert_eq!(annots.len(), 1, "one annotation");
    let annot_ref = annots[0].as_objref().expect("a reference");
    let annot = saved.get(annot_ref).expect("it loads");
    let dict = annot.as_dict().expect("a dictionary");

    let subtype = dict
        .get(saved.intern(b"Subtype"))
        .and_then(Object::as_name)
        .and_then(|n| saved.name_bytes(n));
    assert_eq!(subtype.as_deref(), Some(b"Text".as_slice()));
    assert_eq!(
        dict.get_int(saved.intern(b"F")),
        Some(4),
        "the print flag is set, or it will not appear on paper"
    );
}

/// An annotation without an appearance stream is drawn by guesswork, and
/// viewers guess differently. One is attached on the way in, and it has to
/// survive being written and read back as a real form.
/// What an annotation refers to may be as new as the annotation: a font put
/// in the form's `/DR`, and an array put as an object of its own, by the
/// editor the annotation is added through.
#[test]
fn an_appearance_is_drawn_from_what_the_editor_has() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(doc.clone());
    let parsed = |text: &str| {
        let mut sink = crate::warn::WarningSink::new();
        crate::parse::parse_object_at(text.as_bytes(), 0, doc.names_table(), &mut sink)
            .object
            .as_dict()
            .cloned()
            .expect("a dictionary")
    };

    let font = editor.allocate();
    let font_dict =
        parsed("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    editor.put(font, Object::Dict(font_dict));
    let form = parsed(&format!(
        "<< /Fields [] /DR << /Font << /New {} 0 R >> >> >>",
        font.num
    ));
    let acro_form = editor.intern(b"AcroForm");
    assert!(editor.update_catalog(|catalog| {
        catalog.insert(acro_form, Object::Dict(form));
    }));
    let points = editor.allocate();
    editor.put(
        points,
        Object::Array([10, 10, 60, 10, 60, 60].map(Object::Int).to_vec()),
    );

    for annotation in [
        "<< /Type /Annot /Subtype /FreeText /Rect [10 10 90 40] /DA (/New 10 Tf) \
         /Contents (new) >>"
            .to_owned(),
        format!(
            "<< /Type /Annot /Subtype /Polygon /Rect [0 0 90 90] /Vertices {} 0 R >>",
            points.num
        ),
    ] {
        let added = editor
            .add_annotation(0, parsed(&annotation))
            .expect("it is added");
        let ap = editor
            .get(added)
            .and_then(|o| o.as_dict().cloned())
            .and_then(|d| d.get_dict(editor.intern(b"AP")).cloned());
        assert!(
            ap.is_some(),
            "drawn from the editor's objects: {annotation}"
        );
    }
}

/// An image the editor writes is the object a builder writes for the same
/// data, its soft mask an object of its own, and what is not an image of the
/// size it claims — or names a colour space only a builder registers — writes
/// nothing.
#[test]
fn an_image_is_added_as_an_object_of_its_own() {
    use crate::build::{CompressedImage, ImageColorSpace, ImageData, SoftMask};

    let doc = document(1);
    let mut editor = DocumentEditor::new(doc.clone());
    let samples = ImageData::Rgb8 {
        width: 2,
        height: 1,
        data: &[255, 0, 0, 0, 0, 255],
    };
    let plain = editor.add_image(&samples).expect("samples are an image");
    let masked = ImageData::Compressed(CompressedImage {
        width: 2,
        height: 1,
        bits_per_component: 8,
        color_space: ImageColorSpace::DeviceGray,
        filter: None,
        data: &[0, 128],
        soft_mask: Some(SoftMask {
            width: 2,
            height: 1,
            bits_per_component: 8,
            filter: None,
            data: &[255, 64],
        }),
        color_key_mask: None,
    });
    let masked = editor.add_image(&masked).expect("so are masked samples");

    let next = editor.next;
    for refused in [
        ImageData::Rgb8 {
            width: 2,
            height: 2,
            data: &[0; 6],
        },
        ImageData::Jpeg(b"not a JPEG"),
        ImageData::Compressed(CompressedImage {
            width: 1,
            height: 1,
            bits_per_component: 8,
            color_space: ImageColorSpace::Icc {
                resource: b"CS0",
                components: 3,
            },
            filter: None,
            data: &[0; 3],
            soft_mask: None,
            color_key_mask: None,
        }),
    ] {
        assert!(editor.add_image(&refused).is_none());
    }
    assert_eq!(editor.next, next, "a refused image takes no object number");

    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    let again = CosDocument::open(saved).expect("the saved file opens");
    let dict = |r: ObjRef| {
        let object = again.get(r).expect("an object");
        object
            .as_stream()
            .map(|s| s.dict.clone())
            .expect("a stream")
    };
    let int = |dict: &Dict, key: &[u8]| dict.get_int(again.intern(key));
    let name = |dict: &Dict, key: &[u8]| dict.get_name(again.intern(key));

    let image = dict(plain);
    assert_eq!(name(&image, b"Subtype"), Some(again.intern(b"Image")));
    assert_eq!(
        name(&image, b"ColorSpace"),
        Some(again.intern(b"DeviceRGB"))
    );
    assert_eq!(
        (int(&image, b"Width"), int(&image, b"Height")),
        (Some(2), Some(1))
    );
    assert!(!image.contains_key(again.intern(b"SMask")));
    assert_eq!(
        again.stream_decoded(plain).expect("its samples"),
        [255, 0, 0, 0, 0, 255]
    );
    let mask = dict(masked)
        .get_ref(again.intern(b"SMask"))
        .expect("the mask is its own object");
    assert_eq!(
        name(&dict(mask), b"ColorSpace"),
        Some(again.intern(b"DeviceGray"))
    );
    assert_eq!(again.stream_decoded(mask).expect("its samples"), [255, 64]);
}

/// **What the images of one JBIG2 file share is one object** (7.4.7) however
/// many of them are added, for as long as the editor has it as it was written:
/// not once it is changed, nor where a rollback took it back.
#[test]
fn jbig2_images_of_one_file_share_their_segments() {
    let file = crate::jbig2_image(&crate::jbig2_embed::tests::example()).expect("it reads");
    let limits = tinker_pdf_filters::Limits::new(1 << 20);
    let page = file.page(0, &limits).expect("it is drawn");
    let mut editor = DocumentEditor::new(document(1));
    let shared = |editor: &DocumentEditor, image: ObjRef| {
        let Some(Object::Dict(dict)) = editor.get(image) else {
            panic!("an image");
        };
        let parms = dict.get_dict(Name::DECODE_PARMS).expect("its own");
        parms
            .get_ref(editor.intern(b"JBIG2Globals"))
            .expect("an object")
    };
    let first = editor.add_image(&page.image()).expect("an image");
    let held = shared(&editor, first);
    let next = editor.next;
    let second = editor.add_image(&page.image()).expect("another");
    assert_eq!((shared(&editor, second), editor.next), (held, next + 1));

    let before = editor.checkpoint();
    editor.put(held, Object::Null);
    let third = editor.add_image(&page.image()).expect("a third");
    let anew = shared(&editor, third);
    assert_ne!(anew, held, "the object is none that has them now");
    editor.restore(&before);
    let fourth = editor.add_image(&page.image()).expect("a fourth");
    assert_eq!(shared(&editor, fourth), held);

    let mut other = DocumentEditor::new(document(1));
    let empty = other.checkpoint();
    let image = other.add_image(&page.image()).expect("an image");
    let gone = shared(&other, image);
    other.restore(&empty);
    let image = other.add_image(&page.image()).expect("an image again");
    let held = shared(&other, image);
    // A stream that the editor wrote comes back as its dictionary, and this one's says
    // nothing of what it is.
    let Some(Object::Dict(dict)) = other.get(held) else {
        panic!("the segments {gone:?} had were taken back");
    };
    assert!(dict.get(Name::SUBTYPE).is_none(), "{dict:?}");
}

/// A stamp that is an image is ISO 32000-2's `StampImage`, which has no
/// `/Name`, keeps what else its dictionary says and is drawn from the image;
/// without one, or with something else, nothing is added.
#[test]
fn an_image_stamp_is_added_with_its_look() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(doc.clone());
    let image = editor
        .add_image(&crate::build::ImageData::Gray8 {
            width: 1,
            height: 2,
            data: &[0, 255],
        })
        .expect("samples are an image");
    let mut stamp = Dict::new();
    let numbers = |values: [i64; 4]| Object::Array(values.map(Object::Int).to_vec());
    stamp.insert(editor.intern(b"Rect"), numbers([10, 10, 50, 30]));
    stamp.insert(
        editor.intern(b"Name"),
        Object::Name(editor.intern(b"Approved")),
    );
    stamp.insert(
        editor.intern(b"T"),
        Object::String(crate::object::PdfString::literal(b"A Person".to_vec())),
    );

    let before = editor.checkpoint();
    let next = editor.next;
    let page = editor.page_ref(0).expect("a page");
    assert!(editor.add_image_stamp(0, stamp.clone(), page).is_none());
    assert!(editor.add_image_stamp(9, stamp.clone(), image).is_none());
    assert!(editor.add_image_stamp(0, Dict::new(), image).is_none());
    assert_eq!(editor.next, next, "a refused stamp writes nothing");

    let added = editor
        .add_image_stamp(0, stamp.clone(), image)
        .expect("an image stamp");
    let dict = editor
        .get(added)
        .and_then(|o| o.as_dict().cloned())
        .expect("a dictionary");
    let name = |key: &[u8]| dict.get_name(editor.intern(key));
    assert_eq!(name(b"Type"), Some(editor.intern(b"Annot")));
    assert_eq!(name(b"Subtype"), Some(editor.intern(b"Stamp")));
    assert_eq!(name(b"IT"), Some(editor.intern(b"StampImage")));
    assert_eq!(name(b"Name"), None, "an image stamp has no /Name");
    assert!(dict.contains_key(editor.intern(b"T")));
    let look = dict
        .get_dict(editor.intern(b"AP"))
        .and_then(|ap| ap.get_ref(editor.intern(b"N")))
        .expect("its look");
    assert_eq!(
        editor.stream_bytes(look).expect("its content"),
        b"q\n10 0 0 20 25 10 cm\n/Im0 Do\nQ\n"
    );

    editor.restore(&before);
    assert!(editor.get(added).is_none_or(|o| o.is_null()));
}

/// The dictionary `text` is, read as `doc` reads one.
fn dictionary(doc: &CosDocument, text: &str) -> Dict {
    let mut sink = crate::warn::WarningSink::new();
    crate::parse::parse_object_at(text.as_bytes(), 0, doc.names_table(), &mut sink)
        .object
        .as_dict()
        .cloned()
        .expect("a dictionary")
}

/// 12.5.6.14: a pop-up "shall have no appearance stream", so adding one gives
/// it none, and its window is a form of its own that leaves it as it was.
#[test]
fn a_popups_window_is_a_form_and_not_an_appearance() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(doc.clone());
    let note = "<< /Type /Annot /Subtype /Text /Rect [0 0 9 9] /T (Ada) /Contents (Hm) >>";
    let note = editor
        .add_annotation(0, dictionary(&doc, note))
        .expect("the note is added");
    let popup = format!(
        "<< /Type /Annot /Subtype /Popup /Rect [10 10 110 70] /Parent {} 0 R >>",
        note.num
    );
    let popup = editor
        .add_annotation(0, dictionary(&doc, &popup))
        .expect("the pop-up is added");
    let held = |editor: &DocumentEditor, r: ObjRef| {
        let object = editor.get(r).expect("an object");
        object.as_dict().cloned().expect("a dictionary")
    };
    let before = held(&editor, popup);
    assert!(!before.contains_key(editor.intern(b"AP")));

    let window = editor.add_popup_window(popup).expect("it has a window");
    assert_eq!(held(&editor, popup), before, "the pop-up is as it was");
    let bbox = held(&editor, window)
        .get_array(editor.intern(b"BBox"))
        .and_then(Rect::from_array);
    assert_eq!(
        bbox,
        Some(Rect {
            x0: 10.0,
            y0: 10.0,
            x1: 110.0,
            y1: 70.0
        })
    );
    let content = editor.stream_bytes(window).expect("its content");
    for shown in [&b"(Ada) Tj"[..], b"(Hm) Tj"] {
        assert!(content.windows(shown.len()).any(|w| w == shown));
    }

    let next = editor.next;
    let page = editor.page_ref(0).expect("a page");
    let bare = editor.allocate();
    editor.put(
        bare,
        Object::Dict(dictionary(&doc, "<< /Subtype /Popup /Rect [1 1 1 9] >>")),
    );
    for other in [note, page, window, bare, ObjRef { num: 900, gen: 0 }] {
        assert_eq!(editor.add_popup_window(other), None, "{other:?}");
    }
    assert_eq!(editor.next, next + 1, "a refused window writes nothing");
}

/// 12.5.6.23: a redaction's normal appearance is its mark and its rollover
/// one what is left when it is applied, which one that leaves its region bare
/// does not have.
#[test]
fn a_redaction_is_given_its_mark_and_its_overlay() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(doc.clone());
    let mut looks = |entries: &str| {
        let text = format!("<< /Subtype /Redact /Rect [10 10 60 30] {entries} >>");
        let added = editor
            .add_annotation(0, dictionary(&doc, &text))
            .expect("it is added");
        let object = editor.get(added).expect("the annotation");
        let states = object
            .as_dict()
            .and_then(|d| d.get_dict(editor.intern(b"AP")))
            .cloned()
            .expect("its appearances");
        [b"N", b"R", b"D"].map(|key| {
            let form = states.get_ref(editor.intern(key))?;
            editor
                .stream_bytes(form)
                .map(|data| String::from_utf8_lossy(&data).into_owned())
        })
    };
    let [mark, overlay, down] = looks("/IC [0 0 1]");
    assert!(mark.is_some_and(|mark| mark.starts_with("0.85 0.1 0.1 RG\n")));
    assert_eq!(
        overlay.as_deref(),
        Some("0 0 1 rg\n10 10 m\n60 10 l\n60 30 l\n10 30 l\nh\nf\n")
    );
    assert_eq!(down, None);
    let [mark, overlay, _] = looks("");
    assert!(mark.is_some() && overlay.is_none());
}

#[test]
fn an_annotation_is_given_an_appearance_stream() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(doc.clone());

    let rect = Rect {
        x0: 10.0,
        y0: 10.0,
        x1: 60.0,
        y1: 30.0,
    };
    let square = annot::square(
        &doc,
        rect,
        annot::Color {
            r: 1.0,
            g: 0.0,
            b: 0.0,
        },
        2.0,
    );
    editor.add_annotation(0, square).expect("it is added");

    let saved = reopen(&editor, WriteMode::Incremental);
    let page = pages::collect(&saved)[0].reference;
    let annot_ref = saved
        .get(page)
        .ok()
        .and_then(|o| o.as_dict().cloned())
        .and_then(|d| d.get_array(saved.intern(b"Annots")).map(<[Object]>::to_vec))
        .and_then(|a| a.first().and_then(Object::as_objref))
        .expect("the annotation is on the page");

    let annot = saved.get(annot_ref).expect("it loads");
    let form_ref = annot
        .as_dict()
        .and_then(|d| d.get_dict(saved.intern(b"AP")))
        .and_then(|ap| ap.get_ref(saved.intern(b"N")))
        .expect("with a normal appearance");

    let form = saved.get(form_ref).expect("the form loads");
    let form_dict = form.as_dict().expect("a stream dictionary");
    assert_eq!(
        form_dict
            .get_name(saved.intern(b"Subtype"))
            .and_then(|n| saved.name_bytes(n))
            .as_deref(),
        Some(b"Form".as_slice()),
        "the appearance is a form XObject"
    );

    let content = saved.stream_decoded(form_ref).expect("its content decodes");
    let text = String::from_utf8_lossy(&content);
    assert!(text.contains(" re"), "which draws the square: {text}");
}

/// Several added at once stand after those the page has, in their order, each
/// with an appearance of its own; none is written for a page that is not there.
#[test]
fn annotations_added_together_stand_in_their_order() {
    let doc = document(2);
    let mut editor = DocumentEditor::new(doc.clone());
    let note = |at: f64| {
        let rect = Rect {
            x0: at,
            y0: 10.0,
            x1: at + 20.0,
            y1: 30.0,
        };
        annot::text_note(&doc, rect, "a remark", false)
    };
    let first = editor.add_annotation(1, note(10.0)).expect("it is added");
    let notes = vec![note(40.0), note(70.0), note(100.0)];
    let others = editor.add_annotations(1, notes).expect("they are added");
    assert_eq!(others.len(), 3);
    assert_eq!(editor.add_annotations(1, Vec::new()), Some(Vec::new()));
    let before = editor.object_numbers();
    assert_eq!(editor.add_annotations(2, vec![note(10.0)]), None);
    assert_eq!(editor.object_numbers(), before, "no form is left behind");

    let saved = reopen(&editor, WriteMode::Incremental);
    let page = saved.get(pages::collect(&saved)[1].reference);
    let page = page.expect("the page loads");
    let list = page
        .as_dict()
        .and_then(|page| page.get_array(saved.intern(b"Annots")));
    let list = list.expect("the page has annotations").iter();
    let list: Vec<ObjRef> = list.filter_map(Object::as_objref).collect();
    assert_eq!(list, [&[first][..], &others].concat());
    let drawn = list.iter().map(|annotation| {
        let annotation = saved.get(*annotation).expect("it loads");
        let states = annotation
            .as_dict()
            .and_then(|dict| dict.get_dict(saved.intern(b"AP")));
        states
            .and_then(|states| states.get_ref(saved.intern(b"N")))
            .expect("it is drawn")
    });
    let drawn: std::collections::BTreeSet<ObjRef> = drawn.collect();
    assert_eq!(drawn.len(), 4, "each by its own form");
}

/// A page's trap network is the last of its annotations (12.5.6.21), whatever is added
/// to it afterwards, by itself or together; another annotation that is the last is
/// followed by what is added.
#[test]
fn a_trap_network_stays_the_last_annotation() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let annotation = |subtype: &str| {
        let text = format!("<< /Type /Annot /Subtype /{subtype} /Rect [10 10 20 20] >>");
        dictionary(&doc, &text)
    };
    let first = editor
        .add_annotation(0, annotation("Square"))
        .expect("added");
    let traps = editor
        .add_annotation(0, annotation("TrapNet"))
        .expect("added");
    let second = editor
        .add_annotation(0, annotation("Circle"))
        .expect("added");
    let marks = vec![annotation("PrinterMark"), annotation("PrinterMark")];
    let marks = editor.add_annotations(0, marks).expect("added");

    let page = editor.page_ref(0).expect("a page");
    let page = editor.get(page).expect("it is read");
    let list = editor.resolve_key(page.as_dict().expect("a page"), doc.intern(b"Annots"));
    let list = list.as_array().expect("a list").iter();
    let list: Vec<ObjRef> = list.filter_map(Object::as_objref).collect();
    assert_eq!(list, [first, second, marks[0], marks[1], traps]);
}

/// An appearance supplied by the caller is theirs, not ours to replace.
#[test]
fn a_supplied_appearance_is_left_alone() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(doc.clone());

    let rect = Rect {
        x0: 10.0,
        y0: 10.0,
        x1: 60.0,
        y1: 30.0,
    };
    let mut square = annot::square(
        &doc,
        rect,
        annot::Color {
            r: 1.0,
            g: 0.0,
            b: 0.0,
        },
        2.0,
    );
    let mine = ObjRef::new(4242, 0);
    let mut ap = Dict::new();
    ap.insert(doc.intern(b"N"), Object::Ref(mine));
    square.insert(doc.intern(b"AP"), Object::Dict(ap));

    let annot_ref = editor.add_annotation(0, square).expect("it is added");
    let kept = editor
        .get(annot_ref)
        .and_then(|o| o.as_dict().cloned())
        .and_then(|d| d.get_dict(doc.intern(b"AP")).cloned())
        .and_then(|ap| ap.get_ref(doc.intern(b"N")))
        .expect("the appearance survives");
    assert_eq!(kept, mine);
}

#[test]
fn a_highlights_quadpoints_follow_the_specifications_order() {
    let doc = document(1);
    // Upper-left, upper-right, lower-left, lower-right.
    let quad = [10.0, 30.0, 60.0, 30.0, 10.0, 10.0, 60.0, 10.0];
    let dict = annot::highlight(
        &doc,
        &[quad],
        annot::Color {
            r: 1.0,
            g: 1.0,
            b: 0.0,
        },
    );

    let points = dict
        .get_array(doc.intern(b"QuadPoints"))
        .expect("quad points");
    assert_eq!(points.len(), 8);
    assert_eq!(points[0].as_number(), Some(10.0));
    assert_eq!(points[1].as_number(), Some(30.0), "upper edge first");

    // The rectangle encloses the quad.
    let rect = dict.get_array(doc.intern(b"Rect")).expect("a rect");
    assert_eq!(rect[0].as_number(), Some(10.0));
    assert_eq!(rect[3].as_number(), Some(30.0));
}

/// The rectangle of a highlight holds its quads, corners in order, whichever
/// way the text under each runs.
#[test]
fn a_highlights_rectangle_holds_text_that_is_turned() {
    let doc = document(1);
    let yellow = annot::Color {
        r: 1.0,
        g: 1.0,
        b: 0.0,
    };
    // Upper-left, upper-right, lower-left, lower-right, as the text has them.
    let turned = [
        ("upright", [10.0, 30.0, 60.0, 30.0, 10.0, 10.0, 60.0, 10.0]),
        ("up", [10.0, 10.0, 10.0, 30.0, 60.0, 10.0, 60.0, 30.0]),
        ("over", [60.0, 10.0, 10.0, 10.0, 60.0, 30.0, 10.0, 30.0]),
        ("down", [60.0, 30.0, 60.0, 10.0, 10.0, 30.0, 10.0, 10.0]),
    ];
    let rect = |quads: &[[f64; 8]]| -> Vec<f64> {
        let dict = annot::highlight(&doc, quads, yellow);
        let rect = dict.get_array(doc.intern(b"Rect")).expect("a rect");
        rect.iter().filter_map(Object::as_number).collect()
    };
    for (runs, quad) in turned {
        assert_eq!(rect(&[quad]), [10.0, 10.0, 60.0, 30.0], "{runs}");
    }
    let further = [100.0, 5.0, 90.0, 5.0, 100.0, 9.0, 90.0, 9.0];
    assert_eq!(rect(&[turned[2].1, further]), [10.0, 5.0, 100.0, 30.0]);
}

#[test]
fn a_deleted_object_reads_as_null_afterwards() {
    let doc = document(1);
    let mut editor = DocumentEditor::new(doc);
    let victim = editor.allocate();
    editor.put(victim, Object::Int(5));
    assert_eq!(editor.get(victim), Some(Object::Int(5)));

    editor.delete(victim);
    assert_eq!(
        editor.get(victim),
        Some(Object::Null),
        "a deleted object must not read as its old value"
    );
}

/// An object is changed once the editor writes it or deletes it, and a page's
/// content the editor has not touched is still the file's: what
/// `stream_bytes` reads for it is the file's decode.
#[test]
fn an_object_is_changed_once_written_or_deleted() {
    let doc = document(2);
    let first = pages::collect(&doc)[0].clone();
    let content = pages::contents(&doc, &first)[0];
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(!editor.has_changed(content), "nothing is written yet");
    assert_eq!(
        editor.stream_bytes(content),
        doc.stream_decoded(content).ok(),
        "an untouched stream is the file's"
    );

    let written = editor.allocate();
    assert!(!editor.has_changed(written), "allocated, not written");
    editor.put(written, Object::Int(5));
    assert!(editor.has_changed(written));

    editor.put_stream(
        content,
        StreamData {
            dict: Dict::new(),
            data: b"0 0 m".to_vec(),
        },
    );
    assert!(editor.has_changed(content));
    assert_eq!(editor.stream_bytes(content).as_deref(), Some(&b"0 0 m"[..]));

    let other = pages::contents(&doc, &pages::collect(&doc)[1])[0];
    editor.delete(other);
    assert!(editor.has_changed(other), "a deletion is a change");
    assert_eq!(editor.stream_bytes(other), None);
}

/// The objects there are are the file's and those the editor has written,
/// without those it has deleted, and which of them are streams is told of
/// both: [`DocumentEditor::get`] hands a stream back as its dictionary where
/// the editor wrote it.
#[test]
fn an_editor_tells_which_objects_there_are_and_which_are_streams() {
    let doc = document(1);
    let page = pages::collect(&doc)[0].clone();
    let content = pages::contents(&doc, &page)[0];
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let own = editor.object_numbers();
    assert!(own.contains(&content.num) && own.contains(&page.reference.num));
    assert!(!own.contains(&0), "the head of the free list is none");
    assert!(editor.is_stream(content) && !editor.is_stream(page.reference));

    let (plain, stream) = (editor.allocate(), editor.allocate());
    assert_eq!(editor.object_numbers(), own, "allocated, not written");
    editor.put(plain, Object::Dict(Dict::new()));
    let data = StreamData {
        dict: Dict::new(),
        data: b"0 0 m".to_vec(),
    };
    editor.put_stream(stream, data);
    assert_eq!(editor.get(stream), editor.get(plain), "a dictionary each");
    assert!(editor.is_stream(stream) && !editor.is_stream(plain));

    editor.put(content, Object::Dict(Dict::new()));
    editor.delete(stream);
    assert!(!editor.is_stream(content) && !editor.is_stream(stream));
    let mut numbers = own;
    numbers.push(plain.num);
    assert_eq!(editor.object_numbers(), numbers);
}

#[test]
fn a_rewrite_carries_everything_not_only_the_changes() {
    let mut editor = DocumentEditor::new(document(2));
    editor.rotate_page(0, 90);

    let saved = reopen(&editor, WriteMode::Rewrite);
    assert_eq!(pages::count(&saved), 2, "both pages survive a rewrite");
    assert_eq!(pages::collect(&saved)[0].rotation, 90);

    let content = pages::content_bytes(&saved, &pages::collect(&saved)[1]);
    assert!(
        String::from_utf8_lossy(&content).contains("page 1"),
        "including content streams, whose data lives outside the object"
    );
}

/// A form with a text field, a checkbox whose on state is not `/Yes`, and
/// a radio pair — the shapes that trip a naive filler.
fn form_document() -> Arc<CosDocument> {
    let bytes: &[u8] = b"%PDF-1.7
1 0 obj
<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 20 0 R 30 0 R]
   /NeedAppearances true /DA (/Helv 0 Tf 0 g)
   /DR << /Font << /Helv 5 0 R >> >> >> >>
endobj
2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]
   /Annots [10 0 R 20 0 R 31 0 R 32 0 R] >>
endobj
5 0 obj
<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>
endobj
10 0 obj
<< /FT /Tx /T (name) /Rect [10 150 190 170] /Subtype /Widget /Type /Annot
   /MaxLen 10 >>
endobj
20 0 obj
<< /FT /Btn /T (agree) /Rect [10 120 30 140] /Subtype /Widget /Type /Annot
   /AP << /N << /On 21 0 R /Off 22 0 R >> >> >>
endobj
21 0 obj
<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>
stream

endstream
endobj
22 0 obj
<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>
stream

endstream
endobj
30 0 obj
<< /FT /Btn /Ff 32768 /T (colour) /Kids [31 0 R 32 0 R] >>
endobj
31 0 obj
<< /Parent 30 0 R /Subtype /Widget /Type /Annot /Rect [10 90 30 110] /AS /Off
   /AP << /N << /red 21 0 R /Off 22 0 R >> >> >>
endobj
32 0 obj
<< /Parent 30 0 R /Subtype /Widget /Type /Annot /Rect [40 90 60 110] /AS /Off
   /AP << /N << /blue 21 0 R /Off 22 0 R >> >> >>
endobj
trailer
<< /Size 33 /Root 1 0 R >>
%%EOF
";
    Arc::new(CosDocument::open(bytes).expect("the form opens"))
}

fn field_named(doc: &CosDocument, name: &str) -> form::Field {
    form::fields(doc)
        .into_iter()
        .find(|f| f.name == name)
        .expect("the field is there")
}

/// A name is in use where anything of the hierarchy has it (12.7.3.2): a field, a group
/// whether or not a field is in it, one that says no type and so is none of
/// [`form::fields`], and any of them that names itself in an object of its own. Neither a new
/// name nor a new field is one of those.
#[test]
fn a_name_is_free_where_nothing_beside_it_has_it() {
    let file = b"%PDF-1.7
1 0 obj
<< /Type /Catalog /Pages 2 0 R
   /AcroForm << /Fields [4 0 R 5 0 R 7 0 R 8 0 R 9 0 R 10 0 R 13 0 R] >> >>
endobj
2 0 obj
<< /Type /Pages /Kids [3 0 R] /Count 1 >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>
endobj
4 0 obj
<< /T (Text1) /FT /Tx >>
endobj
5 0 obj
<< /T (Text2) /Kids [6 0 R 14 0 R 14 0 R] >>
endobj
6 0 obj
<< /T (Text1) /FT /Tx /Parent 5 0 R >>
endobj
7 0 obj
<< /T (Text3) /Kids [] >>
endobj
8 0 obj
<< /T (Text4) /Subtype /Widget /Rect [0 0 9 9] >>
endobj
9 0 obj
<< /T 12 0 R /FT /Tx >>
endobj
10 0 obj
<< /T (Text2) /Kids [11 0 R 10 0 R] >>
endobj
11 0 obj
<< /T (Text2) /Kids [] /Parent 10 0 R >>
endobj
12 0 obj
(Text5)
endobj
13 0 obj
<< /T (Text7) /FT /Tx >>
endobj
14 0 obj
<< /T (inner) /Kids [15 0 R] /Parent 5 0 R >>
endobj
15 0 obj
<< /T (Text1) /Kids [] /Parent 14 0 R >>
endobj
trailer
<< /Root 1 0 R >>
%%EOF
";
    let doc = Arc::new(CosDocument::open(&file[..]).expect("it opens"));
    let mut editor = DocumentEditor::new(doc);
    for (prefix, name) in [
        ("Text", "Text6"),
        ("Text2.Text", "Text2.Text3"),
        ("Text2.inner.Text", "Text2.inner.Text2"),
        ("Text2.other.Text", "Text2.other.Text1"),
        ("Text3.Text", "Text3.Text1"),
        ("text", "text1"),
    ] {
        assert_eq!(editor.unique_field_name(prefix).as_deref(), Ok(name));
    }
    let terminal = AddFieldError::AncestorIsTerminal("Text5".to_owned());
    assert_eq!(editor.unique_field_name("Text5.a"), Err(terminal));

    let text = |name: &str| {
        let kind = NewFieldKind::Text {
            page: 0,
            rect: Rect {
                x0: 10.0,
                y0: 10.0,
                x1: 60.0,
                y1: 30.0,
            },
            value: None,
            max_len: None,
        };
        NewField::new(name, kind)
    };
    for name in ["Text3", "Text4", "Text2.Text2", "Text2.inner", "Text5"] {
        let taken = AddFieldError::NameTaken(name.to_owned());
        assert_eq!(editor.add_field(&text(name)), Err(taken));
    }
    assert!(!editor.is_dirty(), "a refusal writes nothing");
    for name in ["Text6", "Text2.Text3", "Text3.Text1"] {
        assert!(editor.add_field(&text(name)).is_ok(), "{name}");
    }
}

/// Several at once are to the byte what they are one after another, and where one is refused
/// there is none of them.
#[test]
fn fields_are_added_together_as_they_are_one_by_one() {
    let doc = form_document();
    let rect = |y0: f64| Rect {
        x0: 10.0,
        y0,
        x1: 60.0,
        y1: y0 + 20.0,
    };
    let text = |name: &str| {
        let kind = NewFieldKind::Text {
            page: 0,
            rect: rect(10.0),
            value: Some(name.to_owned()),
            max_len: None,
        };
        NewField::new(name, kind)
    };
    let buttons = ["left", "right"].map(|export| RadioButton {
        export: export.to_owned(),
        page: 0,
        rect: rect(40.0),
    });
    let side = NewFieldKind::Radio {
        buttons: buttons.to_vec(),
        selected: Some("right".to_owned()),
    };
    let specs = [
        text("a.b.c"),
        text("other"),
        NewField::new("a.b.side", side),
        text("a.d"),
        text("e.b.c"),
    ];
    let mut one_by_one = DocumentEditor::new(Arc::clone(&doc));
    let added = specs.iter().map(|spec| one_by_one.add_field(spec));
    let added: Vec<ObjRef> = added.collect::<Result<_, _>>().expect("each is added");
    let mut together = DocumentEditor::new(Arc::clone(&doc));
    assert_eq!(together.add_fields(&specs), Ok(added));
    let options = WriteOptions::default();
    assert!(together.save(&options) == one_by_one.save(&options));

    let taken = |name: &str| AddFieldError::NameTaken(name.to_owned());
    for (name, reason) in [
        ("name", taken("name")),
        ("other", taken("other")),
        ("a", taken("a")),
        ("a.b", taken("a.b")),
        ("a.b.side", taken("a.b.side")),
        ("a.d.f", AddFieldError::AncestorIsTerminal("a.d".to_owned())),
        ("a..f", AddFieldError::NameMalformed),
    ] {
        let mut specs = specs.to_vec();
        specs.push(text(name));
        specs.push(text("last"));
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let field = name.to_owned();
        let refused = AddFieldRejection { field, reason };
        assert_eq!(editor.add_fields(&specs), Err(refused));
        assert!(!editor.is_dirty(), "{name} leaves none of them");
    }
}

/// The half that usually gets skipped: the value must come with an
/// appearance, or the field shows filled in some viewers and blank in the
/// rest.
#[test]
fn filling_a_text_field_writes_a_value_and_an_appearance() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(editor.set_field_value("name", "Ada"));

    let saved = reopen(&editor, WriteMode::Incremental);
    let field = field_named(&saved, "name");
    assert_eq!(field.value, form::FieldValue::Text("Ada".to_string()));

    let widget = saved.get(field.widgets[0]).expect("the widget loads");
    let form_ref = widget
        .as_dict()
        .and_then(|d| d.get_dict(saved.intern(b"AP")))
        .and_then(|ap| ap.get_ref(saved.intern(b"N")))
        .expect("an appearance was written");
    let content = saved.stream_decoded(form_ref).expect("it decodes");
    let text = String::from_utf8_lossy(&content);
    assert!(text.contains("(Ada) Tj"), "which draws the value: {text}");
    assert!(text.starts_with("/Tx BMC"), "marked as a field appearance");
}

/// What the looks of `widget` are, by their keys.
fn looks_of(editor: &DocumentEditor, widget: ObjRef) -> Vec<(Name, ObjRef)> {
    let (_, widget) = editor.dictionary_at(widget).expect("a widget");
    let looks = editor.appearances_of(&widget);
    let looks = looks.iter().map(|(key, look)| (*key, look.as_objref()));
    let looks = looks.map(|(key, look)| (key, look.expect("a look by itself")));
    looks.collect()
}

/// How many forms an update with what `editor` has changed adds to the file.
fn forms_added(editor: &DocumentEditor) -> usize {
    let saved = reopen(editor, WriteMode::Incremental);
    let added = &saved.bytes()[editor.document().bytes().len()..];
    let added = String::from_utf8_lossy(added);
    added.matches("/Subtype /Form").count()
}

/// What this editor drew of a widget is written over by what it draws of it next, so the file
/// has a field that is filled in again and again as it looks last and not as it looked between.
/// Something else that has come to show one of its looks goes on showing it.
#[test]
fn a_field_is_drawn_over_the_look_it_had() {
    let mut editor = DocumentEditor::new(form_document());
    let widget = ObjRef::new(10, 0);
    assert!(editor.set_field_value("name", "Ada"));
    let first = looks_of(&editor, widget);
    for name in ["Eve", "Bob"] {
        assert!(editor.set_field_value("name", name));
        assert_eq!(looks_of(&editor, widget), first, "{name}");
    }
    assert!(editor.reset_form().is_empty());
    assert!(editor.set_field_value("name", "Eve"));
    assert_eq!(looks_of(&editor, widget), first);
    assert_eq!(forms_added(&editor), 1);
    let drawn = |editor: &DocumentEditor, look: ObjRef| {
        let look = editor.stream_decoded(look).expect("a look");
        String::from_utf8_lossy(&look).into_owned()
    };
    let look = first[0].1;
    assert!(drawn(&editor, look).contains("(Eve) Tj"));

    // The widget itself, by another key, and something else of the document.
    let (_, mut dict) = editor.dictionary_at(widget).expect("a widget");
    let mut looks = editor.appearances_of(&dict);
    looks.insert(editor.intern(b"D"), Object::Ref(look));
    dict.insert(editor.intern(b"AP"), Object::Dict(looks));
    editor.put(widget, Object::Dict(dict));
    assert!(editor.set_field_value("name", "Ada"));
    let now = looks_of(&editor, widget);
    assert_eq!(now[1], (editor.intern(b"D"), look));
    assert!(drawn(&editor, look).contains("(Eve) Tj"));
    assert!(drawn(&editor, now[0].1).contains("(Ada) Tj"));
    assert_eq!(forms_added(&editor), 2);
    let holder = editor.allocate();
    editor.put(holder, Object::Array(vec![Object::Ref(now[0].1)]));
    assert!(editor.set_field_value("name", "Bob"));
    assert!(drawn(&editor, now[0].1).contains("(Ada) Tj"));
    assert!(drawn(&editor, looks_of(&editor, widget)[0].1).contains("(Bob) Tj"));
    assert_eq!(forms_added(&editor), 3);
}

/// Leaving `/NeedAppearances` set asks every viewer to throw away what was
/// just written and rebuild it from its own idea of the field.
#[test]
fn filling_clears_the_rebuild_request() {
    let doc = form_document();
    assert!(form::needs_appearances(&doc), "the fixture sets it");

    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    editor.set_field_value("name", "Ada");
    let saved = reopen(&editor, WriteMode::Incremental);
    assert!(!form::needs_appearances(&saved));
}

/// A form whose looks are left to whoever shows it, but one that a button has for each of its
/// states and one that a text has; `form` is what the catalog says of it, after its fields.
fn undrawn_form(form: &str) -> Arc<CosDocument> {
    let bytes = format!(
        "%PDF-1.7
1 0 obj
<< /Type /Catalog /Pages 2 0 R /AcroForm {form} >>
endobj
2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]
   /Annots [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R 18 0 R] >>
endobj
5 0 obj
<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>
endobj
6 0 obj
<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>
stream

endstream
endobj
7 0 obj
<< /DR << /Font << /Helv 5 0 R >> >> /DA (/Helv 9 Tf 0 g) /Fields 8 0 R
   /NeedAppearances 9 0 R >>
endobj
8 0 obj
[10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R 18 0 R]
endobj
9 0 obj
true
endobj
10 0 obj
<< /FT /Tx /T (name) /V (Bob) /Rect [0 0 90 10] /Subtype /Widget /Type /Annot >>
endobj
11 0 obj
<< /FT /Tx /T (city) /V (Oslo) /Rect [0 20 90 30] /Subtype /Widget /Type /Annot
   /AP << /N 99 0 R /D 6 0 R >> >>
endobj
12 0 obj
<< /FT /Tx /T (drawn) /V (it) /Rect [0 40 90 50] /Subtype /Widget /Type /Annot
   /AP << /N 6 0 R >> >>
endobj
13 0 obj
<< /FT /Ch /Ff 131072 /T (size) /V (L) /Opt [(S) (L)] /Rect [0 60 90 70] /Subtype /Widget
   /Type /Annot >>
endobj
14 0 obj
<< /FT /Btn /Ff 65536 /T (go) /MK << /CA (Go) >> /Rect [0 80 90 90] /Subtype /Widget
   /Type /Annot >>
endobj
15 0 obj
<< /FT /Btn /T (agree) /V /On /AS /On /Rect [0 100 10 110] /Subtype /Widget /Type /Annot
   /AP << /N << /On 6 0 R >> >> >>
endobj
16 0 obj
<< /FT /Btn /T (bare) /V /On /AS /On /Rect [0 120 10 130] /Subtype /Widget /Type /Annot >>
endobj
17 0 obj
<< /FT /Tx /T (lost) /V (it) /Subtype /Widget /Type /Annot >>
endobj
18 0 obj
<< /FT /Sig /T (signed) /Rect [0 140 90 150] /Subtype /Widget /Type /Annot >>
endobj
trailer
<< /Size 19 /Root 1 0 R >>
%%EOF
"
    );
    Arc::new(CosDocument::open(bytes.into_bytes()).expect("the form opens"))
}

/// The entries of `undrawn_form`'s form, in the place of it.
const UNDRAWN: &str = "<< /DR << /Font << /Helv 5 0 R >> >> /DA (/Helv 9 Tf 0 g) /Fields 8 0 R \
                       /NeedAppearances true >>";

/// What the look of `widget` draws, or nothing where it has none.
fn drawn_on(doc: &CosDocument, widget: u32) -> Option<String> {
    let widget = doc.get(ObjRef::new(widget, 0)).ok()?;
    let looks = doc.resolve_key(widget.as_dict()?, doc.intern(b"AP"));
    let look = looks.as_dict()?.get_ref(doc.intern(b"N"))?;
    let look = doc.stream_decoded(look).ok()?;
    Some(String::from_utf8_lossy(&look).into_owned())
}

/// An object of `doc` as a file has it.
fn as_written(doc: &CosDocument, number: u32) -> String {
    let object = doc.get(ObjRef::new(number, 0)).expect("it is there");
    let mut out = Vec::new();
    crate::write::write_object(&mut out, &object, doc.names_table());
    String::from_utf8_lossy(&out).into_owned()
}

/// Whoever shows the form is asked for the looks that are not there until something is filled in,
/// and nobody after: what has none has got one by then, whatever it is that was filled in and
/// however. What is drawn stays as it was, and so does what cannot be.
#[test]
fn what_the_rebuild_request_left_to_draw_is_drawn_as_it_goes() {
    type Fill = fn(&mut DocumentEditor) -> bool;
    let fills: [(&str, Fill); 9] = [
        ("(Ada) Tj", |editor| editor.set_field_value("name", "Ada")),
        ("(Ada) Tj", |editor| {
            let values = [("name", "Eve"), ("name", "Ada")];
            editor.set_field_values(&values) == Ok(vec![])
        }),
        ("(Ada) Tj", |editor| {
            editor.set_calculated_values(&[("name", "Ada")]) == Ok(vec![])
        }),
        ("(Bob) Tj", |editor| {
            editor.select_options("size", &[1]) == Ok(vec![])
        }),
        ("(Bob) Tj", |editor| {
            editor.fill_field("agree", "On") == Ok(vec![])
        }),
        ("(Bob) Tj", |editor| editor.set_checkbox("agree", true)),
        ("(Bob) Tj", |editor| {
            let field = editor.fields().swap_remove(0);
            let skipped = editor.redraw_field(&field);
            editor.settle_looks();
            skipped.is_empty()
        }),
        ("(Ada) Tj", |editor| {
            let field = editor.fields().swap_remove(0);
            let given = editor.give(&field, &Given::Value("Ada".into()));
            // It is the caller's to say when the last has been given.
            assert!(form::needs_appearances(&reopen(
                editor,
                WriteMode::Incremental
            )));
            editor.settle_looks();
            given == Ok(vec![])
        }),
        ("(Bob) Tj", |editor| {
            editor.settle_looks();
            true
        }),
    ];
    let apart = "7 0 R";
    for (at, (name, fill)) in fills.into_iter().enumerate() {
        for form in [UNDRAWN, apart] {
            let label = format!("{at} {form}");
            let doc = undrawn_form(form);
            assert!(form::needs_appearances(&doc), "{label}");
            let mut editor = DocumentEditor::new(Arc::clone(&doc));
            assert!(fill(&mut editor), "{label}");
            let saved = reopen(&editor, WriteMode::Incremental);
            assert!(!form::needs_appearances(&saved), "{label}");

            let shown = [
                (10, name),
                (11, "(Oslo) Tj"),
                (13, "(L) Tj"),
                (14, "(Go) Tj"),
            ];
            for (widget, shown) in shown {
                let look = drawn_on(&saved, widget).expect(&label);
                assert!(look.contains(shown), "{label} {widget}: {look}");
            }
            // Each of these is what it was, whether anything can be drawn of it or not.
            for widget in [12, 15, 16, 17, 18] {
                let (was, is) = (as_written(&doc, widget), as_written(&saved, widget));
                assert_eq!(is, was, "{label}");
            }
            let city = saved.get(ObjRef::new(11, 0)).expect("the widget");
            let looks = city
                .as_dict()
                .and_then(|city| city.get_dict(saved.intern(b"AP")));
            let down = looks.and_then(|looks| looks.get_ref(saved.intern(b"D")));
            assert_eq!(down, Some(ObjRef::new(6, 0)), "{label}: what else it has");
            let fields = form::fields(&saved).len();
            assert_eq!(fields, 9, "{label}: all of the form");
        }
    }

    let doc = undrawn_form(UNDRAWN);
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert_eq!(editor.reset_form(), [skipped_for_its_place(17)]);
    let saved = reopen(&editor, WriteMode::Incremental);
    assert!(!form::needs_appearances(&saved));
    assert!(drawn_on(&saved, 14).is_some_and(|look| look.contains("(Go) Tj")));

    // One that is filled in after it has got its look so is drawn over that.
    let mut editor = DocumentEditor::new(doc);
    assert!(editor.set_field_value("name", "Ada"));
    let drawn = forms_added(&editor);
    assert!(editor.set_field_value("city", "Rome"));
    assert_eq!(forms_added(&editor), drawn);
    let saved = reopen(&editor, WriteMode::Incremental);
    assert!(drawn_on(&saved, 11).is_some_and(|look| look.contains("(Rome) Tj")));
}

fn skipped_for_its_place(widget: u32) -> SkippedWidget {
    SkippedWidget {
        widget: ObjRef::new(widget, 0),
        reason: WidgetDefect::RectMissing,
    }
}

/// What a document names by way of an object that is itself a reference (7.3.10) is added to where
/// it is: nothing is begun anew in the place of it, and the reference between stays one.
#[test]
fn what_a_second_reference_leads_to_is_added_to() {
    /// The objects that hold something, each under the number after that of the reference to
    /// it, with something of what they hold.
    const HELD: [(u32, &str, &str); 12] = [
        (
            20,
            "<< /Fields 22 0 R /DR 24 0 R /DA (/F 9 Tf 0 g) /Kept (form) >>",
            "/Kept (form)",
        ),
        (22, "[10 0 R]", "[10 0 R "),
        (
            24,
            "<< /Font 26 0 R /Kept (resources) >>",
            "/Kept (resources)",
        ),
        (26, "<< /F 5 0 R >>", "/F 5 0 R"),
        (28, "<< /Dests 30 0 R /Kept (names) >>", "/Kept (names)"),
        (30, "<< /Names [(there) [3 0 R /Fit]] >>", "(there)"),
        (
            32,
            "<< /OCGs 34 0 R /D 36 0 R /Kept (layers) >>",
            "/Kept (layers)",
        ),
        (34, "[6 0 R]", "[6 0 R"),
        (36, "<< /Order 38 0 R /OFF [6 0 R] >>", "/OFF [6 0 R]"),
        (38, "[6 0 R]", "[6 0 R"),
        (40, "[10 0 R]", "[10 0 R "),
        (42, "<< /Title (There) >>", "/Title (There)"),
    ];
    let mut bytes = String::from(
        "%PDF-1.7
1 0 obj
<< /Type /Catalog /Pages 2 0 R /AcroForm 20 0 R /Names 28 0 R /OCProperties 32 0 R >>
endobj
2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots 40 0 R >>
endobj
5 0 obj
<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>
endobj
6 0 obj
<< /Type /OCG /Name (Was) >>
endobj
10 0 obj
<< /FT /Tx /T (name) /Rect [0 0 90 10] /Subtype /Widget /Type /Annot >>
endobj
",
    );
    for (at, held, _) in HELD {
        let own = at + 1;
        bytes += &format!("{at} 0 obj\n{own} 0 R\nendobj\n{own} 0 obj\n{held}\nendobj\n");
    }
    bytes += "trailer\n<< /Size 44 /Root 1 0 R /Info 42 0 R >>\n%%EOF\n";
    let doc = Arc::new(CosDocument::open(bytes.into_bytes()).expect("it opens"));

    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let kind = NewFieldKind::Text {
        page: 0,
        rect: Rect {
            x0: 0.0,
            y0: 20.0,
            x1: 90.0,
            y1: 30.0,
        },
        value: None,
        max_len: None,
    };
    editor
        .add_field(&NewField::new("other", kind))
        .expect("a field");
    assert!(editor.add_named_destination(b"new", 0, DestKind::Fit));
    editor.add_layer("Is", true, &LayerUsage::default());
    editor.set_info(b"Author", "Ada");

    let saved = reopen(&editor, WriteMode::Incremental);
    for (at, _, held) in HELD {
        let own = at + 1;
        assert_eq!(as_written(&saved, at), format!("{own} 0 R"), "{held}");
        let now = as_written(&saved, own);
        assert!(now.contains(held), "{own} has {held}: {now}");
    }
    let added = [
        (23, "[10 0 R 4"),
        (27, "/Helv 4"),
        (33, "/OCGs [6 0 R 4"),
        (37, "/Order [6 0 R 4"),
        (41, "[10 0 R 4"),
        (43, "/Author (Ada)"),
    ];
    for (at, held) in added {
        let now = as_written(&saved, at);
        assert!(now.contains(held), "{at} has {held}: {now}");
    }
    let names: Vec<String> = form::fields(&saved)
        .into_iter()
        .map(|field| field.name)
        .collect();
    assert_eq!(names, ["name", "other"]);
    for name in [&b"there"[..], b"new"] {
        assert!(editor.has_named_destination(name));
    }
}

/// A form that asks for nothing is not written again for each field that is filled in.
#[test]
fn a_form_that_asks_for_nothing_is_not_written_again() {
    let quiet = UNDRAWN.replace(" /NeedAppearances true", "");
    let doc = undrawn_form(&quiet);
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(editor.set_field_value("name", "Ada"));
    let bytes = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    rewritten("a field of a quiet form", doc.bytes(), &bytes);
    let added = String::from_utf8_lossy(&bytes[doc.bytes().len()..]).into_owned();
    let is_so = added.contains("(Ada)") && !added.contains("/Fields");
    assert!(is_so, "{added}");
    let saved = reopen(&editor, WriteMode::Incremental);
    assert_eq!(drawn_on(&saved, 14), None, "nobody was asked to draw it");
}

#[test]
fn a_value_the_field_refuses_changes_nothing() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));

    assert!(
        !editor.set_field_value("name", "far too long for ten"),
        "over /MaxLen"
    );
    assert!(!editor.set_field_value("nonesuch", "x"), "no such field");
    assert!(!editor.is_dirty(), "and nothing was written");
}

/// `/Yes` is a convention, not a rule, and assuming it ticks a box the
/// file has no appearance for.
#[test]
fn a_checkbox_uses_the_on_state_its_appearance_declares() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(editor.set_checkbox("agree", true));

    let saved = reopen(&editor, WriteMode::Incremental);
    let field = field_named(&saved, "agree");
    assert_eq!(field.value, form::FieldValue::State("On".to_string()));

    let widget = saved.get(field.widgets[0]).expect("the widget");
    let state = widget
        .as_dict()
        .and_then(|d| d.get_name(saved.intern(b"AS")))
        .and_then(|n| saved.name_bytes(n));
    assert_eq!(
        state.as_deref(),
        Some(b"On".as_slice()),
        "the shown state follows the value"
    );
}

#[test]
fn a_checkbox_turned_off_shows_off() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    editor.set_checkbox("agree", true);
    assert!(editor.set_checkbox("agree", false));

    let saved = reopen(&editor, WriteMode::Incremental);
    let field = field_named(&saved, "agree");
    assert!(!field.value.is_on());
}

/// Setting only the chosen widget leaves the previous one still drawn,
/// which is how two radio options end up looking selected at once.
#[test]
fn selecting_a_radio_turns_its_siblings_off() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(editor.select_radio("colour", "blue"));

    let saved = reopen(&editor, WriteMode::Incremental);
    let field = field_named(&saved, "colour");
    assert_eq!(field.value, form::FieldValue::State("blue".to_string()));
    assert_eq!(states_shown(&saved, &field), ["Off", "blue"]);
}

/// Which of its looks each widget of `field` shows.
fn states_shown(doc: &CosDocument, field: &form::Field) -> Vec<String> {
    let shown = |widget: &ObjRef| -> Option<String> {
        let object = doc.get(*widget).ok()?;
        let state = object.as_dict()?.get_name(doc.intern(b"AS"))?;
        String::from_utf8(doc.name_bytes(state)?.to_vec()).ok()
    };
    field
        .widgets
        .iter()
        .map(|widget| shown(widget).unwrap_or_default())
        .collect()
}

/// Any value may be an object of its own (7.3.10): a button is chosen by the states of its
/// looks, a field goes back to its default, and what else a look holds stays.
#[test]
fn a_form_whose_values_stand_apart_is_filled_and_reset() {
    let bytes: &[u8] = b"%PDF-1.7
1 0 obj
<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 30 0 R 33 0 R] /NeedAppearances 40 0 R
   /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>
endobj
2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [10 0 R 31 0 R 32 0 R 33 0 R] >>
endobj
5 0 obj
<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>
endobj
10 0 obj
<< /FT /Tx /T (name) /DV 41 0 R /Rect [10 150 190 170] /Subtype /Widget /Type /Annot
   /AP 42 0 R >>
endobj
21 0 obj
<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>
stream

endstream
endobj
22 0 obj
<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>
stream

endstream
endobj
30 0 obj
<< /FT /Btn /Ff 32768 /T (colour) /DV 43 0 R /Kids [31 0 R 32 0 R] >>
endobj
31 0 obj
<< /Parent 30 0 R /Subtype /Widget /Type /Annot /Rect [10 90 30 110] /AS /Off /AP 44 0 R >>
endobj
32 0 obj
<< /Parent 30 0 R /Subtype /Widget /Type /Annot /Rect [40 90 60 110] /AS /Off
   /AP << /N 45 0 R >> >>
endobj
33 0 obj
<< /FT /Btn /T (plain) /DV /Yes /AS /Off /Subtype /Widget /Type /Annot /Rect [70 90 90 110] >>
endobj
40 0 obj
true
endobj
41 0 obj
(Ada)
endobj
42 0 obj
<< /N 21 0 R /D 22 0 R >>
endobj
43 0 obj
/red
endobj
44 0 obj
<< /N << /red 21 0 R /Off 22 0 R >> >>
endobj
45 0 obj
<< /blue 21 0 R /Off 22 0 R >>
endobj
trailer
<< /Size 46 /Root 1 0 R >>
%%EOF
";
    let doc = Arc::new(CosDocument::open(bytes).expect("the form opens"));
    assert!(form::needs_appearances(&doc));
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(editor.select_radio("colour", "blue"));
    assert!(editor.set_field_value("name", "Bob"));
    let saved = reopen(&editor, WriteMode::Incremental);
    assert!(!form::needs_appearances(&saved));
    let colour = field_named(&saved, "colour");
    assert_eq!(colour.value, form::FieldValue::State("blue".to_string()));
    assert_eq!(states_shown(&saved, &colour), ["Off", "blue"]);
    let name = field_named(&saved, "name");
    let widget = saved.get(name.widgets[0]).expect("the widget");
    let looks = saved.resolve_key(widget.as_dict().expect("one"), saved.intern(b"AP"));
    let down = looks
        .as_dict()
        .and_then(|looks| looks.get_ref(saved.intern(b"D")));
    assert_eq!(down, Some(ObjRef::new(22, 0)), "what it shows when pressed");

    assert_eq!(editor.reset_form(), []);
    let saved = reopen(&editor, WriteMode::Incremental);
    let colour = field_named(&saved, "colour");
    assert_eq!(colour.value, form::FieldValue::State("red".to_string()));
    assert_eq!(states_shown(&saved, &colour), ["red", "Off"]);
    // One that has no looks is in the state its value has.
    assert_eq!(states_shown(&saved, &field_named(&saved, "plain")), ["Yes"]);
    let name = field_named(&saved, "name");
    assert_eq!(name.value, form::FieldValue::Text("Ada".to_string()));
    let widget = saved.get(name.widgets[0]).expect("the widget");
    let looks = saved.resolve_key(widget.as_dict().expect("one"), saved.intern(b"AP"));
    let normal = looks
        .as_dict()
        .and_then(|looks| looks.get_ref(saved.intern(b"N")));
    let content = saved
        .stream_decoded(normal.expect("a look"))
        .expect("it decodes");
    assert!(String::from_utf8_lossy(&content).contains("(Ada) Tj"));
}

#[test]
fn selecting_a_radio_option_that_does_not_exist_is_refused() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(!editor.select_radio("colour", "green"));
    assert!(!editor.is_dirty());
}

/// A field that was never filled and one filled with nothing are
/// different states, and a submitted form distinguishes them.
#[test]
fn resetting_removes_a_value_that_has_no_default() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    editor.set_field_value("name", "Ada");
    editor.set_checkbox("agree", true);
    editor.reset_form();

    let saved = reopen(&editor, WriteMode::Incremental);
    assert_eq!(field_named(&saved, "name").value, form::FieldValue::None);
    assert!(!field_named(&saved, "agree").value.is_on());
}

/// A button with no value is off (12.7.4.2.4): one that says so has no other value once
/// that is taken out of it, and one that is on has.
#[test]
fn a_reset_changes_no_button_that_stays_off() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let agree = field_named(&doc, "agree").reference;
    for (is_on, changed) in [(false, vec![]), (true, vec![agree]), (false, vec![])] {
        assert!(editor.set_checkbox("agree", is_on));
        assert_eq!(editor.reset(&FieldSelection::All).changed, changed);
        let fields = editor.fields();
        let field = fields.iter().find(|field| field.name == "agree");
        assert_eq!(
            field.map(|field| &field.value),
            Some(&form::FieldValue::None)
        );
    }
}

/// 12.7.5.3 Table 238: a reset may be of some of the fields, or of all but some.
#[test]
fn only_the_fields_listed_are_reset() {
    let doc = form_document();
    let left = |fields: &FieldSelection| {
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        assert!(editor.set_field_value("name", "Ada"));
        assert!(editor.set_checkbox("agree", true));
        assert_eq!(editor.reset_fields(fields), []);
        let saved = reopen(&editor, WriteMode::Incremental);
        let name = field_named(&saved, "name").value != form::FieldValue::None;
        [name, field_named(&saved, "agree").value.is_on()]
    };
    let named = |name: &str| ActionTarget::Field(name.to_owned());
    let listed = vec![named("name"), named("nobody")];
    assert_eq!(left(&FieldSelection::Only(listed.clone())), [false, true]);
    assert_eq!(left(&FieldSelection::AllBut(listed)), [true, false]);
    assert_eq!(left(&FieldSelection::All), [false, false]);
    assert_eq!(left(&FieldSelection::Only(Vec::new())), [true, true]);
}

/// The look a field is created with is read back as it was given, off each widget, before
/// and after it is saved; one that says nothing is written nowhere.
#[test]
fn a_look_reads_back_as_it_was_given() {
    let place = Rect {
        x0: 10.0,
        y0: 20.0,
        x1: 60.0,
        y1: 40.0,
    };
    let button = |export: &str| RadioButton {
        export: export.to_owned(),
        page: 0,
        rect: place,
    };
    let kinds = [
        NewFieldKind::Text {
            page: 0,
            rect: place,
            value: Some("Ada".to_owned()),
            max_len: None,
        },
        NewFieldKind::Checkbox {
            page: 0,
            rect: place,
            export: "Yes".to_owned(),
            checked: true,
        },
        NewFieldKind::Radio {
            buttons: vec![button("a"), button("b")],
            selected: None,
        },
        NewFieldKind::PushButton {
            page: 0,
            rect: place,
            face: ButtonFace::Caption("Send".to_owned()),
        },
        NewFieldKind::Choice {
            page: 0,
            rect: place,
            options: vec!["one".to_owned()],
            combo: true,
            editable: false,
            value: None,
        },
    ];
    let bordered = |width: f64, style: FieldBorderStyle| FieldLook {
        background: Some(vec![0.25, 0.5, 1.0]),
        border: Some(FieldBorder {
            colour: vec![0.0, 1.0, 0.5, 0.125],
            width,
            style,
        }),
        text: vec![1.0],
        rotation: 270,
    };
    let looks = [
        FieldLook::default(),
        FieldLook {
            text: vec![0.0, 0.123456, 1.0],
            ..FieldLook::default()
        },
        FieldLook {
            border: Some(FieldBorder::new(vec![1.0, 0.0, 0.0])),
            ..FieldLook::default()
        },
        FieldLook {
            rotation: 90,
            ..FieldLook::default()
        },
        bordered(0.0, FieldBorderStyle::Solid),
        bordered(2.5, FieldBorderStyle::Dashed(vec![3.0, 1.5])),
        bordered(1.0, FieldBorderStyle::Beveled),
        bordered(1.0, FieldBorderStyle::Inset),
        bordered(1.0, FieldBorderStyle::Underline),
    ];
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let mut made = Vec::new();
    for (index, look) in looks.iter().enumerate() {
        for (kind, spec) in kinds.iter().enumerate() {
            let mut spec = NewField::new(format!("look{index}.kind{kind}"), spec.clone());
            spec.look = look.clone();
            editor.add_field(&spec).expect("created");
            made.push((spec.name, look));
        }
    }
    let saved = reopen(&editor, WriteMode::Incremental);
    for (name, look) in made {
        let fields = editor.fields();
        let field = fields.iter().find(|field| field.name == name).expect("it");
        for widget in &field.widgets {
            assert_eq!(editor.field_look(*widget).as_ref(), Some(look), "{name}");
            let read = FieldLook::of(&saved, *widget);
            assert_eq!(read.as_ref(), Some(look), "{name}, saved");
            let object = saved.get(*widget).expect("a widget");
            let dict = object.as_dict().expect("one");
            let says =
                dict.contains_key(saved.intern(b"MK")) || dict.contains_key(saved.intern(b"BS"));
            let is_push = name.ends_with("kind3");
            let has_box = look.background.is_some() || look.border.is_some();
            let is_turned = look.rotation != 0;
            assert_eq!(says, has_box || is_turned || is_push, "{name}");
        }
    }
    assert_eq!(editor.field_look(ObjRef::new(9999, 0)), None);
}

/// What a look cannot be is refused, and a push button's icon that nothing is drawn by, each
/// before anything is written.
#[test]
fn a_look_that_cannot_be_written_is_refused() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let place = Rect {
        x0: 10.0,
        y0: 20.0,
        x1: 60.0,
        y1: 40.0,
    };
    let caption = NewFieldKind::PushButton {
        page: 0,
        rect: place,
        face: ButtonFace::Caption(String::new()),
    };
    let mut refused = |look: FieldLook| {
        let mut spec = NewField::new("a", caption.clone());
        spec.look = look;
        let refused = editor.add_field(&spec);
        assert!(!editor.is_dirty(), "{:?}", spec.look);
        refused
    };
    for colour in [
        vec![],
        vec![0.0, 0.0],
        vec![0.0; 5],
        vec![1.5],
        vec![-0.1, 0.0, 0.0],
        vec![f64::NAN],
    ] {
        let looks = [
            FieldLook {
                text: colour.clone(),
                ..FieldLook::default()
            },
            FieldLook {
                background: Some(colour.clone()),
                ..FieldLook::default()
            },
            FieldLook {
                border: Some(FieldBorder::new(colour)),
                ..FieldLook::default()
            },
        ];
        for look in looks {
            assert_eq!(refused(look), Err(AddFieldError::ColourUnusable));
        }
    }
    let (solid, dashed) = (FieldBorderStyle::Solid, FieldBorderStyle::Dashed);
    for (width, style) in [
        (-1.0, solid.clone()),
        (f64::INFINITY, solid),
        (1.0, dashed(vec![])),
        (1.0, dashed(vec![0.0, 0.0])),
        (1.0, dashed(vec![1e-9])),
        (1.0, dashed(vec![3.0, -1.0])),
    ] {
        let border = FieldBorder {
            colour: vec![0.0],
            width,
            style,
        };
        let look = FieldLook {
            border: Some(border),
            ..FieldLook::default()
        };
        assert_eq!(refused(look), Err(AddFieldError::BorderUnusable));
    }
    for rotation in [1, 45, 360] {
        let look = FieldLook {
            rotation,
            ..FieldLook::default()
        };
        assert_eq!(refused(look), Err(AddFieldError::RotationUnusable));
    }
    for num in [1, 3, 9999] {
        let icon = ObjRef::new(num, 0);
        let spec = NewFieldKind::PushButton {
            page: 0,
            rect: place,
            face: ButtonFace::Icon(icon),
        };
        let refused = editor.add_field(&NewField::new("a", spec));
        assert_eq!(refused, Err(AddFieldError::IconUnusable(icon)));
        assert!(!editor.is_dirty());
    }
}

/// A document whose form has a list of six options that takes several, one that takes one and
/// a combo box, each with a value and what `/I` says of it, under a field that has a value.
fn choice_document() -> Arc<CosDocument> {
    let widget = "/Type /Annot /Subtype /Widget /FT /Ch /F 4 /P 3 0 R /Parent 10 0 R";
    let options = "/Opt [[(a) (one)] [(b) (two)] (three) (four) (five) (six)]";
    let field = |entries: &str| format!("<< {widget} {options} {entries} >>");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] /DA (/Helv 10 Tf 0 g) \
         /DR << /Font << /Helv 4 0 R >> >> >> >>"
            .to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] \
         /Annots [11 0 R 12 0 R 13 0 R] >>"
            .to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        "null".to_owned(),
        "null".to_owned(),
        "null".to_owned(),
        "null".to_owned(),
        "null".to_owned(),
        "<< /T (all) /V (three) /Kids [11 0 R 12 0 R 13 0 R] >>".to_owned(),
        field(
            "/T (many) /Ff 2097152 /V [(one) (six)] /I [0 5] /DV [(two) (three)] \
             /Rect [10 10 110 48]",
        ),
        field("/T (one) /V (six) /I [5] /TI 4 /DV (one) /Rect [10 60 110 98]"),
        field("/T (combo) /Ff 393216 /V (two) /I [1] /Rect [10 110 110 126]"),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    let count = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {count}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let trailer = format!("trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n");
    out.extend_from_slice(trailer.as_bytes());
    Arc::new(CosDocument::open(out).expect("the fixture opens"))
}

/// The field `name`, and what its dictionary says under each of `keys`, as it is written.
fn says(doc: &CosDocument, name: &str, keys: &[&[u8]]) -> (form::Field, Vec<String>) {
    let fields = form::fields(doc).into_iter();
    let field = fields.into_iter().find(|field| field.name == name);
    let field = field.expect("the field");
    let object = doc.get(field.reference).expect("its dictionary");
    let dict = object.as_dict().expect("one");
    let said = keys.iter().map(|key| {
        let value = dict.get(doc.intern(key));
        value.map_or(String::new(), |value| {
            let mut out = Vec::new();
            crate::write::write_object(&mut out, value, doc.names_table());
            String::from_utf8(out).expect("text")
        })
    });
    let said = said.collect();
    (field, said)
}

/// Options are selected by where they are: `/V` has their texts, `/I` where they are in a
/// field that may have several, and a list box is scrolled no further than it has to be.
#[test]
fn options_are_selected_by_their_places() {
    let doc = choice_document();
    let keys: [&[u8]; 3] = [b"V", b"I", b"TI"];
    for (name, places, value, stated, top, selected) in [
        // Two whole rows: the first of those selected is brought to the foot, or the head.
        (
            "all.many",
            vec![4, 1, 4],
            "[(two) (five)]",
            "[1 4]",
            "",
            vec![1, 4],
        ),
        ("all.many", vec![3], "(four)", "[3]", "2", vec![3]),
        ("all.many", vec![], "[]", "", "", vec![]),
        ("all.one", vec![0], "(one)", "", "0", vec![0]),
        ("all.one", vec![5], "(six)", "", "4", vec![5]),
        ("all.combo", vec![3], "(four)", "", "", vec![3]),
    ] {
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        assert_eq!(
            editor.select_options(name, &places),
            Ok(Vec::new()),
            "{name}"
        );
        let saved = reopen(&editor, WriteMode::Incremental);
        let (field, said) = says(&saved, name, &keys);
        assert_eq!(said, [value, stated, top], "{name} {places:?}");
        assert_eq!(field.selected, selected, "{name} {places:?}");
    }
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    for (name, places) in [
        ("all.many", &[6][..]),
        ("all.one", &[0, 1]),
        ("all.combo", &[0, 1]),
    ] {
        let refused = editor.select_options(name, places);
        assert_eq!(refused, Err(FillError::ValueRefused), "{name}");
    }
    let nowhere = editor.select_options("many", &[0]);
    assert_eq!(nowhere, Err(FillError::NoSuchField));
    assert!(!editor.is_dirty());

    let form = form_document();
    let mut editor = DocumentEditor::new(form);
    let not_a_choice = editor.select_options("name", &[]);
    assert_eq!(not_a_choice, Err(FillError::ValueRefused));
}

/// A choice field is filled with an option's text or its export value, and its value is the
/// text. What `/I` said of the value before goes with it.
#[test]
fn a_choice_field_is_filled_by_text_or_export_value() {
    let doc = choice_document();
    let keys: [&[u8]; 2] = [b"V", b"I"];
    for (name, value, written) in [
        ("all.many", "two", ["(two)", "[1]"]),
        ("all.many", "a", ["(one)", "[0]"]),
        ("all.one", "b", ["(two)", ""]),
        // What is typed is its own text, whatever it would be the export value of.
        ("all.combo", "a", ["(a)", ""]),
        ("all.combo", "typed", ["(typed)", ""]),
    ] {
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        assert_eq!(editor.fill_field(name, value), Ok(Vec::new()), "{name}");
        let saved = reopen(&editor, WriteMode::Incremental);
        assert_eq!(says(&saved, name, &keys).1, written, "{name} {value}");
    }
    let mut editor = DocumentEditor::new(doc);
    let refused = editor.fill_field("all.one", "seven");
    assert_eq!(refused, Err(FillError::ValueRefused));
}

/// A reset selects the options that `/DV` names, all of them.
#[test]
fn a_reset_selects_the_options_of_the_default() {
    let doc = choice_document();
    let mut editor = DocumentEditor::new(doc);
    assert!(editor.reset_form().is_empty());
    let saved = reopen(&editor, WriteMode::Incremental);
    let keys: [&[u8]; 3] = [b"V", b"I", b"TI"];
    let (many, said) = says(&saved, "all.many", &keys);
    assert_eq!(said, ["[(two) (three)]", "[1 2]", ""]);
    assert_eq!(many.selected, [1, 2]);
    let (one, said) = says(&saved, "all.one", &keys);
    assert_eq!(said, ["(one)", "", "0"]);
    assert_eq!(one.selected, [0]);
}

/// The content of the look of the one widget of `field`.
fn look_of(doc: &CosDocument, field: &form::Field) -> String {
    let object = doc.get(field.widgets[0]).expect("the widget");
    let looks = object.as_dict().expect("one").get_dict(doc.intern(b"AP"));
    let look = looks.and_then(|looks| looks.get_ref(doc.intern(b"N")));
    let drawn = doc.stream_decoded(look.expect("a look"));
    String::from_utf8_lossy(&drawn.expect("it is drawn")).into_owned()
}

/// A text field takes its value as its flags say (12.7.4.3 Table 228), however it is given one:
/// a password is drawn as asterisks, and rich text is said as that too (12.7.3.4), but where
/// it is taken from the caller.
#[test]
fn a_text_field_takes_its_value_as_its_flags_say() {
    let text = |name: &str, value: Option<&str>, flags: i64| {
        let kind = NewFieldKind::Text {
            page: 0,
            rect: Rect {
                x0: 10.0,
                y0: 10.0,
                x1: 200.0,
                y1: 60.0,
            },
            value: value.map(str::to_owned),
            max_len: Some(20),
        };
        let mut field = NewField::new(name, kind);
        field.flags = flags;
        field.font_size = 9.5;
        field.look.text = vec![1.0, 0.5, 0.0];
        field
    };
    let mut editor = DocumentEditor::new(document(1));
    let lines = form::flags::RICH_TEXT | form::flags::MULTILINE;
    for field in [
        text("password", Some("secret"), form::flags::PASSWORD),
        text("rich", Some("a < b & c\rd\n\u{1}e"), lines),
        text("empty", None, form::flags::RICH_TEXT),
        text("plain", Some("plain"), 0),
    ] {
        editor.add_field(&field).expect("a field is made");
    }
    let rich = |body: &str| {
        Some(format!(
            "<?xml version=\"1.0\"?><body xmlns=\"http://www.w3.org/1999/xhtml\" \
             xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\" xfa:contentType=\"text/html\" \
             xfa:APIVersion=\"tinker-pdf:1.0\" xfa:spec=\"2.4\">{body}</body>"
        ))
    };
    let made = rich("<p>a &lt; b &amp; c</p><p>d</p><p>e</p>");
    let check = |editor: &DocumentEditor, stars: usize, said: [&Option<String>; 2]| {
        let saved = reopen(editor, WriteMode::Incremental);
        let password = look_of(&saved, &field_named(&saved, "password"));
        assert!(
            password.contains(&format!("({}) Tj", "*".repeat(stars))),
            "{password}"
        );
        for (name, rich) in ["rich", "empty"].into_iter().zip(said) {
            let field = field_named(&saved, name);
            assert_eq!(&field.rich_value, rich, "{name}");
            let style = "font-family:Helvetica;font-size:9.5pt;color:#FF8000";
            assert_eq!(field.default_style.as_deref(), Some(style), "{name}");
        }
        let plain = field_named(&saved, "plain");
        assert_eq!((plain.rich_value, plain.default_style), (None, None));
    };
    check(&editor, 6, [&made, &None]);

    assert_eq!(editor.fill_field("password", "word"), Ok(Vec::new()));
    assert_eq!(editor.fill_field("rich", ""), Ok(Vec::new()));
    assert_eq!(
        editor
            .set_calculated_values(&[("empty", "4>3")])
            .map_err(|e| e.reason),
        Ok(Vec::new())
    );
    let field = editor
        .fields()
        .into_iter()
        .find(|field| field.name == "password");
    let value = field.map(|field| field.value);
    assert_eq!(value, Some(form::FieldValue::Text("word".to_owned())));
    check(&editor, 4, [&rich("<p></p>"), &rich("<p>4&gt;3</p>")]);

    let bold = rich("<p><b>e</b></p>");
    let body = bold.as_deref().expect("a body");
    assert_eq!(editor.fill_rich_text("empty", "e", body), Ok(Vec::new()));
    check(&editor, 4, [&rich("<p></p>"), &bold]);
    for (name, value, refused) in [
        ("plain", "e", FillError::ValueRefused),
        (
            "empty",
            "more than twenty characters",
            FillError::ValueRefused,
        ),
        ("none", "e", FillError::NoSuchField),
    ] {
        assert_eq!(
            editor.fill_rich_text(name, value, body),
            Err(refused),
            "{name}"
        );
    }

    assert!(editor.reset_form().is_empty());
    check(&editor, 6, [&made, &None]);
}

/// What whoever sets an editor's rich text is asked for is what a field of it shows (12.7.4.3
/// Table 228): in the room of its widget, over what its `/DA` and its `/Q` say, several lines
/// from the foot of the page that they are set on and one by where its letters are on that.
#[test]
fn a_field_shows_its_rich_text_as_it_is_set() {
    use crate::appearance::{OneLine, RichTextFault};
    use form::flags::{COMB, MULTILINE, PASSWORD, RICH_TEXT};

    let mut editor = DocumentEditor::new(document(1));
    editor.set_rich_texts(Arc::new(OneLine));
    let mut made = Vec::new();
    for (name, high, size, flags) in [
        ("lines", 50.0, 9.5, MULTILINE),
        ("line", 50.0, 9.5, 0),
        ("lines of any size", 50.0, 0.0, MULTILINE),
        ("a line of any size", 14.0, 0.0, 0),
        ("password", 50.0, 9.5, PASSWORD),
        ("comb", 50.0, 9.5, COMB),
    ] {
        let kind = NewFieldKind::Text {
            page: 0,
            rect: Rect {
                x0: 10.0,
                y0: 10.0,
                x1: 200.0,
                y1: 10.0 + high,
            },
            value: None,
            max_len: Some(20),
        };
        let mut field = NewField::new(name, kind);
        field.flags = RICH_TEXT | flags;
        field.font_size = size;
        field.look.text = vec![1.0, 0.5, 0.0];
        made.push(editor.add_field(&field).expect("a field is made"));
        assert_eq!(editor.fill_rich_text(name, "Plain", "Rich"), Ok(Vec::new()));
    }
    let faults = |editor: &DocumentEditor| -> Vec<(Option<ObjRef>, RichTextFault)> {
        let warnings = editor.document().warnings().into_iter();
        let of_rich_text = warnings.filter_map(|warning| match warning.kind {
            WarningKind::RichText(fault) => Some((warning.object, fault)),
            _ => None,
        });
        of_rich_text.collect()
    };
    // What is not as a text says, of each that is shown, and the one that is in cells.
    let styles = made[..4]
        .iter()
        .map(|field| (Some(*field), RichTextFault::Styles(1)));
    let mut told: Vec<_> = styles.collect();
    told.push((Some(made[5]), RichTextFault::Unset));
    assert_eq!(faults(&editor), told);

    let saved = reopen(&editor, WriteMode::Incremental);
    let look = |name: &str| look_of(&saved, &field_named(&saved, name));
    let asked = |size: &str| {
        format!("(Rich|font-family:Helvetica{size};color:#FF8000|None|Helv Helvetica false false|")
    };
    for (name, foot, says) in [
        ("lines", "2", "[9.5] [1.0, 0.5, 0.0] 0 Broken|186 46) Tj"),
        ("line", "23.28", "[9.5] [1.0, 0.5, 0.0] 0 One|186 46) Tj"),
    ] {
        let look = look(name);
        let start = format!("/Tx BMC\nq\n2 2 186 46 re\nW n\n1 0 0 1 2 {foot} cm\n");
        assert!(look.contains(&start), "{look}");
        assert!(look.contains(&(asked(";font-size:9.5pt") + says)), "{look}");
        assert!(look.ends_with("Q\nEMC\n"), "{look}");
    }
    // A size that is open is by halves from the most that there is room for.
    for (name, sizes) in [
        (
            "lines of any size",
            ["[12.0, 11.5, 11.0, ", "2.0, 1.5, 1.0]"],
        ),
        ("a line of any size", ["[7.19", ", 1.0]"]),
    ] {
        let look = look(name);
        let (_, tried) = look.split_once(&asked("")).expect("it is asked for");
        assert!(tried.starts_with(sizes[0]), "{tried}");
        let (tried, _) = tried.split_once(" [1.0, 0.5, 0.0]").expect("its colour");
        assert!(tried.ends_with(sizes[1]), "{tried}");
    }
    assert!(look("password").contains("(*****) Tj"));
    assert_eq!(look("comb").matches(") Tj").count(), "Plain".len());

    // The font that it is set in comes with the look.
    let widget = saved
        .get(field_named(&saved, "line").widgets[0])
        .expect("the widget");
    let looks = widget.as_dict().expect("one").get_dict(saved.intern(b"AP"));
    let form = looks
        .and_then(|looks| looks.get(saved.intern(b"N")))
        .cloned();
    let mut found = saved.resolve(&form.expect("a look"));
    for key in [&b"Resources"[..], b"Font", b"F0", b"BaseFont"] {
        let dict = found.as_dict().cloned().expect("a dictionary");
        found = saved.resolve_key(&dict, saved.intern(key));
    }
    let named = found.as_name().and_then(|name| saved.name_bytes(name));
    assert_eq!(named.as_deref(), Some(&b"Helvetica"[..]));

    // What says no more than the value does is drawn as that, and so is one with nothing in it.
    assert_eq!(editor.fill_field("lines", "Plain"), Ok(Vec::new()));
    assert_eq!(
        editor.fill_rich_text("line", "Plain", "none"),
        Ok(Vec::new())
    );
    let saved = reopen(&editor, WriteMode::Incremental);
    for name in ["lines", "line"] {
        let look = look_of(&saved, &field_named(&saved, name));
        assert!(look.contains("(Plain) Tj") && !look.contains('|'), "{look}");
    }
    told.push((Some(made[1]), RichTextFault::Empty));
    assert_eq!(faults(&editor), told);
    assert_eq!(editor.fill_rich_text("lines", "", "none"), Ok(Vec::new()));
    assert_eq!(faults(&editor), told);
}

/// An empty signature field is drawn as its box, where it has one, and the form says that it
/// has a signature field whatever else its `/SigFlags` say (12.7.2 Table 219).
#[test]
fn a_signature_field_is_made_without_a_signature() {
    let mut editor = DocumentEditor::new(form_document());
    let (home, mut form) = editor.acroform().expect("a form");
    form.insert(editor.intern(b"SigFlags"), Object::Int(2));
    editor.put_acroform(home, form);
    for (name, x1, y1) in [("seen", 60.0, 40.0), ("unseen", 10.0, 10.0)] {
        let rect = Rect {
            x0: 10.0,
            y0: 10.0,
            x1,
            y1,
        };
        let mut field = NewField::new(name, NewFieldKind::Signature { page: 0, rect });
        field.look.background = Some(vec![0.5]);
        editor.add_field(&field).expect("a field is made");
    }
    let saved = reopen(&editor, WriteMode::Incremental);
    let form = form::acro_form_in(&saved).expect("a form");
    assert_eq!(
        saved.resolve_key(&form, saved.intern(b"SigFlags")).as_int(),
        Some(3)
    );
    let [seen, unseen] = ["seen", "unseen"].map(|name| field_named(&saved, name));
    for field in [&seen, &unseen] {
        assert_eq!(field.kind, form::FieldKind::Signature);
        assert_eq!(field.value, form::FieldValue::None);
    }
    let look = look_of(&saved, &seen);
    assert!(look.contains("0.5 g") && !look.contains("Tx BMC"), "{look}");
    let object = saved.get(unseen.reference).expect("the widget");
    let dict = object.as_dict().expect("one");
    assert!(!dict.contains_key(saved.intern(b"AP")));
}

/// A default that is a text stream (12.7.4.3) is what a reset brings back, and what it draws.
#[test]
fn a_reset_to_a_text_stream_draws_its_text() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let stream = editor.allocate();
    editor.put_stream(
        stream,
        StreamData {
            dict: Dict::new(),
            data: b"Grace".to_vec(),
        },
    );
    let at = field_named(&doc, "name").reference;
    let Some(Object::Dict(mut dict)) = editor.get(at) else {
        panic!("a field");
    };
    dict.insert(editor.intern(b"DV"), Object::Ref(stream));
    editor.put(at, Object::Dict(dict));
    assert!(editor.reset_form().is_empty());
    let saved = reopen(&editor, WriteMode::Incremental);
    let field = field_named(&saved, "name");
    assert_eq!(field.value, form::FieldValue::Text("Grace".to_owned()));
    assert_eq!(field.default, field.value);
    let drawn = look_of(&saved, &field);
    assert!(drawn.contains("(Grace) Tj"), "{drawn}");
}

/// A field that is filled keeps the box its widget says it has, and its text the way round
/// that `/R` has it.
#[test]
fn a_filled_field_keeps_the_box_of_its_widget() {
    let doc = form_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let name = |editor: &DocumentEditor| {
        let fields = editor.fields().into_iter();
        fields
            .into_iter()
            .find(|field| field.name == "name")
            .expect("the field")
    };
    let widget = name(&editor).widgets[0];
    let Some(Object::Dict(mut dict)) = editor.get(widget) else {
        panic!("a widget");
    };
    let mut looks = Dict::new();
    looks.insert(editor.intern(b"R"), Object::Int(180));
    looks.insert(editor.intern(b"BG"), Object::Array(vec![Object::Real(0.5)]));
    looks.insert(editor.intern(b"BC"), Object::Array(vec![Object::Int(0)]));
    dict.insert(editor.intern(b"MK"), Object::Dict(looks));
    editor.put(widget, Object::Dict(dict));
    assert!(editor.set_field_value("name", "Ada"));

    let saved = reopen(&editor, WriteMode::Incremental);
    let object = saved.get(widget).expect("the widget");
    let looks = saved.resolve_key(object.as_dict().expect("one"), saved.intern(b"AP"));
    let normal = looks
        .as_dict()
        .and_then(|looks| looks.get_ref(saved.intern(b"N")));
    let normal = normal.expect("a look");
    let content = saved.stream_decoded(normal).expect("it decodes");
    let content = String::from_utf8_lossy(&content).into_owned();
    assert!(content.starts_with("q\n0.5 g\n0 0 "), "{content}");
    assert!(content.contains("0 G\n1 w\n0.5 0.5 "), "{content}");
    assert!(content.contains("(Ada) Tj"), "{content}");
    let form = saved.get(normal).expect("a form");
    let matrix = form
        .as_dict()
        .and_then(|form| form.get_array(saved.intern(b"Matrix")));
    let matrix = matrix
        .expect("a matrix")
        .iter()
        .filter_map(Object::as_number);
    assert_eq!(matrix.take(4).collect::<Vec<_>>(), [-1.0, 0.0, 0.0, -1.0]);
}

/// A push button has no value to reset, a signature field none before it is signed, and a
/// field of no known type none that is known: they stay, their looks with them. A signature
/// goes with its seal, which an empty box stands for, and one that is not to be seen has no
/// box and is left with no look.
#[test]
fn a_reset_leaves_a_field_without_a_value_alone() {
    let widget = |entries: &str, rect: &str| {
        format!("<< /Type /Annot /Subtype /Widget /Rect [{rect}] {entries} >>")
    };
    let (seen, unseen) = ("0 0 40 20", "0 0 0 0");
    let look = "/AP << /N 9 0 R >>";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R \
         /AcroForm << /Fields [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R] >> >>"
            .to_owned(),
        "<< /Type /Pages /Count 0 /Kids [] >>".to_owned(),
        widget(&format!("/FT /Btn /Ff 65536 /T (send) {look}"), seen),
        widget(&format!("/FT /Sig /T (open) {look}"), seen),
        widget(&format!("/FT /Sig /T (signed) /V 8 0 R {look}"), seen),
        widget(&format!("/FT /Sig /T (unseen) /V 8 0 R {look}"), unseen),
        widget(&format!("/FT /Own /T (own) /V (a) /DV (b) {look}"), seen),
        "<< /Type /Sig /Filter /Adobe.PPKLite /Contents <00> >>".to_owned(),
        "<< /Type /XObject /Subtype /Form /BBox [0 0 40 20] /Length 4 >>\n\
         stream\nq Q\n\nendstream"
            .to_owned(),
    ];
    let mut file = "%PDF-1.7\n".to_owned();
    for (index, object) in objects.iter().enumerate() {
        file += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    file += "trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n";
    let doc = Arc::new(CosDocument::open(file.into_bytes()).expect("the form opens"));
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let before = |num: u32| (*doc.get(ObjRef::new(num, 0)).expect("a field")).clone();

    assert_eq!(editor.reset_form(), []);
    for kept in [3, 4, 7] {
        let after = editor.get(ObjRef::new(kept, 0));
        assert_eq!(after, Some(before(kept)), "{kept} has no value to reset");
    }
    let look_of = |num: u32| {
        let field = editor.get(ObjRef::new(num, 0)).expect("a field");
        let dict = field.as_dict().expect("one").clone();
        assert!(dict.get(editor.intern(b"V")).is_none(), "{num} is unsigned");
        let looks = editor.resolve_key(&dict, editor.intern(b"AP"));
        looks.as_dict()?.get_ref(editor.intern(b"N"))
    };
    let redrawn = look_of(5).expect("a look");
    assert_ne!(redrawn, ObjRef::new(9, 0), "the seal is gone");
    assert_eq!(look_of(6), None, "and so is the one that nobody saw");
}

/// A page, one object under a generation of its own and an object stream of
/// two members, with no cross-reference table at all: a document only the
/// repair scanner opens.
fn rescanned_document() -> Arc<CosDocument> {
    let packed = "7 0 8 8 (seven) (eight)";
    let text = format!(
        "%PDF-1.7
1 0 obj
<< /Type /Catalog /Pages 2 0 R /Kept 5 1 R /Packed [7 0 R 8 0 R] >>
endobj
2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << >> /Contents 4 0 R >>
endobj
4 0 obj
<< /Length 11 >>
stream
0 0 m 1 1 l
endstream
endobj
5 1 obj
(a generation of its own)
endobj
6 0 obj
<< /Type /ObjStm /N 2 /First 8 /Length {} >>
stream
{packed}
endstream
endobj
trailer
<< /Size 9 /Root 1 0 R >>
%%EOF
",
        packed.len()
    );
    let doc = CosDocument::open(text.into_bytes()).expect("the scanner opens it");
    assert_eq!(doc.ladder_level(), crate::LadderLevel::Rescan);
    Arc::new(doc)
}

/// An object as `doc` reads it, spelled with `doc`'s own names, and a
/// stream's stored bytes after its dictionary.
fn spelled(doc: &CosDocument, r: ObjRef) -> Vec<u8> {
    let object = doc.get(r).expect("the object reads");
    let mut out = Vec::new();
    crate::write::write_object(&mut out, &object, doc.names_table());
    if matches!(object.as_ref(), Object::Stream(_)) {
        out.extend_from_slice(&doc.stream_raw(r).expect("its data reads"));
    }
    out
}

/// **An update over a document the repair scanner rebuilt states every
/// object** (ISO 32000-2 7.5.4). The document has no cross-reference section
/// for the update to chain to, so the update's is the file's only table:
/// chained to nothing and stating only what changed, it would leave the page
/// tree and every other object the edit left alone unreachable, read as null
/// by a reader that trusts the table. The section names no `/Prev` and states
/// each object where it lies — the one under generation 1 with its own
/// generation — and writes out the object stream's members, which a classic
/// table cannot place, so the save opens on `Trust` and reads every object
/// the document read. [`DocumentEditor::save_update`] writes the same
/// section, and [`DocumentEditor::changed_numbers`] names the members it
/// writes.
#[test]
fn an_update_over_a_rescanned_document_states_every_object() {
    let doc = rescanned_document();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(editor.rotate_page(0, 90));

    let saved = reopen(&editor, WriteMode::Incremental);
    assert_eq!(saved.ladder_level(), crate::LadderLevel::Trust);
    let update = &saved.bytes()[doc.bytes().len()..];
    assert!(
        !String::from_utf8_lossy(update).contains("/Prev"),
        "no section to chain to"
    );
    for r in [
        ObjRef::new(1, 0),
        ObjRef::new(2, 0),
        ObjRef::new(4, 0),
        ObjRef::new(5, 1),
        ObjRef::new(6, 0),
        ObjRef::new(7, 0),
        ObjRef::new(8, 0),
    ] {
        assert_eq!(
            spelled(&saved, r),
            spelled(&doc, r),
            "{} {} R reads as the document read it",
            r.num,
            r.gen
        );
    }
    let page = &pages::collect(&saved)[0];
    assert_eq!(page.rotation, 90, "and the edit is the update's");
    assert_eq!(
        pages::contents(&saved, page),
        vec![ObjRef::new(4, 0)],
        "its content reached through the page tree the update left where it lies"
    );

    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    assert!(editor.save_update(&options) == update, "one section");
    let changed = editor.changed_numbers();
    assert!(
        changed.contains(&3) && changed.contains(&7) && changed.contains(&8),
        "the page and the members it writes out: {changed:?}"
    );
}

/// A damaged file whose trailer's entries are `trailer`: a catalog whose
/// header the repair scanner cannot read, the page tree it named, a null
/// object, and no cross-reference table.
fn catalogless(trailer: &str) -> Arc<CosDocument> {
    let text = format!(
        "%PDF-1.7
1 0 orj
<< /Type /Catalog /Pages 2 0 R >>
endobj
2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << >> >>
endobj
4 0 obj
null
endobj
trailer
<< /Size 5 {trailer} >>
%%EOF
"
    );
    let doc = CosDocument::open(text.into_bytes()).expect("the scanner opens it");
    assert_eq!(doc.ladder_level(), crate::LadderLevel::Rescan);
    Arc::new(doc)
}

/// **A save of a document with no catalog writes an empty one** (ISO
/// 32000-2 Table 15, 7.7.2). The document's trailer names no object the scan
/// found, names a null one, or names no root at all, so it reads no catalog,
/// and a save that wrote that trailer as it stands would name a root no table
/// places. A rewrite and an incremental update each write a catalog over a
/// page tree of no pages — what the document reads — at the number the
/// trailer names where it names one, and each opens on `Trust`.
#[test]
fn a_save_of_a_document_with_no_catalog_writes_an_empty_one() {
    for (trailer, number) in [
        ("/Root 1 0 R", Some(1)),
        ("/Root 4 0 R", Some(4)),
        ("", None),
    ] {
        let doc = catalogless(trailer);
        assert!(doc.catalog().is_none(), "{trailer:?}: no catalog to read");
        for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
            let what = format!("{trailer:?}, {mode:?}");
            let saved = reopen(&DocumentEditor::new(Arc::clone(&doc)), mode);
            assert_eq!(saved.ladder_level(), crate::LadderLevel::Trust, "{what}");
            let root = saved.trailer().get_ref(Name::ROOT).expect("a root");
            if let Some(number) = number {
                assert_eq!(root, ObjRef::new(number, 0), "{what}");
            }
            let catalog = saved.catalog().expect("a catalog");
            assert_eq!(
                catalog.get_name(Name::TYPE),
                Some(saved.intern(b"Catalog")),
                "{what}"
            );
            assert_eq!(pages::count(&saved), 0, "{what}: no pages, as it read");
        }
    }
}

/// **A copy is recorded with its source, and a rollback forgets it.** A page
/// imported from the document the editor edits is a copy, and so is every
/// object it reaches: each is recorded with the object it copies — the page
/// with the page, its content with the content — so a save's reader can count
/// what each carries as its source's. A page imported from another document
/// copies nothing of this one and records nothing; an object is no copy of
/// itself; and restoring a checkpoint forgets what was recorded after it, as
/// it forgets the objects.
#[test]
fn copies_are_recorded_with_their_sources_and_rolled_back() {
    let doc = document(2);
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let before = editor.checkpoint();

    let original = pages::collect(&doc)[0].clone();
    let page = editor.import_page(&doc, 0, 2).expect("the page duplicates");
    let copies = editor.copies();
    assert!(
        copies.contains(&(page, original.reference)),
        "the page, as a copy of the page: {copies:?}"
    );
    let content = pages::contents(&doc, &original)[0];
    let Some(Object::Dict(copied)) = editor.get(page) else {
        panic!("the copy is a dictionary");
    };
    let copied_content = copied.get_ref(Name::CONTENTS).expect("its content");
    assert!(
        copies.contains(&(copied_content, content)),
        "its content, as a copy of the content: {copies:?}"
    );
    let highest = doc.max_object_number();
    assert!(
        copies
            .iter()
            .all(|(copy, source)| copy.num > highest && source.num <= highest),
        "every copy new, every source the document's: {copies:?}"
    );

    let other = document(1);
    assert!(editor.import_page(&other, 0, 0).is_some());
    assert_eq!(
        editor.copies(),
        copies,
        "another document's page copies none of this one"
    );
    editor.record_copy(page, page);
    assert_eq!(editor.copies(), copies, "no object is a copy of itself");

    editor.restore(&before);
    assert!(editor.copies().is_empty(), "the rollback forgets them");
}

/// Numbers six decimals do not state: a font matrix's 1/2048, a position on
/// the earth, and a scale far below a millionth.
const STATED: [f64; 5] = [
    0.000_488_281_25,
    53.611_990_361_111_1,
    -1.664_442_222_222_22,
    7.25e-9,
    72.3,
];

/// `STATED` as an array, and the array `key` names in `dict` read back.
fn stated() -> Object {
    Object::Array(STATED.map(Object::Real).to_vec())
}

fn numbers(dict: &Dict, key: Name) -> Vec<f64> {
    dict.get_array(key)
        .expect("the array")
        .iter()
        .filter_map(Object::as_number)
        .collect()
}

/// A page whose own dictionary, a dictionary it names and the dictionary of a
/// stream it names each hold [`STATED`], and the numbers of those two.
fn stating() -> (Arc<CosDocument>, ObjRef, ObjRef) {
    let mut editor = DocumentEditor::new(document(1));
    let (matrix, box_) = (editor.intern(b"Matrix"), editor.intern(b"BBox"));
    let (named, form) = (editor.allocate(), editor.allocate());
    let mut dict = Dict::new();
    dict.insert(matrix, stated());
    editor.put_stated(named, Object::Dict(dict.clone()));
    dict.insert(box_, Object::Array([0, 0, 1, 1].map(Object::Int).to_vec()));
    editor.put_stream_stated(
        form,
        StreamData {
            dict,
            data: b"q Q".to_vec(),
        },
    );
    let page = editor.page_ref(0).expect("the page");
    let Some(Object::Dict(mut page_dict)) = editor.get(page) else {
        panic!("a page is a dictionary");
    };
    page_dict.insert(matrix, stated());
    page_dict.insert(editor.intern(b"Named"), Object::Ref(named));
    page_dict.insert(editor.intern(b"Form"), Object::Ref(form));
    editor.put_stated(page, Object::Dict(page_dict));
    let bytes = editor.save(&WriteOptions::default());
    let doc = CosDocument::open(bytes).expect("the fixture opens");
    (Arc::new(doc), named, form)
}

/// The three arrays of [`stating`] as `doc` reads them, through its page.
fn read_stated(doc: &CosDocument, page: u32) -> [Vec<f64>; 3] {
    let matrix = doc.intern(b"Matrix");
    let page = pages::at(doc, page).expect("the page").reference;
    let page = doc.get(page).expect("the page reads");
    let page = page.as_dict().expect("a dictionary");
    let of = |key: &[u8]| {
        let r = page.get_ref(doc.intern(key)).expect("a reference");
        let object = doc.get(r).expect("it reads");
        match object.as_ref() {
            Object::Stream(stream) => numbers(&stream.dict, matrix),
            other => numbers(other.as_dict().expect("a dictionary"), matrix),
        }
    };
    [numbers(page, matrix), of(b"Named"), of(b"Form")]
}

/// **Every save keeps the numbers a file states.** Rounded to the six decimals
/// this engine states its own to, a font matrix's 1/2048 scales each glyph by
/// a two-thousandth less and a position on the earth moves by centimetres,
/// though nothing asked for either: a rewrite, packed into object streams or
/// laid out for the first page, an update of an object that states them, and
/// an import into another document each write them as they were read.
#[test]
fn a_save_keeps_the_numbers_a_file_states() {
    let (doc, named, form) = stating();
    let want = [STATED.to_vec(), STATED.to_vec(), STATED.to_vec()];
    assert_eq!(read_stated(&doc, 0), want, "the fixture states them");

    for (what, options) in [
        ("a rewrite", WriteOptions::default()),
        (
            "a packed rewrite",
            WriteOptions {
                object_streams: true,
                compress: true,
                ..WriteOptions::default()
            },
        ),
        (
            "a linearized rewrite",
            WriteOptions {
                linearize: true,
                ..WriteOptions::default()
            },
        ),
    ] {
        let bytes = DocumentEditor::new(Arc::clone(&doc)).save(&options);
        rewritten(what, doc.bytes(), &bytes);
        let saved = CosDocument::open(bytes).expect("it opens");
        assert_eq!(read_stated(&saved, 0), want, "{what}");
    }

    // An update that writes all three again, each with something added.
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let added = editor.intern(b"Added");
    let page = editor.page_ref(0).expect("the page");
    for r in [page, named] {
        let Some(Object::Dict(mut dict)) = editor.get(r) else {
            panic!("a dictionary");
        };
        dict.insert(added, Object::Bool(true));
        editor.put(r, Object::Dict(dict));
    }
    let Some(Object::Stream(stream)) = editor.get(form) else {
        panic!("a stream");
    };
    let (mut dict, data) = (stream.dict, b"q Q".to_vec());
    dict.insert(added, Object::Bool(true));
    editor.put_stream(form, StreamData { dict, data });
    for mode in [WriteMode::Incremental, WriteMode::Rewrite] {
        assert_eq!(read_stated(&reopen(&editor, mode), 0), want, "{mode:?}");
    }

    // The page brought into another document, and beside itself in its own.
    let mut other = DocumentEditor::new(document(1));
    assert!(other.import_page(&doc, 0, 1).is_some());
    let mut own = DocumentEditor::new(Arc::clone(&doc));
    assert!(own.import_page(&doc, 0, 1).is_some());
    for editor in [other, own] {
        let saved = reopen(&editor, WriteMode::Rewrite);
        assert_eq!(read_stated(&saved, 1), want, "an imported page");
    }
}

/// **A number an edit works out takes six decimals, beside the ones the file
/// states.** The object keeps those the replaced one held, wherever in it they
/// move to, and so does a recorded copy of it; a new object has none to keep.
#[test]
fn an_edits_own_numbers_take_six_decimals() {
    let (doc, named, _) = stating();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let (matrix, own) = (editor.intern(b"Matrix"), editor.intern(b"Own"));
    let third = 1.0 / 3.0;
    let mixed = Object::Array(vec![
        Object::Real(third),
        Object::Real(STATED[1]),
        Object::Real(0.1 + 0.2),
        Object::Real(STATED[0]),
    ]);
    let mut dict = Dict::new();
    dict.insert(own, mixed.clone());
    let kept = vec![0.333_333, STATED[1], 0.3, STATED[0]];
    let read = |editor: &DocumentEditor, r: ObjRef| {
        let Some(Object::Dict(dict)) = editor.get(r) else {
            panic!("a dictionary");
        };
        numbers(&dict, own)
    };

    // A copy, recorded before it is written.
    let copy = editor.allocate();
    editor.record_copy(copy, named);
    editor.put(copy, Object::Dict(dict.clone()));
    assert_eq!(read(&editor, copy), kept);

    // The object itself, and again over what that wrote.
    for _ in 0..2 {
        editor.put(named, Object::Dict(dict.clone()));
        assert_eq!(read(&editor, named), kept);
    }

    // A new object states nothing the file did.
    let new = editor.allocate();
    editor.put(new, Object::Dict(dict.clone()));
    let rounded = vec![0.333_333, 53.611_99, 0.3, 0.000_488];
    assert_eq!(read(&editor, new), rounded);

    // A stream's dictionary goes by the same rule.
    let mut stream = Dict::new();
    stream.insert(matrix, stated());
    stream.insert(own, mixed);
    let form = editor.allocate();
    let data = StreamData {
        dict: stream,
        data: Vec::new(),
    };
    editor.put_stream(form, data.clone());
    assert_eq!(read(&editor, form), rounded);
    editor.record_copy(form, named);
    editor.put_stream(form, data);
    assert_eq!(read(&editor, form), kept);
}

/// **A page brought in as a form keeps the numbers its document states**, its
/// box's and its resources', beside a matrix the caller worked out, which takes
/// six decimals. A page asked for twice is one form, such numbers and all.
#[test]
fn a_page_made_a_form_keeps_its_numbers() {
    let mut source = DocumentEditor::new(document(1));
    let keys = [&b"CropBox"[..], b"ColorSpace", b"Gamma"];
    let [crop, spaces, gamma] = keys.map(|name| source.intern(name));
    let page = source.page_ref(0).expect("the page");
    let Some(Object::Dict(mut dict)) = source.get(page) else {
        panic!("a dictionary");
    };
    let mut calibrated = Dict::new();
    calibrated.insert(gamma, stated());
    let mut resources = Dict::new();
    resources.insert(spaces, Object::Dict(calibrated));
    dict.insert(Name::RESOURCES, Object::Dict(resources));
    let shown = [0.0, 0.0, STATED[1], STATED[4]];
    dict.insert(crop, Object::Array(shown.map(Object::Real).to_vec()));
    source.put_stated(page, Object::Dict(dict));
    let source = reopen(&source, WriteMode::Rewrite);

    let mut editor = DocumentEditor::new(document(1));
    let third = PageForm {
        matrix: Some([1.0 / 3.0, 0.0, 0.0, 1.0 / 3.0, 0.0, 0.0]),
        ..PageForm::default()
    };
    let forms = editor.import_pages_as_forms(&source, &[third.clone(), third]);
    let [form, again] = forms.expect("the page is there")[..] else {
        panic!("a form for each asked for");
    };
    assert_eq!(form, again);
    let Some(Object::Dict(dict)) = editor.get(form) else {
        panic!("a stream's dictionary");
    };
    assert_eq!(numbers(&dict, editor.intern(b"BBox")), shown);
    let matrix = numbers(&dict, editor.intern(b"Matrix"));
    assert_eq!(matrix, [0.333_333, 0.0, 0.0, 0.333_333, 0.0, 0.0]);
    let resources = dict.get_dict(Name::RESOURCES).expect("its resources");
    let calibrated = resources.get_dict(editor.intern(b"ColorSpace"));
    let calibrated = calibrated.expect("the table");
    assert_eq!(numbers(calibrated, editor.intern(b"Gamma")), STATED);
}

/// **Resources copied onto a page keep the numbers the file states**, the
/// inherited dictionary's and those of a table it names, where the copy is
/// written on the page alone ([`DocumentEditor::add_resource`]); what is added
/// beside them is this engine's own.
#[test]
fn a_page_given_its_own_resources_keeps_their_numbers() {
    let mut editor = DocumentEditor::new(document(1));
    let keys = [&b"ColorSpace"[..], b"ExtGState", b"Gamma"];
    let [spaces, state, gamma] = keys.map(|name| editor.intern(name));
    let mut calibrated = Dict::new();
    calibrated.insert(gamma, stated());
    let table = editor.allocate();
    let mut listed = Dict::new();
    listed.insert(gamma, Object::Dict(calibrated.clone()));
    editor.put_stated(table, Object::Dict(listed));

    // The page tree's node holds the resources, one table of them direct and
    // one an object of its own; the page has none.
    let page = editor.page_ref(0).expect("the page");
    let Some(Object::Dict(own)) = editor.get(page) else {
        panic!("a dictionary");
    };
    let tree = own.get_ref(Name::PARENT).expect("the page's parent");
    let Some(Object::Dict(mut node)) = editor.get(tree) else {
        panic!("a dictionary");
    };
    let mut resources = Dict::new();
    resources.insert(state, Object::Dict(calibrated));
    resources.insert(spaces, Object::Ref(table));
    node.insert(Name::RESOURCES, Object::Dict(resources));
    editor.put_stated(tree, Object::Dict(node));
    let mut bare = Dict::new();
    for (key, value) in own.iter().filter(|(key, _)| *key != Name::RESOURCES) {
        bare.insert(*key, value.clone());
    }
    editor.put(page, Object::Dict(bare));
    let bytes = editor.save(&WriteOptions::default());
    let doc = Arc::new(CosDocument::open(bytes).expect("the fixture opens"));

    let mut editor = DocumentEditor::new(doc);
    let [spaces, state, gamma] = keys.map(|name| editor.intern(name));
    let mut added = Dict::new();
    added.insert(gamma, Object::Array(vec![Object::Real(1.0 / 3.0)]));
    let name = editor
        .add_resource(0, b"ColorSpace", b"Cs", Object::Dict(added))
        .expect("it is added");
    let name = editor.intern(&name);
    let Some(Object::Dict(page)) = editor.get(editor.page_ref(0).expect("the page")) else {
        panic!("a dictionary");
    };
    let resources = page.get_dict(Name::RESOURCES).expect("its own");
    let table = resources.get_dict(spaces).expect("its own");
    let state = resources.get_dict(state).expect("the direct one");
    assert_eq!(numbers(state, gamma), STATED);
    assert_eq!(
        numbers(table.get_dict(gamma).expect("copied"), gamma),
        STATED
    );
    assert_eq!(
        numbers(table.get_dict(name).expect("added"), gamma),
        [0.333_333]
    );
}

/// What a pass leaves for the next is handed out once, to who asks for its type, and
/// only while the document is what it was left of: a rollback to that is a change too.
#[test]
fn a_note_is_of_the_document_as_it_was_left() {
    let mut editor = DocumentEditor::new(document(1));
    assert_eq!(editor.take_note::<u32>(), None, "none was left");
    editor.leave_note(7_u32);
    assert_eq!(editor.take_note::<u32>(), Some(7));
    assert_eq!(editor.take_note::<u32>(), None, "it was taken");
    editor.leave_note(7_u32);
    assert_eq!(editor.take_note::<u64>(), None, "none of that type");

    editor.leave_note(7_u32);
    let made = editor.allocate();
    editor.put(made, Object::Int(1));
    assert_eq!(editor.take_note::<u32>(), None, "an object was changed");

    editor.leave_note(7_u32);
    let undone: Result<(), ()> = editor.transaction(|editor| {
        assert_eq!(
            editor.take_note::<u32>(),
            Some(7),
            "nothing was changed yet"
        );
        editor.leave_note(8_u32);
        Err(())
    });
    assert_eq!(undone, Err(()));
    assert_eq!(editor.take_note::<u32>(), None, "it was rolled back");
}
