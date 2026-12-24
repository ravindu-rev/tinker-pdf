//! Insert, import, keep and flatten (phase 10).
//!
//! Only delete, move and rotate existed. Everything a caller needs to
//! *assemble* a document — add a page, take a page from another file, keep a
//! subset, make an annotation permanent — was missing.

mod removed_support;
mod written_support;

use std::sync::Arc;

use tinker_pdf_cos::{
    annot, pages, ColourGlyph, CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject,
    Glyph, GraftMap, Name, Object, PlacedGlyph, Rect, TilingPattern, TilingType, WriteMode,
    WriteOptions,
};

fn document(pages: usize, label: &str) -> Arc<CosDocument> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    for i in 0..pages {
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, &format!("{label} page {i}"));
        });
    }
    Arc::new(CosDocument::open(built("document", builder)).expect("it opens"))
}

fn saved(editor: &DocumentEditor) -> CosDocument {
    let bytes = held_save(
        "saved",
        editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        },
    );
    CosDocument::open(bytes).expect("it reopens")
}

fn text_of(doc: &CosDocument, index: usize) -> String {
    let collected = pages::collect(doc);
    let Some(page) = collected.get(index) else {
        return String::new();
    };
    String::from_utf8_lossy(&pages::content_bytes(doc, page)).into_owned()
}

#[test]
fn a_blank_page_can_be_inserted_anywhere() {
    let doc = document(2, "src");
    let mut editor = DocumentEditor::new(doc);

    assert!(editor.insert_page(1, 300.0, 400.0).is_some());
    let out = saved(&editor);

    let collected = pages::collect(&out);
    assert_eq!(collected.len(), 3);
    assert_eq!(collected[1].media_box.width(), 300.0);
    assert_eq!(collected[1].media_box.height(), 400.0);
    // The pages either side kept their order.
    assert!(text_of(&out, 0).contains("page 0"));
    assert!(text_of(&out, 2).contains("page 1"));
}

#[test]
fn a_page_can_be_appended_but_not_placed_past_the_end() {
    let doc = document(2, "src");
    let mut editor = DocumentEditor::new(Arc::clone(&doc));

    assert!(editor.insert_page(2, 100.0, 100.0).is_some(), "appending");
    assert!(
        editor.insert_page(99, 100.0, 100.0).is_none(),
        "a miscounted index is refused rather than clamped"
    );
    assert!(
        editor.insert_page(0, 0.0, 100.0).is_none(),
        "a degenerate size"
    );
}

/// 7.7.3.2: every page names its parent. An inserted page has never had one,
/// and a reader walking upward for an inherited attribute needs it.
#[test]
fn an_inserted_page_names_its_parent() {
    let doc = document(1, "src");
    let mut editor = DocumentEditor::new(doc);
    editor.insert_page(1, 100.0, 100.0);
    let out = saved(&editor);

    let collected = pages::collect(&out);
    let object = out.get(collected[1].reference).expect("it loads");
    let parent = object
        .as_dict()
        .and_then(|d| d.get_ref(out.intern(b"Parent")));
    assert!(parent.is_some(), "the inserted page has a parent");
}

/// `editor` saved each way there is, and opened again.
fn saved_both_ways(label: &str, editor: &DocumentEditor) -> [CosDocument; 2] {
    [WriteMode::Rewrite, WriteMode::Incremental].map(|mode| {
        let options = WriteOptions {
            mode,
            ..WriteOptions::default()
        };
        CosDocument::open(held_save(label, editor, &options)).expect("it reopens")
    })
}

/// 7.7.2: the catalog names the root of the page tree. A document that has no such node, or no
/// catalog, has no page, and gets both with the first that is put into it: what it is saved as
/// has the pages it was given.
#[test]
fn a_page_put_into_a_document_without_a_page_tree_is_in_the_file() {
    let source = document(2, "source");
    for (what, objects, trailer) in [
        (
            "no page tree",
            &["<< /Type /Catalog /Lang (en) >>"][..],
            "/Root 1 0 R",
        ),
        (
            "a page tree there is none of",
            &["<< /Type /Catalog /Pages 9 0 R /Lang (en) >>"],
            "/Root 1 0 R",
        ),
        (
            "a page tree that is none",
            &["<< /Type /Catalog /Pages 2 0 R /Lang (en) >>", "[1 2]"],
            "/Root 1 0 R",
        ),
        (
            "a page tree that no reference names",
            &["<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> /Lang (en) >>"],
            "/Root 1 0 R",
        ),
        ("no catalog", &["<< /Producer (none) >>"], "/Info 1 0 R"),
    ] {
        let doc = CosDocument::open(file_with(objects, trailer)).expect("it opens");
        assert_eq!(pages::count(&doc), 0, "{what}");
        let mut editor = DocumentEditor::new(Arc::new(doc));
        assert!(editor.insert_page(0, 300.0, 400.0).is_some(), "{what}");
        assert!(editor.import_page(&source, 1, 1).is_some(), "{what}");
        for out in saved_both_ways(what, &editor) {
            let read = pages::collect(&out);
            assert_eq!(read.len(), 2, "{what}");
            assert_eq!(read[0].media_box.height(), 400.0, "{what}");
            assert!(text_of(&out, 1).contains("source page 1"), "{what}");
            let lang = out.catalog().and_then(|catalog| {
                let lang = out.resolve_key(&catalog, out.intern(b"Lang"));
                lang.as_string().map(|lang| lang.bytes.clone())
            });
            let had = objects[0].contains("/Lang");
            assert_eq!(lang.is_some(), had, "{what}: the rest of the catalog");
        }
    }
}

/// 7.7.3.3: a node without kids is a page, so a document whose catalog names a page is that
/// page. Others go beside it and it goes itself, under a root that the document gets.
#[test]
fn a_page_that_is_the_whole_page_tree_takes_others_beside_it() {
    let lone = || {
        let bytes = file(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Page /MediaBox [0 0 90 80] /Rotate 90 >>",
        ]);
        Arc::new(CosDocument::open(bytes).expect("it opens"))
    };
    let boxes = |doc: &CosDocument| -> Vec<(f64, u16)> {
        let pages = pages::collect(doc);
        pages
            .iter()
            .map(|page| (page.media_box.width(), page.rotation))
            .collect()
    };
    assert_eq!(boxes(&lone()), [(90.0, 90)]);

    let mut editor = DocumentEditor::new(lone());
    editor.insert_page(1, 70.0, 80.0).expect("after it");
    editor.insert_page(0, 60.0, 80.0).expect("before it");
    for out in saved_both_ways("pages beside the only one", &editor) {
        assert_eq!(boxes(&out), [(60.0, 0), (90.0, 90), (70.0, 0)]);
    }
    assert!(editor.delete_page(1));
    for out in saved_both_ways("pages in place of the only one", &editor) {
        assert_eq!(boxes(&out), [(60.0, 0), (70.0, 0)]);
        removed_support::none_is_left("pages in place of the only one", &out);
    }

    // Turned, it is what it was: that is no change of the tree.
    let mut editor = DocumentEditor::new(lone());
    assert!(editor.rotate_page(0, 90));
    for out in saved_both_ways("the only page turned", &editor) {
        assert_eq!(boxes(&out), [(90.0, 180)]);
    }
}

/// The merge half: a page from another document, with everything it reaches.
#[test]
fn a_page_can_be_imported_from_another_document() {
    let target = document(1, "target");
    let source = document(2, "source");

    let mut editor = DocumentEditor::new(target);
    assert!(editor.import_page(&source, 1, 1).is_some());
    let out = saved(&editor);

    assert_eq!(pages::count(&out), 2);
    assert!(text_of(&out, 0).contains("target page 0"));
    assert!(
        text_of(&out, 1).contains("source page 1"),
        "the imported page brought its content: {}",
        text_of(&out, 1)
    );
}

/// The imported page's resources come with it. Without that its text has a
/// font resource naming an object that does not exist here.
#[test]
fn an_imported_page_brings_its_resources() {
    let target = document(1, "target");
    let source = document(1, "source");

    let mut editor = DocumentEditor::new(target);
    editor.import_page(&source, 0, 1);
    let out = saved(&editor);

    let collected = pages::collect(&out);
    let resources = collected[1].resources.as_ref().expect("resources came too");
    let fonts = out.resolve_key(resources, out.intern(b"Font"));
    let fonts = fonts.as_dict().expect("a font table");
    assert!(!fonts.is_empty());

    // And the font it names resolves to a real object in *this* document.
    let (_, value) = fonts.entries().first().expect("one font");
    let reference = value.as_objref().expect("an indirect font");
    let object = out.get(reference).expect("it loads");
    assert!(
        object.as_dict().is_some(),
        "the copied font is a dictionary"
    );
}

/// An object is copied with all it reaches to a number given out before, by which
/// what was written already names it.
#[test]
fn an_object_is_copied_to_the_number_it_was_given() {
    let font_of = |doc: &CosDocument, name: &[u8]| {
        let resources = pages::collect(doc)[0].resources.clone()?;
        let fonts = doc.resolve_key(&resources, doc.intern(b"Font"));
        fonts.as_dict()?.get_ref(doc.intern(name))
    };
    let source = {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_embedded_font(b"F0", b"Boxy", &boxy_font()));
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, "AB")
        });
        let source = CosDocument::open(built("a font to copy", builder));
        Arc::new(source.expect("it opens"))
    };
    let mut editor = DocumentEditor::new(document(1, "kept"));
    let to = editor.allocate();
    let page = editor.page_ref(0).expect("the page");
    let mut resources = editor.page_resources(page).expect("its resources");
    let mut fonts = Dict::new();
    fonts.insert(editor.intern(b"F9"), Object::Ref(to));
    resources.insert(editor.intern(b"Font"), Object::Dict(fonts));
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("a page is a dictionary");
    };
    dict.insert(editor.intern(b"Resources"), Object::Dict(resources));
    editor.put(page, Object::Dict(dict));

    let from = font_of(&source, b"F0").expect("the font");
    let mut map = GraftMap::new(Arc::clone(&source));
    assert!(editor.graft_as(&mut map, from, to));
    let other = editor.allocate();
    assert!(!editor.graft_as(&mut map, from, other), "it is there");
    assert_eq!(editor.graft(&mut map, &Object::Ref(from)), Object::Ref(to));
    let out = saved(&editor);
    let read = |doc: &CosDocument, name: &[u8]| {
        let at = font_of(doc, name).expect("a font under the name");
        let dict = doc.get(at).expect("it is there");
        let font = tinker_pdf_cos::font::read(doc, dict.as_dict().expect("a dictionary"));
        let (program, _) = program_of(doc, name);
        (font.base_font().to_string(), font.width_of(65), program)
    };
    assert_eq!(read(&out, b"F9"), read(&source, b"F0"));
}

#[test]
fn importing_a_page_that_does_not_exist_is_refused() {
    let target = document(1, "target");
    let source = document(1, "source");
    let mut editor = DocumentEditor::new(target);
    assert!(editor.import_page(&source, 9, 0).is_none());
    assert!(!editor.is_dirty());
}

/// Several pages come in as one: in the order asked for, a page asked for
/// twice twice, and what they share once.
#[test]
fn pages_imported_together_share_what_they_shared() {
    let target = document(2, "target");
    let source = document(3, "source");
    let fonts = |doc: &CosDocument| {
        let base = doc.intern(b"BaseFont");
        let objects = (1..=doc.max_object_number()).filter_map(|number| {
            let object = doc.get(tinker_pdf_cos::ObjRef::new(number, 0)).ok()?;
            object.as_dict()?.get(base).cloned()
        });
        objects.count()
    };
    let texts = |doc: &CosDocument| -> Vec<bool> {
        let wanted = [
            "target page 0",
            "source page 2",
            "source page 0",
            "source page 2",
            "target page 1",
        ];
        let read = (0..).zip(wanted);
        read.map(|(index, text)| text_of(doc, index).contains(text))
            .collect()
    };

    let mut together = DocumentEditor::new(Arc::clone(&target));
    let brought = together.import_pages(&source, &[2, 0, 2], 1);
    let brought = brought.expect("each is there");
    assert_eq!(together.page_refs()[1..4], brought);
    let together = saved(&together);
    assert_eq!(texts(&together), [true; 5]);
    assert_eq!((fonts(&target), fonts(&together)), (1, 2));

    let mut apart = DocumentEditor::new(Arc::clone(&target));
    for (index, page) in (1..).zip([2, 0, 2]) {
        assert!(apart.import_page(&source, page, index).is_some());
    }
    let apart = saved(&apart);
    assert_eq!(texts(&apart), [true; 5]);
    assert_eq!(fonts(&apart), 4, "one a page brought in on its own");

    // All of them or none.
    let mut editor = DocumentEditor::new(target);
    assert!(editor.import_pages(&source, &[0, 3], 0).is_none());
    assert!(editor.import_pages(&source, &[0], 3).is_none());
    assert!(!editor.is_dirty());
    assert_eq!(editor.import_pages(&source, &[], 0), Some(Vec::new()));
}

/// The split half: keep a subset, in the order given.
#[test]
fn keeping_a_subset_splits_a_document() {
    let doc = document(4, "src");
    let mut editor = DocumentEditor::new(doc);

    assert!(editor.keep_pages(&[2, 0]));
    let out = saved(&editor);

    assert_eq!(pages::count(&out), 2);
    removed_support::none_is_left("a subset", &out);
    assert!(text_of(&out, 0).contains("page 2"), "in the order given");
    assert!(text_of(&out, 1).contains("page 0"));
}

#[test]
fn keeping_an_index_that_does_not_exist_changes_nothing() {
    let doc = document(2, "src");
    let mut editor = DocumentEditor::new(doc);
    assert!(!editor.keep_pages(&[0, 5]));
    assert!(!editor.is_dirty(), "nothing was written");
}

/// A page's box is that of the page the editor has there: one that was added, one that
/// has moved, and one that inherits what the tree has been given since (7.7.3.4).
#[test]
fn a_pages_box_is_the_edited_documents() {
    let doc = document(2, "src");
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let size = |editor: &DocumentEditor, index| {
        let rect = editor.page_box(index)?;
        Some((rect.width(), rect.height()))
    };
    assert!(editor.insert_page(0, 300.0, 400.0).is_some());
    let boxes = [0, 1, 2, 3].map(|index| size(&editor, index));
    assert_eq!(
        boxes,
        [
            Some((300.0, 400.0)),
            Some((200.0, 100.0)),
            Some((200.0, 100.0)),
            None
        ]
    );
    assert!(editor.move_page(0, 2));
    assert_eq!(size(&editor, 2), Some((300.0, 400.0)));

    let media_box = editor.intern(b"MediaBox");
    let set = |editor: &mut DocumentEditor, r, value: Object| {
        let Some(Object::Dict(mut dict)) = editor.get(r) else {
            panic!("a dictionary");
        };
        dict.insert(media_box, value);
        editor.put(r, Object::Dict(dict));
    };
    let page = editor.page_ref(0).expect("the page");
    let parent = editor.get(page).and_then(|page| {
        let page = page.as_dict()?;
        page.get_ref(editor.intern(b"Parent"))
    });
    set(&mut editor, page, Object::Null);
    assert_eq!(size(&editor, 0), Some((612.0, 792.0)), "there is none");
    // The tree's, a corner of which is an object of its own (7.3.10).
    let wide = editor.allocate();
    editor.put(wide, Object::Int(50));
    let corners = vec![
        Object::Int(0),
        Object::Int(0),
        Object::Ref(wide),
        Object::Int(70),
    ];
    set(
        &mut editor,
        parent.expect("its parent"),
        Object::Array(corners),
    );
    assert_eq!(size(&editor, 0), Some((50.0, 70.0)));
    assert_eq!(size(&editor, 1), Some((200.0, 100.0)), "its own");
}

/// 7.7.3.3: a page's `/Contents` is a stream or an array of them, and the array may
/// be an object of its own.
#[test]
fn content_is_appended_after_an_array_that_is_an_object() {
    let doc = document(1, "src");
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let page = pages::collect(&doc)[0].reference;
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("the page is a dictionary");
    };
    let contents = editor.intern(b"Contents");
    let own = dict.get(contents).cloned().expect("the page's content");
    let parts = editor.allocate();
    editor.put(parts, Object::Array(vec![own]));
    dict.insert(contents, Object::Ref(parts));
    editor.put(page, Object::Dict(dict));

    assert!(editor.append_content(0, b"3 4 5 6 re f"));
    let content = text_of(&saved(&editor), 0);
    let (drawn, appended) = (content.find("src page 0"), content.find("3 4 5 6 re f"));
    assert!(drawn.is_some() && drawn < appended, "{content}");
}

/// Flattening makes an annotation permanent: it stops being a separate object
/// a viewer may decline to draw or a user may delete.
#[test]
fn flattening_draws_an_annotation_into_the_content() {
    let doc = document(1, "src");
    let mut editor = DocumentEditor::new(Arc::clone(&doc));

    let rect = Rect {
        x0: 20.0,
        y0: 20.0,
        x1: 80.0,
        y1: 60.0,
    };
    editor
        .add_annotation(
            0,
            annot::square(
                &doc,
                rect,
                annot::Color {
                    r: 1.0,
                    g: 0.0,
                    b: 0.0,
                },
                2.0,
            ),
        )
        .expect("it is added");

    assert_eq!(editor.flatten_annotations(0), Some(1));
    let out = saved(&editor);

    let content = text_of(&out, 0);
    assert!(
        content.contains(" Do"),
        "the appearance is invoked: {content}"
    );

    // And the annotation is gone, or it would be drawn twice.
    let collected = pages::collect(&out);
    let object = out.get(collected[0].reference).expect("it loads");
    let annots = object
        .as_dict()
        .and_then(|d| d.get(out.intern(b"Annots")))
        .cloned();
    assert!(
        annots.is_none() || matches!(annots, Some(Object::Array(ref a)) if a.is_empty()),
        "the annotation was removed: {annots:?}"
    );
}

/// An annotation with no appearance has nothing to draw, so flattening leaves
/// it alone rather than inventing something.
#[test]
fn an_annotation_with_no_appearance_is_not_flattened() {
    let doc = document(1, "src");
    let mut editor = DocumentEditor::new(Arc::clone(&doc));

    let rect = Rect {
        x0: 10.0,
        y0: 10.0,
        x1: 50.0,
        y1: 30.0,
    };
    // A link gets no synthesized appearance, by design.
    let page = pages::collect(&doc)[0].reference;
    editor
        .add_annotation(0, annot::link(&doc, rect, page))
        .expect("it is added");

    assert_eq!(editor.flatten_annotations(0), Some(0));
}

#[test]
fn flattening_a_page_that_does_not_exist_is_refused() {
    let doc = document(1, "src");
    let mut editor = DocumentEditor::new(doc);
    assert!(editor.flatten_annotations(9).is_none());
}

/// A TrueType face whose glyphs are boxes, with a `cmap` so codes resolve.
///
/// Built here rather than read from the system so the test is the same on
/// every platform and the repository carries nothing anyone has to licence.
fn boxy_font() -> Vec<u8> {
    let mut glyph = Vec::new();
    glyph.extend_from_slice(&1i16.to_be_bytes());
    for value in [0i16, 0, 700, 700] {
        glyph.extend_from_slice(&value.to_be_bytes());
    }
    glyph.extend_from_slice(&3u16.to_be_bytes());
    glyph.extend_from_slice(&0u16.to_be_bytes());
    glyph.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
    for dx in [0i16, 700, 0, -700] {
        glyph.extend_from_slice(&dx.to_be_bytes());
    }
    for dy in [0i16, 0, 700, 0] {
        glyph.extend_from_slice(&dy.to_be_bytes());
    }

    let mut head = vec![0u8; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[50..52].copy_from_slice(&1i16.to_be_bytes());

    const FIRST: usize = 32;
    const LAST: usize = 255;
    let size = glyph.len() as u32;
    let mut glyf = Vec::new();
    for _ in FIRST..=LAST {
        glyf.extend_from_slice(&glyph);
    }
    let mut loca = Vec::new();
    for index in 0..=LAST + 1 {
        loca.extend_from_slice(&((index.saturating_sub(FIRST)) as u32 * size).to_be_bytes());
    }

    let tables: [(&[u8; 4], &[u8]); 3] = [(b"head", &head), (b"loca", &loca), (b"glyf", &glyf)];
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    let mut offset = 12 + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, data) in tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len();
        body.extend_from_slice(data);
    }
    out.extend_from_slice(&body);
    out
}

/// A document using only the standard 14 relies on the reader having them; one
/// that embeds its font carries everything it needs. The builder could only do
/// the former.
#[test]
fn a_font_can_be_embedded() {
    let program = boxy_font();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"Boxy", &program));
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "EMBEDDED");
    });

    let doc = CosDocument::open(built("a font can be embedded", builder)).expect("it opens");
    let collected = pages::collect(&doc);
    let resources = collected[0].resources.as_ref().expect("resources");
    let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
    let (_, value) = fonts.as_dict().expect("a font table").entries()[0].clone();

    let font = doc
        .get(value.as_objref().expect("indirect"))
        .expect("loads");
    let font = font.as_dict().expect("a font dictionary");

    // The descriptor points at the program, which is what makes it embedded.
    let descriptor = doc.resolve_key(font, doc.intern(b"FontDescriptor"));
    let descriptor = descriptor.as_dict().expect("a descriptor");
    let file = descriptor
        .get_ref(doc.intern(b"FontFile2"))
        .expect("an embedded program");
    let bytes = doc.stream_decoded(file).expect("it decodes");

    // `boxy_font` has no `maxp` and no `cmap`, so it cannot be subset — and
    // a font that cannot be subset is embedded whole rather than half
    // (ruling 2). The subsetting path has its own tests below.
    assert_eq!(bytes.len(), program.len(), "the whole face is carried");
}

/// Widths come from the program's own metrics, so they agree with the outlines
/// a renderer will draw. A `/Widths` array that disagrees is how text ends up
/// overlapping itself.
#[test]
fn embedded_widths_come_from_the_font_program() {
    let mut builder = DocumentBuilder::new();
    builder.add_embedded_font(b"F0", b"Boxy", &boxy_font());
    builder.add_page(100.0, 100.0, |_| {});

    let doc = CosDocument::open(built("embedded widths come from the font program", builder))
        .expect("it opens");
    let collected = pages::collect(&doc);
    let resources = collected[0].resources.as_ref().expect("resources");
    let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
    let (_, value) = fonts.as_dict().expect("a font table").entries()[0].clone();
    let font = doc
        .get(value.as_objref().expect("indirect"))
        .expect("loads");
    let font = font.as_dict().expect("a dictionary");

    let widths = doc.resolve_key(font, doc.intern(b"Widths"));
    let widths = widths.as_array().expect("an array");
    assert_eq!(widths.len(), 224, "one per code from 32 to 255");
    assert!(
        widths.iter().all(|w| w.as_number().unwrap_or(0.0) > 0.0),
        "and every one is a real advance"
    );
}

/// **Each code is as wide as the glyph its encoding gives it**, `WinAnsi`'s
/// (Annex D.2): a dash, a quotation mark or a euro sign no less than a letter,
/// the two codes that are a space and a hyphen again as wide as those, and the
/// codes it does not use as wide as the bullet they stand for, which the subset
/// keeps where one of them is shown.
#[test]
fn an_embedded_font_s_codes_are_measured_in_its_encoding() {
    let face = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf"
    );
    let face = std::fs::read(face).expect("a committed font");
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"LiberationSerif", &face));
    builder.add_page(100.0, 100.0, |page| {
        page.raw(b"BT /F0 12 Tf 10 50 Td <418180> Tj ET");
    });
    let what = "an embedded font's codes are measured in its encoding";
    let doc = CosDocument::open(built(what, builder)).expect("it opens");

    let widths = doc.resolve_key(&font_on(&doc, 0, b"F0"), doc.intern(b"Widths"));
    let widths = widths.as_array().expect("an array");
    let sfnt = tinker_pdf_font::Sfnt::parse(&face).expect("a font");
    for (code, c) in [
        (b'A', 'A'),
        (0x7f, '\u{2022}'),
        (0x80, '\u{20ac}'),
        (0x81, '\u{2022}'),
        (0x85, '\u{2026}'),
        (0x91, '\u{2018}'),
        (0x94, '\u{201d}'),
        (0x95, '\u{2022}'),
        (0x96, '\u{2013}'),
        (0x97, '\u{2014}'),
        (0x9c, '\u{153}'),
        (0xa0, ' '),
        (0xad, '-'),
        (0xe6, '\u{e6}'),
    ] {
        let glyph = sfnt.glyph_for_char(c).expect("the face has it");
        let advance = f64::from(sfnt.advance(glyph).expect("an advance")) * 1000.0 / 2048.0;
        let stated = widths[usize::from(code) - 32].as_number();
        assert_eq!(stated, Some(advance.round()), "{code:#x}");
    }

    let (subset, _) = program_of(&doc, b"F0");
    for (c, shown) in [
        ('A', true),
        ('B', false),
        ('\u{2022}', true),
        ('\u{20ac}', true),
    ] {
        let glyph = sfnt.glyph_for_char(c).expect("the face has it");
        assert_eq!(draws(&subset, glyph), shown, "{c}");
    }
}

/// Bytes that are not a font are refused rather than written into a dictionary
/// pointing at nothing.
#[test]
fn embedding_something_that_is_not_a_font_is_refused() {
    let mut builder = DocumentBuilder::new();
    assert!(!builder.add_embedded_font(b"F0", b"Nope", b"not a font at all"));
    assert!(!builder.add_embedded_font(b"F0", b"Nope", b""));
}

/// A font complete enough to subset: `maxp` for the glyph count and a `cmap`
/// to look characters up through, which `boxy_font` deliberately lacks.
///
/// `count` glyphs, each a square, with 'A' onto glyph 1 and so on upward.
fn subsettable_font(count: u16) -> Vec<u8> {
    let mut glyf: Vec<u8> = Vec::new();
    let mut loca: Vec<u32> = Vec::new();

    for _ in 0..count {
        loca.push(glyf.len() as u32);
        glyf.extend_from_slice(&1i16.to_be_bytes()); // one contour
        for value in [0i16, 0, 700, 700] {
            glyf.extend_from_slice(&value.to_be_bytes()); // bounding box
        }
        glyf.extend_from_slice(&3u16.to_be_bytes()); // last point index
        glyf.extend_from_slice(&0u16.to_be_bytes()); // no instructions
                                                     // On curve, both deltas one positive byte.
        glyf.extend_from_slice(&[0x37; 4]);
        glyf.extend_from_slice(&[10, 20, 30, 40]);
        glyf.extend_from_slice(&[10, 20, 30, 40]);
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
    }
    loca.push(glyf.len() as u32);

    let mut loca_bytes = Vec::new();
    for offset in &loca {
        loca_bytes.extend_from_slice(&offset.to_be_bytes());
    }

    let mut head = vec![0u8; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[50..52].copy_from_slice(&1u16.to_be_bytes()); // long loca

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&count.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[34..36].copy_from_slice(&count.to_be_bytes());

    let mut hmtx = Vec::new();
    for glyph in 0..count {
        hmtx.extend_from_slice(&(500 + glyph).to_be_bytes());
        hmtx.extend_from_slice(&0i16.to_be_bytes());
    }

    // cmap format 4: one segment from 'A' upward, plus the required
    // terminating segment at 0xFFFF.
    let first = u16::from(b'A');
    let last = first + count - 2;
    let mut sub = Vec::new();
    for value in [4u16, 32, 0, 4, 4, 1, 0] {
        sub.extend_from_slice(&value.to_be_bytes());
    }
    sub.extend_from_slice(&last.to_be_bytes());
    sub.extend_from_slice(&0xFFFFu16.to_be_bytes());
    sub.extend_from_slice(&0u16.to_be_bytes());
    sub.extend_from_slice(&first.to_be_bytes());
    sub.extend_from_slice(&0xFFFFu16.to_be_bytes());
    sub.extend_from_slice(&1u16.wrapping_sub(first).to_be_bytes());
    sub.extend_from_slice(&1u16.to_be_bytes());
    sub.extend_from_slice(&0u16.to_be_bytes());
    sub.extend_from_slice(&0u16.to_be_bytes());

    let mut cmap = Vec::new();
    for value in [0u16, 1, 3, 1] {
        cmap.extend_from_slice(&value.to_be_bytes());
    }
    cmap.extend_from_slice(&12u32.to_be_bytes());
    cmap.extend_from_slice(&sub);

    let tables: [(&[u8; 4], &[u8]); 7] = [
        (b"OS/2", &[]),
        (b"cmap", &cmap),
        (b"glyf", &glyf),
        (b"head", &head),
        (b"hhea", &hhea),
        (b"hmtx", &hmtx),
        (b"loca", &loca_bytes),
    ];

    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&((tables.len() + 1) as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]);

    // The directory must be sorted by tag; "maxp" sorts after "loca", so it
    // goes last.
    let mut all: Vec<(&[u8], &[u8])> = tables.iter().map(|(t, d)| (&t[..], *d)).collect();
    all.push((b"maxp", &maxp));

    let mut offset = 12 + all.len() * 16;
    let mut body = Vec::new();
    for (tag, data) in &all {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len();
        body.extend_from_slice(data);
    }
    out.extend_from_slice(&body);
    out
}

/// Reads the embedded program and the base font name out of a written file.
fn embedded_program(bytes: Vec<u8>) -> (Vec<u8>, String) {
    let doc = CosDocument::open(bytes).expect("it opens");
    let collected = pages::collect(&doc);
    let resources = collected[0].resources.as_ref().expect("resources");
    let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
    let (_, value) = fonts.as_dict().expect("a font table").entries()[0].clone();
    let font = doc
        .get(value.as_objref().expect("indirect"))
        .expect("loads");
    let font = font.as_dict().expect("a font dictionary");

    let base = doc.resolve_key(font, doc.intern(b"BaseFont"));
    let base = base
        .as_name()
        .and_then(|n| doc.name_bytes(n))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();

    let descriptor = doc.resolve_key(font, doc.intern(b"FontDescriptor"));
    let descriptor = descriptor.as_dict().expect("a descriptor");
    let file = descriptor
        .get_ref(doc.intern(b"FontFile2"))
        .expect("an embedded program");
    (doc.stream_decoded(file).expect("it decodes"), base)
}

/// The headline: a document that draws two letters carries a font holding two
/// letters, not the whole face. Without this, embedding a real face costs
/// megabytes per document and nobody can afford to do it.
#[test]
fn an_embedded_font_is_cut_down_to_what_the_document_draws() {
    let program = subsettable_font(64);

    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"Boxy", &program));
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "AB");
    });

    let (embedded, _) = embedded_program(built(
        "an embedded font is cut down to what the document draws",
        builder,
    ));
    assert!(
        embedded.len() < program.len(),
        "the subset is smaller: {} vs {}",
        embedded.len(),
        program.len()
    );
}

/// The glyphs that were drawn have to survive it. A subset that is smaller
/// because it dropped the letters on the page is not a subset.
#[test]
fn the_glyphs_that_were_drawn_survive_subsetting() {
    let program = subsettable_font(32);

    let mut builder = DocumentBuilder::new();
    builder.add_embedded_font(b"F0", b"Boxy", &program);
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "AC");
    });

    let (embedded, _) = embedded_program(built(
        "the glyphs that were drawn survive subsetting",
        builder,
    ));
    let sfnt = tinker_pdf_font::Sfnt::parse(&embedded).expect("the subset is a font");

    for c in ['A', 'C'] {
        let glyph = sfnt.glyph_for_char(c).expect("mapped");
        let outline = tinker_pdf_font::glyf::outline(&sfnt, glyph).expect("an outline");
        assert!(!outline.segments.is_empty(), "{c} still draws");
    }

    let unused = sfnt.glyph_for_char('Z').expect("still mapped");
    let outline = tinker_pdf_font::glyf::outline(&sfnt, unused).unwrap_or_default();
    assert!(
        outline.segments.is_empty(),
        "and a letter nobody drew is gone"
    );
}

/// 9.6.4: a subset's name carries a six-letter tag and a plus sign, which is
/// how a reader knows the program is not the whole face. Without it, two
/// different subsets of the same font look like the same font.
#[test]
fn a_subset_font_name_carries_its_tag() {
    let mut builder = DocumentBuilder::new();
    builder.add_embedded_font(b"F0", b"Boxy", &subsettable_font(32));
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "AB");
    });

    let (_, base) = embedded_program(built("a subset font name carries its tag", builder));
    let (tag, name) = base.split_once('+').expect("a subset tag and a plus sign");
    assert_eq!(name, "Boxy");
    assert_eq!(tag.len(), 6, "six letters: {tag}");
    assert!(
        tag.bytes().all(|b| b.is_ascii_uppercase()),
        "all uppercase: {tag}"
    );
}

/// Ruling 4: the same document written twice is the same bytes. A tag from a
/// counter or a clock would break that, and it is the kind of thing that only
/// shows up when someone diffs two builds.
#[test]
fn the_same_document_subsets_to_the_same_bytes() {
    let build = || {
        let mut builder = DocumentBuilder::new();
        builder.add_embedded_font(b"F0", b"Boxy", &subsettable_font(32));
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, "AB");
        });
        built("the same document subsets to the same bytes", builder)
    };
    assert_eq!(build(), build());
}

/// Turning it off gives the whole face, for a document that will be edited
/// afterwards by something needing the other glyphs.
#[test]
fn subsetting_can_be_turned_off() {
    let program = subsettable_font(32);

    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    builder.add_embedded_font(b"F0", b"Boxy", &program);
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "AB");
    });

    let (embedded, base) = embedded_program(built("subsetting can be turned off", builder));
    assert_eq!(embedded.len(), program.len(), "the whole face");
    assert_eq!(base, "Boxy", "and no subset tag, because it is not one");
}

/// A font that draws text but maps none of it — no `cmap`, or a symbolic font
/// addressed some other way — must not be subset on that evidence. Doing so
/// keeps `.notdef` alone and every letter comes out blank, which reads as a
/// rendering bug and gets found far too late.
#[test]
fn a_font_that_maps_nothing_is_embedded_whole() {
    let program = boxy_font();

    let mut builder = DocumentBuilder::new();
    builder.add_embedded_font(b"F0", b"Boxy", &program);
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "TEXT");
    });

    let (embedded, base) =
        embedded_program(built("a font that maps nothing is embedded whole", builder));
    assert_eq!(embedded.len(), program.len(), "the whole face is carried");
    assert_eq!(base, "Boxy");
}

/// `/Length1` says how long the embedded program is, and a reader uses it to
/// find the end of the font. Leaving the original's length there points it
/// past the end of a subset stream.
#[test]
fn length1_describes_the_subset_and_not_the_original() {
    let program = subsettable_font(64);

    let mut builder = DocumentBuilder::new();
    builder.add_embedded_font(b"F0", b"Boxy", &program);
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "AB");
    });

    let bytes = built("length1 describes the subset and not the original", builder);
    let (embedded, _) = embedded_program(bytes.clone());

    let doc = CosDocument::open(bytes).expect("it opens");
    let collected = pages::collect(&doc);
    let resources = collected[0].resources.as_ref().expect("resources");
    let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
    let (_, value) = fonts.as_dict().expect("a font table").entries()[0].clone();
    let font = doc
        .get(value.as_objref().expect("indirect"))
        .expect("loads");
    let font = font.as_dict().expect("a dictionary");
    let descriptor = doc.resolve_key(font, doc.intern(b"FontDescriptor"));
    let descriptor = descriptor.as_dict().expect("a descriptor");
    let file = descriptor
        .get_ref(doc.intern(b"FontFile2"))
        .expect("a program");
    let stream = doc.get(file).expect("loads");
    let stream = stream.as_stream().expect("a stream");

    let length1 = doc
        .resolve_key(&stream.dict, doc.intern(b"Length1"))
        .as_number()
        .expect("a length") as usize;
    assert_eq!(
        length1,
        embedded.len(),
        "the subset's length, not the face's"
    );
}

/// The font page `at` names `resource`.
fn font_on(doc: &CosDocument, at: usize, resource: &[u8]) -> Dict {
    let collected = pages::collect(doc);
    let resources = collected[at].resources.as_ref().expect("resources");
    let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
    let font = doc.resolve_key(fonts.as_dict().expect("a font table"), doc.intern(resource));
    font.as_dict().cloned().expect("the font")
}

/// The program embedded for the font the first page names `resource`, and the
/// font dictionary its descriptor hangs off: the descendant, for a composite
/// font.
fn program_of(doc: &CosDocument, resource: &[u8]) -> (Vec<u8>, Dict) {
    program_on(doc, 0, resource)
}

/// [`program_of`] for page `at`.
fn program_on(doc: &CosDocument, at: usize, resource: &[u8]) -> (Vec<u8>, Dict) {
    let mut font = font_on(doc, at, resource);
    let descendants = doc.resolve_key(&font, doc.intern(b"DescendantFonts"));
    if let Some(first) = descendants.as_array().and_then(<[Object]>::first) {
        font = doc
            .resolve(first)
            .as_dict()
            .cloned()
            .expect("the descendant");
    }
    let descriptor = doc.resolve_key(&font, doc.intern(b"FontDescriptor"));
    let file = descriptor
        .as_dict()
        .expect("a descriptor")
        .get_ref(doc.intern(b"FontFile2"))
        .expect("an embedded program");
    (doc.stream_decoded(file).expect("it decodes"), font)
}

/// Whether glyph `glyph` of a `glyf` program draws anything.
fn draws(program: &[u8], glyph: u16) -> bool {
    let sfnt = tinker_pdf_font::Sfnt::parse(program).expect("a font");
    tinker_pdf_font::glyf::outline(&sfnt, glyph).is_some_and(|outline| !outline.is_empty())
}

/// Which of `letters` a program cut from [`subsettable_font`] still draws:
/// that face gives `A` glyph 1, and so on upward.
fn drawn_letters(program: &[u8], letters: &str) -> String {
    letters
        .chars()
        .filter(|&c| {
            let glyph = u16::try_from(u32::from(c) - u32::from('A') + 1).expect("a glyph");
            draws(program, glyph)
        })
        .collect()
}

/// `/W`, flattened to its numbers.
fn widths(doc: &CosDocument, cid: &Dict) -> Vec<f64> {
    fn flatten(doc: &CosDocument, value: &Object, out: &mut Vec<f64>) {
        let value = doc.resolve(value);
        match value.as_array() {
            Some(items) => {
                for item in items {
                    flatten(doc, item, out);
                }
            }
            None => out.push(value.as_number().expect("a number")),
        }
    }
    let mut out = Vec::new();
    flatten(doc, &doc.resolve_key(cid, doc.intern(b"W")), &mut out);
    out
}

/// **A face drawn only through `raw` keeps the outlines its operators
/// show.** `raw` records no characters, so a subset cut to what the builder's
/// calls recorded drew every letter it showed blank. What its text-showing
/// operators show is read as the page is pushed, and the program is still a
/// subset of the face.
#[test]
fn a_face_drawn_only_through_raw_keeps_its_outlines() {
    let program = subsettable_font(64);
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"Boxy", &program));
    builder.add_page(200.0, 100.0, |page| {
        page.raw(b"BT /F0 12 Tf 10 50 Td (AC) Tj ET");
    });
    let (embedded, base) = embedded_program(built(
        "a face drawn only through raw keeps its outlines",
        builder,
    ));
    assert!(embedded.len() < program.len(), "still a subset");
    assert!(base.ends_with("+Boxy"), "and named as one: {base}");
    assert_eq!(drawn_letters(&embedded, "ABCZ"), "AC");
}

/// **Raw operators are read in the font the page leaves selected**, as a
/// reader reads them: the font a text call selected, for a `Tj` after it; a
/// `Tf` in one call, for the text of the next; the font `q` saved, after its
/// `Q`; and `'`, `"` and `TJ` as well as `Tj` — while a comment and an inline
/// image's data show nothing.
#[test]
fn raw_operators_are_read_in_the_font_the_page_leaves_selected() {
    let program = subsettable_font(64);
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"Boxy", &program));
    assert!(builder.add_embedded_font(b"F1", b"Boxy", &program));
    builder.add_page(200.0, 200.0, |page| {
        page.text(b"F0", 12.0, 10.0, 180.0, "A");
        page.raw(b"BT 10 170 Td (B) Tj ET");
        page.raw(b"BT /F1 12 Tf");
        page.raw(b"10 160 Td (C) Tj ET");
        page.raw(b"q BT /F0 12 Tf 10 150 Td (D) Tj ET Q BT 10 140 Td (E) Tj ET");
        page.raw(b"BT 10 130 Td (F) ' 0 0 (G) \" [(H) -100 (I)] TJ ET % (Z) Tj");
        page.raw(b"BI /W 6 /H 1 /CS /G /BPC 8 ID (Y) Tj EI");
    });
    let doc = CosDocument::open(built(
        "raw operators are read in the font the page leaves selected",
        builder,
    ))
    .expect("it opens");
    let letters = "ABCDEFGHIYZ";
    assert_eq!(drawn_letters(&program_of(&doc, b"F0").0, letters), "ABD");
    assert_eq!(drawn_letters(&program_of(&doc, b"F1").0, letters), "CEFGHI");
}

/// **A composite face drawn through `raw` keeps its glyphs and states their
/// widths**: an `/Identity-H` string's two-byte codes are the glyphs, each kept
/// in the subset and measured in `/W` — which had no entry for a glyph `raw`
/// alone drew, so a reader gave it `/DW`'s em — and a code past the face's
/// glyphs is drawn as CID 0 (9.7.6.3), which leaves every other width stated.
#[test]
fn a_composite_face_drawn_through_raw_keeps_and_measures_its_glyphs() {
    let program = subsettable_font(64);
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"C0", b"Boxy", &program));
    builder.add_page(200.0, 100.0, |page| {
        page.raw(b"BT /C0 12 Tf 10 50 Td <000300050FFF> Tj ET");
    });
    let doc = CosDocument::open(built(
        "a composite face drawn through raw keeps and measures its glyphs",
        builder,
    ))
    .expect("it opens");
    let (embedded, descendant) = program_of(&doc, b"C0");
    assert!(embedded.len() < program.len(), "still a subset");
    for (glyph, kept) in [(0, true), (3, true), (4, false), (5, true)] {
        assert_eq!(draws(&embedded, glyph), kept, "glyph {glyph}");
    }
    // `hmtx` gives glyph `g` an advance of 500 + g units of a 1000-unit em.
    assert_eq!(
        widths(&doc, &descendant),
        [0.0, 500.0, 3.0, 503.0, 5.0, 505.0]
    );
}

/// **A font name given again stands for the last font it was given**, for the
/// strings `raw` shows as for a reader: a byte is a code where a simple font has
/// taken a composite one's name, and two are where it is the other way round.
#[test]
fn a_font_name_given_again_stands_for_the_last_font() {
    let program = subsettable_font(64);
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"Boxy", &program));
    assert!(builder.add_embedded_font(b"F0", b"Boxy", &program));
    assert!(builder.add_embedded_font(b"F1", b"Boxy", &program));
    assert!(builder.add_cid_font(b"F1", b"Boxy", &program));
    builder.add_page(200.0, 100.0, |page| {
        page.raw(b"BT /F0 12 Tf 10 50 Td (AC) Tj /F1 12 Tf <00030005> Tj ET");
    });
    let doc = CosDocument::open(built(
        "a font name given again stands for the last font",
        builder,
    ))
    .expect("it opens");
    assert_eq!(
        drawn_letters(&program_of(&doc, b"F0").0, "ABCDEFGHIYZ"),
        "AC"
    );
    let (embedded, descendant) = program_of(&doc, b"F1");
    for (glyph, kept) in [(3, true), (4, false), (5, true)] {
        assert_eq!(draws(&embedded, glyph), kept, "glyph {glyph}");
    }
    assert_eq!(widths(&doc, &descendant), [3.0, 503.0, 5.0, 505.0]);
}

/// **A name given to another font for the pages after shares nothing with the
/// first**: each program keeps what its own pages draw, however they draw it,
/// and a glyph reads as what it was drawn for in its own font.
#[test]
fn a_name_given_to_another_font_shares_nothing_with_the_first() {
    let program = subsettable_font(64);
    let mut builder = DocumentBuilder::new();
    let pages = [("A", &b"(B) Tj"[..], "one"), ("C", b"(D) Tj", "two")];
    for (letter, raw, text) in pages {
        assert!(builder.add_embedded_font(b"F0", b"Boxy", &program));
        assert!(builder.add_cid_font(b"C0", b"Boxy", &program));
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, letter);
            page.raw(&[b"BT /F0 12 Tf ", raw, b" ET"].concat());
            assert!(page.glyphs(b"C0", 12.0, 10.0, 20.0, &[Glyph { id: 3, text }]));
        });
    }
    let doc = CosDocument::open(built(
        "a name given to another font shares nothing with the first",
        builder,
    ))
    .expect("it opens");
    for (at, (kept, reads)) in [("AB", "one"), ("CD", "two")].into_iter().enumerate() {
        let (embedded, _) = program_on(&doc, at, b"F0");
        assert_eq!(drawn_letters(&embedded, "ABCDEZ"), kept, "page {at}");
        let font = tinker_pdf_cos::font::read(&doc, &font_on(&doc, at, b"C0"));
        assert_eq!(font.decode(&[0, 3])[0].text, reads, "page {at}");
    }
}

/// **A form's, a tiling pattern's and a drawn colour glyph's content keep what
/// they show**: each is read in the fonts registered before it, which are the
/// ones its `/Resources` names — a form and a pattern as they are added, a
/// colour glyph's procedure once a run has drawn the glyph and put the
/// procedure in the file, and never for a glyph no run drew.
#[test]
fn content_a_caller_wrote_whole_keeps_what_it_shows() {
    let program = subsettable_font(64);
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"Boxy", &program));
    assert!(builder.add_form(
        b"Fm0",
        &FormXObject {
            bbox: [0.0, 0.0, 100.0, 100.0],
            matrix: None,
            group: None,
            content: b"BT /F0 12 Tf (J) Tj ET",
        },
    ));
    assert!(builder.add_tiling_pattern(
        b"P0",
        &TilingPattern {
            bbox: [0.0, 0.0, 10.0, 10.0],
            x_step: 10.0,
            y_step: 10.0,
            matrix: None,
            tiling_type: TilingType::ConstantSpacing,
            content: b"BT /F0 8 Tf (K) Tj ET",
        },
    ));
    assert!(builder.add_colour_font(b"Co0", b"Colour", 1000));
    for (id, content) in [
        (1, b"BT /F0 12 Tf (L) Tj ET"),
        (2, b"BT /F0 12 Tf (M) Tj ET"),
    ] {
        assert!(builder.add_colour_glyph(
            b"Co0",
            &ColourGlyph {
                id,
                advance: 500.0,
                bbox: [0.0, 0.0, 500.0, 500.0],
                content,
            },
        ));
    }
    let mut run = Vec::new();
    assert!(builder.colour_glyph_run(
        &mut run,
        b"Co0",
        12.0,
        [1.0, 0.0, 0.0, 1.0, 10.0, 20.0],
        &[PlacedGlyph {
            glyph: Glyph { id: 1, text: "x" },
            x: 0.0,
            rise: 0.0,
        }],
    ));
    builder.add_page(200.0, 100.0, |page| {
        assert!(page.form(b"Fm0"));
        page.raw(&run);
    });
    let doc = CosDocument::open(built(
        "content a caller wrote whole keeps what it shows",
        builder,
    ))
    .expect("it opens");
    assert_eq!(
        drawn_letters(&program_of(&doc, b"F0").0, "JKLMN"),
        "JKL",
        "glyph 2 was never drawn, so its procedure is in no file"
    );
}

/// **Content shown in the font it is drawn in keeps every glyph its codes
/// reach**: a form that selects no font of its own shows text in whatever
/// font is current where it is drawn, which may be any, so every embedded
/// font keeps every character `WinAnsiEncoding` gives a code — and nothing
/// past them, so the face is still cut.
#[test]
fn text_in_an_inherited_font_keeps_every_code() {
    // Glyphs 1 to 299 are `A` to U+016B, a range `WinAnsiEncoding` covers in
    // part: its codes reach `Z`, `ÿ` and `Œ`, and no code reaches `Ā`.
    let program = subsettable_font(300);
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"Boxy", &program));
    assert!(builder.add_form(
        b"Fm0",
        &FormXObject {
            bbox: [0.0, 0.0, 100.0, 100.0],
            matrix: None,
            group: None,
            content: b"BT 10 10 Td (a) Tj ET",
        },
    ));
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "A");
        assert!(page.form(b"Fm0"));
    });
    let (embedded, base) =
        embedded_program(built("text in an inherited font keeps every code", builder));
    assert!(embedded.len() < program.len(), "still a subset");
    assert!(base.ends_with("+Boxy"), "and named as one: {base}");
    assert_eq!(
        drawn_letters(&embedded, "AZ\u{FF}\u{152}\u{100}"),
        "AZ\u{FF}\u{152}"
    );
}

/// Four pages, the last hanging from the root of the page tree and the others
/// from a node under it that hands them all 7.7.3.4 lets it: their fonts, their
/// size, their crop and their turn.
fn nested() -> Arc<CosDocument> {
    let mut editor = DocumentEditor::new(document(4, "nested"));
    let pages = editor.page_refs();
    let [resources, media, crop, rotate] =
        [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"].map(|key| editor.intern(key));
    let (parent, kids) = (editor.intern(b"Parent"), editor.intern(b"Kids"));

    let mut node = Dict::new();
    let handed = editor.allocate();
    for page in pages.iter().take(3) {
        let Some(Object::Dict(own)) = editor.get(*page) else {
            panic!("a page");
        };
        let mut left = Dict::new();
        for (key, value) in own.iter() {
            if [resources, media].contains(key) {
                node.insert(*key, value.clone());
            } else {
                left.insert(*key, value.clone());
            }
        }
        left.insert(parent, Object::Ref(handed));
        editor.put(*page, Object::Dict(left));
    }
    let tree = editor.catalog().expect("a catalog");
    let tree = tree.get_ref(editor.intern(b"Pages")).expect("a page tree");
    node.insert(
        editor.intern(b"Type"),
        Object::Name(editor.intern(b"Pages")),
    );
    node.insert(editor.intern(b"Count"), Object::Int(3));
    node.insert(parent, Object::Ref(tree));
    let three = pages.iter().take(3).map(|page| Object::Ref(*page));
    node.insert(kids, Object::Array(three.collect()));
    let edges = [10, 20, 190, 90].map(Object::Int);
    node.insert(crop, Object::Array(edges.to_vec()));
    node.insert(rotate, Object::Int(90));
    editor.put(handed, Object::Dict(node));

    let Some(Object::Dict(mut root)) = editor.get(tree) else {
        panic!("the root");
    };
    let under = [handed, pages[3]].map(Object::Ref);
    root.insert(kids, Object::Array(under.to_vec()));
    editor.put(tree, Object::Dict(root));
    Arc::new(saved(&editor))
}

/// Everything a reader takes a page to be, and which of its document's fonts
/// it can show text in.
fn reading(doc: &CosDocument, page: &pages::Page) -> (Rect, Rect, u16, usize, String) {
    let fonts = page.resources.as_ref().map_or(0, |resources| {
        let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
        fonts.as_dict().map_or(0, Dict::len)
    });
    let content = String::from_utf8_lossy(&pages::content_bytes(doc, page)).into_owned();
    (page.media_box, page.crop_box, page.rotation, fonts, content)
}

/// A save that states the page order hangs every page from the root, so what a
/// node between them handed a page is stated on the page.
#[test]
fn a_page_keeps_what_the_tree_hands_it_when_the_order_changes() {
    let doc = nested();
    let read = |doc: &CosDocument| -> Vec<_> {
        let pages = pages::collect(doc);
        pages.iter().map(|page| reading(doc, page)).collect()
    };
    let before = read(&doc);
    let turned: Vec<u16> = before.iter().map(|page| page.2).collect();
    assert_eq!(turned, [90, 90, 90, 0]);
    assert_eq!(before[0].1.x0, 10.0);
    assert!(before.iter().all(|page| page.3 == 1));

    type Edit = fn(&mut DocumentEditor);
    let edits: [(&str, Edit, &[Option<usize>]); 5] = [
        (
            "a page moved",
            |editor| assert!(editor.move_page(0, 3)),
            &[Some(1), Some(2), Some(3), Some(0)],
        ),
        (
            "a page deleted",
            |editor| assert!(editor.delete_page(1)),
            &[Some(0), Some(2), Some(3)],
        ),
        (
            "two pages kept",
            |editor| assert!(editor.keep_pages(&[2, 0])),
            &[Some(2), Some(0)],
        ),
        (
            "a page inserted",
            |editor| assert!(editor.insert_page(1, 50.0, 60.0).is_some()),
            &[Some(0), None, Some(1), Some(2), Some(3)],
        ),
        (
            "a page imported",
            |editor| {
                let source = document(1, "source");
                assert!(editor.import_page(&source, 0, 4).is_some());
            },
            &[Some(0), Some(1), Some(2), Some(3), None],
        ),
    ];
    for (label, edit, order) in edits {
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        edit(&mut editor);
        let incremental = held_save(label, &editor, &WriteOptions::default());
        let incremental = CosDocument::open(incremental).expect("it reopens");
        for out in [saved(&editor), incremental] {
            removed_support::none_is_left(label, &out);
            let after = read(&out);
            assert_eq!(after.len(), order.len(), "{label}");
            for (page, was) in after.iter().zip(order) {
                if let Some(was) = was {
                    assert_eq!(*page, before[*was], "{label}: page {was}");
                }
            }
        }
    }

    // The fonts the node holds are written once, for the pages under it to
    // share as they did.
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(editor.move_page(3, 0));
    let out = saved(&editor);
    let named = pages::collect(&out).into_iter().skip(1).map(|page| {
        let page = out.get(page.reference).expect("a page");
        let resources = out.intern(b"Resources");
        page.as_dict().and_then(|page| page.get_ref(resources))
    });
    let named: Vec<_> = named.collect();
    assert!(named[0].is_some());
    assert_eq!(named, [named[0]; 3]);
}

/// A page has one place in the page tree (7.7.3.2), so one kept twice is two
/// pages, that look alike until one of them is changed.
#[test]
fn a_page_kept_twice_is_two_pages() {
    let doc = nested();
    let read = |doc: &CosDocument| -> Vec<_> {
        let pages = pages::collect(doc);
        pages.iter().map(|page| reading(doc, page)).collect()
    };
    let before = read(&doc);
    let mut editor = DocumentEditor::new(doc);
    let page = editor.page_ref(0);
    assert!(editor.keep_pages(&[0, 3, 0, 0]));
    assert_eq!(editor.page_ref(0), page, "the first is the page there was");
    let mut refs = editor.page_refs();
    refs.sort();
    refs.dedup();
    assert_eq!(refs.len(), 4);
    let mut expected = [0, 3, 0, 0].map(|page: usize| before[page].clone());
    assert_eq!(read(&saved(&editor)), expected);

    assert!(editor.rotate_page(2, 90));
    expected[2].2 = 180;
    let incremental = held_save("a page kept twice", &editor, &WriteOptions::default());
    let incremental = CosDocument::open(incremental).expect("it reopens");
    for out in [saved(&editor), incremental] {
        assert_eq!(read(&out), expected);
        removed_support::none_is_left("a page kept twice", &out);
    }
}

/// A document from elsewhere may name one page at several places. The page at
/// one of them is made a page of its own, reads as it did, and is changed
/// there and nowhere else; and the first place keeps the page there was.
#[test]
fn a_page_at_several_places_is_changed_at_one() {
    let read = |doc: &CosDocument| -> Vec<_> {
        let pages = pages::collect(doc);
        pages.iter().map(|page| reading(doc, page)).collect()
    };
    let doc = nested();
    let before = read(&doc);
    let mut editor = DocumentEditor::new(doc);
    let tree = editor.catalog().expect("a catalog");
    let tree = tree.get_ref(editor.intern(b"Pages")).expect("a page tree");
    let Some(Object::Dict(mut root)) = editor.get(tree) else {
        panic!("the root");
    };
    let kids = editor.intern(b"Kids");
    let mut under = root.get_array(kids).expect("two").to_vec();
    under.extend([under[1].clone(), under[1].clone()]);
    root.insert(kids, Object::Array(under));
    root.insert(editor.intern(b"Count"), Object::Int(6));
    editor.put(tree, Object::Dict(root));
    let options = WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    };
    let doc = Arc::new(CosDocument::open(editor.save(&options)).expect("it opens"));
    let mut expected = [0, 1, 2, 3, 3, 3].map(|page: usize| before[page].clone());
    assert_eq!(read(&doc), expected);

    let mut editor = DocumentEditor::new(doc);
    let pages = editor.page_refs();
    assert_eq!(pages[3..], [pages[3]; 3]);
    assert_eq!(editor.part_page(1), Some(pages[1]), "at one place");
    assert!(editor.part_page(6).is_none(), "at none");
    assert!(!editor.is_dirty());

    let own = editor.part_page(4).expect("the page");
    assert_eq!(
        editor.page_refs()[3..],
        [pages[3], own, pages[3]],
        "one place"
    );
    assert_eq!(editor.part_page(4), Some(own), "once");
    assert_eq!(editor.part_page(3), Some(pages[3]), "the first");
    let last = editor.page_refs()[5];
    assert_eq!(editor.page_refs()[3..5], [pages[3], own]);
    assert!(![pages[3], own].contains(&last));

    assert!(editor.rotate_page(4, 90));
    expected[4].2 = 90;
    assert!(editor.set_crop_box(3, 0.0, 0.0, 50.0, 50.0));
    let edges = [0, 0, 50, 50].map(Object::Int);
    expected[3].1 = Rect::from_array(&edges).expect("a rectangle");
    let incremental = held_save("a page parted", &editor, &WriteOptions::default());
    let incremental = CosDocument::open(incremental).expect("it reopens");
    for out in [saved(&editor), incremental] {
        assert_eq!(read(&out), expected);
    }
}

/// A page brought into a document takes neither the crop nor the turn its page
/// tree's root hands the pages it had, and brings what its own tree handed it.
#[test]
fn a_page_brought_in_is_read_as_it_was() {
    let mut editor = DocumentEditor::new(document(1, "target"));
    let tree = editor.catalog().expect("a catalog");
    let tree = tree.get_ref(editor.intern(b"Pages")).expect("a page tree");
    let Some(Object::Dict(mut root)) = editor.get(tree) else {
        panic!("the root");
    };
    let edges = [5, 5, 45, 45].map(Object::Int);
    root.insert(editor.intern(b"CropBox"), Object::Array(edges.to_vec()));
    root.insert(editor.intern(b"Rotate"), Object::Int(180));
    editor.put(tree, Object::Dict(root));
    let target = Arc::new(saved(&editor));
    assert_eq!(pages::collect(&target)[0].rotation, 180);

    let source = nested();
    let mut editor = DocumentEditor::new(target);
    assert!(editor.insert_page(1, 300.0, 400.0).is_some());
    for page in [0, 3] {
        assert!(editor.import_page(&source, page, page.min(1) + 2).is_some());
    }
    let out = saved(&editor);
    let read = pages::collect(&out);
    assert_eq!(
        read[0].rotation, 180,
        "the document's own page is as it was"
    );
    assert_eq!(read[1].rotation, 0);
    assert_eq!(read[1].crop_box, read[1].media_box);
    for (at, from) in [(2, 0), (3, 3)] {
        let from = &pages::collect(&source)[from];
        assert_eq!(reading(&out, &read[at]), reading(&source, from));
    }
}

/// 7.7.3.4: a turn the tree hands the page is the turn it has, and a further
/// one is from there.
#[test]
fn a_page_is_turned_from_the_turn_it_has() {
    let mut editor = DocumentEditor::new(nested());
    assert!(editor.rotate_page(0, 90));
    assert!(editor.rotate_page(3, 90));
    let read = pages::collect(&saved(&editor));
    let turned: Vec<u16> = read.iter().map(|page| page.rotation).collect();
    assert_eq!(turned, [180, 90, 90, 90]);
}

/// A page's box is that of the page the editor has at the index, as it has it.
#[test]
fn a_page_s_box_is_the_one_the_editor_has_there() {
    let mut editor = DocumentEditor::new(nested());
    let size = |editor: &DocumentEditor, index| {
        editor
            .page_box(index)
            .map(|rect| (rect.width(), rect.height()))
    };
    assert_eq!(size(&editor, 0), Some((200.0, 100.0)), "handed down");
    assert!(editor.insert_page(0, 50.0, 60.0).is_some());
    assert_eq!(size(&editor, 0), Some((50.0, 60.0)));
    assert_eq!(size(&editor, 1), Some((200.0, 100.0)));
    let media = tinker_pdf_cos::PageBoundary::MediaBox;
    assert!(editor.set_page_boundary(1, media, 0.0, 0.0, 70.0, 80.0));
    assert!(editor.move_page(0, 4));
    assert_eq!(size(&editor, 0), Some((70.0, 80.0)));
    assert_eq!(size(&editor, 4), Some((50.0, 60.0)));
    assert_eq!(size(&editor, 5), None);
}

/// 7.7.3.3: `/Contents` may be an array of streams, and the array an object of
/// its own.
#[test]
fn content_named_by_an_indirect_array_stays_where_more_is_appended() {
    let mut editor = DocumentEditor::new(document(1, "listed"));
    let page = editor.page_ref(0).expect("a page");
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("a page");
    };
    let contents = editor.intern(b"Contents");
    let list = editor.allocate();
    let stream = dict.get(contents).cloned().expect("content");
    editor.put(list, Object::Array(vec![stream]));
    dict.insert(contents, Object::Ref(list));
    editor.put(page, Object::Dict(dict));
    let listed = Arc::new(saved(&editor));

    let mut editor = DocumentEditor::new(listed);
    assert!(editor.append_content(0, b"0 0 5 5 re f"));
    let text = text_of(&saved(&editor), 0);
    assert!(text.contains("listed page 0"), "{text}");
    assert!(text.contains("0 0 5 5 re f"), "{text}");
}

/// Flattening draws beside what a page has: the fonts its page tree hands it
/// (7.7.3.4) stay, and so does what an earlier flattening drew.
#[test]
fn flattening_keeps_what_the_page_already_draws_with() {
    let doc = nested();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    for x0 in [20.0, 90.0] {
        let rect = Rect {
            x0,
            y0: 30.0,
            x1: x0 + 50.0,
            y1: 70.0,
        };
        let red = annot::Color {
            r: 1.0,
            g: 0.0,
            b: 0.0,
        };
        let square = annot::square(&doc, rect, red, 2.0);
        assert!(editor.add_annotation(0, square).is_some());
        assert_eq!(editor.flatten_annotations(0), Some(1));
    }
    let out = saved(&editor);
    let page = &pages::collect(&out)[0];
    let resources = page.resources.as_ref().expect("resources");
    let fonts = out.resolve_key(resources, out.intern(b"Font"));
    assert_eq!(fonts.as_dict().map(Dict::len), Some(1));
    let forms = out.resolve_key(resources, out.intern(b"XObject"));
    let forms: Vec<_> = forms.as_dict().expect("forms").iter().collect();
    assert_eq!(forms.len(), 2);
    assert_ne!(forms[0].1, forms[1].1);
    let content = text_of(&out, 0);
    assert!(content.contains("nested page 0"), "{content}");
    assert_eq!(content.matches(" Do").count(), 2, "{content}");
}

/// 7.3.10: a page tree whose `/Kids` and `/Count` are objects of their own is
/// one the strict validator accepts, and every layout this writer has keeps
/// its pages.
#[test]
fn a_tree_whose_kids_are_an_object_of_their_own_keeps_its_pages() {
    let mut editor = DocumentEditor::new(document(3, "apart"));
    let tree = editor.catalog().expect("a catalog");
    let tree = tree.get_ref(editor.intern(b"Pages")).expect("a page tree");
    let Some(Object::Dict(mut root)) = editor.get(tree) else {
        panic!("the root");
    };
    for key in [&b"Kids"[..], b"Count"] {
        let key = editor.intern(key);
        let value = root.get(key).cloned().expect("a page tree's entry");
        let apart = editor.allocate();
        editor.put(apart, value);
        root.insert(key, Object::Ref(apart));
    }
    editor.put(tree, Object::Dict(root));
    let apart = Arc::new(saved(&editor));

    let editor = DocumentEditor::new(Arc::clone(&apart));
    for linearize in [false, true] {
        let options = WriteOptions {
            mode: WriteMode::Rewrite,
            linearize,
            ..WriteOptions::default()
        };
        let out = held_save("a tree of objects apart", &editor, &options);
        let out = CosDocument::open(out).expect("it reopens");
        assert_eq!(pages::count(&out), 3, "linearize: {linearize}");
        for page in 0..3 {
            let text = text_of(&out, page);
            assert!(text.contains(&format!("apart page {page}")), "{text}");
        }
    }
}

/// `objects` as a file of its own, numbered from one, the first the catalog.
fn file(objects: &[&str]) -> Vec<u8> {
    file_with(objects, "/Root 1 0 R")
}

/// `objects` as a file of its own, numbered from one, with `trailer` in its trailer.
fn file_with(objects: &[&str], trailer: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} {trailer} >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    out
}

/// Five pages under two nodes and the root, which give them everything a page
/// inherits: 4 and 5 all four attributes from node 3, 5 with a crop box of its
/// own; 7 its resources from node 6, its media box from node 3 above that and
/// its turn from the root; 8 everything of its own; 9 all but its media box
/// from the root.
const TREE: [&str; 11] = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R 8 0 R 9 0 R] /Count 5 /Rotate 180 \
     /Resources << /Font << /Root 10 0 R >> >> >>",
    "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R 6 0 R] /Count 3 \
     /MediaBox [0 0 200 300] /CropBox [10 20 110 220] /Rotate 90 /Resources 11 0 R >>",
    "<< /Type /Page /Parent 3 0 R >>",
    "<< /Type /Page /Parent 3 0 R /CropBox [50 50 80 80] >>",
    "<< /Type /Pages /Parent 3 0 R /Kids [7 0 R] /Count 1 /CropBox null /Rotate 180 \
     /Resources << /Font << /Inner 10 0 R >> >> >>",
    "<< /Type /Page /Parent 6 0 R >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400] /Rotate 0 /Resources << >> >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 500] >>",
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    "<< /Font << /Shared 10 0 R >> >>",
];

/// [`TREE`] as a file.
fn tree_of_inherited_attributes() -> Vec<u8> {
    file(&TREE)
}

/// [`TREE`] as a file whose nodes and pages have each list of kids, count, box
/// and turn behind a reference, and each corner of a box behind another, as any
/// value may be (7.3.10).
fn tree_stated_by_reference() -> Vec<u8> {
    let mut objects = TREE.map(String::from).to_vec();
    for node in 0..TREE.len() {
        for key in ["/Kids ", "/Count ", "/MediaBox ", "/CropBox ", "/Rotate "] {
            let Some((_, rest)) = TREE[node].split_once(key) else {
                continue;
            };
            let ends = if rest.starts_with('[') { "]" } else { " " };
            let (value, _) = rest.split_once(ends).expect("it ends");
            let value = format!("{value}{}", ends.trim());
            let at = objects.len() + 1;
            let apart = format!("{key}{at} 0 R");
            objects[node] = objects[node].replace(&format!("{key}{value}"), &apart);
            if key.ends_with("Box ") && value.starts_with('[') {
                let corners = [1, 2, 3, 4].map(|corner| format!("{} 0 R", at + corner));
                objects.push(format!("[{}]", corners.join(" ")));
                let numbers = value.trim_matches(['[', ']']).split(' ');
                objects.extend(numbers.map(String::from));
            } else {
                objects.push(value);
            }
        }
    }
    file(&objects.iter().map(String::as_str).collect::<Vec<_>>())
}

/// How page `index` of `doc` reads: its boxes, its turn and the fonts its
/// resources name.
fn reads(doc: &CosDocument, index: usize) -> (Rect, Rect, u16, Vec<String>) {
    let collected = pages::collect(doc);
    let page = &collected[index];
    let resources = page.resources.clone().unwrap_or_default();
    let fonts = doc.resolve_key(&resources, Name::FONT);
    let fonts = fonts.as_dict().cloned().unwrap_or_default();
    let named = fonts
        .iter()
        .filter_map(|(name, _)| doc.name_bytes(*name))
        .map(|name| String::from_utf8_lossy(&name).into_owned())
        .collect();
    (page.media_box, page.crop_box, page.rotation, named)
}

/// 7.7.3.4: a page operation writes the page tree as one node, and a page
/// reads there as it read under the nodes that went, whatever they gave it and
/// wherever what they state stands.
#[test]
fn a_page_keeps_what_the_nodes_above_it_gave_it() {
    type Operation = fn(&mut DocumentEditor, &CosDocument) -> Vec<usize>;
    let operations: [(&str, Operation); 5] = [
        ("a page deleted", |editor, _| {
            assert!(editor.delete_page(3));
            vec![0, 1, 2, 4]
        }),
        ("a page moved", |editor, _| {
            assert!(editor.move_page(0, 4));
            vec![1, 2, 3, 4, 0]
        }),
        ("pages kept", |editor, _| {
            assert!(editor.keep_pages(&[4, 2, 0]));
            vec![4, 2, 0]
        }),
        ("every page imported again", |editor, doc| {
            for page in 0..5 {
                assert!(editor.import_page(doc, page, 5 + page).is_some());
            }
            vec![0, 1, 2, 3, 4, 0, 1, 2, 3, 4]
        }),
        ("the attributes changed first", |editor, _| {
            let node = tinker_pdf_cos::ObjRef::new(3, 0);
            let Some(Object::Dict(mut dict)) = editor.get(node) else {
                panic!("node 3 is a dictionary");
            };
            dict.insert(editor.intern(b"Rotate"), Object::Int(90));
            editor.put(node, Object::Dict(dict));
            assert!(editor.move_page(4, 4));
            vec![0, 1, 2, 3, 4]
        }),
    ];
    let bytes = tree_of_inherited_attributes();
    let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));
    let before: Vec<_> = (0..5).map(|index| reads(&doc, index)).collect();
    assert_eq!(before[0].2, 90, "the premise: node 3's turn");
    assert_eq!(before[0].3, ["Shared"], "and its resources");
    assert_eq!(before[2].0.y1, 300.0, "node 3's box, through node 6");
    assert_eq!(before[2].3, ["Inner"], "the nearer node's resources");
    let apart = Arc::new(CosDocument::open(tree_stated_by_reference()).expect("it opens"));
    assert_eq!(pages::count(&apart), 5);
    for (what, operation) in operations {
        for (doc, mode) in [&doc, &apart]
            .into_iter()
            .flat_map(|doc| [WriteMode::Incremental, WriteMode::Rewrite].map(|mode| (doc, mode)))
        {
            let mut editor = DocumentEditor::new(Arc::clone(doc));
            let order = operation(&mut editor, doc);
            let saved = CosDocument::open(held_save(
                what,
                &editor,
                &WriteOptions {
                    mode,
                    ..WriteOptions::default()
                },
            ))
            .expect("it reopens");
            assert_eq!(pages::count(&saved) as usize, order.len(), "{what}");
            removed_support::none_is_left(what, &saved);
            for (now, was) in order.iter().enumerate() {
                assert_eq!(
                    reads(&saved, now),
                    before[*was],
                    "{what}, {mode:?}: page {was}, now {now}"
                );
            }
            assert!(saved.warnings().is_empty(), "{:?}", saved.warnings());
        }
    }
}

/// A page the nodes above gave nothing is written with its new parent and
/// nothing more, and a tree whose pages stand under its root alone is not
/// walked for a save.
#[test]
fn a_page_under_the_root_alone_is_written_as_it_was() {
    let doc = document(3, "flat");
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    editor.count_work();
    assert!(editor.move_page(2, 0));
    let walks = |editor: &DocumentEditor| editor.work().expect("counting").stats().page_walks;
    let before = walks(&editor);
    let out = saved(&editor);
    assert_eq!(walks(&editor), before, "no walk for a flat tree");
    let first = pages::collect(&out)[0].reference;
    let keys = |doc: &CosDocument, r| -> Vec<Vec<u8>> {
        let object = doc.get(r).expect("it reads");
        let dict = object.as_dict().expect("a page");
        dict.iter()
            .filter_map(|(key, _)| doc.name_bytes(*key))
            .map(|key| key.to_vec())
            .collect()
    };
    assert_eq!(keys(&out, first), keys(&doc, first));

    let nested = Arc::new(CosDocument::open(tree_of_inherited_attributes()).expect("it opens"));
    let mut editor = DocumentEditor::new(nested);
    editor.count_work();
    assert!(editor.move_page(4, 0));
    let before = walks(&editor);
    let _ = saved(&editor);
    assert_eq!(walks(&editor), before + 1, "one walk of the nodes that go");
}

/// A page new to a tree whose root states what a page inherits reads as it
/// was made or as it read in its own document, never as the root turns,
/// crops or dresses its own pages.
#[test]
fn a_page_new_to_the_tree_takes_nothing_from_its_root() {
    let bytes = file(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] /Rotate 5 0 R \
         /CropBox [20 20 40 40] /Resources << /Font << /Root 4 0 R >> >> >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "270",
    ]);
    let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));
    let bare = CosDocument::open(file(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 70] >>",
    ]))
    .expect("it opens");
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(editor.insert_page(1, 30.0, 50.0).is_some());
    assert!(editor.import_page(&bare, 0, 2).is_some());
    let out = saved(&editor);
    assert_eq!(reads(&out, 0), reads(&doc, 0), "the root's own page");
    let whole = |x1: f64, y1: f64| Rect {
        x0: 0.0,
        y0: 0.0,
        x1,
        y1,
    };
    assert_eq!(
        reads(&out, 1),
        (whole(30.0, 50.0), whole(30.0, 50.0), 0, Vec::new()),
        "a blank page, all of it, upright"
    );
    assert_eq!(
        reads(&out, 2),
        (whole(60.0, 70.0), whole(60.0, 70.0), 0, Vec::new()),
        "an imported page, as its own document shows it"
    );
}

/// A turn counts from the rotation a page has, a node above it stating one
/// for a page that does not; and a page's box is the page's in the order as
/// it stands, inherited alike.
#[test]
fn a_turn_and_a_page_box_read_what_a_page_inherits() {
    for bytes in [tree_of_inherited_attributes(), tree_stated_by_reference()] {
        let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        assert!(editor.insert_page(0, 30.0, 50.0).is_some());
        let boxes: Vec<(f64, f64)> = (0..editor.page_count())
            .filter_map(|index| editor.page_box(index))
            .map(|rect| (rect.width(), rect.height()))
            .collect();
        assert_eq!(
            boxes,
            [
                (30.0, 50.0),
                (200.0, 300.0),
                (200.0, 300.0),
                (200.0, 300.0),
                (400.0, 400.0),
                (500.0, 500.0),
            ]
        );
        assert_eq!(editor.page_box(6), None, "past the last page");
        for index in 0..6 {
            assert!(editor.rotate_page(index, 90));
        }
        let out = saved(&editor);
        let turned: Vec<u16> = (0..6).map(|index| reads(&out, index).2).collect();
        assert_eq!(turned, [90, 180, 180, 270, 90, 270]);
    }
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf_cos::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// `editor` saved with `options`, held to the validate-on-save helper as a
/// rewrite of the bytes it was opened over: an encrypted save with the user
/// password it was sealed with.
#[track_caller]
fn held_save(
    label: &str,
    editor: &tinker_pdf_cos::DocumentEditor,
    options: &tinker_pdf_cos::WriteOptions,
) -> Vec<u8> {
    let bytes = editor.save(options);
    let input = editor.document().bytes();
    match &options.encryption {
        Some(encryption) => written_support::rewritten(
            label,
            input,
            written_support::Locked {
                bytes: bytes.clone(),
                key: written_support::Key::Password(&encryption.user_password),
            },
        ),
        None => written_support::rewritten(label, input, &bytes),
    };
    bytes
}
