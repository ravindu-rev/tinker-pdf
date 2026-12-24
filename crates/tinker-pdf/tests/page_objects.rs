//! A page read into the objects it draws, and edited
//! (`docs/design/page-objects.md`): what each reads as, held to what the
//! builder that made the page wrote, and what each edit writes, held to a page
//! built with the edit made.

use tinker_pdf::page_objects::{
    self, Applied, ClipShape, Edit, EditError, FillRule, Inserted, ObjectColor, ObjectCopy,
    ObjectId, ObjectKind, PageObject, PageObjects, ReadError, Reader, TextRun, Tie,
};
use tinker_pdf::write::{self, SaveOptions};
use tinker_pdf::{
    Bitmap, BlendMode, CieSpace, DeviceSpace, Document, DocumentBuilder, DocumentEditor, ExtGState,
    FontKind, FormXObject, Function, Glyph, ImageData, ImagePath, LayerUsage, LineCap, MaskKind,
    ObjRef, Object, Quad, RenderOptions, Shading, StateMask, Stats, TilingPattern, TilingType,
    TransparencyGroup, WriteMode, WriteOptions,
};
use tinker_pdf_content::interpret::skip_inline_image;
use tinker_pdf_content::{Token, Tokenizer, MAX_FORM_DEPTH};
use tinker_pdf_cos::{Dict, Resolve, StreamData};

mod content_grammar_support;
mod guard_support;
mod render_support;
use render_support::{curvy_font, same_picture};
mod written_support;
use written_support::{authored, Handed};

/// A document with everything the pages here draw registered, and its embedded
/// faces kept whole: `/F0`, a simple font; `/C0`, a composite one; `/Im0`, a
/// four-pixel image; `/Sh0`, an axial shading; `/Fm0`, a form of a rectangle
/// and a word at its own scale; `/GS0`, half alpha multiplied; and `/Spot`, a
/// Separation.
fn builder() -> DocumentBuilder {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()));
    assert!(builder.add_cid_font(b"C0", b"CurvyCid", &curvy_font()));
    let samples: [u8; 12] = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0];
    assert!(builder.add_image(
        b"Im0",
        &ImageData::Rgb8 {
            width: 2,
            height: 2,
            data: &samples,
        }
    ));
    assert!(builder.add_shading(
        b"Sh0",
        &Shading::Axial {
            color_space: DeviceSpace::Rgb,
            coords: [200.0, 200.0, 260.0, 260.0],
            function: Function::Exponential {
                domain: [0.0, 1.0],
                c0: vec![1.0, 0.0, 0.0],
                c1: vec![0.0, 0.0, 1.0],
                n: 1.0,
            },
            extend: (true, true),
        }
    ));
    assert!(builder.add_form(
        b"Fm0",
        &FormXObject {
            bbox: [0.0, 0.0, 60.0, 40.0],
            matrix: Some([2.0, 0.0, 0.0, 2.0, 150.0, 20.0]),
            group: None,
            content: b"0 0.5 0 rg 5 5 20 10 re f BT /F0 8 Tf 5 25 Td (in form) Tj ET",
        }
    ));
    assert!(builder.add_ext_gstate(
        b"GS0",
        &ExtGState {
            fill_alpha: Some(0.5),
            blend_mode: Some(BlendMode::Multiply),
            ..ExtGState::default()
        }
    ));
    assert!(builder.add_separation_color_space(
        b"Spot",
        b"Reflex Blue",
        DeviceSpace::Rgb,
        &Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0, 1.0, 1.0],
            c1: vec![0.0, 0.0, 0.5],
            n: 1.0,
        },
    ));
    builder
}

/// The page every kind of object is drawn on, in the order of [`KINDS`].
fn each_kind() -> Vec<u8> {
    let mut builder = builder();
    builder.add_page(300.0, 300.0, |page| {
        page.fill_rect(10.0, 10.0, 40.0, 20.0, 0.25);
        page.raw(b"q 0 0 1 RG 3 w 1 J [6 2] 1 d 20 60 m 80 60 l S Q");
        page.text(b"F0", 14.0, 30.0, 200.0, "Hand made");
        page.image(b"Im0", 100.0, 100.0, 50.0, 40.0);
        page.raw(b"q 200 200 60 60 re W n");
        assert!(page.shading(b"Sh0"));
        page.raw(b"Q");
        assert!(page.form(b"Fm0"));
        page.raw(
            b"q 20 0 0 30 5 250 cm BI /W 2 /H 1 /BPC 8 /CS /G ID Q\x00 EI Q % the last of them",
        );
    });
    builder.finish()
}

/// What the objects of [`each_kind`] are, in order.
const KINDS: [&str; 7] = [
    "path",
    "path",
    "text",
    "image",
    "shading",
    "form",
    "inline image",
];

fn kind(object: &PageObject) -> &'static str {
    match &object.kind {
        ObjectKind::Path { .. } => "path",
        ObjectKind::Text(_) => "text",
        ObjectKind::Image { .. } => "image",
        ObjectKind::InlineImage => "inline image",
        ObjectKind::Shading { .. } => "shading",
        ObjectKind::Form { .. } => "form",
        other => panic!("a kind this suite does not know: {other:?}"),
    }
}

fn open(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("it opens")
}

/// Page `index` of `bytes`, read by an editor the read leaves as it was.
fn objects(bytes: &[u8], index: u32) -> PageObjects {
    let editor = open(bytes).editor();
    let page = page_objects::read(&editor, index).expect("the page reads");
    assert!(!editor.is_dirty(), "a read changes nothing");
    page
}

fn run(object: &PageObject) -> &TextRun {
    match &object.kind {
        ObjectKind::Text(run) => run,
        other => panic!("not a run: {other:?}"),
    }
}

fn children(object: &PageObject) -> &[PageObject] {
    match &object.kind {
        ObjectKind::Form { children, .. } => children,
        other => panic!("not a form: {other:?}"),
    }
}

/// The first page of `bytes` with its content cut before every operator, so
/// that each operator begins a stream of its own and its operands end the one
/// before: 7.7.3.3 lets `/Contents` part anywhere between two tokens.
fn split_at_every_operator(bytes: &[u8]) -> Vec<u8> {
    let mut editor = open(bytes).editor();
    let page = editor.page_ref(0).expect("the page");
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("a page is a dictionary");
    };
    let contents = editor.intern(b"Contents");
    let whole = dict.get_ref(contents).expect("one stream");
    let content = editor.stream_bytes(whole).expect("it decodes");

    let mut cuts = vec![0];
    let mut tokens = Tokenizer::new(&content);
    while let Some(token) = tokens.next_token() {
        let Token::Operator(operator) = token else {
            continue;
        };
        cuts.push(tokens.position() - operator.len());
        if operator == b"BI" {
            let image = skip_inline_image(tokens.rest());
            tokens.seek(tokens.position() + image);
        }
    }
    cuts.push(content.len());
    let parts: Vec<Object> = cuts
        .windows(2)
        .map(|cut| {
            let part = editor.allocate();
            editor.put_stream(
                part,
                StreamData {
                    dict: tinker_pdf::Dict::new(),
                    data: content[cut[0]..cut[1]].to_vec(),
                },
            );
            Object::Ref(part)
        })
        .collect();
    assert!(parts.len() > 20);
    dict.insert(contents, Object::Array(parts));
    editor.put(page, Object::Dict(dict));
    editor.delete(whole);
    editor.save(&WriteOptions::default())
}

/// **A page built with one object of each kind reads back as those objects**
/// (ED-01.8): seven, in the order drawn, each with the colour, the matrix, the
/// line, the font, the size and the text the builder wrote; the same seven with
/// the content cut between every operator and its operands; and the editor they
/// were read through unchanged.
#[test]
fn a_built_page_reads_as_what_the_builder_drew() {
    let bytes = each_kind();
    authored("a page of every kind", &bytes);
    let page = objects(&bytes, 0);
    let kinds: Vec<&str> = page.objects().iter().map(kind).collect();
    assert_eq!(kinds, KINDS);
    // The form's two are counted with them.
    assert_eq!((page.drawn(), page.kept()), (9, 9));
    let [filled, dashed, words, image, shading, form, inline] = page.objects() else {
        unreachable!("seven, by their kinds");
    };

    const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    assert_eq!(filled.fill.color, ObjectColor::Gray(0.25));
    assert_eq!(filled.matrix, IDENTITY);
    assert_eq!(filled.bbox, Some((10.0, 10.0, 50.0, 30.0)));
    let ObjectKind::Path {
        segments,
        fill,
        stroke,
        clip,
    } = &filled.kind
    else {
        unreachable!("a path, by its kind");
    };
    assert_eq!(segments.len(), 5);
    assert_eq!(
        (*fill, *stroke, *clip),
        (Some(FillRule::NonZero), false, None)
    );

    assert!(matches!(
        dashed.kind,
        ObjectKind::Path {
            fill: None,
            stroke: true,
            ..
        }
    ));
    assert_eq!(dashed.stroke.color, ObjectColor::Rgb([0.0, 0.0, 1.0]));
    assert_eq!(dashed.stroke.light, [0, 0, 255]);
    assert_eq!(dashed.line.width, 3.0);
    assert_eq!(dashed.line.cap, LineCap::Round);
    assert_eq!(dashed.line.dashes, [6.0, 2.0]);
    assert_eq!(dashed.line.dash_phase, 1.0);
    assert_eq!(dashed.bbox, Some((18.5, 58.5, 81.5, 61.5)));

    let shown = run(words);
    assert_eq!(shown.text, "Hand made");
    assert_eq!(shown.size, 14.0);
    assert_eq!(shown.font.name.as_deref(), Some(&b"F0"[..]));
    assert_eq!(shown.font.base_font.as_deref(), Some("Curvy"));
    assert_eq!(shown.font.kind, Some(FontKind::TrueType));
    assert!(shown.font.reference.is_some());
    assert_eq!(shown.text_matrix, [1.0, 0.0, 0.0, 1.0, 30.0, 200.0]);
    assert_eq!(shown.glyphs.len(), 9);
    assert_eq!(shown.glyphs[0].quad.ll, (30.0, 200.0 - 0.2 * 14.0));

    assert_eq!(image.matrix, [50.0, 0.0, 0.0, 40.0, 100.0, 100.0]);
    assert_eq!(image.bbox, Some((100.0, 100.0, 150.0, 140.0)));
    let ObjectKind::Image { name, reference } = &image.kind else {
        unreachable!("an image, by its kind");
    };
    assert_eq!(name, b"Im0");
    assert!(reference.is_some());

    let ObjectKind::Shading { name } = &shading.kind else {
        unreachable!("a shading, by its kind");
    };
    assert_eq!(name, b"Sh0");
    // It paints what clips it.
    assert_eq!(shading.bbox, None);
    assert_eq!(shading.visible, Some((200.0, 200.0, 260.0, 260.0)));
    let clip = &page.clips()[shading.clip.expect("a clip")];
    assert!(matches!(
        clip.shape,
        ClipShape::Path {
            rule: FillRule::NonZero,
            form_box: false,
            ..
        }
    ));

    // The form's children are in its own space, and placed by its matrix.
    let [rectangle, word] = children(form) else {
        panic!("a rectangle and a word");
    };
    assert_eq!(form.matrix, IDENTITY);
    let placed = [2.0, 0.0, 0.0, 2.0, 150.0, 20.0];
    assert_eq!((rectangle.matrix, rectangle.placement), (IDENTITY, placed));
    assert_eq!(rectangle.fill.color, ObjectColor::Rgb([0.0, 0.5, 0.0]));
    assert_eq!(rectangle.bbox, Some((160.0, 30.0, 200.0, 50.0)));
    assert_eq!((run(word).text.as_str(), run(word).size), ("in form", 8.0));
    let boxed = &page.clips()[rectangle.clip.expect("the form's box")];
    assert!(matches!(
        boxed.shape,
        ClipShape::Path { form_box: true, .. }
    ));
    assert_eq!(boxed.visible, Some((150.0, 20.0, 270.0, 100.0)));

    assert_eq!(inline.matrix, [20.0, 0.0, 0.0, 30.0, 5.0, 250.0]);

    // Named by their places, forms opened.
    let names: Vec<String> = page.walk().iter().map(|(id, _)| id.to_string()).collect();
    assert_eq!(names, ["0", "1", "2", "3", "4", "5", "5/0", "5/1", "6"]);
    let inside = ObjectId::from(5).child(1);
    assert_eq!(page.object(&inside), Some(word));
    assert_eq!(page.object(&ObjectId::from(7)), None);
    assert_eq!(page.object(&ObjectId::from(3).child(0)), None);

    let cut = split_at_every_operator(&bytes);
    authored("the same page in as many streams as operators", &cut);
    let same = objects(&cut, 0);
    assert_eq!(same.objects(), page.objects());
    assert_eq!(same.clips(), page.clips());
}

/// Every image [`Page::images`](tinker_pdf::Page::images) lists the page's
/// content placing is an object here with the same matrix, and no other image
/// is: one drawn twice, one inside a form drawn twice, and an inline one.
#[test]
fn image_objects_are_the_placements_the_listing_gives() {
    let mut builder = builder();
    assert!(builder.add_form(
        b"Fm1",
        &FormXObject {
            bbox: [0.0, 0.0, 100.0, 100.0],
            matrix: Some([0.5, 0.25, -0.25, 0.5, 40.0, 30.0]),
            group: None,
            content: b"q 30 0 0 20 5 5 cm /Im0 Do Q",
        }
    ));
    builder.add_page(300.0, 300.0, |page| {
        page.image(b"Im0", 100.0, 100.0, 50.0, 40.0);
        page.raw(b"q 0.7 0.1 -0.1 0.7 0 0 cm");
        page.image(b"Im0", 10.0, 20.0, 30.0, 40.0);
        assert!(page.form(b"Fm1"));
        page.raw(b"Q");
        assert!(page.form(b"Fm1"));
        page.raw(b"q 20 0 0 30 5 250 cm BI /W 1 /H 1 /BPC 8 /CS /G ID x EI Q");
    });
    let bytes = builder.finish();
    let document = open(&bytes);
    let mut listed: Vec<[f64; 6]> = Vec::new();
    for image in document.page(0).expect("the page").images() {
        for (placement, path) in image.placements.iter().zip(&image.paths) {
            assert!(matches!(path, ImagePath::Content));
            listed.push(*placement);
        }
    }
    let page = objects(&bytes, 0);
    let mut drawn: Vec<[f64; 6]> = page
        .walk()
        .iter()
        .filter(|(_, object)| {
            matches!(
                object.kind,
                ObjectKind::Image { .. } | ObjectKind::InlineImage
            )
        })
        .map(|(_, object)| object.placement)
        .collect();
    assert_eq!(drawn.len(), 5);
    let order = |a: &[f64; 6], b: &[f64; 6]| a.partial_cmp(b).expect("finite");
    listed.sort_by(order);
    drawn.sort_by(order);
    assert_eq!(drawn, listed);
}

/// A colour reads as it was written, whatever set it: an operator of a device
/// space, a space the resources name, a pattern in one, and one inherited by a
/// form from what drew it.
#[test]
fn a_colour_reads_as_it_was_written() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_separation_color_space(
        b"Spot",
        b"Reflex Blue",
        DeviceSpace::Rgb,
        &Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0, 1.0, 1.0],
            c1: vec![0.0, 0.0, 0.5],
            n: 1.0,
        },
    ));
    assert!(builder.add_form(
        b"Fm0",
        &FormXObject {
            bbox: [0.0, 0.0, 50.0, 50.0],
            matrix: None,
            group: None,
            content: b"0 0 9 9 re f 0 0 5 5 re S",
        }
    ));
    builder.add_page(200.0, 200.0, |page| {
        page.raw(b"0 0 9 9 re f");
        page.raw(b"0.1 0.2 0.3 0.4 k 0 0 9 9 re f");
        page.raw(b"/Spot cs 0.75 scn 0 0 9 9 re f");
        assert!(page.form(b"Fm0"));
        page.raw(b"/DeviceRGB cs 0.5 0.25 0.125 sc 0 0 9 9 re f");
    });
    let page = objects(&builder.finish(), 0);
    let spot = ObjectColor::In {
        space: b"Spot".to_vec(),
        components: vec![0.75],
        pattern: None,
    };
    let [initial, cmyk, named, form, device] = page.objects() else {
        panic!("four rectangles and a form");
    };
    assert_eq!(initial.fill.color, ObjectColor::Gray(0.0));
    assert_eq!(cmyk.fill.color, ObjectColor::Cmyk([0.1, 0.2, 0.3, 0.4]));
    assert_eq!(cmyk.fill.ink, Some([26, 51, 77, 102]));
    assert_eq!(named.fill.color, spot);
    assert_eq!(named.fill.light, [64, 64, 159]);
    let [filled, stroked] = children(form) else {
        panic!("two rectangles");
    };
    assert_eq!(filled.fill.color, spot, "as it was at the `Do`");
    assert_eq!(stroked.stroke.color, ObjectColor::Gray(0.0));
    assert_eq!(
        device.fill.color,
        ObjectColor::In {
            space: b"DeviceRGB".to_vec(),
            components: vec![0.5, 0.25, 0.125],
            pattern: None,
        }
    );
}

/// A run shown in a composite font reads its text through the font's own
/// mapping, a code a glyph; and one with no font the resources hold reads as a
/// run with no glyph, which is what a render draws of it.
#[test]
fn a_run_reads_through_its_font() {
    let mut builder = builder();
    builder.add_page(200.0, 200.0, |page| {
        let glyphs = [
            Glyph { id: 3, text: "o" },
            Glyph { id: 4, text: "n" },
            Glyph { id: 5, text: "e" },
        ];
        assert!(page.glyphs(b"C0", 12.0, 20.0, 30.0, &glyphs));
        page.raw(b"BT /Gone 12 Tf (lost) Tj ET");
    });
    let page = objects(&builder.finish(), 0);
    let [one, lost] = page.objects() else {
        panic!("two runs");
    };
    let one = run(one);
    assert_eq!(one.text, "one");
    assert_eq!(one.font.kind, Some(FontKind::Type0));
    let codes: Vec<u32> = one.glyphs.iter().map(|glyph| glyph.code).collect();
    assert_eq!(codes, [3, 4, 5]);
    let lost = run(lost);
    assert_eq!((lost.text.as_str(), lost.glyphs.len()), ("", 0));
    assert_eq!(lost.font.name.as_deref(), Some(&b"Gone"[..]));
    assert_eq!((lost.font.reference, lost.font.kind), (None, None));
}

/// The layer that hides a sequence hides what stands in it, a form's children
/// among them, and each object says which; and a sequence carries its
/// identifier.
#[test]
fn what_hides_an_object_is_named() {
    let mut builder = builder();
    let shown = builder.add_layer("Shown", true).expect("a layer");
    let hidden = builder.add_layer("Hidden", false).expect("a layer");
    builder.add_page(300.0, 300.0, |page| {
        page.tagged(b"P", |page| page.fill_rect(0.0, 0.0, 9.0, 9.0, 0.5));
        assert!(page.optional(shown, |page| page.fill_rect(0.0, 0.0, 9.0, 9.0, 0.5)));
        assert!(page.optional(hidden, |page| {
            page.fill_rect(0.0, 0.0, 9.0, 9.0, 0.5);
            assert!(page.form(b"Fm0"));
        }));
        page.fill_rect(0.0, 0.0, 9.0, 9.0, 0.5);
    });
    let page = objects(&builder.finish(), 0);
    let hides: Vec<(String, Option<&str>)> = page
        .walk()
        .iter()
        .map(|(id, object)| (id.to_string(), object.hidden_by.as_deref()))
        .collect();
    let hides: Vec<(&str, Option<&str>)> =
        hides.iter().map(|(id, by)| (id.as_str(), *by)).collect();
    assert_eq!(
        hides,
        [
            ("0", None),
            ("1", None),
            ("2", Some("Hidden")),
            ("3", Some("Hidden")),
            ("3/0", Some("Hidden")),
            ("3/1", Some("Hidden")),
            ("4", None),
        ]
    );
    let scope = |place: usize| page.objects()[place].scope.map(|at| &page.scopes()[at]);
    let tagged = scope(0).expect("a sequence");
    assert_eq!(tagged.tag, b"P");
    assert_eq!(tagged.props.as_ref().and_then(|p| p.mcid), Some(0));
    assert_eq!(scope(2).expect("a layer").tag, b"OC");
    assert!(scope(4).is_none());
}

/// A page reads as its editor has it: what an edit before the read drew is
/// among its objects, a page the editor moved reads under its new index, and
/// one the document does not have is refused by how many it has.
#[test]
fn a_page_reads_as_its_editor_has_it() {
    let mut builder = builder();
    builder.add_page(300.0, 300.0, |page| page.fill_rect(0.0, 0.0, 9.0, 9.0, 0.5));
    builder.add_page(300.0, 300.0, |page| {
        page.text(b"F0", 9.0, 5.0, 5.0, "Second")
    });
    let mut editor = open(&builder.finish()).editor();
    let before = Reader::new(&editor).expect("a reader");
    assert!(editor.append_content(0, b"q 1 0 0 rg 5 5 20 20 re f Q"));
    assert!(editor.move_page(1, 0));

    let after = Reader::new(&editor).expect("a reader");
    assert_eq!(after.page_count(), 2);
    let first = after.page(0).expect("the page moved first");
    assert_eq!(run(&first.objects()[0]).text, "Second");
    let second = after.page(1).expect("the page moved second");
    assert_eq!(second.index(), 1);
    let kinds: Vec<&str> = second.objects().iter().map(kind).collect();
    assert_eq!(kinds, ["path", "path"]);
    assert_eq!(
        second.objects()[1].fill.color,
        ObjectColor::Rgb([1.0, 0.0, 0.0])
    );
    // A reader is the editor as it was when it was taken.
    assert_eq!(before.page(0).expect("the page").objects().len(), 1);

    let refused = after.page(2).expect_err("there is no third page");
    assert_eq!(refused, ReadError::NoSuchPage { page: 2, pages: 2 });
    assert_eq!(
        refused.to_string(),
        "there is no page 2: the document has 2"
    );
    assert!(page_objects::read(&editor, 7).is_err());
}

/// A page's inherited resources resolve its names, as they do in a render, and
/// one with no content draws nothing.
#[test]
fn a_page_reads_with_the_resources_it_inherits() {
    let content = "BT /F1 12 Tf 10 10 Td (inherited) Tj ET";
    let pdf = format!(
        "%PDF-1.7\n\
         1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 6 0 R] /MediaBox [0 0 99 99] \
         /Resources << /Font << /F1 4 0 R >> >> >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>\nendobj\n\
         4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
         5 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
         6 0 obj\n<< /Type /Page /Parent 2 0 R >>\nendobj\n\
         7 0 obj\n[5 0 R]\nendobj\n\
         trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    );
    let page = objects(pdf.as_bytes(), 0);
    let [shown] = page.objects() else {
        panic!("one run");
    };
    assert_eq!(run(shown).text, "inherited");
    assert_eq!(run(shown).font.base_font.as_deref(), Some("Helvetica"));
    let empty = objects(pdf.as_bytes(), 1);
    assert!(empty.objects().is_empty());
    assert_eq!((empty.drawn(), empty.kept()), (0, 0));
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
    paths
        .into_iter()
        .filter_map(|path| {
            let document = Document::open(std::fs::read(&path).expect("it reads")).ok()?;
            let locked = document.is_encrypted() && document.authenticate("").is_err();
            let a_pdf = document.archive().is_none();
            (a_pdf && !locked).then(|| (path.display().to_string(), document))
        })
        .collect()
}

/// **An edit list that asks for nothing writes nothing** (ED-01.9): over every
/// page of every document committed here that opens, whatever its content
/// holds, and over pages with comments, inline images and content in parts, the
/// editor is as untouched as it was.
#[test]
fn a_no_op_edit_writes_nothing() {
    let mut documents = committed_documents();
    let read = documents.len();
    assert!(read >= 12, "{read} documents");
    let kinds = each_kind();
    documents.push(("every kind".to_string(), open(&kinds)));
    let cut = split_at_every_operator(&kinds);
    documents.push(("every kind, in parts".to_string(), open(&cut)));
    let mut drawn = 0;
    for (label, document) in documents {
        let mut editor = document.editor();
        let reader = Reader::new(&editor).expect("a reader");
        for index in 0..reader.page_count() {
            let page = reader.page(index).expect("the page reads");
            drawn += page.drawn();
            let applied = page_objects::apply(&mut editor, &page, &[]);
            assert_eq!(applied, Ok(Applied::default()), "{label}, page {index}");
        }
        assert!(!editor.is_dirty(), "{label}");
    }
    assert!(drawn > 40, "{drawn} objects");
}

/// The harness every edited stream here is held to refuses what 8.2 does: one
/// line of each thing a careless edit could write, and none of what the
/// builder does.
#[test]
fn the_grammar_harness_rejects_what_8_2_forbids() {
    for (content, wrong) in [
        ("BT q (a) Tj Q ET", "q at 3: does not stand inside Text"),
        ("BT BT (a) Tj ET ET", "BT at 3: does not stand inside Text"),
        ("0 0 1 1 re f Q", "Q at 13: has no q"),
        ("q 0 0 1 1 re f", "the end: 1 q have no Q"),
        (
            "BT 1 0 0 1 3 3 cm ET",
            "cm at 15: does not stand inside Text",
        ),
        ("0 0 1 1 re 1 g f", "g at 13: does not stand inside Path"),
        (
            "0 0 1 1 re W 1 1 l f",
            "l at 17: does not stand inside ClippingPath",
        ),
        ("1 1 l S", "l at 4: does not stand inside Page"),
        ("(a) Tj", "Tj at 4: does not stand inside Page"),
        ("0 0 1 1 re", "the end: inside Path"),
        ("BT /P BMC (a) Tj ET EMC", "ET at 17: ends no text object"),
        (
            "/P BMC BT EMC (a) Tj ET",
            "EMC at 10: ends no marked content",
        ),
        ("/P BMC", "the end: [Marked] are open"),
        ("0 0 1 re f", "re at 6: takes `nnnn` and is given `nnn`"),
        ("(a) 1 0 0 rg", "rg at 10: takes `nnn` and is given `snnn`"),
        ("1 2 3", "the end: 3 operands are left over"),
        ("1 x", "x at 2: is no operator of Annex A"),
        ("BI /W 1 ID x", "BI at 0: the image has no EI"),
    ] {
        let found = content_grammar_support::violations(content.as_bytes());
        assert!(
            found.iter().any(|said| said.starts_with(wrong)),
            "{content}: {found:?}"
        );
    }
    let admitted: &[u8] = b"q 2 0 0 2 1 1 cm /P <</MCID 0 /X true>> BDC BT /F1 9 Tf \
        [(a) -9 (b)] TJ 1 2 (c) \" 0.5 g T* EMC ET Q";
    let found = content_grammar_support::violations(admitted);
    assert_eq!(found.len(), 2, "marked content opened outside: {found:?}");
    let admitted: &[u8] = b"/P <</MCID 0 /X true>> BDC q 2 0 0 2 1 1 cm BT /F1 9 Tf \
        [(a) -9 (b)] TJ 1 2 (c) \" 0.5 g T* ET Q EMC % the end\n\
        0 0 m 1 1 l 2 2 3 3 v h W* B* /Cs1 cs 1 2 /P1 scn BI /W 1 ID xx EI /Im Do";
    assert!(content_grammar_support::violations(admitted).is_empty());

    let kinds = each_kind();
    content_grammar_support::holds("every kind", &open(&kinds), 0);
    let cut = split_at_every_operator(&kinds);
    content_grammar_support::holds("every kind, in parts", &open(&cut), 0);
}

/// A page's content, its streams joined.
fn content(document: &Document, index: u32) -> Vec<u8> {
    let page = tinker_pdf_cos::pages::at(document.cos(), index).expect("the page");
    tinker_pdf_cos::pages::content_bytes(document.cos(), &page)
}

/// Page 0 of `bytes`, a document this engine built, with `edits` made to it:
/// saved whole and as an update, each held by the strict validator and to 8.2's
/// grammar, and both drawing one picture. Hands back the one saved whole.
#[track_caller]
fn edited(label: &str, bytes: &[u8], edits: &[Edit]) -> Document {
    let mut editor = open(bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let applied = page_objects::apply(&mut editor, &page, edits)
        .unwrap_or_else(|refused| panic!("{label}: {refused}"));
    assert!(!applied.written.is_empty(), "{label}: something is written");
    let written = |mode| {
        let options = WriteOptions {
            mode,
            ..WriteOptions::default()
        };
        let saved = editor.save(&options);
        let document = authored(label, Handed::from(saved).with_copies(editor.copies()));
        content_grammar_support::holds(label, &document, 0);
        document
    };
    let update = written(WriteMode::Incremental);
    let whole = written(WriteMode::Rewrite);
    assert_eq!(content(&update, 0), content(&whole, 0), "{label}");
    whole
}

/// Page `index` of `document` drawn at one pixel a point and at a scale that
/// puts no edge on a pixel's.
fn pictures(document: &Document, index: u32) -> [Bitmap; 2] {
    [1.0, 1.37].map(|scale| {
        let page = document.page(index).expect("the page");
        page.render(&RenderOptions {
            scale,
            ..RenderOptions::default()
        })
    })
}

/// Asserts page 0 of `document` draws what page 0 of `built` does, to the byte,
/// and that there is something to see.
#[track_caller]
fn draws_as(label: &str, document: &Document, built: &[u8]) {
    let built = open(built);
    for (was, is) in pictures(&built, 0).into_iter().zip(pictures(document, 0)) {
        assert!(render_support::ink(&was) > 0, "{label}: a blank page");
        same_picture(was, is, label);
    }
}

/// Every character page 0 of `document` shows, with where it is, in reading
/// order.
fn characters(document: &Document) -> Vec<(String, (f64, f64))> {
    let text = document.page(0).expect("the page").text();
    text.lines()
        .into_iter()
        .flat_map(|line| &line.chars)
        .map(|c| (c.text.clone(), c.origin))
        .collect()
}

/// The content `edited` holds is `original`'s with the bytes from `from` to
/// `to` of it replaced: every operator before and after them kept.
#[track_caller]
fn keeps_the_rest(label: &str, original: &[u8], edited: &[u8], from: &str, to: &str) {
    let find = |needle: &str| {
        original
            .windows(needle.len())
            .position(|window| window == needle.as_bytes())
            .unwrap_or_else(|| panic!("{label}: the content writes {needle:?}"))
    };
    let (before, after) = (&original[..find(from)], &original[find(to)..]);
    let text = String::from_utf8_lossy(edited);
    assert!(edited.starts_with(before), "{label}: before it, {text}");
    assert!(edited.ends_with(after), "{label}: after it, {text}");
}

/// One thing a page draws, as the operators of a page of its own.
type Draw = (&'static str, &'static str);

/// Things of every kind to draw between two others, each where a page builds it
/// alone. Every one of them but the last two is one object.
const EACH: [Draw; 9] = [
    ("a filled path", "0 0.5 0 rg 100 60 60 40 re f"),
    (
        "a stroked path",
        "0.5 0 0 RG 5 w 110 60 m 160 120 l 180 70 l s",
    ),
    (
        "a filled and stroked path",
        "0 1 1 rg 0 0 1 RG 4 w [6 3] 0 d 100 60 60 40 re B*",
    ),
    ("a run", "BT /F0 20 Tf 100 60 Td (Drawn) Tj ET"),
    ("an image", "q 60 0 0 40 100 60 cm /Im0 Do Q"),
    ("a shading", "q 200 200 60 60 re W n /Sh0 sh Q"),
    ("a form", "/Fm0 Do"),
    (
        "an inline image",
        "q 60 0 0 40 100 60 cm BI /W 2 /H 1 /BPC 8 /CS /G ID a~ EI Q",
    ),
    (
        "a run of a composite font",
        "BT /C0 20 Tf 100 60 Td <000300040005> Tj ET",
    ),
];

const BEFORE: &str = "1 0 0 rg 20 20 100 60 re f BT /F0 16 Tf 20 150 Td (Before) Tj ET";
const AFTER: &str = "0 0 1 rg 150 90 100 60 re f BT /F0 16 Tf 20 250 Td (After) Tj ET";

/// A 300-point page drawing `parts`, one after another.
fn page_of(parts: &[&str]) -> Vec<u8> {
    let mut builder = builder();
    builder.add_page(300.0, 300.0, |page| {
        for part in parts {
            page.raw(part.as_bytes());
        }
    });
    builder.finish()
}

/// **A page with an object removed draws as the page built without it**
/// (ED-01.10), whatever kind of object it is, drawn over one thing and under
/// another: the same picture to the byte, every other operator's bytes kept, and
/// the text of what is left where it was.
#[test]
fn removing_an_object_renders_as_the_page_built_without_it() {
    for (label, drawn) in EACH {
        let bytes = page_of(&[BEFORE, drawn, AFTER]);
        // Its place on the page: after a rectangle and a run.
        let page = objects(&bytes, 0);
        assert_eq!(page.objects().len(), 5, "{label}");
        let removed = edited(label, &bytes, &[Edit::Remove { object: 2.into() }]);
        let without = page_of(&[BEFORE, AFTER]);
        draws_as(label, &removed, &without);
        assert_ne!(
            pictures(&removed, 0)[0].data,
            pictures(&open(&bytes), 0)[0].data,
            "{label}: it was to be seen"
        );
        assert_eq!(characters(&removed), characters(&open(&without)), "{label}");
        let (was, is) = (content(&open(&bytes), 0), content(&removed, 0));
        keeps_the_rest(label, &was, &is, drawn, AFTER);
        assert_eq!(objects(&page_of(&[BEFORE, AFTER]), 0).objects().len(), 4);
    }
}

/// A run taken out of a text object leaves the ones after it where they were:
/// by a displacement of its advance, after what a `'` and a `"` do besides
/// showing, and by nothing where nothing shows from where it stood.
#[test]
fn a_run_removed_leaves_the_others_where_they_were() {
    let around = |run: &str| {
        format!("BT /F0 14 Tf 0.5 Tc 1 Tw 90 Tz 17 TL 20 200 Td (one ) Tj {run} (three ) Tj T* (four) Tj ET")
    };
    for (label, run, left, first) in [
        ("Tj", "(two ) Tj", "] TJ", "one "),
        ("TJ", "[-250 (tw) 120 (o ) 40] TJ", "] TJ", "one "),
        ("'", "(two ) '", "T*\n[", "one "),
        ("\"", "3 0.25 (two ) \"", "3 Tw\n0.25 Tc\nT*\n[", "one "),
    ] {
        let bytes = page_of(&[&around(run)]);
        let page = objects(&bytes, 0);
        let two = page
            .objects()
            .iter()
            .position(|object| run_text(object) == Some("two "))
            .expect("the run");
        let removed = edited(label, &bytes, &[Edit::Remove { object: two.into() }]);
        let was = characters(&open(&bytes));
        let is = characters(&removed);
        let kept: Vec<_> = was
            .iter()
            .filter(|(_, at)| !page.objects()[two].bbox.is_some_and(|b| inside(b, *at)))
            .cloned()
            .collect();
        assert_eq!(is, kept, "{label}: to the bit");
        assert_eq!(
            is.first().map(|(c, _)| c.as_str()),
            first.get(..1),
            "{label}"
        );
        let text = String::from_utf8(content(&removed, 0)).expect("ASCII");
        assert!(text.contains(left), "{label}: {text}");
        assert!(!text.contains("tw"), "{label}: {text}");
    }

    // The last to show from the pen leaves it where it stood.
    for (label, tail) in [
        ("the last", "ET"),
        ("before a Td", "0 -20 Td (three) Tj ET"),
    ] {
        let bytes = page_of(&[&format!(
            "BT /F0 14 Tf 20 200 Td (one ) Tj (two ) Tj {tail}"
        )]);
        let removed = edited(label, &bytes, &[Edit::Remove { object: 1.into() }]);
        let text = String::from_utf8(content(&removed, 0)).expect("ASCII");
        assert!(!text.contains("TJ"), "{label}: {text}");
        let without = page_of(&[&format!("BT /F0 14 Tf 20 200 Td (one ) Tj {tail}")]);
        assert_eq!(characters(&removed), characters(&open(&without)), "{label}");
        draws_as(label, &removed, &without);
    }

    // Two next to each other, and the first of all.
    let bytes = page_of(&[&around("(two ) Tj")]);
    let remove = |object: usize| Edit::Remove {
        object: object.into(),
    };
    let removed = edited("two of four", &bytes, &[remove(0), remove(1)]);
    let was = characters(&open(&bytes));
    assert_eq!(characters(&removed), was[8..], "to the bit");
}

fn run_text(object: &PageObject) -> Option<&str> {
    match &object.kind {
        ObjectKind::Text(run) => Some(&run.text),
        _ => None,
    }
}

fn inside((x0, y0, x1, y1): (f64, f64, f64, f64), (x, y): (f64, f64)) -> bool {
    x0 <= x && x < x1 && y0 <= y && y <= y1
}

/// A path that also clips goes on clipping once it is removed, what a path
/// was built among stays where it was, and the brackets of the sequence an
/// object stood in stay for the structure element that names them.
#[test]
fn what_an_object_did_besides_draw_stays() {
    let clipped = "q 0 1 0 rg 60 60 100 100 re W* B 1 0 0 rg 20 20 300 100 re f Q";
    let bytes = page_of(&[clipped, AFTER]);
    let removed = edited("a clip", &bytes, &[Edit::Remove { object: 0.into() }]);
    let without = "q 60 60 100 100 re W* n 1 0 0 rg 20 20 300 100 re f Q";
    draws_as("a clip", &removed, &page_of(&[without, AFTER]));

    let sequence = "/P <</MCID 0>> BDC 0 0 1 rg 20 20 90 90 re f EMC";
    let bytes = page_of(&[sequence, AFTER]);
    let removed = edited("a sequence", &bytes, &[Edit::Remove { object: 0.into() }]);
    let text = String::from_utf8(content(&removed, 0)).expect("ASCII");
    assert!(
        text.starts_with("/P <</MCID 0>> BDC 0 0 1 rg EMC"),
        "{text}"
    );
}

/// An object named twice, one the page does not draw, one inside a form the list
/// has removed and one that cannot be taken apart are refused by name, and
/// nothing is written.
#[test]
fn an_edit_refused_writes_nothing() {
    let bytes = page_of(&[BEFORE, "/Fm0 Do", "10 10 50 50 re f 60 60 70 70 v S"]);
    let mut editor = open(&bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let remove = |object: ObjectId| Edit::Remove { object };
    let child = ObjectId::from(2).child(0);
    for (edits, refused, said) in [
        (
            vec![remove(9.into())],
            EditError::NoSuchObject { object: 9.into() },
            "the page draws no object 9",
        ),
        (
            vec![remove(0.into()), remove(0.into())],
            EditError::Removed { object: 0.into() },
            "object 0 is removed earlier in the list",
        ),
        (
            vec![remove(ObjectId::from(2).child(9))],
            EditError::NoSuchObject {
                object: ObjectId::from(2).child(9),
            },
            "the page draws no object 2/9",
        ),
        (
            vec![remove(2.into()), remove(child.clone())],
            EditError::Removed { object: child },
            "object 2/0 is removed earlier in the list",
        ),
    ] {
        assert_eq!(refused.to_string(), said);
        assert_eq!(
            page_objects::apply(&mut editor, &page, &edits),
            Err(refused)
        );
        assert!(!editor.is_dirty(), "{said}");
    }

    // 8.5.2.1: the stroke begins at the point the rectangle leaves, which goes
    // on being left: the rectangle is ended and not painted.
    let applied = page_objects::apply(&mut editor, &page, &[remove(3.into())]);
    assert!(applied.is_ok());
    let left = editor.stream_bytes(editor.page_contents(editor.page_ref(0).expect("a page"))[0]);
    let left = String::from_utf8(left.expect("a stream")).expect("ASCII");
    assert!(left.contains("10 10 50 50 re\nn 60 60 70 70 v S"), "{left}");
}

/// What `make` changes of the object at place 2, once and with each thing.
fn changing(make: &[Change]) -> Vec<Edit> {
    changing_of(&2.into(), make)
}

fn changing_of(object: &ObjectId, make: &[Change]) -> Vec<Edit> {
    let object = || object.clone();
    make.iter()
        .map(|change| match change.clone() {
            Change::Matrix(matrix) => Edit::Matrix {
                object: object(),
                matrix,
            },
            Change::Fill(color) => Edit::Fill {
                object: object(),
                color,
            },
            Change::Stroke(color) => Edit::Stroke {
                object: object(),
                color,
            },
            Change::Blend(mode) => Edit::Blend {
                object: object(),
                mode,
            },
            Change::Dash(dashes, phase) => Edit::Dash {
                object: object(),
                dashes,
                phase,
            },
        })
        .collect()
}

/// One thing to change of an object's state.
#[derive(Clone, Debug)]
enum Change {
    Matrix([f64; 6]),
    Fill(ObjectColor),
    Stroke(ObjectColor),
    Blend(BlendMode),
    Dash(Vec<f64>, f64),
}

/// The object an edit was to change is as it was asked to be, and every other
/// is what it was.
#[track_caller]
fn reads_as_changed(label: &str, was: &PageObjects, is: &PageObjects, changes: &[Change]) {
    let (was, is) = (was.objects(), is.objects());
    assert_eq!(was.len(), is.len(), "{label}");
    for (place, (was, is)) in was.iter().zip(is).enumerate() {
        if place != 2 {
            assert_eq!(was, is, "{label}: object {place} is as it was");
            continue;
        }
        for change in changes {
            match change {
                Change::Matrix(matrix) => assert_eq!(&is.matrix, matrix, "{label}"),
                Change::Fill(color) => assert_eq!(&is.fill.color, color, "{label}"),
                Change::Stroke(color) => assert_eq!(&is.stroke.color, color, "{label}"),
                Change::Blend(mode) => assert_eq!(&is.blend, mode, "{label}"),
                Change::Dash(dashes, phase) => {
                    let line = (&is.line.dashes, &is.line.dash_phase);
                    assert_eq!(line, (dashes, phase), "{label}");
                }
            }
        }
    }
}

/// **An object given another matrix, colour, blend mode or dash draws as the
/// page built with it so** (ED-01.11): every kind of object that is no text,
/// each edit that shows on it and several at once, between things drawn before
/// it and after it in states of their own; the same picture to the byte, every
/// other operator's bytes kept, and the objects reading back as asked.
#[test]
fn a_state_edit_renders_as_the_page_built_with_that_state() {
    use Change::{Blend, Dash, Fill, Matrix, Stroke};
    let magenta = || ObjectColor::Rgb([1.0, 0.0, 1.0]);
    let cyan = || ObjectColor::Cmyk([1.0, 0.0, 0.0, 0.0]);
    let filled = "0 0.5 0 rg 100 60 60 40 re f";
    let stroked = "0.5 0 0 RG 5 w 110 60 m 160 120 l 180 70 l s";
    let both = "0 1 1 rg 0 0 1 RG 4 w [6 3] 0 d 100 60 60 40 re B*";
    let clips = "0 1 1 rg 100 60 60 40 re W* f";
    let image = "q 60 0 0 40 100 60 cm /Im0 Do Q";
    let shading = "q 100 60 80 80 re W n /Sh0 sh Q";
    let form = "0.2 g /Fm0 Do";
    let inline = "q 60 0 0 40 100 60 cm BI /W 2 /H 1 /BPC 8 /CS /G ID a~ EI Q";
    let cases: [(&str, &str, Vec<Change>, &str); 20] = [
        (
            "a filled path moved",
            filled,
            vec![Matrix([1.5, 0.0, 0.0, 0.75, -20.0, 30.0])],
            "0 0.5 0 rg q 1.5 0 0 0.75 -20 30 cm 100 60 60 40 re f Q",
        ),
        (
            "a filled path recoloured",
            filled,
            vec![Fill(magenta())],
            "1 0 1 rg 100 60 60 40 re f",
        ),
        (
            "a filled path in CMYK",
            filled,
            vec![Fill(cyan())],
            "1 0 0 0 k 100 60 60 40 re f",
        ),
        (
            "a filled path in a named space",
            filled,
            vec![Fill(ObjectColor::In {
                space: b"Spot".to_vec(),
                components: vec![0.6],
                pattern: None,
            })],
            "/Spot cs 0.6 scn 100 60 60 40 re f",
        ),
        (
            "a filled path multiplied",
            filled,
            vec![Blend(BlendMode::Multiply)],
            "0 0.5 0 rg /GM gs 100 60 60 40 re f",
        ),
        (
            "a stroked path recoloured",
            stroked,
            vec![Stroke(magenta())],
            "1 0 1 RG 5 w 110 60 m 160 120 l 180 70 l s",
        ),
        (
            "a stroked path dashed",
            stroked,
            vec![Dash(vec![9.0, 4.0], 2.0)],
            "0.5 0 0 RG 5 w [9 4] 2 d 110 60 m 160 120 l 180 70 l s",
        ),
        (
            "a dashed path made solid",
            both,
            vec![Dash(vec![], 0.0)],
            "0 1 1 rg 0 0 1 RG 4 w 100 60 60 40 re B*",
        ),
        (
            "a stroked path turned, its width with it",
            stroked,
            vec![Matrix([0.0, 1.5, -1.0, 0.0, 220.0, 10.0])],
            "0.5 0 0 RG 5 w q 0 1.5 -1 0 220 10 cm 110 60 m 160 120 l 180 70 l s Q",
        ),
        (
            "everything at once",
            both,
            vec![
                Matrix([1.25, 0.25, 0.0, 1.0, -20.0, 30.0]),
                Fill(magenta()),
                Stroke(cyan()),
                Blend(BlendMode::Darken),
                Dash(vec![2.0], 1.0),
            ],
            "1 0 1 rg 1 0 0 0 K 4 w [2] 1 d /GD gs q 1.25 0.25 0 1 -20 30 cm \
             100 60 60 40 re B* Q",
        ),
        (
            "a path that clips recoloured",
            clips,
            vec![Fill(magenta())],
            "1 0 1 rg 100 60 60 40 re W* f",
        ),
        (
            "a path that clips moved, its clip staying",
            clips,
            vec![Matrix([1.0, 0.0, 0.0, 1.0, 30.0, 10.0])],
            "0 1 1 rg 130 70 60 40 re f 100 60 60 40 re W* n",
        ),
        (
            "an image moved",
            image,
            vec![Matrix([90.0, 0.0, 0.0, 60.0, 120.0, 70.0])],
            "q 90 0 0 60 120 70 cm /Im0 Do Q",
        ),
        (
            "an image multiplied",
            image,
            vec![Blend(BlendMode::Multiply)],
            "q /GM gs 60 0 0 40 100 60 cm /Im0 Do Q",
        ),
        (
            "a shading under another matrix",
            shading,
            vec![Matrix([0.5, 0.0, 0.0, 0.5, 40.0, 0.0])],
            "q 100 60 80 80 re W n 0.5 0 0 0.5 40 0 cm /Sh0 sh Q",
        ),
        (
            "a shading taken as a difference",
            shading,
            vec![Blend(BlendMode::Difference)],
            "q 100 60 80 80 re W n /GX gs /Sh0 sh Q",
        ),
        (
            "a form moved",
            form,
            vec![Matrix([0.5, 0.0, 0.0, 1.0, 10.0, 40.0])],
            "0.2 g q 0.5 0 0 1 10 40 cm /Fm0 Do Q",
        ),
        (
            "a form taken as a difference",
            form,
            vec![Blend(BlendMode::Difference)],
            "0.2 g /GX gs /Fm0 Do",
        ),
        (
            "an inline image moved",
            inline,
            vec![Matrix([30.0, 0.0, 0.0, 80.0, 100.0, 60.0])],
            "q 30 0 0 80 100 60 cm BI /W 2 /H 1 /BPC 8 /CS /G ID a~ EI Q",
        ),
        (
            "an inline image darkened",
            inline,
            vec![Blend(BlendMode::Darken)],
            "q /GD gs 60 0 0 40 100 60 cm BI /W 2 /H 1 /BPC 8 /CS /G ID a~ EI Q",
        ),
    ];
    for (label, drawn, changes, built) in cases {
        let bytes = page_of(&[BEFORE, drawn, AFTER]);
        let changed = edited(label, &bytes, &changing(&changes));
        // What the built page sets for the object is its own, but for a clip,
        // which the object makes for what follows too.
        let built = if drawn == clips {
            page_with_modes(&[BEFORE, built, AFTER])
        } else {
            page_with_modes(&[BEFORE, "q", built, "Q", AFTER])
        };
        draws_as(label, &changed, &built);
        assert_ne!(
            pictures(&changed, 0)[0].data,
            pictures(&open(&bytes), 0)[0].data,
            "{label}: it was to be seen"
        );
        let is = page_objects::read(&changed.editor(), 0).expect("the page reads");
        reads_as_changed(label, &objects(&bytes, 0), &is, &changes);
        assert_eq!(characters(&changed), characters(&open(&built)), "{label}");
        let (was, is) = (content(&open(&bytes), 0), content(&changed, 0));
        keeps_the_rest(label, &was, &is, drawn, AFTER);
    }
}

/// [`page_of`] with `/GM`, `/GD` and `/GX` registered besides, graphics states
/// that multiply, darken and take the difference and set nothing else.
fn page_with_modes(parts: &[&str]) -> Vec<u8> {
    let mut builder = builder_with_modes();
    builder.add_page(300.0, 300.0, |page| {
        for part in parts {
            page.raw(part.as_bytes());
        }
    });
    builder.finish()
}

fn builder_with_modes() -> DocumentBuilder {
    let mut builder = builder();
    for (name, mode) in [
        (b"GM", BlendMode::Multiply),
        (b"GD", BlendMode::Darken),
        (b"GX", BlendMode::Difference),
    ] {
        assert!(builder.add_ext_gstate(
            name,
            &ExtGState {
                blend_mode: Some(mode),
                ..ExtGState::default()
            }
        ));
    }
    builder
}

/// An edit that asks for what an object already is changes nothing, however it
/// is spelled, and neither does one a later edit of the list takes back.
#[test]
fn an_edit_that_restates_the_state_writes_nothing() {
    let drawn = "/GS0 gs 0 1 1 rg /DeviceCMYK CS 0 0 0 0.5 SCN 4 w [6 3] 1 d \
                 q 2 0 0 2 9 9 cm 10 6 6 4 re B Q";
    let bytes = page_of(&[BEFORE, drawn, AFTER]);
    let mut editor = open(&bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let named = |space: &[u8], components: &[f64]| ObjectColor::In {
        space: space.to_vec(),
        components: components.to_vec(),
        pattern: None,
    };
    let same = [
        Change::Matrix([2.0, 0.0, 0.0, 2.0, 9.0, 9.0]),
        Change::Fill(ObjectColor::Rgb([0.0, 1.0, 1.0])),
        Change::Fill(named(b"DeviceRGB", &[0.0, 1.0, 1.0])),
        Change::Stroke(named(b"DeviceCMYK", &[0.0, 0.0, 0.0, 0.5])),
        Change::Stroke(ObjectColor::Cmyk([0.0, 0.0, 0.0, 0.5])),
        Change::Blend(BlendMode::Multiply),
        Change::Dash(vec![6.0, 3.0], 1.0),
    ];
    let undone = [
        Change::Fill(ObjectColor::Gray(0.5)),
        Change::Fill(ObjectColor::Rgb([0.0, 1.0, 1.0])),
    ];
    let every = changing(&same);
    for edits in [changing(&same[..1]), every, changing(&undone)] {
        let applied = page_objects::apply(&mut editor, &page, &edits);
        assert_eq!(applied, Ok(Applied::default()));
        assert!(!editor.is_dirty());
    }
}

/// A blend mode is a graphics state the page's resources have or are given:
/// one that sets the mode alone is used where there is one, and a page whose
/// resources are inherited, or shared with another page, is given a dictionary
/// of its own, the other's untouched.
#[test]
fn a_blend_mode_is_registered_on_the_page_alone() {
    let multiply = changing(&[Change::Blend(BlendMode::Multiply)]);
    let bytes = page_with_modes(&[BEFORE, "0 1 0 rg 100 60 60 40 re f", AFTER]);
    let reused = edited("one it has", &bytes, &multiply);
    let text = String::from_utf8(content(&reused, 0)).expect("ASCII");
    assert!(text.contains("/GM gs"), "{text}");

    let rectangles = "1 g 0 0 9 9 re f 0 g 20 20 9 9 re f 0.5 g 5 5 40 40 re f";
    let pdf = format!(
        "%PDF-1.7\n\
         1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] \
         /MediaBox [0 0 99 99] /Resources << /ExtGState << /GS0 << /BM /Multiply /ca 0.5 >> >> \
         >> >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>\nendobj\n\
         4 0 obj\n<< /Type /Page /Parent 2 0 R /Resources 6 0 R /Contents 7 0 R >>\nendobj\n\
         5 0 obj\n<< /Type /Page /Parent 2 0 R /Resources 6 0 R /Contents 7 0 R >>\nendobj\n\
         6 0 obj\n<< /ProcSet [/PDF] >>\nendobj\n\
         7 0 obj\n<< /Length {} >>\nstream\n{rectangles}\nendstream\nendobj\n\
         trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n",
        rectangles.len()
    );
    for (index, name) in [(0, "/GS1 gs"), (1, "/GS0 gs")] {
        let mut editor = open(pdf.as_bytes()).editor();
        let page = page_objects::read(&editor, index).expect("the page reads");
        page_objects::apply(&mut editor, &page, &multiply).expect("it applies");
        for untouched in [2, 6, 7] {
            let object = tinker_pdf::ObjRef::new(untouched, 0);
            assert!(!editor.has_changed(object), "object {untouched}");
        }
        let saved = editor.save(&WriteOptions::default());
        let document = written_support::rewritten(
            "resources of a page's own",
            pdf.as_bytes(),
            Handed::from(saved).with_copies(editor.copies()),
        );
        for other in (0..3).filter(|page| *page != index) {
            assert_eq!(
                content(&document, other),
                content(&open(pdf.as_bytes()), other)
            );
        }
        content_grammar_support::holds("resources of a page's own", &document, index);
        let text = String::from_utf8(content(&document, index)).expect("ASCII");
        assert!(text.contains(name), "{text}");
        let read = page_objects::read(&document.editor(), index).expect("the page reads");
        assert_eq!(read.objects()[2].blend, BlendMode::Multiply);
        assert_eq!(read.objects()[2].fill.alpha, 1.0);
    }
}

/// What an edit copies onto a page and into a form, resources inherited or in
/// an object of their own, keeps every number as the file states it there: a
/// white point of seven decimals, and an alpha of eight.
#[test]
fn copied_resources_keep_the_numbers_the_file_states() {
    const WHITE: &str = "[0.9504559 1.0000001 1.0890578]";
    const ALPHA: &str = "/ca 0.12345678";
    let calibrated = format!("/ColorSpace << /Cal [/CalRGB << /WhitePoint {WHITE} >>] >>");
    let drawn = "0 0 9 9 re f /Fm0 Do";
    let form = "1 1 5 5 re f";
    let pdf = format!(
        "%PDF-1.7\n\
         1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 99 99] \
         /Resources << /XObject << /Fm0 5 0 R >> /ExtGState 7 0 R {calibrated} >> >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>\nendobj\n\
         4 0 obj\n<< /Length {} >>\nstream\n{drawn}\nendstream\nendobj\n\
         5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Resources 6 0 R \
         /Length {} >>\nstream\n{form}\nendstream\nendobj\n\
         6 0 obj\n<< /ExtGState 7 0 R {calibrated} >>\nendobj\n\
         7 0 obj\n<< /GS0 << {ALPHA} >> >>\nendobj\n\
         trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n",
        drawn.len(),
        form.len()
    );
    let mut editor = open(pdf.as_bytes()).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let multiply = [Change::Blend(BlendMode::Multiply)];
    // The page's rectangle, and the one its form draws.
    let mut edits = changing_of(&0.into(), &multiply);
    edits.extend(changing_of(&ObjectId::from(1).child(0), &multiply));
    page_objects::apply(&mut editor, &page, &edits).expect("it applies");
    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Rewrite,
        compress: false,
        object_streams: false,
        ..WriteOptions::default()
    });
    let text = String::from_utf8_lossy(&saved);
    // Each as the file has it, and as the page or the form was given it: the
    // tree node's and the form's white points, and the graphics state both name.
    assert_eq!(text.matches("/BM /Multiply").count(), 2, "{text}");
    assert_eq!(text.matches(WHITE).count(), 4, "{text}");
    assert_eq!(text.matches(ALPHA).count(), 3, "{text}");
}

/// Operators a producer wrote inside a path come out of it, before the `q`,
/// where they do for the path and for what follows it all that they did.
#[test]
fn operators_inside_a_path_are_taken_out_of_it() {
    let drawn = "100 60 60 40 re 0 0.5 0 rg 5 w 110 70 20 20 re [3] 0 d B";
    let after = "150 90 100 60 re B";
    let mut builder = builder();
    builder.add_page(300.0, 300.0, |page| {
        page.raw([BEFORE, drawn, after].join("\n").as_bytes());
    });
    let bytes = builder.finish();
    let red = Change::Stroke(ObjectColor::Rgb([1.0, 0.0, 0.0]));
    let changed = edited("operators in a path", &bytes, &changing(&[red]));
    let built = "0 0.5 0 rg 5 w [3] 0 d q 1 0 0 RG 100 60 60 40 re 110 70 20 20 re B Q";
    draws_as(
        "operators in a path",
        &changed,
        &page_of(&[BEFORE, built, after]),
    );
}

/// What cannot be done is refused by name, and nothing is written: a matrix no
/// other can be reached from, or that draws nothing; a number an operator does
/// not take; a name the page has not; a colour of the wrong length; and a `q`
/// too many.
#[test]
fn a_state_edit_that_cannot_be_made_is_refused() {
    let flat = "q 0 0 0 0 50 50 cm 0 0 5 5 re f Q";
    let deep = format!("{} 0 0 5 5 re f {}", "q ".repeat(64), "Q ".repeat(64));
    let plain = "0 0 5 5 re f";
    let mixed = "0 0 5 5 re /Im0 Do 1 1 5 5 re f";
    let object = || ObjectId::from(2);
    let grey = |components: Vec<f64>| {
        Change::Fill(ObjectColor::In {
            space: b"Spot".to_vec(),
            components,
            pattern: None,
        })
    };
    let missing = |space: &[u8], pattern: Option<&[u8]>| {
        Change::Stroke(ObjectColor::In {
            space: space.to_vec(),
            components: Vec::new(),
            pattern: pattern.map(<[u8]>::to_vec),
        })
    };
    let matrix = [1.0, 0.0, 0.0, 1.0, 5.0, 5.0];
    let singular = EditError::Singular { object: object() };
    let bad = EditError::BadNumber { object: object() };
    let absent = |name: &[u8]| EditError::NoSuchResource {
        object: object(),
        name: name.to_vec(),
    };
    for (drawn, change, refused) in [
        (flat, Change::Matrix(matrix), singular.clone()),
        (
            plain,
            Change::Matrix([1.0, 2.0, 2.0, 4.0, 0.0, 0.0]),
            singular,
        ),
        (plain, Change::Matrix([f64::NAN; 6]), bad.clone()),
        (
            plain,
            Change::Fill(ObjectColor::Gray(f64::INFINITY)),
            bad.clone(),
        ),
        (plain, Change::Dash(vec![1.0, -1.0], 0.0), bad.clone()),
        (plain, Change::Dash(vec![0.0, 0.0], 0.0), bad.clone()),
        (plain, Change::Dash(vec![1.0], -1.0), bad),
        (plain, missing(b"Gone", None), absent(b"Gone")),
        (plain, missing(b"Pattern", Some(b"P9")), absent(b"P9")),
        (
            plain,
            grey(vec![0.5, 0.5]),
            EditError::BadColor { object: object() },
        ),
        (
            deep.as_str(),
            Change::Blend(BlendMode::Screen),
            EditError::TooDeep { object: object() },
        ),
        (
            // The image is drawn before the path it stands in is.
            mixed,
            Change::Blend(BlendMode::Screen),
            EditError::Entangled { object: 3.into() },
        ),
    ] {
        let bytes = page_of(&[BEFORE, drawn, AFTER]);
        let mut editor = open(&bytes).editor();
        let page = page_objects::read(&editor, 0).expect("the page reads");
        let mut edits = changing(&[change]);
        if drawn == mixed {
            edits = vec![Edit::Blend {
                object: 3.into(),
                mode: BlendMode::Screen,
            }];
        }
        assert_eq!(
            page_objects::apply(&mut editor, &page, &edits),
            Err(refused.clone()),
            "{drawn}"
        );
        assert!(!editor.is_dirty(), "{refused}");
    }
}

/// Three runs in one text object, the second between things that set its state
/// and whatever `tail` does after it, and what a page draws round them.
fn three_runs(state: &str, tail: &str) -> Vec<u8> {
    let text = format!(
        "q {state} BT /F0 20 Tf 0.5 Tc 24 TL 20 200 Td (first ) Tj (second ) Tj {tail} ET Q"
    );
    page_of(&["0.9 g 0 190 300 30 re f", &text, AFTER])
}

/// The place of the run whose text is `text` among `page`'s objects.
fn place(page: &PageObjects, text: &str) -> usize {
    let found = page
        .objects()
        .iter()
        .position(|o| run_text(o) == Some(text));
    found.unwrap_or_else(|| panic!("a run of {text:?}"))
}

/// `run` alone in a text object, set down where `object` was read, after
/// `state`.
fn alone(state: &str, object: &PageObject) -> String {
    let shown = run(object);
    let [a, b, c, d, e, f] = shown.text_matrix;
    let text: String = shown.text.replace('(', "\\(");
    format!(
        "q {state} BT /F0 {} Tf {} Tc {a} {b} {c} {d} {e} {f} Tm ({text}) Tj ET Q",
        shown.size, shown.char_spacing
    )
}

/// **A run in the middle of a text object given another colour, blend mode, dash
/// or matrix draws as the page built with it so** (ED-01.12), and what is shown
/// before it and after it in the same text object draws as it did, wherever the
/// next operator takes the pen from: the pen, the line, a matrix of its own, or
/// nowhere.
#[test]
fn a_text_run_state_edit_renders_as_built() {
    use Change::{Blend, Dash, Fill, Matrix, Stroke};
    let magenta = || ObjectColor::Rgb([1.0, 0.0, 1.0]);
    let stroked = "0 0.4 0 rg 0 0 0.6 RG 1 Tr 1.5 w";
    let edits: [(&str, &str, Vec<Change>, &str); 7] = [
        (
            "recoloured",
            "0 0.4 0 rg",
            vec![Fill(magenta())],
            "1 0 1 rg",
        ),
        (
            "blended",
            "0 0.4 0 rg",
            vec![Blend(BlendMode::Multiply)],
            "0 0.4 0 rg /GM gs",
        ),
        (
            "dashed",
            stroked,
            vec![Dash(vec![3.0, 1.0], 0.5)],
            "0 0 0.6 RG 1 Tr 1.5 w [3 1] 0.5 d",
        ),
        (
            "stroked in another colour",
            stroked,
            vec![Stroke(magenta())],
            "1 0 1 RG 1 Tr 1.5 w",
        ),
        (
            "moved",
            "0 0.4 0 rg",
            vec![Matrix([1.5, 0.0, 0.0, 1.5, -30.0, -240.0])],
            "0 0.4 0 rg 1.5 0 0 1.5 -30 -240 cm",
        ),
        (
            "turned, its stroke with it",
            stroked,
            vec![Matrix([0.0, 1.5, -1.0, 0.0, 300.0, -60.0])],
            "0 0 0.6 RG 1 Tr 1.5 w 0 1.5 -1 0 300 -60 cm",
        ),
        (
            "everything",
            stroked,
            vec![
                Matrix([1.0, 0.0, 0.0, 1.0, 10.0, -40.0]),
                Stroke(magenta()),
                Blend(BlendMode::Multiply),
                Dash(vec![2.0], 0.0),
            ],
            "1 0 1 RG 1 Tr 1.5 w [2] 0 d /GM gs 1 0 0 1 10 -40 cm",
        ),
    ];
    let tails = [
        "(third) Tj",
        "[-300 (third) 9] TJ",
        "T* (third) Tj",
        "0 -30 Td (third) Tj",
        "(third) '",
        "1 0 0 1 90 160 Tm (third) Tj",
        "0.5 g [-800] TJ (third) Tj",
        "",
    ];
    for (what, state, changes, built) in edits {
        for tail in tails {
            let label = format!("a run {what}, before {tail:?}");
            let bytes = three_runs(state, tail);
            let was = objects(&bytes, 0);
            let second = place(&was, "second ");
            assert_eq!(second, 2);
            let changed = edited(&label, &bytes, &changing(&changes));

            // Every run in a text object of its own, where it was read.
            let mut parts = vec!["0.9 g 0 190 300 30 re f".to_string()];
            for object in &was.objects()[1..was.objects().len() - 2] {
                let own = match run(object).text.as_str() {
                    "second " => alone(built, object),
                    _ if tail.starts_with("0.5 g") && run(object).text == "third" => {
                        alone(&format!("{state} 0.5 g"), object)
                    }
                    _ => alone(state, object),
                };
                parts.push(own);
            }
            parts.push(AFTER.to_string());
            let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
            let built = page_with_modes(&parts);
            draws_as(&label, &changed, &built);
            assert_eq!(characters(&changed), characters(&open(&built)), "{label}");

            let is = page_objects::read(&changed.editor(), 0).expect("the page reads");
            reads_as_changed(&label, &was, &is, &changes);
            let (was, is) = (content(&open(&bytes), 0), content(&changed, 0));
            keeps_the_rest(&label, &was, &is, " (second ) Tj", AFTER);
            let text = |content: &[u8]| String::from_utf8_lossy(content).into_owned();
            // The pen is put back where it is next read, and not before.
            let shows = tail.strip_prefix("0.5 g ").unwrap_or(tail);
            for kept in ["20 200 Td (first ) Tj", shows] {
                assert!(text(&is).contains(kept), "{label}: {}", text(&is));
            }
        }
    }
}

/// A colour is put back by the operators that set it, so one of a space no
/// device operator spells is what it was, to the last component; a page that
/// set none is given the black it began with; and one whose resources take
/// DeviceGray for another space, which no operator then chooses, has the run set
/// apart instead.
#[test]
fn a_colour_is_put_back_as_it_was_written() {
    let spot = "/Spot cs 0.123456789 scn";
    for (state, after) in [
        (spot, "1 0 1 rg (second ) Tj\n/Spot cs 0.123456789 scn"),
        (
            "0.25 0.5 0.75 rg",
            "1 0 1 rg (second ) Tj\n 0.25 0.5 0.75 rg",
        ),
        ("", "1 0 1 rg (second ) Tj\n0 g"),
    ] {
        let bytes = three_runs(state, "(third) Tj");
        // Nothing before the text object sets a colour but its own `state`.
        let text = String::from_utf8(content(&open(&bytes), 0)).expect("ASCII");
        let bytes = page_of(&[&text["0.9 g 0 190 300 30 re f".len()..]]);
        let was = objects(&bytes, 0);
        let edits = [Edit::Fill {
            object: place(&was, "second ").into(),
            color: ObjectColor::Rgb([1.0, 0.0, 1.0]),
        }];
        let changed = edited(state, &bytes, &edits);
        let text = String::from_utf8(content(&changed, 0)).expect("ASCII");
        let squeezed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let wanted: String = after.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(squeezed.contains(&wanted), "{state}: {text}");
        let is = page_objects::read(&changed.editor(), 0).expect("the page reads");
        let third = |page: &PageObjects| page.objects()[place(page, "third")].clone();
        assert_eq!(third(&was), third(&is), "{state}");
    }

    // 8.6.5.6: `0 g` would choose the space that stands for DeviceGray here,
    // and the black the page begins with is DeviceGray's.
    let mut builder = builder();
    assert!(builder.add_cie_color_space(
        b"DefaultGray",
        &CieSpace::CalGray {
            white: [0.9505, 1.0, 1.089],
            black: [0.0; 3],
            gamma: 2.2,
        }
    ));
    builder.add_page(300.0, 300.0, |page| {
        page.raw(b"BT /F0 20 Tf 20 200 Td (first ) Tj (second ) Tj (third) Tj ET");
    });
    let bytes = builder.finish();
    let was = objects(&bytes, 0);
    let edits = [Edit::Fill {
        object: 1.into(),
        color: ObjectColor::Rgb([1.0, 0.0, 1.0]),
    }];
    let changed = edited("a default space", &bytes, &edits);
    let text = String::from_utf8(content(&changed, 0)).expect("ASCII");
    assert!(text.contains("ET\nq\n1 0 1 rg\nBT"), "{text}");
    let is = page_objects::read(&changed.editor(), 0).expect("the page reads");
    assert_eq!(was.objects()[2], is.objects()[2]);
}

/// A run in a marked-content sequence opened inside its text object keeps its
/// place in both, where it can be placed by its text matrix alone, which carries
/// its glyphs as the matrix asked for would; a stroke's width such a matrix
/// would scale it cannot, and neither can a run be taken out of a text object
/// that clips as one: each is refused by name.
#[test]
fn a_run_that_cannot_be_set_apart_is_placed_or_refused() {
    let scaled = [1.5, 0.0, 0.0, 1.5, -30.0, -60.0];
    let moved = [1.0, 0.0, 0.0, 1.0, 0.0, -40.0];
    let tagged = |mode: &str| {
        format!(
            "0 0.4 0 rg {mode} BT /F0 20 Tf 20 200 Td (first ) Tj /P <</MCID 0>> BDC \
             (second ) Tj EMC (third) Tj ET"
        )
    };
    let clipping = "0 0.4 0 rg q BT /F0 40 Tf 7 Tr 20 200 Td (first ) Tj (second ) Tj \
                    (third) Tj ET 1 0 0 rg 0 0 300 300 re f Q";
    let run = |matrix: [f64; 6]| {
        [Edit::Matrix {
            object: 1.into(),
            matrix,
        }]
    };
    for (label, drawn, matrix) in [
        ("tagged, scaled", tagged("0 Tr"), scaled),
        (
            "tagged, stroked and moved",
            tagged("1 Tr 2 w 0 0 1 RG"),
            moved,
        ),
        ("clipping", clipping.to_string(), scaled),
    ] {
        let bytes = page_of(&[&drawn]);
        let was = objects(&bytes, 0);
        let changed = edited(label, &bytes, &run(matrix));
        let is = page_objects::read(&changed.editor(), 0).expect("the page reads");
        for kept in [0, 2] {
            assert_eq!(was.objects()[kept], is.objects()[kept], "{label}");
        }
        // The glyphs stand where the matrix would have carried them.
        let quads = |object: &PageObject| -> Vec<Quad> {
            crate::run(object)
                .glyphs
                .iter()
                .map(|glyph| glyph.quad)
                .collect()
        };
        let [a, b, c, d, e, f] = matrix;
        let carry = |(x, y): (f64, f64)| (a * x + c * y + e, b * x + d * y + f);
        for (was, is) in quads(&was.objects()[1]).iter().zip(quads(&is.objects()[1])) {
            for (was, is) in [(was.ll, is.ll), (was.ur, is.ur)] {
                let was = carry(was);
                assert!((was.0 - is.0).abs() < 1e-9 && (was.1 - is.1).abs() < 1e-9);
            }
        }
        let text = String::from_utf8(content(&changed, 0)).expect("ASCII");
        assert_eq!(text.matches("BT").count(), 1, "{label}: {text}");
        assert_eq!(was.objects()[1].scope, is.objects()[1].scope, "{label}");
    }

    let object = || ObjectId::from(1);
    for (drawn, refused, said) in [
        (
            tagged("1 Tr 2 w 0 0 1 RG"),
            EditError::SplitsSequence { object: object() },
            "object 1 stands in marked content opened inside its text object",
        ),
        (
            clipping.replace("7 Tr", "5 Tr"),
            EditError::ClippingText { object: object() },
            "the text object of object 1 clips as one",
        ),
    ] {
        let mut editor = open(&page_of(&[&drawn])).editor();
        let page = page_objects::read(&editor, 0).expect("the page reads");
        assert_eq!(refused.to_string(), said);
        let applied = page_objects::apply(&mut editor, &page, &run(scaled));
        assert_eq!(applied, Err(refused));
        assert!(!editor.is_dirty());
    }
}

/// A `'` and a `"` do more than show, and a run they show, given another colour
/// or matrix, still does the rest: the line feed, and the spacings that outlast
/// the text object.
#[test]
fn a_run_of_a_quote_keeps_what_else_it_does() {
    for shown in ["(second ) '", "4 1 (second ) \""] {
        for tail in [
            "(third one) Tj",
            "(third one) '",
            "ET BT 90 40 Td (third one) Tj",
        ] {
            let label = format!("{shown} {tail}");
            let drawn =
                format!("0 0.4 0 rg BT /F0 20 Tf 24 TL 20 200 Td (first ) Tj {shown} {tail} ET");
            let bytes = page_of(&[&drawn]);
            let was = objects(&bytes, 0);
            for (edit, set) in [
                (
                    Edit::Matrix {
                        object: 1.into(),
                        matrix: [1.0, 0.25, 0.0, 1.0, 20.0, -60.0],
                    },
                    "1 0.25 0 1 20 -60 cm",
                ),
                (
                    Edit::Fill {
                        object: 1.into(),
                        color: ObjectColor::Rgb([1.0, 0.0, 1.0]),
                    },
                    "1 0 1 rg",
                ),
            ] {
                let changed = edited(&label, &bytes, &[edit]);
                let is = page_objects::read(&changed.editor(), 0).expect("the page reads");
                for kept in [0, 2] {
                    assert_eq!(was.objects()[kept], is.objects()[kept], "{label}");
                }
                let [first, second, third] = was.objects() else {
                    panic!("three runs");
                };
                let spaced = |object: &PageObject, state: &str| {
                    let spacing = run(object).word_spacing;
                    alone(&format!("{state} {spacing} Tw"), object)
                };
                let built = page_of(&[
                    &spaced(first, "0 0.4 0 rg"),
                    &spaced(second, &format!("0 0.4 0 rg {set}")),
                    &spaced(third, "0 0.4 0 rg"),
                ]);
                draws_as(&label, &changed, &built);
            }
        }
    }
}

/// 8.2 admits text in a text object alone, and content that shows some outside
/// any, or draws a form that does, shows it from where the last text object
/// left the pen: it stays where it was when a run of that object is taken off
/// the page or moved, or the edit is refused where one operator reads both of
/// 9.4.2's matrices and they stand apart.
#[test]
fn what_is_shown_outside_a_text_object_stays_where_it_was() {
    let mut builder = builder();
    assert!(builder.add_form(
        b"Stray",
        &FormXObject {
            bbox: [0.0, 0.0, 300.0, 300.0],
            matrix: None,
            group: None,
            content: b"(in form) Tj",
        }
    ));
    let contents = [
        "BT /F0 20 Tf 20 200 Td (first ) Tj (second ) Tj ET 0.5 g (third) Tj",
        "BT /F0 20 Tf 20 200 Td (first ) Tj (second ) Tj ET 0 -30 Td (third) Tj",
        "BT /F0 20 Tf 20 200 Td (first ) Tj (second ) Tj ET /Stray Do",
        "/F0 20 Tf (first) Tj (second) Tj",
    ];
    for content in contents {
        builder.add_page(300.0, 300.0, |page| page.raw(content.as_bytes()));
    }
    let bytes = builder.finish();
    let removed = |place: usize| Edit::Remove {
        object: place.into(),
    };
    let moved = |place: usize| Edit::Matrix {
        object: place.into(),
        matrix: [1.0, 0.0, 0.0, 1.0, 30.0, 40.0],
    };
    for (index, edit, applies) in [
        (0, removed(1), true),
        (0, moved(1), true),
        (1, removed(1), true),
        (1, moved(1), true),
        (2, removed(1), true),
        (2, moved(1), false),
        (3, removed(0), true),
        (3, moved(0), false),
    ] {
        let label = format!("page {index}, {edit:?}");
        let mut editor = open(&bytes).editor();
        let was = page_objects::read(&editor, index).expect("the page reads");
        let object = edit.object().clone();
        let applied = page_objects::apply(&mut editor, &was, std::slice::from_ref(&edit));
        if !applies {
            assert_eq!(applied, Err(EditError::Entangled { object }), "{label}");
            assert!(!editor.is_dirty(), "{label}");
            continue;
        }
        assert!(applied.is_ok(), "{label}: {applied:?}");
        let is = page_objects::read(&editor, index).expect("the page reads");
        assert_eq!(was.objects().last(), is.objects().last(), "{label}");
    }
}

/// What `shows` shows, alone in a text object, in the font `font` at `size`, set
/// down where the first glyph of the run `object` was read, after `state`.
fn set_down(state: &str, object: &PageObject, font: &str, size: f64, shows: &str) -> String {
    let shown = run(object);
    let [a, b, c, d, e, f] = shown.text_matrix;
    format!(
        "q {state} BT /{font} {size} Tf {} Tc {} Tw {a} {b} {c} {d} {e} {f} Tm {shows} ET Q",
        shown.char_spacing, shown.word_spacing
    )
}

/// `Tj` of `text` in the codes of the simple font `/F0`.
fn in_codes(text: &str) -> String {
    let escaped = text.replace('\\', "\\\\");
    format!("({}) Tj", escaped.replace('(', "\\(").replace(')', "\\)"))
}

/// What the glyphs of `/C0` stand for on a page of [`page_of_both`], from the
/// first on; the last of them has no outline.
const GLYPHS: [&str; 7] = ["n", "o", "d", "e", "s", "c", " "];

/// `Tj` of `text` in the codes of the composite font `/C0`.
fn in_glyphs(text: &str) -> String {
    let mut out = String::from("<");
    for character in text.chars() {
        let glyph = GLYPHS.iter().position(|glyph| glyph.starts_with(character));
        let glyph = glyph.unwrap_or_else(|| panic!("no glyph for {character:?}"));
        out += &format!("{:04x}", glyph + 1);
    }
    out + "> Tj"
}

/// A page that draws a run of every glyph of `glyphs` in `/C0`, whose mapping
/// they make, and then `parts`.
fn page_of_both(glyphs: &[&str], parts: &[&str]) -> Vec<u8> {
    let mut builder = builder();
    builder.add_page(300.0, 300.0, |page| {
        let glyphs: Vec<Glyph<'_>> = (1..)
            .zip(glyphs)
            .map(|(id, text)| Glyph { id, text })
            .collect();
        assert!(page.glyphs(b"C0", 12.0, 20.0, 30.0, &glyphs));
        for part in parts {
            page.raw(part.as_bytes());
        }
    });
    builder.finish()
}

/// Makes the edits `make` gives of the run that says `"second "`, which `drawn`
/// writes between the comments `%2` and `%3` of a text object, and asserts the
/// page draws as the one with every run in a text object of its own where it was
/// read and `second` in the place of that one; that everything but it is what it
/// was; and that it says `says`.
#[track_caller]
fn shows_as_built(
    label: &str,
    drawn: &str,
    make: impl Fn(ObjectId) -> Vec<Edit>,
    second: impl Fn(&str, &PageObject) -> String,
    says: &str,
) {
    let state = "0 0.4 0 rg 1 0 0 RG 2 Tr 0.5 w";
    let ground = "0.9 g 0 190 300 30 re f";
    let whole = format!("q {state} BT {drawn} ET Q");
    let bytes = page_of_both(&GLYPHS, &[ground, &whole, AFTER]);
    let was = objects(&bytes, 0);
    let edited_at = place(&was, "second ");
    let changed = edited(label, &bytes, &make(edited_at.into()));

    let mut parts = vec![ground.to_string()];
    let runs = 2..was.objects().len() - 2;
    for (at, object) in was
        .objects()
        .iter()
        .enumerate()
        .take(runs.end)
        .skip(runs.start)
    {
        let own = run(object);
        let (font, shows) = match own.font.name.as_deref() {
            Some(b"C0") => ("C0", in_glyphs(&own.text)),
            _ => ("F0", in_codes(&own.text)),
        };
        parts.push(match at == edited_at {
            true => second(state, object),
            false => set_down(state, object, font, own.size, &shows),
        });
    }
    parts.push(AFTER.to_string());
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let built = page_of_both(&GLYPHS, &parts);
    draws_as(label, &changed, &built);
    // A run placed by its text matrix is carried by one product where the page
    // built so makes two, so its glyphs may stand a rounding apart.
    let (are, were) = (characters(&changed), characters(&open(&built)));
    assert_eq!(are.len(), were.len(), "{label}");
    for ((is, at), (was, stood)) in are.iter().zip(&were) {
        let apart = (at.0 - stood.0).abs().max((at.1 - stood.1).abs());
        assert!(is == was && apart < 1e-9, "{label}: {is:?} at {at:?}");
    }
    let text = changed.page(0).expect("the page").text().plain_text();
    assert!(text.contains(says.trim()), "{label}: {text}");

    let is = page_objects::read(&changed.editor(), 0).expect("the page reads");
    assert_eq!(was.objects().len(), is.objects().len(), "{label}");
    for (at, (was, is)) in was.objects().iter().zip(is.objects()).enumerate() {
        if at == edited_at {
            assert_eq!(run(is).text, says, "{label}");
        } else {
            assert_eq!(was, is, "{label}: object {at} is as it was");
        }
    }
    let (was, is) = (content(&open(&bytes), 0), content(&changed, 0));
    keeps_the_rest(label, &was, &is, " %2", " %3");
}

/// The operators that show `"second "` in the middle of a text object of each
/// font, and what follows it there, in the font's codes: with the pen, a number
/// or a line it goes on from, a place of its own, and nothing.
const SIMPLE: &str = "/F0 20 Tf 0.5 Tc 24 TL 20 200 Td (first ) Tj";
const SIMPLE_SECOND: [&str; 4] = [
    "(second ) Tj",
    "[-300 (sec) 120 (ond ) -80] TJ",
    "(second ) '",
    "4 1 (second ) \"",
];
const SIMPLE_AFTER: [&str; 6] = [
    "(third) Tj",
    "[-300 (third) 9] TJ",
    "T* (third) Tj",
    "(third) '",
    "1 0 0 1 90 160 Tm (third) Tj",
    "",
];
const COMPOSITE: &str = "/C0 20 Tf 0.5 Tc 24 TL 20 200 Td <0002000100060004> Tj";
const COMPOSITE_SECOND: [&str; 2] = [
    "<0005000400060002000100030007> Tj",
    "[70 <00050004> -90 <00060002000100030007>] TJ",
];
const COMPOSITE_AFTER: [&str; 3] = ["<0003000200010004> Tj", "T* <0003000200010004> Tj", ""];

/// **A run given new text draws as the page built with that text in its place**
/// (ED-01.13), in a simple font and in a composite one: longer, shorter, or of
/// characters a string escapes, whatever operator showed the run and wherever
/// what follows shows from. The page's text reads the new text, and every other
/// run is where it was. A run given none is taken off the page.
#[test]
fn a_run_given_new_text_renders_as_built() {
    let given = |text: &'static str| {
        move |object: ObjectId| {
            let text = text.to_string();
            vec![Edit::Text { object, text }]
        }
    };
    let texts = ["a longer (second) one \\ ", "2", "seconds"];
    let mut turn = texts.iter().cycle();
    for second in SIMPLE_SECOND {
        for after in SIMPLE_AFTER {
            let text = turn.next().expect("it cycles");
            let label = format!("{second} given {text:?} before {after:?}");
            let drawn = format!("{SIMPLE} %2\n{second} %3\n{after}");
            let built = |state: &str, object: &PageObject| {
                set_down(state, object, "F0", 20.0, &in_codes(text))
            };
            shows_as_built(&label, &drawn, given(text), built, text);
        }
    }
    let texts = ["one second ", "so", "seconds"];
    let mut turn = texts.iter().cycle();
    for second in COMPOSITE_SECOND {
        for after in COMPOSITE_AFTER {
            let text = turn.next().expect("it cycles");
            let label = format!("{second} given {text:?} before {after:?}");
            let drawn = format!("{COMPOSITE} %2\n{second} %3\n{after}");
            let built = |state: &str, object: &PageObject| {
                set_down(state, object, "C0", 20.0, &in_glyphs(text))
            };
            shows_as_built(&label, &drawn, given(text), built, text);
        }
    }

    let drawn = format!("BT {SIMPLE} (second ) Tj (third) Tj ET");
    let bytes = page_of(&[&drawn]);
    let none = Edit::Text {
        object: 1.into(),
        text: String::new(),
    };
    let without = edited("no text", &bytes, &[none]);
    let removed = edited("removed", &bytes, &[Edit::Remove { object: 1.into() }]);
    assert_eq!(content(&without, 0), content(&removed, 0));
}

/// **A run given another font, or another size, draws as the page built with it
/// so** (ED-01.13), from a simple font to a composite one, back, and in its own:
/// with new text, another colour and another matrix as well; and what follows
/// shows in the font it did, where it did.
#[test]
fn a_run_given_another_font_renders_as_built() {
    let given = |font: &'static [u8], size: Option<f64>| {
        move |object: ObjectId| {
            let font = font.to_vec();
            vec![Edit::Font { object, font, size }]
        }
    };
    for after in SIMPLE_AFTER {
        for second in SIMPLE_SECOND {
            let drawn = format!("{SIMPLE} %2\n{second} %3\n{after}");
            let label = format!("{second} in the composite font before {after:?}");
            let built = |state: &str, object: &PageObject| {
                set_down(state, object, "C0", 13.5, &in_glyphs("second "))
            };
            shows_as_built(&label, &drawn, given(b"C0", Some(13.5)), built, "second ");

            // Its own strings, and the numbers between them, at the new size.
            let label = format!("{second} larger, before {after:?}");
            let built = |state: &str, object: &PageObject| {
                let shows = match second.ends_with("TJ") {
                    true => "[(sec) 120 (ond ) -80] TJ",
                    false => "(second ) Tj",
                };
                set_down(state, object, "F0", 31.0, shows)
            };
            shows_as_built(&label, &drawn, given(b"F0", Some(31.0)), built, "second ");
        }
    }
    for after in COMPOSITE_AFTER {
        for second in COMPOSITE_SECOND {
            let drawn = format!("{COMPOSITE} %2\n{second} %3\n{after}");
            let label = format!("{second} in the simple font before {after:?}");
            let built = |state: &str, object: &PageObject| {
                set_down(state, object, "F0", 20.0, "(second ) Tj")
            };
            shows_as_built(&label, &drawn, given(b"F0", None), built, "second ");
        }
    }

    let everything = |object: ObjectId| {
        vec![
            Edit::Font {
                object: object.clone(),
                font: b"C0".to_vec(),
                size: Some(30.0),
            },
            Edit::Text {
                object: object.clone(),
                text: "seconds".to_string(),
            },
            Edit::Fill {
                object: object.clone(),
                color: ObjectColor::Rgb([1.0, 0.0, 1.0]),
            },
            Edit::Matrix {
                object,
                matrix: [1.0, 0.0, 0.0, 1.0, -20.0, -75.0],
            },
        ]
    };
    let built = |state: &str, object: &PageObject| {
        let state = format!("{state} 1 0 1 rg 1 0 0 1 -20 -75 cm");
        set_down(&state, object, "C0", 30.0, &in_glyphs("seconds"))
    };
    for second in SIMPLE_SECOND {
        let label = format!("{second} given everything");
        let drawn = format!("{SIMPLE} %2\n{second} %3\n(third) Tj");
        shows_as_built(&label, &drawn, everything, built, "seconds");
        // Where it cannot be set apart, all of it is put back after it.
        let label = format!("{second} given everything in marked content");
        let drawn = format!("{SIMPLE} /P <</MCID 0>> BDC %2\n{second} EMC %3\n(third) Tj");
        shows_as_built(&label, &drawn, everything, built, "seconds");
    }
}

/// A font a graphics state selected (8.4.5) is put back after a run given
/// another by the name the page's resources have for it, or by a new one where
/// they have none.
#[test]
fn a_font_a_graphics_state_selected_is_put_back_by_name() {
    let drawn = "/GF gs BT 20 200 Td (nod ) Tj (second ) Tj (nodes) Tj ET";
    for named in [true, false] {
        let mut editor = open(&page_of_both(&GLYPHS, &[drawn])).editor();
        let page = editor.page_ref(0).expect("the page");
        let resources = editor.page_resources(page).expect("its resources");
        let fonts = match resources.get(editor.intern(b"Font")) {
            Some(Object::Ref(fonts)) => editor.get(*fonts),
            direct => direct.cloned(),
        };
        let Some(Object::Dict(mut fonts)) = fonts else {
            panic!("a dictionary of fonts");
        };
        let simple = fonts.get(editor.intern(b"F0")).cloned().expect("/F0");
        let mut state = tinker_pdf::Dict::new();
        let selects = Object::Array(vec![simple, Object::Int(20)]);
        state.insert(editor.intern(b"Font"), selects);
        let mut states = tinker_pdf::Dict::new();
        states.insert(editor.intern(b"GF"), Object::Dict(state));
        if !named {
            let simple = editor.intern(b"F0");
            let mut others = tinker_pdf::Dict::new();
            for (name, font) in fonts.iter().filter(|(name, _)| *name != simple) {
                others.insert(*name, font.clone());
            }
            fonts = others;
        }
        let mut resources = tinker_pdf::Dict::new();
        resources.insert(editor.intern(b"Font"), Object::Dict(fonts));
        resources.insert(editor.intern(b"ExtGState"), Object::Dict(states));
        let Some(Object::Dict(mut dict)) = editor.get(page) else {
            panic!("a page is a dictionary");
        };
        dict.insert(editor.intern(b"Resources"), Object::Dict(resources));
        editor.put(page, Object::Dict(dict));
        let bytes = editor.save(&WriteOptions::default());

        let was = objects(&bytes, 0);
        let label = format!("its font named: {named}");
        let changed = edited(
            &label,
            &bytes,
            &[Edit::Font {
                object: 2.into(),
                font: b"C0".to_vec(),
                size: Some(30.0),
            }],
        );
        let is = page_objects::read(&changed.editor(), 0).expect("the page reads");
        for kept in [1, 3] {
            let (was, is) = (run(&was.objects()[kept]), run(&is.objects()[kept]));
            assert_eq!(was.font.name.is_some(), named, "{label}");
            assert!(is.font.name.is_some(), "{label}: a `Tf` names it");
            let unnamed = |run: &TextRun| {
                let mut run = run.clone();
                run.font.name = None;
                run
            };
            assert_eq!(unnamed(was), unnamed(is), "{label}");
        }
    }
}

/// The run at `place` on page 0 of `bytes` given `text`: the codes it then shows
/// it by.
fn given_text(bytes: &[u8], place: usize, text: &str) -> Result<Vec<u32>, EditError> {
    let mut editor = open(bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let edit = Edit::Text {
        object: place.into(),
        text: text.to_string(),
    };
    page_objects::apply(&mut editor, &page, &[edit])?;
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let run = run(&page.objects()[place]);
    assert_eq!(run.text, text);
    Ok(run.glyphs.iter().map(|glyph| glyph.code).collect())
}

/// A run keeps the codes it shows its characters by, where a font has several
/// for one; a character no code stands for alone is shown by the code of the
/// ligature it is in; and one of a run that is not drawn needs no glyph.
#[test]
fn a_run_is_encoded_as_its_font_says() {
    // Two glyphs that say `s`, and one that says `fi`.
    let glyphs = ["s", "s", "fi", "n", "e", "o", " "];
    let own = page_of_both(&glyphs, &["BT /C0 20 Tf 20 200 Td <000200050002> Tj ET"]);
    assert_eq!(given_text(&own, 1, "ness"), Ok(vec![4, 5, 2, 2]));
    let other = page_of_both(&glyphs, &["BT /C0 20 Tf 20 200 Td <00040005> Tj ET"]);
    assert_eq!(given_text(&other, 1, "ness"), Ok(vec![4, 5, 1, 1]));
    assert_eq!(given_text(&other, 1, "fine"), Ok(vec![3, 4, 5]));
    let refused = given_text(&other, 1, "if").expect_err("no code says an `i`");
    assert!(matches!(refused, EditError::NoCode { character: 'i', .. }));

    // A subset holds the glyphs of what the page shows, here `a` and `b`, and
    // no others.
    let subset = |mode: &str| {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()));
        builder.add_page(300.0, 300.0, |page| {
            page.raw(b"BT /F0 20 Tf 20 100 Td (b) Tj ET");
            page.raw(format!("BT /F0 20 Tf {mode} 20 200 Td (a) Tj ET").as_bytes());
        });
        builder.finish()
    };
    assert_eq!(given_text(&subset("0 Tr"), 1, "ab"), Ok(vec![0x61, 0x62]));
    let refused = given_text(&subset("0 Tr"), 1, "abc").expect_err("no glyph draws a `c`");
    assert!(matches!(refused, EditError::NoGlyph { character: 'c', .. }));
    let unseen = given_text(&subset("3 Tr"), 1, "abc");
    assert_eq!(unseen, Ok(vec![0x61, 0x62, 0x63]));
}

/// A run is given text in any kind of font: one whose codes are of one byte and
/// of two, one whose glyphs are procedures, and one that embeds no program and
/// is drawn by whatever face a reader has.
#[test]
fn every_kind_of_font_is_given_text() {
    // Page 3 shows `string` in the font object 4 is.
    let page_in = |font: &str, streams: &[&str], string: &str| {
        let shown = format!("BT /T0 20 Tf 20 200 Td {string} Tj ET");
        let mut out = String::from(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 300 300] >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 10 0 R \
             /Resources << /Font << /T0 4 0 R >> >> >>\nendobj\n",
        );
        out += &format!("4 0 obj\n<< /Type /Font {font} >>\nendobj\n");
        for (number, stream) in (10..).zip([&[shown.as_str()], streams].concat()) {
            out += &format!(
                "{number} 0 obj\n<< /Length {} >>\nstream\n{stream}\nendstream\nendobj\n",
                stream.len()
            );
        }
        out += "trailer\n<< /Size 20 /Root 1 0 R >>\n%%EOF\n";
        out.into_bytes()
    };

    let mixed = "/Subtype /Type0 /BaseFont /Mixed /Encoding 11 0 R /ToUnicode 12 0 R \
        /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Mixed /DW 500 \
        /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>]";
    let spaces = "2 begincodespacerange <20> <7e> <8140> <fefe> endcodespacerange";
    let encoding = format!(
        "/CMapName /Mixed def begincmap {spaces} \
         2 begincidrange <20> <7e> 1 <8140> <817e> 200 endcidrange endcmap"
    );
    let says =
        format!("begincmap {spaces} 2 beginbfchar <41> <0041> <8141> <3042> endbfchar endcmap");
    let bytes = page_in(mixed, &[&encoding, &says], "<41>");
    let codes = given_text(&bytes, 0, "A\u{3042}A\u{3042}");
    assert_eq!(codes, Ok(vec![0x41, 0x8141, 0x41, 0x8141]));

    let type3 = "/Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] \
        /CharProcs << /a 11 0 R /b 11 0 R >> /Encoding << /Differences [97 /a /b /c] >> \
        /FirstChar 97 /LastChar 99 /Widths [500 600 700]";
    let bytes = page_in(type3, &["500 0 d0 0 0 400 700 re f"], "(a)");
    assert_eq!(given_text(&bytes, 0, "bab"), Ok(vec![98, 97, 98]));
    let refused = given_text(&bytes, 0, "abc").expect_err("no procedure draws a `c`");
    assert!(matches!(refused, EditError::NoGlyph { character: 'c', .. }));

    let absent = "/Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding";
    let bytes = page_in(absent, &[], "(a)");
    assert_eq!(given_text(&bytes, 0, "\u{20AC}1"), Ok(vec![0x80, 0x31]));
}

/// **A character the run's font cannot show is refused by name** (ED-01.13), the
/// font named with it, whether it has no code for it or no glyph; so is a run
/// whose glyphs nothing says the text of, asked to be shown in another font; and
/// a refusal, like a run given the text and the font it has, leaves the editor
/// as it was.
#[test]
fn a_character_the_font_cannot_draw_is_refused_by_name() {
    let object = || ObjectId::from(1);
    let text = |text: &str| Edit::Text {
        object: object(),
        text: text.to_string(),
    };
    let font = |font: &[u8], size: Option<f64>| Edit::Font {
        object: object(),
        font: font.to_vec(),
        size,
    };
    let no_code = |character: char, font: &str| EditError::NoCode {
        object: object(),
        character,
        font: font.to_string(),
    };
    let simple = "BT /F0 20 Tf 20 200 Td [(node) -200 (s)] TJ ET";
    let unmapped = "BT /C0 20 Tf 20 200 Td <00010107> Tj ET";
    let gone = "BT /Gone 20 Tf 20 200 Td (nodes) Tj ET";
    // As many operands as the interpreter lets the earliest go of.
    let long = format!(
        "BT /F0 20 Tf 20 200 Td [(no){}(des)] TJ ET",
        " 1".repeat(1 << 17)
    );
    let six = &GLYPHS[..6];
    let cases: Vec<(&str, Vec<Edit>, EditError, &str)> = vec![
        (
            simple,
            vec![text("no\u{2603}")],
            no_code('\u{2603}', "Curvy"),
            "object 1: the font Curvy has no code for '\u{2603}'",
        ),
        (
            simple,
            vec![font(b"C0", None), text("nodz")],
            no_code('z', "CurvyCid"),
            "object 1: the font CurvyCid has no code for 'z'",
        ),
        (
            unmapped,
            vec![font(b"F0", None)],
            EditError::NoText { object: object() },
            "object 1 shows a glyph nothing says the text of",
        ),
        (
            gone,
            vec![text("node")],
            no_code('n', "Gone"),
            "object 1: the font Gone has no code for 'n'",
        ),
        (
            simple,
            vec![font(b"Gone", None)],
            EditError::NoSuchResource {
                object: object(),
                name: b"Gone".to_vec(),
            },
            "object 1 has no resource /Gone",
        ),
        (
            simple,
            vec![font(b"F0", Some(f64::NAN))],
            EditError::BadNumber { object: object() },
            "a number asked for object 1 is not one it can take",
        ),
        (
            &long,
            vec![font(b"F0", Some(10.0))],
            EditError::PartlyRead { object: object() },
            "object 1 has more operands than are read of one",
        ),
        (
            "q 9 0 0 9 9 9 cm /Im0 Do Q",
            vec![text("node")],
            EditError::NotText { object: object() },
            "object 1 shows no text",
        ),
        (
            "q 9 0 0 9 9 9 cm /Im0 Do Q",
            vec![text("")],
            EditError::NotText { object: object() },
            "object 1 shows no text",
        ),
    ];
    for (drawn, edits, refused, said) in cases {
        let mut editor = open(&page_of_both(six, &[drawn])).editor();
        let page = page_objects::read(&editor, 0).expect("the page reads");
        assert_eq!(refused.to_string(), said);
        let applied = page_objects::apply(&mut editor, &page, &edits);
        assert_eq!(applied, Err(refused), "{drawn}");
        assert!(!editor.is_dirty(), "{drawn}");
    }

    // What the run is already, and what a later edit takes back.
    let mut editor = open(&page_of_both(six, &[simple])).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    for edits in [
        vec![text("nodes")],
        vec![font(b"F0", None)],
        vec![font(b"F0", Some(20.0))],
        vec![
            text("n"),
            font(b"C0", Some(3.0)),
            text("nodes"),
            font(b"F0", None),
        ],
    ] {
        let applied = page_objects::apply(&mut editor, &page, &edits);
        assert_eq!(applied, Ok(Applied::default()), "{edits:?}");
        assert!(!editor.is_dirty(), "{edits:?}");
    }

    // A run read only in part may be given other text, the whole of it.
    let edited = edited("in part", &page_of_both(six, &[&long]), &[text("done")]);
    let is = page_objects::read(&edited.editor(), 0).expect("the page reads");
    assert_eq!(run(&is.objects()[1]).text, "done");
}

/// A document of 300-point pages, each drawing the parts given for it, with
/// everything [`page_with_modes`] registers.
fn pages_of(pages: &[&[&str]]) -> Vec<u8> {
    let mut builder = builder_with_modes();
    for parts in pages {
        builder.add_page(300.0, 300.0, |page| {
            for part in *parts {
                page.raw(part.as_bytes());
            }
        });
    }
    builder.finish()
}

fn moved(object: impl Into<ObjectId>, before: impl Into<ObjectId>) -> Edit {
    Edit::Move {
        object: object.into(),
        before: before.into(),
    }
}

fn inserted(before: impl Into<ObjectId>, copy: ObjectCopy) -> Edit {
    Edit::Insert {
        before: before.into(),
        content: Inserted::Object(copy),
    }
}

fn written(before: impl Into<ObjectId>, operators: &str) -> Edit {
    Edit::Insert {
        before: before.into(),
        content: Inserted::Operators(operators.as_bytes().to_vec()),
    }
}

/// Page `index` of `bytes`, whose object `object` is to be drawn elsewhere.
#[track_caller]
fn copied(bytes: &[u8], index: u32, object: impl Into<ObjectId>) -> ObjectCopy {
    let object = object.into();
    let copy = objects(bytes, index).copy(&object);
    copy.unwrap_or_else(|| panic!("page {index} draws no {object}"))
}

/// The state a page is in where what [`inserting_renders_as_the_page_built_with_it`]
/// copies is drawn, which none of it sets itself.
const OF_ITS_OWN: &str = "0.3 0.2 0.7 rg 0 0.4 0.4 RG 2 w 1 J 0.5 Tc 80 Tz /GS0 gs";

/// **A page with an object of another inserted draws as the page built with
/// it** (ED-01.14): A and C, with B between them read from another page, for
/// every kind of B, against one page that draws the three, in the state B was
/// drawn in: the same picture to the byte, every operator of A and of C as it
/// was, and the text and the objects in the order drawn.
#[test]
fn inserting_renders_as_the_page_built_with_it() {
    for (label, drawn) in EACH {
        let bytes = pages_of(&[&[BEFORE, AFTER], &[AFTER, OF_ITS_OWN, drawn]]);
        let mut editor = open(&bytes).editor();
        let reader = Reader::new(&editor).expect("a reader");
        let page = reader.page(0).expect("the page reads");
        let copy = reader.page(1).expect("the other").copy(&2.into());
        let edits = [inserted(2, copy.expect("the page draws it"))];
        page_objects::apply(&mut editor, &page, &edits).expect("it applies");
        for mode in [WriteMode::Incremental, WriteMode::Rewrite] {
            let options = WriteOptions {
                mode,
                ..WriteOptions::default()
            };
            let saved = editor.save(&options);
            let document = authored(label, Handed::from(saved).with_copies(editor.copies()));
            content_grammar_support::holds(label, &document, 0);
            let built = pages_of(&[&[BEFORE, "q", OF_ITS_OWN, drawn, "Q", AFTER]]);
            draws_as(label, &document, &built);
            assert_eq!(characters(&document), characters(&open(&built)), "{label}");
            let was = content(&open(&bytes), 0);
            keeps_the_rest(label, &was, &content(&document, 0), AFTER, AFTER);
            assert_eq!(
                content(&document, 1),
                content(&open(&bytes), 1),
                "{label}: the page it was read from is as it was"
            );
            let is = page_objects::read(&document.editor(), 0).expect("the page reads");
            let kinds = |page: &PageObjects| -> Vec<&'static str> {
                page.objects().iter().map(kind).collect()
            };
            assert_eq!(kinds(&is), kinds(&objects(&built, 0)), "{label}");
        }
    }
}

/// **A page reordered draws as the page built in that order** (ED-01.14): every
/// kind of object moved to be the first drawn and to be the last, taking along
/// the state it was drawn in; the same picture to the byte, and every operator
/// of what was not moved as it was.
#[test]
fn reordering_renders_as_the_page_built_in_that_order() {
    const PLAIN: &str = "0 Tc 100 Tz";
    for (label, drawn) in EACH {
        let bytes = pages_of(&[&[BEFORE, OF_ITS_OWN, drawn, PLAIN, AFTER]]);
        let by_itself = format!("q 1 0 0 rg {OF_ITS_OWN} {drawn} Q");
        let rest = format!("q {OF_ITS_OWN} {PLAIN} {AFTER} Q");
        let (by_itself, rest) = (by_itself.as_str(), rest.as_str());
        for (place, built) in [
            (0, [by_itself, BEFORE, rest]),
            (5, [BEFORE, rest, by_itself]),
        ] {
            let is = edited(label, &bytes, &[moved(2, place)]);
            let built = pages_of(&[&built]);
            draws_as(label, &is, &built);
            assert_eq!(characters(&is), characters(&open(&built)), "{label}");
            let text = String::from_utf8_lossy(&content(&is, 0)).into_owned();
            for kept in [BEFORE, OF_ITS_OWN, PLAIN, AFTER] {
                assert!(text.contains(kept), "{label}, to {place}: {text}");
            }
        }
    }
}

/// An object moved to where it is already stays there: before itself, or before
/// what is drawn next; nothing is written, and what else the list asks of it is
/// done where it is.
#[test]
fn a_move_to_its_own_place_writes_nothing() {
    for (label, drawn) in EACH {
        let bytes = page_of(&[BEFORE, drawn, AFTER]);
        let mut editor = open(&bytes).editor();
        let page = page_objects::read(&editor, 0).expect("the page reads");
        for edits in [
            vec![moved(2, 2)],
            vec![moved(2, 3)],
            vec![moved(2, 0), moved(2, 5), moved(2, 3)],
            (0..5).map(|object| moved(object, object + 1)).collect(),
        ] {
            let applied = page_objects::apply(&mut editor, &page, &edits);
            assert_eq!(applied, Ok(Applied::default()), "{label}");
            assert!(!editor.is_dirty(), "{label}");
        }
    }
    let bytes = page_of(&[BEFORE, "0 0.5 0 rg 100 60 60 40 re f", AFTER]);
    let grey = || changing(&[Change::Fill(ObjectColor::Gray(0.5))]);
    let moved_too = [grey(), vec![moved(2, 3)]].concat();
    let is = edited("recoloured where it is", &bytes, &moved_too);
    let only = edited("recoloured", &bytes, &grey());
    assert_eq!(content(&is, 0), content(&only, 0));
}

/// A page whose objects are drawn in a state each takes over from the ones
/// before it: what the page writes for each, and what draws the same on a page
/// that draws nothing else, `@` for the matrix a run was read at.
const TAKING_OVER: [(&str, &str); 14] = [
    (
        "1 0 0 rg 0 0.5 0 RG 3 w 20 20 100 60 re B",
        "1 0 0 rg 0 0.5 0 RG 3 w 20 20 100 60 re B",
    ),
    (
        "/GS0 gs 40 40 60 70 re f",
        "1 0 0 rg /GS0 gs 40 40 60 70 re f",
    ),
    (
        "q 0 0 1 rg BT /F0 18 Tf 0.5 Tc 90 Tz 22 TL 20 150 Td (one ) Tj",
        "0 0 1 rg /GS0 gs BT /F0 18 Tf 0.5 Tc 90 Tz @ (one ) Tj ET",
    ),
    (
        "0 1 1 rg [(tw) -200 (o )] TJ",
        "0 1 1 rg /GS0 gs BT /F0 18 Tf 0.5 Tc 90 Tz @ [(tw) -200 (o )] TJ ET",
    ),
    (
        "1 Tr 0.5 w 3 0.2 (three ) \"",
        "0 0.5 0 RG 0.5 w /GS0 gs BT /F0 18 Tf 0.2 Tc 3 Tw 90 Tz 1 Tr @ (three ) Tj ET",
    ),
    (
        "0 Tr T* /C0 14 Tf 4 Ts <000300040005> Tj",
        "0 1 1 rg /GS0 gs BT /C0 14 Tf 0.2 Tc 3 Tw 90 Tz 4 Ts @ <000300040005> Tj ET",
    ),
    (
        "ET Q q 60 0 0 40 150 20 cm /Im0 Do Q",
        "/GS0 gs 60 0 0 40 150 20 cm /Im0 Do",
    ),
    (
        "q 150 90 100 60 re W n 0.5 g 140 80 60 60 re f",
        "/GS0 gs 150 90 100 60 re W n 0.5 g 140 80 60 60 re f",
    ),
    ("/Sh0 sh", "/GS0 gs 150 90 100 60 re W n /Sh0 sh"),
    ("Q 0.2 g /Fm0 Do", "/GS0 gs 0.2 g /Fm0 Do"),
    (
        "q 2 0 0 2 100 100 cm /Shade gs 0 0 1 rg 45 20 50 60 re f",
        "/GS0 gs 2 0 0 2 100 100 cm /Shade gs 0 0 1 rg 45 20 50 60 re f",
    ),
    (
        "1 0 0 1 -40 0 cm [2 1] 0 d 0 J 60 30 m 90 70 l S",
        "/GS0 gs 2 0 0 2 100 100 cm /Shade gs 1 0 0 1 -40 0 cm 0 0.5 0 RG 3 w \
         [2 1] 0 d 60 30 m 90 70 l S",
    ),
    (
        "Q /Pattern cs /Tile scn 20 200 90 60 re f",
        "/GS0 gs /Pattern cs /Tile scn 20 200 90 60 re f",
    ),
    (
        "q 30 0 0 20 200 100 cm BI /W 2 /H 1 /BPC 8 /CS /G ID a~ EI Q",
        "/GS0 gs 30 0 0 20 200 100 cm BI /W 2 /H 1 /BPC 8 /CS /G ID a~ EI",
    ),
];

/// Pages of 300 points with everything here registered, `/Shade`, a graphics
/// state that masks by a shape drawn in the state it is set in, and `/Tile`, a
/// tiling pattern, besides.
fn shaded_pages_of(pages: &[&[&str]]) -> Vec<u8> {
    let mut builder = builder_with_modes();
    assert!(builder.add_form(
        b"Shape",
        &FormXObject {
            bbox: [0.0, 0.0, 100.0, 100.0],
            matrix: None,
            group: Some(TransparencyGroup {
                color_space: DeviceSpace::Gray,
                isolated: true,
                knockout: false,
            }),
            content: b"50 10 m 100 60 l 20 90 l h f 0 0 40 100 re S",
        }
    ));
    assert!(builder.add_ext_gstate(
        b"Shade",
        &ExtGState {
            soft_mask: Some(StateMask::Group {
                kind: MaskKind::Alpha,
                form: b"Shape",
                backdrop: None,
                transfer: None,
            }),
            ..ExtGState::default()
        }
    ));
    assert!(builder.add_tiling_pattern(
        b"Tile",
        &TilingPattern {
            bbox: [0.0, 0.0, 10.0, 10.0],
            x_step: 12.0,
            y_step: 11.0,
            matrix: Some([1.0, 0.2, 0.0, 1.0, 3.0, 4.0]),
            tiling_type: TilingType::ConstantSpacing,
            content: b"1 0 1 rg 1 1 6 7 re f",
        }
    ));
    for parts in pages {
        builder.add_page(300.0, 300.0, |page| {
            for part in *parts {
                page.raw(part.as_bytes());
            }
        });
    }
    builder.finish()
}

/// What draws each object of a page of [`TAKING_OVER`] by itself.
fn by_themselves(page: &PageObjects) -> Vec<String> {
    let drawn = page.objects().iter().zip(TAKING_OVER);
    let alone = drawn.map(|(object, (_, alone))| {
        let matrix = match &object.kind {
            ObjectKind::Text(run) => run.text_matrix.map(|number| number.to_string()),
            _ => Default::default(),
        };
        let placed = format!("{} Tm", matrix.join(" "));
        format!("q {} Q", alone.replace('@', &placed))
    });
    alone.collect()
}

/// Asserts `is` draws page 0 of `built` at one pixel for two points.
#[track_caller]
fn looks_as(label: &str, is: &Document, built: &[u8]) {
    let small = RenderOptions {
        scale: 0.5,
        ..RenderOptions::default()
    };
    let of = |document: &Document| document.page(0).expect("the page").render(&small);
    same_picture(of(&open(built)), of(is), label);
}

/// **Every object of a page may go anywhere among the others** and takes its
/// state along, however it came by it: each of [`TAKING_OVER`] in every gap
/// between them draws as the page built in that order from each by itself. The
/// one place that cannot take most of them is inside a clip that would cut them,
/// which is refused by name.
#[test]
fn an_object_takes_its_state_wherever_it_goes() {
    let parts = TAKING_OVER.map(|(drawn, _)| drawn);
    let bytes = shaded_pages_of(&[&parts]);
    let page = objects(&bytes, 0);
    assert_eq!(page.objects().len(), parts.len());
    let alone = by_themselves(&page);
    let in_order = |order: &[usize]| {
        let parts: Vec<&str> = order.iter().map(|at| alone[*at].as_str()).collect();
        shaded_pages_of(&[&parts])
    };
    let every: Vec<usize> = (0..parts.len()).collect();
    draws_as("as it is", &open(&bytes), &in_order(&every));

    let mut refused = Vec::new();
    for object in 0..parts.len() {
        for before in 0..=parts.len() {
            if before == object || before == object + 1 {
                continue;
            }
            let label = format!("{object} before {before}");
            let mut editor = open(&bytes).editor();
            let read = page_objects::read(&editor, 0).expect("the page reads");
            match page_objects::apply(&mut editor, &read, &[moved(object, before)]) {
                Ok(_) => {}
                Err(EditError::Clipped { before: at }) => {
                    assert_eq!(at, before.into(), "{label}");
                    refused.push((object, before));
                    continue;
                }
                Err(other) => panic!("{label}: {other}"),
            }
            let saved = editor.save(&WriteOptions::default());
            let is = authored(&label, Handed::from(saved).with_copies(editor.copies()));
            content_grammar_support::holds(&label, &is, 0);
            let mut order: Vec<usize> = every.iter().copied().filter(|at| *at != object).collect();
            order.insert(before - usize::from(before > object), object);
            looks_as(&label, &is, &in_order(&order));
        }
    }
    // All but the inline image, which stands inside it.
    let outside = (0..13).filter(|object| ![7, 8].contains(object));
    let cut: Vec<(usize, usize)> = outside.map(|object| (object, 8)).collect();
    assert_eq!(refused, cut);
}

/// `bytes` with every name of `names` that page `index` uses called by the
/// other of its pair: in its content, and in resources of its own.
fn renamed(bytes: &[u8], index: u32, names: &[(&str, &str)]) -> Vec<u8> {
    let mut editor = open(bytes).editor();
    let page = editor.page_ref(index).expect("the page");
    let another = |name: &str| {
        let pair = names.iter().find(|(from, _)| *from == name);
        pair.map_or(name, |(_, to)| to).to_string()
    };
    let resources = editor.page_resources(page).expect("its resources");
    let mut own = Dict::new();
    for (category, table) in resources.iter() {
        let resolved = Resolve::resolve(&editor, table);
        let Some(table) = resolved.as_dict() else {
            own.insert(*category, table.clone());
            continue;
        };
        let mut called = Dict::new();
        for (name, entry) in table.iter() {
            let name = editor.document().name_bytes(*name).expect("a name");
            let name = another(std::str::from_utf8(&name).expect("ASCII"));
            called.insert(editor.intern(name.as_bytes()), entry.clone());
        }
        own.insert(*category, Object::Dict(called));
    }
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("a page");
    };
    dict.insert(tinker_pdf_cos::Name::RESOURCES, Object::Dict(own));
    editor.put(page, Object::Dict(dict));
    for stream in editor.page_contents(page) {
        let was = editor.stream_bytes(stream).expect("its content");
        let was = String::from_utf8(was).expect("ASCII");
        // No name is written but before white space.
        let words = was.split_inclusive(char::is_whitespace).map(|word| {
            let name = word.trim_end().strip_prefix('/');
            name.map_or(word.to_string(), |name| {
                format!("/{}{}", another(name), &word[name.len() + 1..])
            })
        });
        let data = words.collect::<String>().into_bytes();
        let dict = Dict::new();
        editor.put_stream(stream, StreamData { dict, data });
    }
    let saved = editor.save(&WriteOptions::default());
    written_support::rewritten("renamed", bytes, Handed::from(saved.clone()));
    saved
}

/// **A copy draws what it did on any page**, whatever the page it is drawn on
/// calls things: every object of [`TAKING_OVER`] read from a page whose fonts,
/// graphics states and patterns go by each other's names or by names of their
/// own, and drawn before everything on the page, inside a text object and after
/// everything.
#[test]
fn a_copy_takes_its_state_and_its_resources_along() {
    let parts = TAKING_OVER.map(|(drawn, _)| drawn);
    let same = shaded_pages_of(&[&parts, &parts]);
    let names = [
        ("F0", "C0"),
        ("C0", "F0"),
        ("GS0", "Shade"),
        ("Shade", "GS0"),
        ("Tile", "Tile2"),
        ("Im0", "Fm0"),
        ("Fm0", "Im0"),
        ("Sh0", "Shaded"),
    ];
    let bytes = renamed(&same, 1, &names);
    let swapped = open(&bytes);
    same_picture(
        pictures(&swapped, 0)[0].clone(),
        pictures(&swapped, 1)[0].clone(),
        "renamed",
    );
    let alone = by_themselves(&objects(&bytes, 0));
    for object in 0..parts.len() {
        for before in [0, 4, parts.len()] {
            let label = format!("{object} copied before {before}");
            let mut editor = open(&bytes).editor();
            let reader = Reader::new(&editor).expect("a reader");
            let read = reader.page(0).expect("the page reads");
            let copy = reader.page(1).expect("the other").copy(&object.into());
            let edits = [inserted(before, copy.expect("the page draws it"))];
            page_objects::apply(&mut editor, &read, &edits)
                .unwrap_or_else(|refused| panic!("{label}: {refused}"));
            let saved = editor.save(&WriteOptions::default());
            let handed = Handed::from(saved).with_copies(editor.copies());
            let is = written_support::rewritten(&label, &bytes, handed);
            content_grammar_support::holds(&label, &is, 0);
            let mut order: Vec<&str> = alone.iter().map(String::as_str).collect();
            order.insert(before, &alone[object]);
            looks_as(&label, &is, &shaded_pages_of(&[&order]));
        }
    }
}

/// What `edits` make of page 0 of `bytes`, as its content reads.
#[track_caller]
fn written_as(label: &str, bytes: &[u8], edits: &[Edit]) -> String {
    let mut editor = open(bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    page_objects::apply(&mut editor, &page, edits)
        .unwrap_or_else(|refused| panic!("{label}: {refused}"));
    let saved = editor.save(&WriteOptions::default());
    let handed = Handed::from(saved).with_copies(editor.copies());
    let is = written_support::rewritten(label, bytes, handed);
    content_grammar_support::holds(label, &is, 0);
    String::from_utf8(content(&is, 0)).expect("ASCII")
}

/// Asserts `edits` of page 0 of `bytes` are refused so, and write nothing.
#[track_caller]
fn refused_as(label: &str, bytes: &[u8], edits: &[Edit], refused: EditError) {
    let mut editor = open(bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let applied = page_objects::apply(&mut editor, &page, edits);
    assert_eq!(applied, Err(refused), "{label}");
    assert!(!editor.is_dirty(), "{label}");
}

/// **An object moved stays in its marked content** (14.6): a sequence whose
/// objects all go to one place goes with them, brackets and all; one that says
/// nothing of itself is opened again where some of them go; and one that says
/// which it is, or what it stands for, is never parted.
#[test]
fn a_move_takes_marked_content_along() {
    let bytes = page_of(&[
        "0.9 g 0 0 300 300 re f",
        "/P <</MCID 0>> BDC 0 0 1 rg 20 20 90 90 re f",
        "BT /F0 14 Tf 30 150 Td (in it) Tj ET EMC",
        "/Span <</ActualText (said)>> BDC 1 0 0 rg 120 20 30 30 re f EMC",
        "/Note BMC 0 1 0 rg 160 20 30 30 re f",
        "200 20 30 30 re f EMC",
        "BT /F0 14 Tf 30 250 Td (one ) Tj /Note BMC (two ) Tj EMC (three ) Tj ET",
    ]);
    let end = 9;
    for (label, edits, count, tail) in [
        (
            "all of a sequence",
            vec![moved(1, end), moved(2, end)],
            [("/P <</MCID 0>> BDC", 1), ("/Note BMC", 2)],
            "/P <</MCID 0>> BDC\nq\n0 0 1 rg\n 20 20 90 90 re f\nQ\nq\n0 0 1 rg\nBT\n\
             1 0 0 1 30 150 Tm\n (in it) Tj\nET\nQ\nEMC\n",
        ),
        (
            "all that a sequence draws",
            vec![moved(3, end)],
            [("/ActualText", 1), ("EMC", 4)],
            "/Span <</ActualText (said)>> BDC\nq\n1 0 0 rg\n 120 20 30 30 re f\nQ\nEMC\n",
        ),
        (
            "all that is left of a sequence",
            vec![moved(4, end), Edit::Remove { object: 5.into() }],
            [("/Note BMC", 2), ("EMC", 4)],
            "/Note BMC\nq\n 160 20 30 30 re f\nQ\nEMC\n",
        ),
        (
            "some of a sequence",
            vec![moved(4, end)],
            [("/Note BMC", 3), ("EMC", 5)],
            "/Note BMC\nq\n 160 20 30 30 re f\nQ\nEMC\n",
        ),
        (
            "out of a text object",
            vec![moved(7, end)],
            [("/Note BMC", 2), ("EMC", 4)],
            "/Note BMC\nq\nBT\n1 0 0 1 61.36 250 Tm\n (two ) Tj\nET\nQ\nEMC\n",
        ),
    ] {
        let is = written_as(label, &bytes, &edits);
        for (bracket, times) in count {
            assert_eq!(
                is.matches(bracket).count(),
                times,
                "{label}: {bracket} in {is}"
            );
        }
        assert!(is.trim_end().ends_with(tail.trim_end()), "{label}: {is}");
    }

    // Into a sequence, it is drawn in it; and past its end, or before its
    // beginning, it is not.
    let is = written_as("into a sequence", &bytes, &[moved(0, 2)]);
    let inside = "BDC 0 0 1 rg 20 20 90 90 re f\nq\n0.9 g\n 0 0 300 300 re f\nQ\nBT";
    assert!(is.contains(inside), "{is}");
    let is = written_as("between two", &bytes, &[moved(0, 3)]);
    let between = "(in it) Tj ET EMC\nq\n0.9 g\n 0 0 300 300 re f\nQ\n/Span";
    assert!(is.contains(between), "{is}");

    let shared = |object: usize| EditError::SharedSequence {
        object: object.into(),
    };
    refused_as("one of two", &bytes, &[moved(1, end)], shared(1));
    refused_as("the other", &bytes, &[moved(2, 0)], shared(2));
    let parted = [moved(1, end), moved(0, end), moved(2, end)];
    refused_as("with one between", &bytes, &parted, shared(1));
    assert_eq!(
        shared(1).to_string(),
        "object 1 shares a marked-content sequence that cannot be parted"
    );
}

/// A copy is drawn in what the object's marked content says of it wherever it
/// is drawn: its layers, a hidden one too, and the text it stands for where it
/// is all of what does; but under no `/MCID`, which names one sequence of a page
/// (14.7.4.2).
#[test]
fn a_copy_is_drawn_in_the_marked_content_it_can_be() {
    let mut builder = builder();
    let hidden = builder.add_layer("Hidden", false).expect("a layer");
    builder.add_page(300.0, 300.0, |page| page.raw(BEFORE.as_bytes()));
    builder.add_page(300.0, 300.0, |page| {
        page.raw(b"/P <</MCID 0>> BDC 0 0 1 rg 20 20 90 90 re f EMC");
        page.raw(b"/Span <</ActualText (said) /MCID 1>> BDC 5 5 9 9 re f EMC");
        page.raw(b"/Span <</ActualText (said)>> BDC 20 20 30 30 re f EMC");
        page.raw(b"/Span <</Alt (both)>> BDC 60 20 30 30 re f 90 20 30 30 re f EMC");
        page.raw(b"/P <</MCID 2>> BDC /Note BMC 9 9 9 9 re f EMC EMC");
        assert!(page.optional(hidden, |page| page.raw(b"1 1 0 rg 160 100 30 30 re f")));
    });
    let bytes = builder.finish();
    for (object, opened) in [
        (0, vec![]),
        (1, vec![]),
        (2, vec!["/Span <</ActualText (said)>> BDC"]),
        (3, vec![]),
        (4, vec![]),
        (5, vec!["/Note BMC"]),
        (6, vec!["/OC /OC0 BDC"]),
    ] {
        let label = format!("a copy of {object}");
        let mut editor = open(&bytes).editor();
        let reader = Reader::new(&editor).expect("a reader");
        let page = reader.page(0).expect("the page reads");
        let copy = reader.page(1).expect("the other").copy(&object.into());
        let edit = inserted(2, copy.expect("the page draws it"));
        page_objects::apply(&mut editor, &page, &[edit])
            .unwrap_or_else(|refused| panic!("{label}: {refused}"));
        let saved = editor.save(&WriteOptions::default());
        let is = authored(&label, Handed::from(saved).with_copies(editor.copies()));
        content_grammar_support::holds(&label, &is, 0);
        let text = String::from_utf8(content(&is, 0)).expect("ASCII");
        let brackets: Vec<&str> = text
            .lines()
            .filter(|line| line.ends_with("BDC") || line.ends_with("BMC"))
            .map(str::trim)
            .collect();
        assert_eq!(brackets, opened, "{label}: {text}");
        let read = page_objects::read(&is.editor(), 0).expect("the page reads");
        let hides = read.objects()[2].hidden_by.as_deref();
        assert_eq!(hides, (object == 6).then_some("Hidden"), "{label}");
    }
}

/// The places nothing can be drawn in, or not the object that is to be, are
/// refused by name: under a clip, in a hidden layer, inside a path or before one
/// that goes on from the last, in a text object that clips as one or inside a
/// sequence opened in it, under 64 saved states, and past the end.
#[test]
fn a_place_that_cannot_take_it_is_refused() {
    let mut layered = builder();
    let hidden = layered.add_layer("Hidden", false).expect("a layer");
    layered.add_page(300.0, 300.0, |page| {
        page.raw(b"0 0 9 9 re f");
        let hides = |page: &mut tinker_pdf::PageBuilder| {
            page.raw(b"1 1 0 rg 160 100 30 30 re f 5 5 9 9 re f");
        };
        assert!(page.optional(hidden, hides));
    });
    let layered = layered.finish();
    let deep = format!(
        "0 0 9 9 re f {} 1 1 5 5 re f 2 2 5 5 re f {}",
        "q ".repeat(64),
        "Q ".repeat(64)
    );
    let clipped = "0 0 9 9 re f q 50 50 60 60 re W n 0 0 99 99 re f 9 9 99 99 re f Q";
    let round = "0 0 9 9 re f q 50 50 m 99 50 l 70 99 l h W n 0 0 99 99 re f 9 9 99 99 re f Q";
    let path = "0 0 9 9 re f 20 20 5 5 re /Im0 Do 30 20 5 5 re f";
    let leans = "0 0 9 9 re f 10 10 50 50 re f 60 60 70 70 v S";
    let text = "0 0 9 9 re f BT /F0 20 Tf 5 Tr 20 20 Td (one) Tj (two) Tj ET 0 0 99 99 re f";
    let sequence = "0 0 9 9 re f BT /F0 20 Tf 20 20 Td /P BMC (one) Tj (two) Tj EMC ET";
    let at = |place: usize| ObjectId::from(place);
    for (label, bytes, before, refused, said) in [
        (
            "a clip",
            page_of(&[clipped]),
            at(2),
            EditError::Clipped { before: at(2) },
            "a clip before object 2 would cut what is drawn there",
        ),
        (
            "a clip of another shape",
            page_of(&[round]),
            at(2),
            EditError::Clipped { before: at(2) },
            "a clip before object 2 would cut what is drawn there",
        ),
        (
            "a hidden layer",
            layered,
            at(2),
            EditError::Hidden { before: at(2) },
            "a hidden layer stands round the place before object 2",
        ),
        (
            "a path",
            page_of(&[path]),
            at(2),
            EditError::Entangled { object: at(2) },
            "object 2 cannot be taken apart from what is drawn around it",
        ),
        (
            "a path that goes on",
            page_of(&[leans]),
            at(2),
            EditError::Entangled { object: at(2) },
            "object 2 cannot be taken apart from what is drawn around it",
        ),
        (
            "text that clips",
            page_of(&[text]),
            at(2),
            EditError::ClippingText { object: at(2) },
            "the text object of object 2 clips as one",
        ),
        (
            "a sequence in a text object",
            page_of(&[sequence]),
            at(2),
            EditError::SplitsSequence { object: at(2) },
            "object 2 stands in marked content opened inside its text object",
        ),
        (
            "64 saved states",
            page_of(&[&deep]),
            at(2),
            EditError::TooDeep { object: at(2) },
            "object 2 would be drawn too deep to be read",
        ),
        (
            "past the end",
            page_of(&["0 0 9 9 re f /Fm0 Do"]),
            at(3),
            EditError::NoSuchObject { object: at(3) },
            "the page draws no object 3",
        ),
    ] {
        assert_eq!(refused.to_string(), said, "{label}");
        let edits = [Edit::Insert {
            before: before.clone(),
            content: Inserted::Operators(b"0 0 300 300 re f".to_vec()),
        }];
        refused_as(label, &bytes, &edits, refused.clone());
        // What is moved there is refused as well; nothing lets out of it what
        // comes from elsewhere.
        refused_as(label, &bytes, &[moved(0, before)], refused);
    }

    // What the clip holds may be drawn under it, and anything where it holds the
    // page: a rectangle past every side of it cuts nothing.
    let inside = [
        written(2, "60 60 20 20 re f"),
        written(2, "70 70 30 30 re f"),
    ];
    written_as("inside a clip", &page_of(&[clipped]), &inside);
    let page = "0 0 9 9 re f q -1 -1 302 302 re W n 0 0 99 99 re f 9 9 99 99 re f Q";
    let whole = [written(2, "0 0 300 300 re f"), written(2, "/Sh0 sh")];
    written_as("a clip to the page", &page_of(&[page]), &whole);
}

/// **Operators a caller writes are drawn as if they began the page**: in the
/// state a page begins with whatever is in force where they go, in a text object
/// among its runs too, and with nothing of theirs in force after them.
#[test]
fn operators_written_begin_in_the_state_of_a_page() {
    let state = "0 0.5 0 rg 1 0 0 RG 4 w 1 J [5 3] 0 d 3 Tc 5 Tw 70 Tz 19 TL 4 Ts 1 Tr /GS0 gs";
    let around = "BT /F0 16 Tf 20 150 Td (Before) Tj";
    let after = "(after) Tj";
    let below = "0 -20 Td (below) Tj ET";
    for (label, operators) in [
        ("a path", "30 100 100 90 re B"),
        (
            "one that sets some of it",
            "0 0 1 RG 2 w 30 100 100 90 re S",
        ),
        (
            "text over two lines",
            "BT /F0 20 Tf 40 140 Td (first) Tj T* (second) Tj ET",
        ),
        (
            "text by quotes",
            "BT /F0 20 Tf 40 140 Td 25 TL (first) Tj (second) ' 1 2 (th ird) \" ET",
        ),
        ("a form", "/Fm0 Do"),
        ("an image", "q 60 0 0 40 40 120 cm /Im0 Do Q"),
        (
            "a colour space of the page's",
            "/Spot cs 0.5 scn 30 100 100 90 re f",
        ),
        ("a state of the page's", "/GX gs 1 g 30 100 100 90 re f"),
        (
            "a clip of their own",
            "40 110 60 60 re W n 0 0 200 200 re f",
        ),
        ("two of them", "30 100 20 90 re f 0.5 g 60 100 20 90 re f"),
    ] {
        let bytes = page_with_modes(&[state, around, after, below]);
        let is = edited(label, &bytes, &[written(1, operators)]);
        let built = page_with_modes(
            &[
                "q",
                state,
                around,
                "ET Q q",
                operators,
                "Q q",
                state,
                "BT /F0 16 Tf 1 0 0 1 @ Tm",
                after,
                "1 0 0 1 20 150 Tm",
                below,
                "Q",
            ]
            .map(|part| part.replace('@', &pen_after(&bytes)))
            .each_ref()
            .map(String::as_str),
        );
        draws_as(label, &is, &built);
        let text = String::from_utf8(content(&is, 0)).expect("ASCII");
        assert!(text.contains(operators), "{label}: {text}");
    }
}

/// Where the second run of page 0 of `bytes` stands, `x y`.
fn pen_after(bytes: &[u8]) -> String {
    let [_, _, _, _, x, y] = run(&objects(bytes, 0).objects()[1]).text_matrix;
    format!("{x} {y}")
}

/// Operators that do not read as whole objects are refused with the place in
/// them the first that does not stands at, and a name the page does not have is
/// refused by it.
#[test]
fn operators_that_are_not_whole_are_refused() {
    for (operators, at) in [
        ("", 0),
        ("1 g", 3),
        ("0 0 5 5 re", 10),
        ("0 0 5 5 re f 1 0 0", 12),
        ("q 0 0 5 5 re f", 14),
        ("0 0 5 5 re f Q", 12),
        ("0 0 5 5 re f ET", 12),
        ("(a) Tj", 0),
        ("0 0 5 re f", 0),
        ("/P BMC 0 0 5 5 re f", 19),
        ("0 0 5 5 re f EMC", 12),
        ("0 0 5 5 re f BX", 15),
        ("BT /F0 9 Tf (a) Tj", 18),
        ("BT 0 0 5 5 re f ET", 2),
        ("0 0 5 5 re f 3 bogus", 12),
        ("BI /W 1 /H 1 ID x", 0),
    ] {
        let before = ObjectId::from(1);
        let refused = EditError::NotWhole { before, at };
        let bytes = page_of(&[BEFORE]);
        refused_as(operators, &bytes, &[written(1, operators)], refused);
    }
    let said = EditError::NotWhole {
        before: 1.into(),
        at: 12,
    };
    assert_eq!(
        said.to_string(),
        "the operators to draw before object 1 are not whole objects at byte 12"
    );
    for (operators, name) in [
        ("/Gone Do 0 0 5 5 re f", "Gone"),
        ("BT /F9 9 Tf (a) Tj ET 0 0 5 5 re f", "F9"),
        ("/Cs9 cs 0.5 scn 0 0 5 5 re f", "Cs9"),
        ("/GS9 gs 0 0 5 5 re f", "GS9"),
    ] {
        let refused = EditError::NoSuchResource {
            object: 1.into(),
            name: name.as_bytes().to_vec(),
        };
        refused_as(name, &page_of(&[BEFORE]), &[written(1, operators)], refused);
    }
    let deep = format!("{} 0 0 5 5 re f {}", "q ".repeat(64), "Q ".repeat(64));
    let refused = EditError::TooDeep { object: 1.into() };
    refused_as(
        "too deep",
        &page_of(&[BEFORE]),
        &[written(1, &deep)],
        refused,
    );
}

/// More than one edit may write is refused as soon as it is written, not once
/// everything the list asks for has been.
#[test]
fn drawing_more_than_an_edit_may_is_refused() {
    let padded = format!("%{}\n0 0 5 5 re f", " ".repeat(8 << 20));
    let many: Vec<Edit> = (0..20).map(|_| written(1, &padded)).collect();
    let bytes = page_of(&[BEFORE]);
    let mut editor = open(&bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let applied = page_objects::apply(&mut editor, &page, &many);
    let Err(EditError::TooLarge { bytes }) = applied else {
        panic!("{applied:?}");
    };
    let cap = 64 << 20;
    assert!(bytes > cap, "{bytes}");
    assert!(bytes < cap + 2 * padded.len(), "{bytes}");
    assert!(!editor.is_dirty());
}

/// `bytes` as `change` leaves the document.
fn altered(bytes: &[u8], change: impl FnOnce(&mut DocumentEditor)) -> Vec<u8> {
    let mut editor = open(bytes).editor();
    change(&mut editor);
    let saved = editor.save(&WriteOptions::default());
    written_support::rewritten("altered", bytes, Handed::from(saved.clone()));
    saved
}

/// A dictionary of `entries`.
fn dictionary(editor: &DocumentEditor, entries: &[(&str, Object)]) -> Object {
    let mut dict = Dict::new();
    for (key, value) in entries {
        dict.insert(editor.intern(key.as_bytes()), value.clone());
    }
    Object::Dict(dict)
}

/// The entry `name` in `category` of what page `index` names.
fn resource(editor: &DocumentEditor, index: u32, category: &str, name: &str) -> Object {
    let page = editor.page_ref(index).expect("the page");
    let resources = editor.page_resources(page).expect("its resources");
    let table = Resolve::resolve_key(editor, &resources, editor.intern(category.as_bytes()));
    let table = table.as_dict().expect("a category");
    let entry = table.get(editor.intern(name.as_bytes()));
    entry.cloned().expect("a resource")
}

/// Has page `index` alone name `entry` so in `category`.
fn give(editor: &mut DocumentEditor, index: u32, category: &str, name: &str, entry: Object) {
    let page = editor.page_ref(index).expect("the page");
    let mut resources = editor.page_resources(page).expect("its resources");
    let key = editor.intern(category.as_bytes());
    let table = Resolve::resolve_key(editor, &resources, key);
    let mut table = table.as_dict().cloned().unwrap_or_default();
    table.insert(editor.intern(name.as_bytes()), entry);
    resources.insert(key, Object::Dict(table));
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("a page");
    };
    dict.insert(tinker_pdf_cos::Name::RESOURCES, Object::Dict(resources));
    editor.put(page, Object::Dict(dict));
}

/// Page 0 of `bytes` with `edits` made, `copy` the object of page 1 whose place
/// they are given.
#[track_caller]
fn copying(
    bytes: &[u8],
    object: impl Into<ObjectId>,
    edits: impl FnOnce(ObjectCopy) -> Vec<Edit>,
) -> Result<Vec<u8>, EditError> {
    let mut editor = open(bytes).editor();
    let reader = Reader::new(&editor).expect("a reader");
    let page = reader.page(0).expect("the page reads");
    let copy = reader.page(1).expect("the other").copy(&object.into());
    let edits = edits(copy.expect("the page draws it"));
    if let Err(refused) = page_objects::apply(&mut editor, &page, &edits) {
        assert!(!editor.is_dirty(), "{refused}");
        return Err(refused);
    }
    let saved = editor.save(&WriteOptions::default());
    let handed = Handed::from(saved.clone()).with_copies(editor.copies());
    let is = written_support::rewritten("a copy", bytes, handed);
    content_grammar_support::holds("a copy", &is, 0);
    Ok(saved)
}

/// **What else an edit list asks of an object it moves is done where the object
/// goes**: its matrix, its colours, its blend mode and its dash, and what a run
/// shows and in what font, each as where it stood.
#[test]
fn an_object_moved_is_changed_where_it_goes() {
    use Change::{Blend, Dash, Fill, Matrix, Stroke};
    let magenta = || ObjectColor::Rgb([1.0, 0.0, 1.0]);
    let text = |text: &str| Edit::Text {
        object: 2.into(),
        text: text.to_string(),
    };
    let font = |font: &str, size: f64| Edit::Font {
        object: 2.into(),
        font: font.as_bytes().to_vec(),
        size: Some(size),
    };
    let run = "0 0.5 0 rg 1 Tc BT /F0 20 Tf 100 60 Td (Drawn) Tj ET";
    let turned = [0.8, 0.3, -0.3, 0.8, 40.0, 10.0];
    for (label, drawn, edits, built) in [
        (
            "a path",
            "0 0.5 0 rg 5 w 100 60 60 40 re B",
            changing(&[
                Matrix(turned),
                Fill(magenta()),
                Stroke(ObjectColor::Gray(0.5)),
                Blend(BlendMode::Multiply),
                Dash(vec![6.0, 2.0], 1.0),
            ]),
            "1 0 1 rg 0.5 G 5 w /GM gs [6 2] 1 d 0.8 0.3 -0.3 0.8 40 10 cm 100 60 60 40 re B",
        ),
        (
            "an image",
            "q 60 0 0 40 100 60 cm /Im0 Do Q",
            changing(&[
                Matrix([30.0, 9.0, 0.0, 80.0, 100.0, 60.0]),
                Blend(BlendMode::Darken),
            ]),
            "/GD gs 30 9 0 80 100 60 cm /Im0 Do",
        ),
        (
            "a run",
            run,
            [
                changing(&[Matrix(turned), Fill(magenta()), Blend(BlendMode::Multiply)]),
                vec![text("No other"), font("F0", 30.0)],
            ]
            .concat(),
            "1 0 1 rg 1 Tc /GM gs 0.8 0.3 -0.3 0.8 40 10 cm \
             BT /F0 30 Tf 100 60 Td (No other) Tj ET",
        ),
        (
            "a run's words",
            run,
            vec![text("Words")],
            "0 0.5 0 rg 1 Tc BT /F0 20 Tf 100 60 Td (Words) Tj ET",
        ),
        ("a run of no words", run, vec![text("")], ""),
    ] {
        let bytes = page_with_modes(&[BEFORE, drawn, AFTER]);
        for (place, before) in [(0, 0), (4, 5)] {
            let label = format!("{label}, drawn {place}");
            let list = [vec![moved(2, before)], edits.clone()].concat();
            let is = edited(&label, &bytes, &list);
            let mut parts = vec![BEFORE.to_string(), "q 1 Tc".to_string(), AFTER.to_string()];
            if !drawn.contains("Tc") {
                parts[1] = "q".to_string();
            }
            parts.push("Q".to_string());
            let first = if place == 0 { "q 0 g" } else { "q" };
            parts.insert(place, format!("{first} {built} Q"));
            let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
            draws_as(&label, &is, &page_with_modes(&parts));
        }
    }
}

/// **What a text object's outlines clip is clipped by them wherever it goes**
/// (9.3.6), painting none of them again; what a Type 3 font shows has none, and
/// clips nothing.
#[test]
fn an_object_clipped_by_text_is_clipped_where_it_goes() {
    let outlines = "BT /F0 90 Tf 5 Tr 1 0 0 RG 2 w 20 100 Td (Dr) Tj /C0 60 Tf 7 Tr 90 Tz \
                    <00030004> Tj ET";
    let under = "0 0.5 0 rg 0 80 150 90 re f 0 0 1 rg 100 90 200 100 re f";
    let bytes = page_of(&["0.9 g 0 0 300 300 re f q", outlines, under, "Q", AFTER]);
    let read = objects(&bytes, 0);
    // The ground, the two runs, the two under them, and what comes after.
    assert_eq!(read.objects().len(), 7);
    let is = edited("clipped by text", &bytes, &[moved(3, 7)]);
    let clips = outlines.replace("5 Tr", "7 Tr");
    let built = page_of(&[
        "0.9 g 0 0 300 300 re f q",
        outlines,
        "0 0 1 rg 100 90 200 100 re f Q",
        AFTER,
        "q",
        &clips,
        "0 0.5 0 rg 0 80 150 90 re f Q",
    ]);
    draws_as("clipped by text", &is, &built);
    // Two that come one after another are each under a clip of their own.
    let is = edited("both of them", &bytes, &[moved(3, 7), moved(4, 7)]);
    let built = page_of(&[
        "0.9 g 0 0 300 300 re f q",
        outlines,
        "Q",
        AFTER,
        "q",
        &clips,
        under,
        "Q",
    ]);
    draws_as("both of them", &is, &built);

    // The run that clips cannot go, nor be drawn apart from its text object.
    let clipping = |object: usize| EditError::ClippingText {
        object: object.into(),
    };
    for run in [1, 2] {
        for edit in [moved(run, 7), Edit::Remove { object: run.into() }] {
            refused_as("what clips", &bytes, &[edit], clipping(run));
        }
    }
    // Where nothing is drawn under it, it clips nothing.
    let bytes = page_of(&["0.9 g 0 0 300 300 re f q", outlines, "Q", AFTER]);
    let edits = [Edit::Remove { object: 1.into() }];
    let is = edited("a clip of nothing", &bytes, &edits);
    let built = page_of(&["0.9 g 0 0 300 300 re f", AFTER]);
    draws_as("a clip of nothing", &is, &built);
}

/// An object a form draws is drawn as a page draws it: under the form's matrix,
/// its box and the state it was run in, and in the layer the form is in.
#[test]
fn a_copy_out_of_a_form_draws_what_the_form_did() {
    let mut layered = builder();
    let layer = layered.add_layer("Notes", true).expect("a layer");
    layered.add_page(300.0, 300.0, |page| {
        page.raw(BEFORE.as_bytes());
        page.raw(AFTER.as_bytes());
    });
    layered.add_page(300.0, 300.0, |page| {
        page.raw(b"0.5 Tc 1 0 0 RG q 1 0 0 1 0 60 cm /Fm0 Do Q");
        assert!(page.optional(layer, |page| page.raw(b"0 0 9 9 re f")));
    });
    let plain = layered.finish();
    let layered = altered(&plain, |editor| {
        let layer = resource(editor, 1, "Properties", "OC0");
        let form = form_named(editor, 1, "Fm0");
        restream(editor, form, |editor, dict, _| {
            dict.insert(editor.intern(b"OC"), layer);
        });
    });
    for (label, bytes, in_a_layer) in [
        ("a form", plain, false),
        ("a form in a layer", layered, true),
    ] {
        for (child, drawn) in [
            (0, "0 0.5 0 rg 5 5 20 10 re f"),
            (1, "0 0.5 0 rg BT /F0 8 Tf 5 25 Td (in form) Tj ET"),
        ] {
            let label = format!("{label}, its {child}");
            let id = ObjectId::from(0).child(child);
            let is = copying(&bytes, id, |copy| vec![inserted(2, copy)]);
            let is = open(&is.unwrap_or_else(|refused| panic!("{label}: {refused}")));
            let built = pages_of(&[&[
                BEFORE,
                "q 0.5 Tc 1 0 0 1 0 60 cm 2 0 0 2 150 20 cm 0 0 60 40 re W n",
                drawn,
                "Q",
                AFTER,
            ]]);
            draws_as(&label, &is, &built);
            let text = String::from_utf8(content(&is, 0)).expect("ASCII");
            assert_eq!(text.contains("/OC /MC0 BDC"), in_a_layer, "{label}: {text}");
        }
    }
}

/// An object drawn by a form inside a form that is a transparency group is
/// drawn under both boxes and both matrices, in the colours and the line the
/// outer one had it inherit; the alpha and the mode of the group it was in,
/// which shaped the group's result, stay behind (11.6.6).
#[test]
fn a_copy_out_of_nested_forms_takes_what_each_gave_it() {
    let mut builder = builder_with_modes();
    let group = TransparencyGroup {
        color_space: DeviceSpace::Rgb,
        isolated: true,
        knockout: false,
    };
    for (name, matrix, group, content) in [
        (
            b"Inner",
            [1.0, 0.2, 0.0, 1.0, 10.0, 0.0],
            None,
            &b"0 1 1 rg 20 20 90 50 re B BT 0 12 Td (inner) Tj ET"[..],
        ),
        (
            b"Outer",
            [1.5, 0.0, 0.0, 1.5, 100.0, 100.0],
            Some(group),
            b"4 w 10 10 70 70 re W n q 0.5 0 0 1 0 0 cm /Inner Do Q 0 0 30 30 re S",
        ),
    ] {
        let form = FormXObject {
            bbox: [0.0, 0.0, 100.0, 60.0],
            matrix: Some(matrix),
            group,
            content,
        };
        assert!(builder.add_form(name, &form));
    }
    let around = "/GS0 gs 0.4 0 0.4 RG BT /F0 14 Tf 2 Tc ET /Outer Do";
    for parts in [[BEFORE, AFTER].join(" "), around.to_string()] {
        builder.add_page(300.0, 300.0, |page| page.raw(parts.as_bytes()));
    }
    let bytes = builder.finish();
    let outer = "q 0.4 0 0.4 RG 4 w 1.5 0 0 1.5 100 100 cm 0 0 100 60 re W n 10 10 70 70 re W n";
    let inner = "0.5 0 0 1 0 0 cm 1 0.2 0 1 10 0 cm 0 0 100 60 re W n 0 1 1 rg";
    let run = "BT /F0 14 Tf 2 Tc 0 12 Td (inner) Tj ET";
    for (path, drawn) in [
        (vec![0, 0, 0], [inner, "20 20 90 50 re B"]),
        (vec![0, 0, 1], [inner, run]),
        (vec![0, 1], ["", "0 0 30 30 re S"]),
    ] {
        let (first, inside) = path.split_first().expect("a place");
        let id = inside
            .iter()
            .fold(ObjectId::from(*first), |id, at| id.child(*at));
        let label = format!("a copy of {id}");
        let is = copying(&bytes, id, |copy| vec![inserted(2, copy)]);
        let is = open(&is.unwrap_or_else(|refused| panic!("{label}: {refused}")));
        let built = pages_of(&[&[BEFORE, outer, drawn[0], drawn[1], "Q", AFTER]]);
        draws_as(&label, &is, &built);
    }
    // The form itself goes with the state its group is drawn in.
    let is = copying(&bytes, 0, |copy| vec![inserted(2, copy)]).expect("it applies");
    let copied = page_objects::read(&open(&is).editor(), 0).expect("the page reads");
    let form = &copied.objects()[2];
    assert_eq!((form.fill.alpha, form.blend), (0.5, BlendMode::Multiply));
    let inner = &children(form)[0];
    assert_eq!((inner.fill.alpha, inner.blend), (1.0, BlendMode::Normal));
}

/// Has `/T3` on page `index` be a Type 3 font with no resources of its own whose
/// glyph `a` is drawn by `procedure`.
fn give_type3(editor: &mut DocumentEditor, index: u32, procedure: &str) {
    let glyph = editor.allocate();
    let data = procedure.as_bytes().to_vec();
    let dict = Dict::new();
    editor.put_stream(glyph, StreamData { dict, data });
    let name = |editor: &DocumentEditor, name: &str| Object::Name(editor.intern(name.as_bytes()));
    let numbers =
        |numbers: &[f64]| Object::Array(numbers.iter().copied().map(Object::Real).collect());
    let procedures = dictionary(editor, &[("a", Object::Ref(glyph))]);
    let differences = Object::Array(vec![Object::Int(97), name(editor, "a")]);
    let encoding = dictionary(
        editor,
        &[
            ("Type", name(editor, "Encoding")),
            ("Differences", differences),
        ],
    );
    let entries = [
        ("Type", name(editor, "Font")),
        ("Subtype", name(editor, "Type3")),
        ("FontBBox", numbers(&[0.0, 0.0, 1000.0, 1000.0])),
        ("FontMatrix", numbers(&[0.001, 0.0, 0.0, 0.001, 0.0, 0.0])),
        ("CharProcs", procedures),
        ("Encoding", encoding),
        ("FirstChar", Object::Int(97)),
        ("LastChar", Object::Int(97)),
        ("Widths", numbers(&[1000.0])),
    ];
    let font = dictionary(editor, &entries);
    let at = editor.allocate();
    editor.put(at, font);
    give(editor, index, "Font", "T3", Object::Ref(at));
}

/// The form page `index` names so.
fn form_named(editor: &DocumentEditor, index: u32, name: &str) -> ObjRef {
    match resource(editor, index, "XObject", name) {
        Object::Ref(form) => form,
        other => panic!("{name} is no form: {other:?}"),
    }
}

/// `stream` written again, its dictionary and its bytes as `change` leaves them.
fn restream(
    editor: &mut DocumentEditor,
    stream: ObjRef,
    change: impl FnOnce(&DocumentEditor, &mut Dict, &mut Vec<u8>),
) {
    let was = editor.get(stream).and_then(|was| was.as_dict().cloned());
    // Without what says how its bytes are written, which is the save's.
    let of_the_bytes = [b"Length".as_slice(), b"Filter"].map(|key| editor.intern(key));
    let mut dict = Dict::new();
    for (key, value) in was.expect("a stream").iter() {
        if !of_the_bytes.contains(key) {
            dict.insert(*key, value.clone());
        }
    }
    let mut data = editor.stream_bytes(stream).expect("its content");
    change(editor, &mut dict, &mut data);
    editor.put_stream(stream, StreamData { dict, data });
}

/// `dict` without its `/Resources`.
fn without_resources(dict: &mut Dict) {
    let mut kept = Dict::new();
    for (key, value) in dict.iter() {
        if *key != tinker_pdf_cos::Name::RESOURCES {
            kept.insert(*key, value.clone());
        }
    }
    *dict = kept;
}

/// A form and a Type 3 font that bring no resources draw by the names of
/// whatever draws them (8.10.1, 9.6.5): copied to a page that has none of a
/// name, the page is given what it stood for, and to one where it stands for
/// something else, they are refused.
#[test]
fn what_brings_no_resources_is_given_what_it_names() {
    let own = "q 0.2 0.5 0.2 rg /Fm0 Do 40 0 0 40 20 200 cm BT /T3 1 Tf (aa) Tj ET Q";
    let bytes = altered(&pages_of(&[&[BEFORE, AFTER], &[own]]), |editor| {
        give_type3(
            editor,
            1,
            "1000 0 d0 q 900 0 0 900 0 0 cm /Im7 Do Q 0 0 300 300 re f",
        );
        let image = resource(editor, 1, "XObject", "Im0");
        give(editor, 1, "XObject", "Im7", image);
        let simple = resource(editor, 1, "Font", "F0");
        give(editor, 1, "Font", "F7", simple);
        let form = form_named(editor, 1, "Fm0");
        restream(editor, form, |_, dict, data| {
            without_resources(dict);
            *data = b"0 0.5 0 rg 5 5 20 10 re f BT /F7 8 Tf 5 25 Td (in form) Tj ET".to_vec();
        });
    });
    let shown = objects(&bytes, 1);
    assert_eq!(shown.objects().len(), 2);
    for (object, category, name, (x0, y0, x1, y1)) in [
        (0, "Font", "F7", (150, 20, 270, 90)),
        (1, "XObject", "Im7", (20, 200, 100, 240)),
    ] {
        let label = format!("copying {object}");
        let is = copying(&bytes, object, |copy| vec![inserted(2, copy)])
            .unwrap_or_else(|refused| panic!("{label}: {refused}"));
        let document = open(&is);
        let entry = resource(&document.editor(), 0, category, name);
        assert_eq!(entry, resource(&document.editor(), 1, category, name));
        // What page 1 draws of it, page 0 does between the others.
        let [was, is] = [1, 0].map(|index| pictures(&document, index)[0].clone());
        for y in 300 - y1..300 - y0 {
            let row = 3 * (300 * y + x0)..3 * (300 * y + x1);
            assert_eq!(was.data[row.clone()], is.data[row], "{label}, row {y}");
        }
        assert!(
            render_support::ink(&was) > 1000,
            "{label}: something to see"
        );

        let taken = altered(&bytes, |editor| {
            let other = match category {
                "Font" => resource(editor, 0, "Font", "C0"),
                _ => resource(editor, 0, "XObject", "Fm0"),
            };
            give(editor, 0, category, name, other);
        });
        let refused = EditError::TiedToPlace {
            object: 2.into(),
            by: Tie::Resources,
        };
        assert_eq!(
            refused.to_string(),
            "object 2 is drawn by the resources of another place"
        );
        let is = copying(&taken, object, |copy| vec![inserted(2, copy)]);
        assert_eq!(is, Err(refused), "{label}");
    }
}

/// What no operator makes again in another place is refused by what it is: the
/// default colour spaces of its page, the space a pattern is placed by, and a
/// value nothing sets.
#[test]
fn what_ties_an_object_to_its_place_is_named() {
    let tied = |place: usize, by: Tie| EditError::TiedToPlace {
        object: place.into(),
        by,
    };
    // 8.6.5.6.
    let plain = pages_of(&[&[BEFORE, AFTER], &["0.5 g 100 60 60 40 re f"]]);
    let defaults = altered(&plain, |editor| {
        let spot = resource(editor, 1, "ColorSpace", "Spot");
        give(editor, 1, "ColorSpace", "DefaultGray", spot);
    });
    let is = copying(&defaults, 0, |copy| vec![inserted(2, copy)]);
    assert_eq!(is, Err(tied(2, Tie::DefaultSpaces)));

    // 8.7.2: the form's, which is twice the page's and moved.
    let mut builder = builder();
    let tile = TilingPattern {
        bbox: [0.0, 0.0, 10.0, 10.0],
        x_step: 12.0,
        y_step: 11.0,
        matrix: None,
        tiling_type: TilingType::ConstantSpacing,
        content: b"1 0 1 rg 1 1 6 7 re f",
    };
    assert!(builder.add_tiling_pattern(b"Tile", &tile));
    for (name, matrix) in [
        (b"Fm1", Some([2.0, 0.0, 0.0, 2.0, 5.0, 5.0])),
        (b"Fm2", None),
    ] {
        assert!(builder.add_form(
            name,
            &FormXObject {
                bbox: [0.0, 0.0, 90.0, 90.0],
                matrix,
                group: None,
                content: b"/Pattern cs /Tile scn 10 10 60 60 re f",
            }
        ));
    }
    for parts in [[BEFORE, AFTER], ["/Fm1 Do", "/Fm2 Do"]] {
        builder.add_page(300.0, 300.0, |page| {
            for part in parts {
                page.raw(part.as_bytes());
            }
        });
    }
    let bytes = builder.finish();
    let of = |form: usize| ObjectId::from(form).child(0);
    let is = copying(&bytes, of(0), |copy| vec![inserted(2, copy)]);
    assert_eq!(is, Err(tied(2, Tie::PatternSpace)));
    assert!(copying(&bytes, of(1), |copy| vec![inserted(2, copy)]).is_ok());

    // A smoothness no operator unsets, a black DeviceGray does not name here,
    // and no font.
    let shades = "q 100 60 80 80 re W n /Sh0 sh Q /Smooth gs 5 5 9 9 re f 9 9 9 9 re f";
    let smooth = altered(&page_of(&[shades]), |editor| {
        let state = dictionary(editor, &[("SM", Object::Real(0.02))]);
        give(editor, 0, "ExtGState", "Smooth", state);
    });
    let refused = tied(0, Tie::InitialState);
    assert_eq!(
        refused.to_string(),
        "object 0 is drawn by a state no operator sets of another place"
    );
    refused_as("a smoothness", &smooth, &[moved(0, 3)], refused.clone());
    let black = altered(
        &page_of(&["5 5 9 9 re f 1 0 0 rg 9 9 9 9 re f 9 9 9 9 re f"]),
        |editor| {
            let spot = resource(editor, 0, "ColorSpace", "Spot");
            give(editor, 0, "ColorSpace", "DefaultGray", spot);
        },
    );
    refused_as("a black", &black, &[moved(0, 3)], refused);
    let unnamed = [written(2, "BT 20 20 Td (a) Tj ET 0 0 9 9 re f")];
    refused_as(
        "no font",
        &page_of(&[BEFORE, AFTER]),
        &unnamed,
        tied(2, Tie::InitialState),
    );
}

/// A copy that cannot be drawn is refused by name: one of another document, one
/// under a matrix that is no number or draws nothing, one that names what its
/// own page does not have, and one whose colour was read only in part.
#[test]
fn a_copy_that_cannot_be_drawn_is_refused() {
    let long = format!("/Spot cs {} scn 40 40 9 9 re f", "0.5 ".repeat(1 << 17));
    let bytes = pages_of(&[
        &[BEFORE, AFTER],
        &[
            "1 0 0 rg 0 0 9 9 re f",
            "/Gone cs 0.5 scn 20 20 9 9 re f",
            &long,
        ],
    ]);
    let other = page_of(&["0 0 9 9 re f"]);
    let foreign = copied(&other, 0, 0);
    refused_as(
        "another document's",
        &bytes,
        &[inserted(2, foreign)],
        EditError::OtherDocument,
    );
    let numbers =
        |matrix: [f64; 6]| copying(&bytes, 0, |copy| vec![inserted(2, copy.under(matrix))]);
    let object = || ObjectId::from(2);
    let nan = [f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0];
    assert_eq!(numbers(nan), Err(EditError::BadNumber { object: object() }));
    let flat = [1.0, 1.0, 1.0, 1.0, 0.0, 0.0];
    assert_eq!(numbers(flat), Err(EditError::Singular { object: object() }));
    let missing = EditError::NoSuchResource {
        object: object(),
        name: b"Gone".to_vec(),
    };
    let renamed = altered(&bytes, |editor| {
        let simple = resource(editor, 1, "Font", "F0");
        give(editor, 1, "Font", "Another", simple);
    });
    let is = |object: usize| copying(&renamed, object, |copy| vec![inserted(2, copy)]);
    assert_eq!(is(1), Err(missing));
    assert_eq!(is(2), Err(EditError::PartlyRead { object: object() }));

    // Two copies of one object of one reading, under one matrix, are one.
    let page = objects(&bytes, 1);
    let copy = |at: usize| page.copy(&at.into()).expect("the page draws it");
    assert_eq!(copy(0), copy(0));
    assert_ne!(copy(0), copy(1));
    assert_ne!(copy(0), copy(0).under([1.0, 0.0, 0.0, 1.0, 5.0, 5.0]));
    assert!(page.copy(&9.into()).is_none());
    assert_ne!(copy(0), objects(&bytes, 1).copy(&0.into()).expect("again"));
}

/// An inline image the content ends inside, with no `EI`, is given one where
/// something is written after it: changed where it stands, and drawn again
/// elsewhere.
#[test]
fn an_inline_image_without_an_end_is_ended() {
    let drawn = "1 0 0 rg 5 5 9 9 re f q 60 0 0 40 100 60 cm BI /W 2 /H 1 /BPC 8 /CS /G ID a~";
    let mut builder = builder_with_modes();
    builder.add_page(300.0, 300.0, |page| page.raw(b"0 0 9 9 re f"));
    let bytes = altered(&builder.finish(), |editor| {
        let stream = editor.page_contents(editor.page_ref(0).expect("a page"))[0];
        let (dict, data) = (Dict::new(), drawn.as_bytes().to_vec());
        editor.put_stream(stream, StreamData { dict, data });
    });
    let mut editor = open(&bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    assert_eq!(kind(&page.objects()[1]), "inline image");
    let content_now = |editor: &DocumentEditor| {
        let stream = editor.page_contents(editor.page_ref(0).expect("a page"))[0];
        String::from_utf8(editor.stream_bytes(stream).expect("its content")).expect("ASCII")
    };
    let blend = Edit::Blend {
        object: 1.into(),
        mode: BlendMode::Multiply,
    };
    page_objects::apply(&mut editor, &page, &[blend]).expect("it applies");
    let is = content_now(&editor);
    let ended = "/GM gs\n BI /W 2 /H 1 /BPC 8 /CS /G ID a~\nEI\nQ";
    assert!(is.replace("\n\n", "\n").ends_with(ended), "{is}");

    let mut editor = open(&bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    page_objects::apply(&mut editor, &page, &[moved(1, 0)]).expect("it applies");
    let is = content_now(&editor);
    let ended = "cm\n BI /W 2 /H 1 /BPC 8 /CS /G ID a~\nEI\nQ\n1 0 0 rg";
    assert!(is.replace("\n\n", "\n").contains(ended), "{is}");
}

/// A form's name, whether it is a transparency group, and what it draws.
type Held<'a> = (&'a str, bool, &'a [&'a str]);

/// A document of 300-point pages, each drawing the parts given for it, with
/// everything [`page_with_modes`] registers and `forms`, each as large as a page
/// and turned a little, and each with the ones before it among its resources.
fn holding(forms: &[Held<'_>], pages: &[&[&str]]) -> Vec<u8> {
    let mut builder = builder_with_modes();
    for (name, is_group, parts) in forms {
        let group = TransparencyGroup {
            color_space: DeviceSpace::Rgb,
            isolated: true,
            knockout: false,
        };
        let content = parts.join("\n");
        let form = FormXObject {
            bbox: [0.0, 0.0, 300.0, 300.0],
            matrix: Some([0.9, 0.1, -0.1, 0.9, 25.0, 5.0]),
            group: is_group.then_some(group),
            content: content.as_bytes(),
        };
        assert!(builder.add_form(name.as_bytes(), &form));
    }
    for parts in pages {
        builder.add_page(300.0, 300.0, |page| {
            for part in *parts {
                page.raw(part.as_bytes());
            }
        });
    }
    builder.finish()
}

/// The object `inside` names in what page 0 of a document draws by the object
/// at `form`.
fn inside_of(form: usize, inside: &[usize]) -> ObjectId {
    let outer = ObjectId::from(form);
    inside.iter().fold(outer, |id, place| id.child(*place))
}

/// The form object `id` of `page` draws.
#[track_caller]
fn form_of(page: &PageObjects, id: &ObjectId) -> ObjRef {
    match page.object(id).map(|object| &object.kind) {
        Some(ObjectKind::Form { reference, .. }) => reference.expect("an object of its own"),
        other => panic!("{id} is no form: {other:?}"),
    }
}

/// `edits` made to page `index` of what `editor` has, and what was written.
#[track_caller]
fn making(label: &str, editor: &mut DocumentEditor, index: u32, edits: &[Edit]) -> Vec<ObjRef> {
    let page = page_objects::read(editor, index).expect("the page reads");
    let applied = page_objects::apply(editor, &page, edits);
    applied
        .unwrap_or_else(|refused| panic!("{label}: {refused}"))
        .written
}

/// What `editor` saves, held to the strict validator and, on every page, to
/// 8.2's grammar.
#[track_caller]
fn saved(label: &str, input: &[u8], editor: &DocumentEditor) -> Document {
    let saved = editor.save(&WriteOptions::default());
    let handed = Handed::from(saved).with_copies(editor.copies());
    let document = written_support::rewritten(label, input, handed);
    for index in 0..document.page_count() {
        content_grammar_support::holds(label, &document, index);
    }
    document
}

/// Asserts page `index` of `is` draws what page `other` of `built` does.
#[track_caller]
fn same_page(label: &str, is: &Document, index: u32, built: &Document, other: u32) {
    let pairs = pictures(built, other).into_iter().zip(pictures(is, index));
    for (was, is) in pairs {
        assert!(render_support::ink(&was) > 0, "{label}: a blank page");
        same_picture(was, is, label);
    }
}

/// **What a form draws is edited as what a page draws is** (ED-01.15): with a
/// path recoloured and a run removed, and with every other edit an object of a
/// page takes, a form that is drawn once draws as the form built so, a group as
/// much as one that is none. The form is all that is written: what draws it
/// keeps its bytes, as does everything else the form draws.
#[test]
fn an_edit_inside_a_form_renders_as_the_form_built_so() {
    use Change::{Blend, Dash, Fill, Matrix, Stroke};
    /// What the form draws, what is asked of it, and what the form built so
    /// draws.
    type Case = (
        &'static str,
        Vec<&'static str>,
        Vec<Edit>,
        Vec<&'static str>,
    );
    const DRAWN: &str = "q 1.5 0 0 1.5 -50 -20 cm 0 1 1 rg 0 0 1 RG 4 w 100 60 60 40 re B Q";
    let at = |place: usize| inside_of(2, &[place]);
    let green = Edit::Fill {
        object: at(0),
        color: ObjectColor::Rgb([0.0, 0.6, 0.0]),
    };
    let changes = |changes: &[Change]| -> Vec<Edit> { changing_of(&at(2), changes) };
    let mut cases: Vec<Case> = vec![
        (
            "a path recoloured and a run removed",
            vec![BEFORE, DRAWN, AFTER],
            vec![green, Edit::Remove { object: at(1) }],
            vec!["0 0.6 0 rg 20 20 100 60 re f", DRAWN, AFTER],
        ),
        (
            "a path under another matrix, in other colours",
            vec![BEFORE, DRAWN, AFTER],
            changes(&[
                Matrix([0.5, 0.25, -0.5, 1.0, 80.0, 30.0]),
                Fill(ObjectColor::Gray(0.75)),
                Stroke(ObjectColor::Cmyk([0.0, 1.0, 0.5, 0.0])),
                Dash(vec![9.0, 4.0], 2.0),
                Blend(BlendMode::Multiply),
            ]),
            vec![
                BEFORE,
                "q 0.5 0.25 -0.5 1 80 30 cm /GM gs 0.75 g 0 1 0.5 0 K 4 w [9 4] 2 d \
                 100 60 60 40 re B Q",
                AFTER,
            ],
        ),
        (
            "a run of other text at another size",
            vec![BEFORE, "BT /F0 14 Tf 100 60 Td (one) Tj ET", AFTER],
            vec![
                Edit::Text {
                    object: at(2),
                    text: "Drawn".to_string(),
                },
                Edit::Font {
                    object: at(2),
                    font: b"F0".to_vec(),
                    size: Some(20.0),
                },
            ],
            vec![BEFORE, "BT /F0 20 Tf 100 60 Td (Drawn) Tj ET", AFTER],
        ),
        (
            "operators drawn between two others",
            vec!["/GS0 gs", BEFORE, "0.8 0 0 0.8 0 0 cm", AFTER],
            vec![written(at(2), "0 0.5 0 rg 100 60 60 40 re f")],
            vec![
                "q /GS0 gs",
                BEFORE,
                "Q 0 0.5 0 rg 100 60 60 40 re f",
                "/GS0 gs 0.8 0 0 0.8 0 0 cm",
                AFTER,
            ],
        ),
        (
            "the first drawn last",
            vec![BEFORE, DRAWN, AFTER],
            vec![moved(at(0), at(5))],
            vec![
                "1 0 0 rg BT /F0 16 Tf 20 150 Td (Before) Tj ET",
                DRAWN,
                AFTER,
                "1 0 0 rg 20 20 100 60 re f",
            ],
        ),
    ];
    for (label, drawn) in EACH {
        let removed = vec![Edit::Remove { object: at(2) }];
        let without = vec![BEFORE, AFTER];
        cases.push((label, vec![BEFORE, drawn, AFTER], removed, without));
    }
    let page: [&str; 3] = [
        BEFORE,
        "q 0 0.4 0.4 rg 0.8 0 0 0.8 30 30 cm /Held Do Q",
        AFTER,
    ];
    for (label, parts, edits, built) in cases {
        for is_group in [false, true] {
            let label = format!("{label}, a group: {is_group}");
            let bytes = holding(&[("Held", is_group, &parts)], &[&page, &["9 9 9 9 re f"]]);
            let mut editor = open(&bytes).editor();
            let read = page_objects::read(&editor, 0).expect("the page reads");
            let form = form_of(&read, &2.into());
            assert_eq!(making(&label, &mut editor, 0, &edits), [form], "{label}");
            let changed = edited(&label, &bytes, &edits);
            let built = holding(&[("Held", is_group, &built)], &[&page]);
            draws_as(&label, &changed, &built);
            assert_eq!(characters(&changed), characters(&open(&built)), "{label}");
        }
    }
}

/// `/Held`'s content in the tests of which stream an edit inside it writes: a
/// rectangle, a run and another rectangle.
const HELD: [&str; 3] = [
    "1 0 0 rg 20 20 100 60 re f",
    "BT /F0 16 Tf 20 150 Td (Before) Tj ET",
    "0 0 1 rg 150 90 100 60 re f",
];

/// A rectangle recoloured and the run removed, in the form drawn by the object
/// at `form`, and what `/Held` draws then.
fn changed_in(form: &ObjectId) -> [Edit; 2] {
    [
        Edit::Fill {
            object: form.child(0),
            color: ObjectColor::Rgb([0.0, 0.6, 0.0]),
        },
        Edit::Remove {
            object: form.child(1),
        },
    ]
}

const CHANGED: [&str; 2] = ["0 0.6 0 rg 20 20 100 60 re f", HELD[2]];

/// **A form something else draws too is copied for the placement edited**
/// (ED-01.15): the copy is named anew by the page and drawn by that `Do`, and
/// the page's other placement, and another page that draws the form, draw what
/// they did.
#[test]
fn a_form_drawn_twice_is_copied_for_the_placement_edited() {
    let first = "q 0.4 0 0 0.4 10 10 cm /Held Do Q";
    let second = "q 0.4 0 0 0.4 150 150 cm /Held Do Q";
    let other: [&[&str]; 1] = [&["0.5 g 0 0 9 9 re f /Held Do"]];
    let forms: [Held<'_>; 2] = [("Held", false, &HELD), ("Changed", false, &CHANGED)];
    for (label, page, built) in [
        (
            "the first",
            [first, second],
            [&first.replace("Held", "Changed"), second],
        ),
        (
            "the second",
            [second, first],
            [second, &first.replace("Held", "Changed")],
        ),
    ] {
        let bytes = holding(&forms[..1], &[&page, other[0]]);
        let built = open(&holding(&forms, &[&built, other[0]]));
        let place = usize::from(label == "the second");
        let mut editor = open(&bytes).editor();
        let read = page_objects::read(&editor, 0).expect("the page reads");
        let form = form_of(&read, &place.into());
        let written = making(label, &mut editor, 0, &changed_in(&place.into()));
        let page = editor.page_ref(0).expect("the page");
        let [copy, contents, dictionary] = written[..] else {
            panic!("{label}: {written:?}");
        };
        assert!(editor.copies().contains(&(copy, form)), "{label}");
        assert_eq!(editor.page_contents(page), [contents], "{label}");
        assert_eq!(dictionary, page, "{label}");
        assert!(!editor.has_changed(form), "{label}: the form is as it was");

        let is = saved(label, &bytes, &editor);
        same_page(label, &is, 0, &built, 0);
        same_page(label, &is, 1, &built, 1);
        let is = Reader::new(&is.editor()).expect("a reader");
        let was = Reader::new(&open(&bytes).editor()).expect("a reader");
        let [is, was] = [is, was].map(|reader| reader.page(0).expect("the page reads"));
        assert_eq!(is.objects()[1 - place], was.objects()[1 - place], "{label}");
        let named = |page: &PageObjects, at: usize| match &page.objects()[at].kind {
            ObjectKind::Form { name, .. } => name.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(named(&is, place), b"Held0", "{label}");
        assert_eq!(named(&is, 1 - place), b"Held", "{label}");
    }
}

/// `written`, each as the object it copies, or as itself, and whether it is a
/// copy.
fn as_copies(editor: &DocumentEditor, written: &[ObjRef]) -> Vec<(ObjRef, bool)> {
    let copies = editor.copies();
    let of = |object: &ObjRef| copies.iter().find(|(copy, _)| copy == object);
    let named = written.iter().map(|object| match of(object) {
        Some((_, form)) => (*form, true),
        None => (*object, false),
    });
    named.collect()
}

/// A form is written itself only where the placement edited is all that draws
/// it: a form of another page, a soft mask's group, a glyph's procedure, a
/// tiling cell, an annotation's appearance, a page that has the form for its
/// content and what the same list draws anew each keep it as it was.
#[test]
fn a_form_anything_else_draws_is_copied() {
    let draws = "q 0.4 0 0 0.4 10 10 cm /Held Do Q";
    let held: Held<'_> = ("Held", true, &HELD);
    let plain = || holding(&[held], &[&[draws], &["0 0 9 9 re f"]]);
    let around: Held<'_> = ("Around", false, &["0.5 0 0 0.5 0 0 cm /Held Do"]);
    let with = |give: &dyn Fn(&mut DocumentBuilder), content: &str| {
        let mut builder = builder_with_modes();
        let content_of = HELD.join("\n");
        let form = FormXObject {
            bbox: [0.0, 0.0, 300.0, 300.0],
            matrix: None,
            group: Some(TransparencyGroup {
                color_space: DeviceSpace::Gray,
                isolated: true,
                knockout: false,
            }),
            content: content_of.as_bytes(),
        };
        assert!(builder.add_form(b"Held", &form));
        give(&mut builder);
        builder.add_page(300.0, 300.0, |page| {
            page.raw(draws.as_bytes());
            page.raw(content.as_bytes());
        });
        builder.finish()
    };
    let masking = |builder: &mut DocumentBuilder| {
        let mask = StateMask::Group {
            kind: MaskKind::Luminosity,
            form: b"Held",
            backdrop: None,
            transfer: None,
        };
        let state = ExtGState {
            soft_mask: Some(mask),
            ..ExtGState::default()
        };
        assert!(builder.add_ext_gstate(b"Hides", &state));
    };
    let tiling = |builder: &mut DocumentBuilder| {
        let tile = TilingPattern {
            bbox: [0.0, 0.0, 30.0, 30.0],
            x_step: 40.0,
            y_step: 40.0,
            matrix: None,
            tiling_type: TilingType::ConstantSpacing,
            content: b"0.1 0 0 0.1 0 0 cm /Held Do",
        };
        assert!(builder.add_tiling_pattern(b"Tiles", &tile));
    };
    let shows = "BT /T3 1 Tf 90 0 0 90 150 150 Tm (a) Tj ET";
    type Others<'a> = &'a dyn Fn(&PageObjects) -> Vec<Edit>;
    let none: Others<'_> = &|_| Vec::new();
    let again = |page: &PageObjects| {
        let copy = page.copy(&0.into()).expect("the page draws it");
        vec![inserted(1, copy.under([0.5, 0.0, 0.0, 0.5, 140.0, 0.0]))]
    };
    let by_name = |_: &PageObjects| vec![written(1, "0.3 0 0 0.3 200 9 cm /Held Do")];
    for (label, bytes, others, copies) in [
        ("nothing else", plain(), none, false),
        (
            "a form of another page",
            holding(&[held, around], &[&[draws], &["/Around Do"]]),
            none,
            true,
        ),
        (
            "a soft mask",
            with(&masking, "/Hides gs 0 0 200 200 re f"),
            none,
            true,
        ),
        (
            "a mask no state in force has",
            with(&masking, "0 0 200 200 re f"),
            none,
            false,
        ),
        (
            "a tiling cell",
            with(&tiling, "/Pattern cs /Tiles scn 150 150 99 99 re f"),
            none,
            true,
        ),
        (
            "a glyph",
            altered(&holding(&[held], &[&[draws], &[shows]]), |editor| {
                give_type3(editor, 1, "1000 0 d0 3 0 0 3 0 0 cm /Held Do");
            }),
            none,
            true,
        ),
        (
            "an appearance",
            altered(&plain(), |editor| {
                let form = Object::Ref(form_named(editor, 0, "Held"));
                let normal = dictionary(editor, &[("N", form)]);
                let corners = [200, 200, 280, 280].map(Object::Int).to_vec();
                let name = |name: &[u8]| Object::Name(editor.intern(name));
                let note = dictionary(
                    editor,
                    &[
                        ("Type", name(b"Annot")),
                        ("Subtype", name(b"Stamp")),
                        ("Rect", Object::Array(corners)),
                        ("AP", normal),
                    ],
                );
                let note = note.as_dict().expect("a dictionary").clone();
                editor.add_annotation(0, note).expect("the page");
            }),
            none,
            true,
        ),
        (
            "another page's content",
            altered(&plain(), |editor| {
                let form = form_named(editor, 0, "Held");
                let page = editor.page_ref(1).expect("the page");
                let Some(Object::Dict(mut dict)) = editor.get(page) else {
                    panic!("a page");
                };
                dict.insert(tinker_pdf_cos::Name::CONTENTS, Object::Ref(form));
                editor.put(page, Object::Dict(dict));
            }),
            none,
            true,
        ),
        ("a copy drawn anew", plain(), &again, true),
        ("operators drawn anew", plain(), &by_name, true),
    ] {
        let was = open(&bytes);
        let mut editor = was.editor();
        let form = form_named(&editor, 0, "Held");
        let mut edits = others(&page_objects::read(&editor, 0).expect("the page reads"));
        edits.extend(changed_in(&0.into()));
        let written = making(label, &mut editor, 0, &edits);
        let written = as_copies(&editor, &written);
        assert_eq!(written[0], (form, copies), "{label}");
        assert_eq!(editor.has_changed(form), !copies, "{label}");
        let is = saved(label, &bytes, &editor);
        for index in 1..is.page_count() {
            same_page(label, &is, index, &was, index);
        }
        let page = page_objects::read(&is.editor(), 0).expect("the page reads");
        let form = children(&page.objects()[0]);
        assert_eq!(form.len(), 2, "{label}");
        let green = ObjectColor::Rgb([0.0, 0.6, 0.0]);
        assert_eq!(form[0].fill.color, green, "{label}");
        // What the list draws anew is what was read.
        for anew in page.objects().iter().skip(1) {
            if let ObjectKind::Form { children, .. } = &anew.kind {
                let red = ObjectColor::Rgb([1.0, 0.0, 0.0]);
                assert_eq!((children.len(), &children[0].fill.color), (3, &red));
            }
        }
    }
}

/// **A form inside a form is copied outwards as far as another placement goes**,
/// and no further: into the form that draws it, where that is drawn once, and
/// into a copy of that one where it is not.
#[test]
fn an_edit_in_a_nested_form_is_written_outwards() {
    const ONE: &str = "q 0.5 0 0 0.5 0 0 cm /Inner Do Q 0.8 g 250 5 20 20 re f";
    const TWO: &str = "q 0.5 0 0 0.5 0 0 cm /Inner Do Q q 0.5 0 0 0.5 150 150 cm /Inner Do Q";
    let once: &[&str] = &["0.5 g 0 0 9 9 re f", "/Outer Do"];
    let twice: &[&str] = &[
        "0.5 g 0 0 9 9 re f",
        "/Outer Do 0.5 0 0 0.5 0 0 cm /Outer Do",
    ];
    for (label, outer, page, built, pages, copies) in [
        (
            "each drawn once",
            ONE,
            once,
            ONE,
            "Outer",
            &[("Inner", false)][..],
        ),
        (
            "the inner drawn twice",
            TWO,
            once,
            &TWO.replacen("Inner", "Changed", 1),
            "Outer",
            &[("Inner", true), ("Outer", false)],
        ),
        (
            "the outer drawn twice",
            ONE,
            twice,
            &ONE.replacen("Inner", "Changed", 1),
            "Other",
            &[("Inner", true), ("Outer", true)],
        ),
        (
            "both drawn twice",
            TWO,
            twice,
            &TWO.replacen("Inner", "Changed", 1),
            "Other",
            &[("Inner", true), ("Outer", true)],
        ),
    ] {
        let bytes = holding(
            &[("Inner", false, &HELD), ("Outer", false, &[outer])],
            &[page],
        );
        let mut editor = open(&bytes).editor();
        let written = making(label, &mut editor, 0, &changed_in(&inside_of(1, &[0])));
        let was = open(&bytes).editor();
        let wanted = copies.iter();
        let wanted = wanted.map(|(name, copy)| (form_named(&was, 0, name), *copy));
        let wanted: Vec<(ObjRef, bool)> = wanted.collect();
        let written = as_copies(&editor, &written);
        assert_eq!(written[..wanted.len()], wanted, "{label}");
        // The page's content and itself, where it names a copy.
        let page_too = if copies.last().is_some_and(|(_, copy)| *copy) {
            2
        } else {
            0
        };
        assert_eq!(written.len(), wanted.len() + page_too, "{label}");

        let is = saved(label, &bytes, &editor);
        let drawn = page.join(" ").replacen("Outer", pages, 1);
        let changed: Held<'_> = match copies {
            [_] => ("Inner", false, &CHANGED),
            _ => ("Changed", false, &CHANGED),
        };
        let built = holding(
            &[
                ("Inner", false, &HELD),
                changed,
                ("Outer", false, &[outer]),
                (pages, false, &[built]),
            ],
            &[&[&drawn]],
        );
        same_page(label, &is, 0, &open(&built), 0);
    }
}

/// The placements of one form an edit list changes alike are drawn by one
/// stream, and where they are all that draws the form, by the form itself: no
/// copy is written that is not drawn, and no form is left that nothing draws.
#[test]
fn placements_edited_alike_are_one_stream() {
    const AT: [&str; 3] = ["0 0", "90 90", "180 180"];
    let page_of = |forms: [&str; 3]| -> Vec<String> {
        let placed = AT.iter().zip(forms).filter(|(_, form)| !form.is_empty());
        let draws = |(at, form): (&&str, &str)| format!("q 0.3 0 0 0.3 {at} cm /{form} Do Q");
        placed.map(draws).collect()
    };
    const OTHER: [&str; 3] = [
        HELD[0],
        "0.5 g BT /F0 16 Tf 20 150 Td (Before) Tj ET",
        HELD[2],
    ];
    let forms: [Held<'_>; 3] = [
        ("Held", false, &HELD),
        ("Changed", false, &CHANGED),
        ("Other", false, &OTHER),
    ];
    let of = |forms: &[Held<'_>], page: &[String]| {
        let parts: Vec<&str> = page.iter().map(String::as_str).collect();
        holding(forms, &[&parts])
    };
    let placed = |form: usize, at: [f64; 2]| Edit::Matrix {
        object: form.into(),
        matrix: [0.3, 0.0, 0.0, 0.3, at[0], at[1]],
    };
    let bytes = of(&forms[..1], &page_of(["Held"; 3]));
    let greyed = |form: usize| Edit::Fill {
        object: inside_of(form, &[1]),
        color: ObjectColor::Gray(0.5),
    };
    let removed = |form: usize| Edit::Remove {
        object: form.into(),
    };
    let alike = |forms: &[usize]| -> Vec<Edit> {
        let edits = forms.iter().map(|form| changed_in(&(*form).into()));
        edits.flatten().collect()
    };
    // Whether each form written is a copy, and what is drawn at each place.
    for (label, edits, copies, drawn) in [
        (
            "two of three",
            alike(&[0, 2]),
            &[true][..],
            ["Changed", "Held", "Changed"],
        ),
        ("all three", alike(&[0, 1, 2]), &[false], ["Changed"; 3]),
        (
            "all, one otherwise",
            [alike(&[0, 2]), vec![greyed(1)]].concat(),
            &[false, true],
            ["Changed", "Other", "Changed"],
        ),
        (
            "two, each otherwise",
            [alike(&[2]), vec![greyed(1)]].concat(),
            &[true, true],
            ["Held", "Other", "Changed"],
        ),
        // A placement the list takes away draws the form no more.
        (
            "all that are left",
            [alike(&[0]), vec![removed(1), removed(2)]].concat(),
            &[false],
            ["Changed", "", ""],
        ),
        (
            "one of the two left",
            [alike(&[0]), vec![removed(1)]].concat(),
            &[true],
            ["Changed", "", "Held"],
        ),
        // One that is only drawn later still draws it, and the copy is what is
        // drawn wherever its own goes.
        (
            "another moved",
            [alike(&[0]), vec![moved(1, 3)]].concat(),
            &[true],
            ["Changed", "Held", "Held"],
        ),
        (
            "itself moved",
            [alike(&[0]), vec![moved(0, 3)]].concat(),
            &[true],
            ["Changed", "Held", "Held"],
        ),
        (
            "two that change places",
            [
                alike(&[0]),
                vec![placed(0, [90.0, 90.0]), placed(1, [0.0, 0.0])],
            ]
            .concat(),
            &[true],
            ["Held", "Changed", "Held"],
        ),
    ] {
        let mut editor = open(&bytes).editor();
        let read = page_objects::read(&editor, 0).expect("the page reads");
        let form = form_of(&read, &0.into());
        let written = making(label, &mut editor, 0, &edits);
        let written = as_copies(&editor, &written);
        let (of_forms, rest) = written.split_at(copies.len());
        let wanted: Vec<(ObjRef, bool)> = copies.iter().map(|copy| (form, *copy)).collect();
        assert_eq!(of_forms, wanted, "{label}");
        // The page itself is written where it names a copy.
        let page = editor.page_ref(0).expect("the page");
        assert!(rest.iter().all(|(_, copy)| !copy), "{label}: {rest:?}");
        assert_eq!(
            rest.contains(&(page, false)),
            copies.contains(&true),
            "{label}"
        );
        let is = saved(label, &bytes, &editor);
        let built = open(&of(&forms, &page_of(drawn)));
        same_page(label, &is, 0, &built, 0);
    }
}

/// `bytes` with the forms `drawn` pairs each naming the other of its pair, so
/// that it may draw it.
fn naming_each_other(bytes: &[u8], drawn: &[(&str, &str)]) -> Vec<u8> {
    let mut editor = open(bytes).editor();
    for (form, drawn) in drawn {
        let named = Object::Ref(form_named(&editor, 0, drawn));
        let form = form_named(&editor, 0, form);
        restream(&mut editor, form, |editor, dict, _| {
            let own = Resolve::resolve_key(editor, dict, tinker_pdf_cos::Name::RESOURCES);
            let mut own = own.as_dict().expect("its resources").clone();
            let forms = Resolve::resolve_key(editor, &own, tinker_pdf_cos::Name::XOBJECT);
            let mut forms = forms.as_dict().cloned().unwrap_or_default();
            forms.insert(editor.intern(drawn.as_bytes()), named);
            own.insert(tinker_pdf_cos::Name::XOBJECT, Object::Dict(forms));
            dict.insert(tinker_pdf_cos::Name::RESOURCES, Object::Dict(own));
        });
    }
    editor.save(&WriteOptions::default())
}

/// A form that draws itself, which 8.10.1 forbids and no reader follows, is
/// edited where its own stream can be written. A copy of it would draw the form
/// it copies, and two that draw each other cannot each be written after the
/// other: neither is made.
#[test]
fn a_form_that_draws_itself_is_edited_in_place_or_not_at_all() {
    let itself = [HELD[0], HELD[1], HELD[2], "0.5 0 0 0.5 0 0 cm /Held Do"];
    let changed = [CHANGED[0], CHANGED[1]];
    let draws = "q 0.4 0 0 0.4 10 10 cm /Held Do Q";
    let again = "q 0.4 0 0 0.4 150 150 cm /Held Do Q";
    let document = |page: &[&str]| {
        let bytes = holding(&[("Held", false, &itself)], &[page]);
        naming_each_other(&bytes, &[("Held", "Held")])
    };
    let bytes = document(&[draws]);
    let mut editor = open(&bytes).editor();
    let form = form_named(&editor, 0, "Held");
    let read = page_objects::read(&editor, 0).expect("the page reads");
    let inner = &children(&read.objects()[0])[3];
    assert!(matches!(
        inner.kind,
        ObjectKind::Form {
            passed_over: true,
            ..
        }
    ));
    let written = making("drawn once", &mut editor, 0, &changed_in(&0.into()));
    assert_eq!(written, [form]);
    let is = open(&editor.save(&WriteOptions::default()));
    let built = open(&holding(&[("Held", false, &changed)], &[&[draws]]));
    same_page("drawn once", &is, 0, &built, 0);

    let refused = EditError::Entangled { object: 0.into() };
    let edits = changed_in(&0.into());
    refused_as("drawn twice", &document(&[draws, again]), &edits, refused);

    let one = [HELD[0], "0.5 0 0 0.5 0 0 cm /Two Do"];
    let two = [HELD[2], "0.5 0 0 0.5 0 0 cm /One Do"];
    let forms: [Held<'_>; 2] = [("One", false, &one), ("Two", false, &two)];
    let bytes = holding(&forms, &[&["/One Do", "/Two Do"]]);
    let bytes = naming_each_other(&bytes, &[("One", "Two"), ("Two", "One")]);
    let grey = |object: ObjectId| Edit::Fill {
        object,
        color: ObjectColor::Gray(0.5),
    };
    let in_each = [grey(inside_of(0, &[1, 0])), grey(inside_of(1, &[1, 0]))];
    let refused = EditError::Entangled { object: 0.into() };
    refused_as(
        "two that draw each other",
        &bytes,
        &in_each,
        refused.clone(),
    );
    refused_as("one inside the other", &bytes, &in_each[..1], refused);
}

/// An edit made from an old reading is refused where what it read is there no
/// longer: a form's content, the form a name stands for, or what an object
/// copied or an operator written draws.
#[test]
fn a_form_changed_since_it_was_read_is_stale() {
    let draws = "q 0.4 0 0 0.4 10 10 cm /Held Do Q";
    let forms: [Held<'_>; 3] = [
        ("Held", false, &HELD),
        ("Changed", false, &CHANGED),
        ("Around", false, &["/Changed Do"]),
    ];
    let bytes = holding(&forms, &[&[draws, "0 0 9 9 re f"], &["/Around Do"]]);
    let rewrite = |name: &'static str| {
        move |editor: &mut DocumentEditor| {
            let form = form_named(editor, 0, name);
            restream(editor, form, |_, _, data| data.extend_from_slice(b" 0 g"));
        }
    };
    let renamed = |editor: &mut DocumentEditor| {
        let other = resource(editor, 0, "XObject", "Changed");
        give(editor, 0, "XObject", "Held", other);
    };
    type Change<'a> = &'a dyn Fn(&mut DocumentEditor);
    let nothing: Change<'_> = &|_| {};
    let of_the_page = || vec![Edit::Remove { object: 1.into() }];
    let of_the_form = || changed_in(&0.into()).to_vec();
    let by_name = || vec![written(1, "/Around Do")];
    let (held, changed) = (rewrite("Held"), rewrite("Changed"));
    for (label, change, edits, stale) in [
        ("nothing", nothing, of_the_form(), false),
        ("the form drawn", &held, of_the_page(), true),
        ("the form edited", &held, of_the_form(), true),
        ("another form", &changed, of_the_form(), false),
        (
            "the name, for an edit of the page",
            &renamed,
            of_the_page(),
            false,
        ),
        (
            "the name, for one of the form",
            &renamed,
            of_the_form(),
            true,
        ),
        ("what operators draw", &changed, by_name(), true),
        ("the form drawn, for operators", &held, by_name(), true),
    ] {
        let mut editor = open(&bytes).editor();
        let page = page_objects::read(&editor, 0).expect("the page reads");
        change(&mut editor);
        let revision = editor.revision();
        let applied = page_objects::apply(&mut editor, &page, &edits);
        if stale {
            assert_eq!(applied, Err(EditError::Stale), "{label}");
            assert_eq!(editor.revision(), revision, "{label}");
        } else {
            assert!(applied.is_ok(), "{label}: {applied:?}");
        }
    }

    // A copy is of what the page it was read from drew then.
    for (name, stale) in [("Changed", true), ("Around", true), ("Held", false)] {
        let mut editor = open(&bytes).editor();
        let reader = Reader::new(&editor).expect("a reader");
        let copy = reader.page(1).expect("the other").copy(&0.into());
        rewrite(name)(&mut editor);
        let page = page_objects::read(&editor, 0).expect("the page reads");
        let edits = [inserted(1, copy.expect("the page draws it"))];
        let applied = page_objects::apply(&mut editor, &page, &edits);
        assert_eq!(
            applied == Err(EditError::Stale),
            stale,
            "{name}: {applied:?}"
        );
    }

    // The same reading twice: the first edit is what has happened since.
    let mut editor = open(&bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let edits = changed_in(&0.into());
    assert!(page_objects::apply(&mut editor, &page, &edits).is_ok());
    let again = page_objects::apply(&mut editor, &page, &edits);
    assert_eq!(again, Err(EditError::Stale));
    assert_eq!(
        again.unwrap_err().to_string(),
        "the page has changed since it was read"
    );
}

/// Two pages of one reading that draw one form are edited one after the other,
/// and each edit knows what the ones before it left: the form is copied for as
/// long as another page draws it, and is the last one's own.
#[test]
fn a_form_shared_by_pages_is_the_last_ones_own() {
    let draws = "q 0.4 0 0 0.4 10 10 cm /Held Do Q";
    let bytes = holding(&[("Held", false, &HELD)], &[&[draws][..]; 3]);
    for order in [[0, 1, 2], [2, 0, 1]] {
        let label = format!("{order:?}");
        let mut editor = open(&bytes).editor();
        let form = form_named(&editor, 0, "Held");
        let reader = Reader::new(&editor).expect("a reader");
        for (at, index) in order.into_iter().enumerate() {
            let page = reader.page(index).expect("the page reads");
            let edits = changed_in(&0.into());
            let applied = page_objects::apply(&mut editor, &page, &edits);
            let written = applied.expect("it applies").written;
            let is_last = at == 2;
            assert_eq!(as_copies(&editor, &written)[0], (form, !is_last), "{label}");
            assert_eq!(written.len(), if is_last { 1 } else { 3 }, "{label}");
        }
        let is = saved(&label, &bytes, &editor);
        let built = open(&holding(&[("Held", false, &CHANGED)], &[&[draws]]));
        for index in 0..3 {
            same_page(&label, &is, index, &built, 0);
        }
    }
}

/// Has an element of a structure tree claim the first sequence of the form page 0
/// names `Held` (14.7.4.2).
fn claimed(editor: &mut DocumentEditor) {
    let page = editor.page_ref(0).expect("the page");
    let form = form_named(editor, 0, "Held");
    restream(editor, form, |editor, dict, _| {
        dict.insert(editor.intern(b"StructParents"), Object::Int(0));
    });
    let (root, element) = (editor.allocate(), editor.allocate());
    let name = |name: &str| Object::Name(editor.intern(name.as_bytes()));
    let claim = [
        ("Type", name("MCR")),
        ("Pg", Object::Ref(page)),
        ("Stm", Object::Ref(form)),
        ("MCID", Object::Int(0)),
    ];
    let paragraph = [
        ("Type", name("StructElem")),
        ("S", name("P")),
        ("P", Object::Ref(root)),
        ("K", dictionary(editor, &claim)),
    ];
    let of_the_form = Object::Array(vec![Object::Ref(element)]);
    let parents = [("Nums", Object::Array(vec![Object::Int(0), of_the_form]))];
    let tree = [
        ("Type", name("StructTreeRoot")),
        ("K", Object::Ref(element)),
        ("ParentTree", dictionary(editor, &parents)),
        ("ParentTreeNextKey", Object::Int(1)),
    ];
    let paragraph = dictionary(editor, &paragraph);
    let tree = dictionary(editor, &tree);
    let marked = dictionary(editor, &[("Marked", Object::Bool(true))]);
    let [tree_root, mark_info] =
        ["StructTreeRoot", "MarkInfo"].map(|key| editor.intern(key.as_bytes()));
    editor.put(element, paragraph);
    editor.put(root, tree);
    assert!(editor.update_catalog(|catalog| {
        catalog.insert(tree_root, Object::Ref(root));
        catalog.insert(mark_info, marked);
    }));
}

/// The stream the element of [`claimed`] names, as `document` has it.
fn claims(document: &Document) -> Option<ObjRef> {
    let editor = document.editor();
    let mut at = editor.catalog().expect("a catalog");
    for key in ["StructTreeRoot", "K", "K"] {
        let next = Resolve::resolve_key(&editor, &at, editor.intern(key.as_bytes()));
        at = next.as_dict().expect("a dictionary").clone();
    }
    at.get_ref(editor.intern(b"Stm"))
}

/// **The structure tree goes on naming the form** (14.7.4.2): a copy keeps the
/// marked content of the form it was made of, its `/MCID`s with it, and the
/// element that claims the form's sequence claims the form's still. A form
/// written itself is claimed as it was.
#[test]
fn a_copy_of_a_form_is_claimed_by_no_element() {
    let sequence = "/P << /MCID 0 >> BDC 0 0 1 rg 20 20 100 60 re f EMC";
    let once = "q 0.4 0 0 0.4 10 10 cm /Held Do Q";
    let again = "q 0.4 0 0 0.4 150 150 cm /Held Do Q";
    for (label, parts) in [("once", &[once][..]), ("twice", &[once, again])] {
        let bytes = holding(&[("Held", false, &[sequence])], &[parts]);
        let bytes = altered(&bytes, claimed);
        let mut editor = open(&bytes).editor();
        let form = form_named(&editor, 0, "Held");
        assert_eq!(claims(&open(&bytes)), Some(form), "{label}");
        let fill = Edit::Fill {
            object: inside_of(0, &[0]),
            color: ObjectColor::Rgb([0.0, 0.6, 0.0]),
        };
        let written = making(label, &mut editor, 0, &[fill]);
        let is_copied = parts.len() > 1;
        assert_eq!(
            as_copies(&editor, &written)[0],
            (form, is_copied),
            "{label}"
        );
        let drawn = editor.stream_bytes(written[0]).expect("its content");
        assert!(drawn.starts_with(b"/P << /MCID 0 >> BDC"), "{label}");
        let is = saved(label, &bytes, &editor);
        assert_eq!(claims(&is), Some(form), "{label}");
    }
}

/// Of a list refused where what is drawn last is worked out, nothing is left:
/// not the copy a form edited before would have been, nor the number it would
/// have had.
#[test]
fn a_refusal_leaves_no_copy_behind() {
    let draws = "q 0.4 0 0 0.4 10 10 cm /Held Do Q";
    let page = [draws, draws, "BT /F0 20 Tf 9 200 Td (Text) Tj ET"];
    let bytes = holding(&[("Held", false, &HELD)], &[&page]);
    let mut editor = open(&bytes).editor();
    let read = page_objects::read(&editor, 0).expect("the page reads");
    let (next, revision) = (editor.upcoming(), editor.revision());
    let mut edits = changed_in(&0.into()).to_vec();
    edits.push(Edit::Font {
        object: 2.into(),
        font: b"F9".to_vec(),
        size: None,
    });
    let refused = EditError::NoSuchResource {
        object: 2.into(),
        name: b"F9".to_vec(),
    };
    let applied = page_objects::apply(&mut editor, &read, &edits);
    assert_eq!(applied, Err(refused));
    assert!(!editor.is_dirty() && editor.copies().is_empty());
    assert_eq!((editor.upcoming(), editor.revision()), (next, revision));

    edits.pop();
    let applied = page_objects::apply(&mut editor, &read, &edits);
    assert_eq!(applied.expect("it applies").written[0], next);
}

/// A form that brings no resources names what whatever draws it does (8.10.1):
/// what an edit inside it has to name is named there, by the page or by the form
/// around it, and the form is given no resources of its own.
#[test]
fn a_form_without_resources_is_edited_by_the_names_of_what_draws_it() {
    let draws = "q 0.4 0 0 0.4 10 10 cm /Held Do Q";
    let edits = |form: &ObjectId| {
        let overlay = Edit::Blend {
            object: form.child(2),
            mode: BlendMode::Overlay,
        };
        let other_font = Edit::Font {
            object: form.child(1),
            font: b"F7".to_vec(),
            size: Some(30.0),
        };
        [overlay, other_font]
    };
    let around: Held<'_> = ("Around", false, &[draws]);
    let bare = |pages: &[&[&str]]| {
        altered(
            &holding(&[("Held", false, &HELD), around], pages),
            |editor| {
                let form = form_named(editor, 0, "Held");
                restream(editor, form, |_, dict, _| without_resources(dict));
                let around = form_named(editor, 0, "Around");
                let font = resource(editor, 0, "Font", "F0");
                // The font goes by a name of its own in what draws the form.
                for index in 0..pages.len() {
                    give(editor, index as u32, "Font", "F7", font.clone());
                }
                restream(editor, around, |editor, dict, _| {
                    let own = Resolve::resolve_key(editor, dict, tinker_pdf_cos::Name::RESOURCES);
                    let mut own = own.as_dict().expect("its resources").clone();
                    let key = tinker_pdf_cos::Name::FONT;
                    let fonts = Resolve::resolve_key(editor, &own, key);
                    let mut fonts = fonts.as_dict().expect("its fonts").clone();
                    fonts.insert(editor.intern(b"F7"), font);
                    own.insert(key, Object::Dict(fonts));
                    dict.insert(tinker_pdf_cos::Name::RESOURCES, Object::Dict(own));
                });
            },
        )
    };
    const IS: [&str; 3] = [
        HELD[0],
        "BT /F0 30 Tf 20 150 Td (Before) Tj ET",
        "/GO gs 0 0 1 rg 150 90 100 60 re f",
    ];
    let built = |page: &str| {
        let mut builder = builder_with_modes();
        let mode = ExtGState {
            blend_mode: Some(BlendMode::Overlay),
            ..ExtGState::default()
        };
        assert!(builder.add_ext_gstate(b"GO", &mode));
        for (name, parts) in [("Held", &IS[..]), ("Around", &[draws])] {
            let content = parts.join("\n");
            let form = FormXObject {
                bbox: [0.0, 0.0, 300.0, 300.0],
                matrix: Some([0.9, 0.1, -0.1, 0.9, 25.0, 5.0]),
                group: None,
                content: content.as_bytes(),
            };
            assert!(builder.add_form(name.as_bytes(), &form));
        }
        builder.add_page(300.0, 300.0, |of| of.raw(page.as_bytes()));
        open(&builder.finish())
    };
    let resources_of = |document: &Document, form: ObjRef| {
        let dict = document.cos().get(form).expect("the form");
        let dict = dict.as_dict().expect("a stream");
        dict.get(tinker_pdf_cos::Name::RESOURCES).is_some()
    };
    // Drawn by the page: once, and by another page too.
    for (label, pages, copied) in [
        ("one page", &[&[draws][..]][..], false),
        ("two pages", &[&[draws][..], &[draws]], true),
    ] {
        let bytes = bare(pages);
        let mut editor = open(&bytes).editor();
        let form = form_named(&editor, 0, "Held");
        let written = making(label, &mut editor, 0, &edits(&0.into()));
        assert_eq!(as_copies(&editor, &written)[0], (form, copied), "{label}");
        let page = editor.page_ref(0).expect("the page");
        assert_eq!(written.last(), Some(&page), "{label}: it names the mode");
        let is = saved(label, &bytes, &editor);
        assert!(!resources_of(&is, written[0]), "{label}");
        same_page(label, &is, 0, &built(draws), 0);
        for index in 1..is.page_count() {
            same_page(label, &is, index, &open(&bytes), index);
        }
    }

    // Drawn by a form, whose resources then name the mode; the page is not
    // written at all.
    let bytes = bare(&[&["/Around Do"]]);
    let mut editor = open(&bytes).editor();
    let [form, outer] = ["Held", "Around"].map(|name| form_named(&editor, 0, name));
    let written = making("in a form", &mut editor, 0, &edits(&inside_of(0, &[0])));
    assert_eq!(written, [form, outer]);
    let is = saved("in a form", &bytes, &editor);
    assert!(!resources_of(&is, form) && resources_of(&is, outer));
    same_page("in a form", &is, 0, &built("/Around Do"), 0);
}

/// What a form is drawn in goes on into it (8.10.1), so an edit inside one that
/// puts something back puts back what is there now: what the page set, and what
/// the same list has it set instead, whether or not the form goes elsewhere.
#[test]
fn an_edit_inside_a_form_goes_on_from_what_draws_it() {
    // Nothing in the form sets the colour its runs and its last path are in.
    const SHOWS: &str = "BT /F0 16 Tf 20 150 Td (one ) Tj (two ) Tj (three) Tj ET";
    const LAST: &str = "150 90 100 60 re f";
    let red = "BT /F0 16 Tf 20 150 Td (one ) Tj 1 0 0 rg (two ) Tj @ (three) Tj ET";
    let recolour = |object: ObjectId, color: [f64; 3]| Edit::Fill {
        object,
        color: ObjectColor::Rgb(color),
    };
    let two = |form: usize| recolour(inside_of(form, &[1]), [1.0, 0.0, 0.0]);
    let blue = |form: usize| recolour(form.into(), [0.0, 0.0, 1.0]);
    let place = Edit::Matrix {
        object: 1.into(),
        matrix: [0.5, 0.0, 0.0, 0.5, 100.0, 100.0],
    };
    let first = "0.3 g 0 0 9 9 re f";
    let last = "0.6 g 200 0 9 9 re f";
    let page = [first, "q 0 0.5 0 rg 0.8 0 0 0.8 10 10 cm /Held Do Q", last];
    for is_group in [false, true] {
        let bytes = holding(&[("Held", is_group, &[SHOWS, LAST])], &[&page]);
        for (label, edits, now, built) in [
            (
                "the run alone",
                vec![two(1)],
                "0 0.5 0 rg",
                [first, page[1], last].to_vec(),
            ),
            (
                "and what the form is drawn in",
                vec![two(1), blue(1)],
                "0 0 1 rg",
                vec![first, "q 0 0 1 rg 0.8 0 0 0.8 10 10 cm /Held Do Q", last],
            ),
            (
                "and where it is",
                vec![blue(1), two(1), place.clone()],
                "0 0 1 rg",
                vec![first, "q 0 0 1 rg 0.5 0 0 0.5 100 100 cm /Held Do Q", last],
            ),
            (
                "and drawn after all",
                vec![two(1), moved(1, 3), blue(1)],
                "0 0 1 rg",
                vec![first, last, "q 0 0 1 rg 0.8 0 0 0.8 10 10 cm /Held Do Q"],
            ),
        ] {
            let label = format!("{label}, a group: {is_group}");
            let is = edited(&label, &bytes, &edits);
            let shows = red.replace('@', now);
            let built = holding(&[("Held", is_group, &[&shows, LAST])], &[&built]);
            draws_as(&label, &is, &built);
        }
    }

    // In a sequence of its text object the run cannot be set apart, and what it
    // leaves is put back by the operator the page set it with.
    let marked = "/P BMC BT /F0 16 Tf 20 150 Td /P BMC (one ) Tj (two ) Tj (three) Tj EMC ET EMC";
    let bytes = holding(&[("Held", false, &[marked, LAST])], &[&page]);
    let form = content_grammar_support::forms(&edited("marked", &bytes, &[two(1)]), 0);
    let text = String::from_utf8(form[0].1.clone()).expect("ASCII");
    assert!(text.contains("0 0.5 0 rg"), "{text}");
    // Of a list that changes what the page sets too, no operator there says
    // what it becomes.
    let refused = EditError::SplitsSequence {
        object: inside_of(1, &[1]),
    };
    refused_as("marked, and blue", &bytes, &[two(1), blue(1)], refused);
}

/// **Places inside a form take what a page's do**: an object the page draws, one
/// of another page and operators, each at its place in the form and cut by
/// nothing. The box of the form clips what is drawn in it (8.10.2), and what
/// would be cut is refused, as is a place in a form that a layer hides. What a
/// stream draws stays in it: a move out of a form, or into one, is refused.
#[test]
fn things_are_drawn_at_places_inside_a_form() {
    let drawn = "0 0.5 0 rg 100 60 60 40 re f";
    let page: &[&str] = &["0.3 g 0 0 9 9 re f", "/Held Do", "0.6 g 200 0 9 9 re f"];
    let bytes = holding(&[("Held", false, &HELD)], &[page, &[drawn]]);
    let between = [HELD[0], "q", drawn, "Q", HELD[1], HELD[2]];
    let last = [HELD[0], HELD[1], HELD[2], "q", drawn, "Q"];
    let at = |place: usize| inside_of(1, &[place]);
    for (label, before, built) in [("between", at(1), &between[..]), ("last", at(3), &last)] {
        let built = holding(&[("Held", false, built)], &[page]);
        let is = edited(label, &bytes, &[written(before.clone(), drawn)]);
        draws_as(label, &is, &built);
        let made = |bytes: &[u8]| {
            let mut editor = open(bytes).editor();
            let reader = Reader::new(&editor).expect("a reader");
            let read = reader.page(0).expect("the page reads");
            let copy = reader.page(1).expect("the other").copy(&0.into());
            // Where the form's own space has it.
            let copy = copy.expect("a path").under([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            let edits = [inserted(before.clone(), copy)];
            page_objects::apply(&mut editor, &read, &edits).expect("it applies");
            saved(label, bytes, &editor)
        };
        same_page(label, &made(&bytes), 0, &open(&built), 0);
    }

    for (label, bytes, edits, refused, said) in [
        (
            "past the form's box",
            bytes.clone(),
            vec![written(at(1), "250 9 100 40 re f")],
            EditError::Clipped { before: at(1) },
            "a clip before object 1/1 would cut what is drawn there",
        ),
        (
            "in a hidden layer",
            {
                let mut builder = builder_with_modes();
                let layer = builder.add_layer("Hidden", false).expect("a layer");
                let content = HELD.join("\n");
                let form = FormXObject {
                    bbox: [0.0, 0.0, 300.0, 300.0],
                    matrix: None,
                    group: None,
                    content: content.as_bytes(),
                };
                assert!(builder.add_form(b"Held", &form));
                builder.add_page(300.0, 300.0, |of| {
                    of.raw(page.join("\n").as_bytes());
                    assert!(of.optional(layer, |of| of.raw(b"9 9 9 9 re f")));
                });
                altered(&builder.finish(), |editor| {
                    let layer = resource(editor, 0, "Properties", "OC0");
                    let form = form_named(editor, 0, "Held");
                    restream(editor, form, |editor, dict, _| {
                        dict.insert(editor.intern(b"OC"), layer);
                    });
                })
            },
            vec![written(at(1), drawn)],
            EditError::Hidden { before: at(1) },
            "a hidden layer stands round the place before object 1/1",
        ),
        (
            "out of the form",
            bytes.clone(),
            vec![moved(at(0), 0)],
            EditError::AnotherStream {
                object: at(0),
                before: 0.into(),
            },
            "object 1/0 is drawn by another stream than the place before object 0",
        ),
        (
            "into the form",
            bytes.clone(),
            vec![moved(0, at(3))],
            EditError::AnotherStream {
                object: 0.into(),
                before: at(3),
            },
            "object 0 is drawn by another stream than the place before object 1/3",
        ),
        (
            "past its last place",
            bytes.clone(),
            vec![written(at(4), drawn)],
            EditError::NoSuchObject { object: at(4) },
            "the page draws no object 1/4",
        ),
        (
            "in a form drawn inside a path",
            page_of(&["20 20 5 5 re /Fm0 Do f"]),
            vec![written(inside_of(0, &[0]), drawn)],
            EditError::Entangled { object: 0.into() },
            "object 0 cannot be taken apart from what is drawn around it",
        ),
        (
            "in what is no form",
            bytes.clone(),
            vec![written(inside_of(0, &[0]), drawn)],
            EditError::NoSuchObject {
                object: inside_of(0, &[0]),
            },
            "the page draws no object 0/0",
        ),
    ] {
        assert_eq!(refused.to_string(), said, "{label}");
        refused_as(label, &bytes, &edits, refused);
    }
}

/// Forms are followed as deep as [`MAX_FORM_DEPTH`] goes, and nothing is put
/// where it would draw one past it. A page with more of them below draws what
/// was not read, which may be the form edited, so that one is copied.
#[test]
fn nothing_is_drawn_deeper_than_forms_are_followed() {
    let nested = |forms: usize| {
        let names: Vec<String> = (0..forms).map(|at| format!("At{at}")).collect();
        let inner = names.iter().map(|name| format!("/{name} Do"));
        let parts: Vec<Vec<String>> = std::iter::once(String::from("9 9 5 5 re f"))
            .chain(inner)
            .map(|drawn| vec![String::from("0.5 g 0 0 5 5 re f"), drawn])
            .collect();
        let parts: Vec<Vec<&str>> = parts
            .iter()
            .map(|parts| parts.iter().map(String::as_str).collect())
            .collect();
        let held: Vec<Held<'_>> = names
            .iter()
            .zip(&parts)
            .map(|(name, parts)| (name.as_str(), false, &parts[..]))
            .collect();
        holding(&held, &[&[&format!("/At{} Do", forms - 1)]])
    };
    let depth = MAX_FORM_DEPTH as usize;
    let deepest = nested(depth);
    // The second thing each draws is the form in it.
    let at = |depth: usize, place: usize| {
        let mut inside = vec![1; depth - 1];
        inside.push(place);
        inside_of(0, &inside)
    };
    let rectangle = written(at(depth, 1), "20 20 9 9 re f");
    let form = |depth: usize| written(at(depth, 1), "/Fm0 Do");
    let refused = EditError::TooDeep {
        object: at(depth, 1),
    };
    refused_as("one more form", &deepest, &[form(depth)], refused);
    for (label, edits) in [("a path", [rectangle]), ("one above it", [form(depth - 1)])] {
        let mut editor = open(&deepest).editor();
        assert_eq!(making(label, &mut editor, 0, &edits).len(), 1, "{label}");
    }

    let grey = [Edit::Remove { object: at(1, 0) }];
    for (label, bytes, copied) in [
        ("all followed", deepest, false),
        ("one passed over", nested(depth + 1), true),
    ] {
        let mut editor = open(&bytes).editor();
        let read = page_objects::read(&editor, 0).expect("the page reads");
        let form = form_of(&read, &0.into());
        let written = making(label, &mut editor, 0, &grey);
        assert_eq!(as_copies(&editor, &written)[0], (form, copied), "{label}");
        saved(label, &bytes, &editor);
    }
}

/// A page draws a form in a dozen bytes, and each placement the list changes
/// otherwise is a copy as long as the form: past what one list may write they
/// are refused, and a list for a few of them at a time is not.
#[test]
fn copies_of_a_form_past_what_a_list_may_write_are_refused() {
    let long = format!("0 0 9 9 re f %{}", " ".repeat(13 << 20));
    let placements = ["q 0.1 0 0 0.1 0 0 cm /Held Do Q"; 6];
    let bytes = holding(&[("Held", false, &[&long])], &[&placements]);
    let mut editor = open(&bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let every: Vec<Edit> = (0..6)
        .map(|form| Edit::Fill {
            object: inside_of(form, &[0]),
            color: ObjectColor::Gray(form as f64 / 8.0 + 0.1),
        })
        .collect();
    let applied = page_objects::apply(&mut editor, &page, &every);
    let Err(EditError::TooLarge { bytes }) = applied else {
        panic!("{applied:?}");
    };
    assert!(bytes > 64 << 20 && bytes < 66 << 20, "{bytes}");
    assert!(!editor.is_dirty());
    assert_eq!(
        EditError::TooLarge { bytes }.to_string(),
        format!("the edits write {bytes} bytes, more than one list may")
    );
    let applied = page_objects::apply(&mut editor, &page, &every[..5]);
    // Five copies: the sixth placement still draws the form.
    assert_eq!(applied.expect("it applies").written.len(), 5 + 2);
}

/// A document of `count` pages in one flat tree, each drawing `page` from a
/// stream of its own, then `/Own`, a form nothing else draws, and `/Shared`,
/// one every page does; both draw `form`.
fn many(count: usize, page: &[&str], form: &[&str]) -> Vec<u8> {
    // 1 the catalog, 2 the page tree, 3 to 5 the face, 6 the form they share,
    // then each page, its content and its form from 7.
    let form = guard_support::stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 300 300]\n\
         /Resources << /Font << /F0 3 0 R >> >>",
        form.join("\n").as_bytes(),
    );
    let kids = (0..count).map(|at| format!("{} 0 R ", 7 + 3 * at));
    let mut objects = vec![
        guard_support::object("<< /Type /Catalog /Pages 2 0 R >>"),
        guard_support::object(&format!(
            "<< /Type /Pages /Count {count} /MediaBox [0 0 300 300] /Kids [{}] >>",
            kids.collect::<String>()
        )),
    ];
    objects.extend(guard_support::face(3));
    objects.push(form.clone());
    let placed = "q 0.5 0 0 0.5 140 0 cm /Own Do Q q 0.3 0 0 0.3 200 200 cm /Shared Do Q";
    let drawn = [page, &[placed]].concat().join("\n");
    for at in 0..count {
        let content = 8 + 3 * at;
        objects.push(guard_support::object(&format!(
            "<< /Type /Page /Parent 2 0 R /Contents {content} 0 R /Resources <<\n\
             /Font << /F0 3 0 R >> /XObject << /Own {} 0 R /Shared 6 0 R >> >> >>",
            content + 1
        )));
        objects.push(guard_support::stream("", drawn.as_bytes()));
        objects.push(form.clone());
    }
    guard_support::pdf(&objects)
}

/// **Editing every page of a document is linear in its pages** (guard A2's
/// sizes and bound, `docs/design/performance.md`): one reading of the editor,
/// each page read from it, an object removed from it and another recoloured,
/// and one save count at most 4.4 times at 4 000 pages what they do at 1 000.
/// So do the same edits of what its forms draw, one form it alone draws and one
/// every page does. The tally is the one the save hands back, with the view,
/// every page's reading and every edit in it.
#[test]
fn editing_every_page_is_linear() {
    const BOUND: f64 = 1.1 * 4.0;
    let its_own = vec![
        Edit::Fill {
            object: 0.into(),
            color: ObjectColor::Rgb([0.0, 0.6, 0.0]),
        },
        Edit::Remove { object: 1.into() },
    ];
    let of_its_forms = [changed_in(&3.into()), changed_in(&4.into())].concat();
    for (label, edits, built) in [
        ("its own", its_own, many(1, &CHANGED, &HELD)),
        ("its forms'", of_its_forms, many(1, &HELD, &CHANGED)),
    ] {
        let built = open(&built);
        let [small, large] = guard_support::A2_PAGES.map(|count| {
            let input = many(count, &HELD, &HELD);
            let mut editor = open(&input).editor();
            editor.count_work();
            let reader = Reader::new(&editor).expect("a view");
            for index in 0..reader.page_count() {
                let page = reader.page(index).expect("the page reads");
                let applied = page_objects::apply(&mut editor, &page, &edits);
                applied.unwrap_or_else(|refused| panic!("{label}, page {index}: {refused}"));
            }
            let options = SaveOptions {
                stats: true,
                ..SaveOptions::default()
            };
            let saved = write::save(&mut editor, &options);
            let handed = Handed::from(saved.bytes).with_copies(editor.copies());
            let document = written_support::rewritten(label, &input, handed);
            let pages = document.page_count();
            assert_eq!(pages as usize, count);
            for index in [0, pages / 2, pages - 1] {
                same_page(label, &document, index, &built, 0);
            }
            saved.stats.expect("asked for")
        });
        let ratio = large.work() as f64 / small.work() as f64;
        let each = |of: fn(&Stats) -> u64| of(&large) as f64 / of(&small).max(1) as f64;
        let counters = format!(
            "page walks {:.2}, nodes {:.2}, entries {:.2}, streams {:.2}, rows {:.2}, \
             tokens {:.2}, operators {:.2}",
            each(|stats| stats.page_walks),
            each(|stats| stats.page_nodes_visited),
            each(|stats| stats.page_entries_copied),
            each(|stats| stats.streams_decoded),
            each(|stats| stats.xref_entries_read),
            each(|stats| stats.content_tokens_read),
            each(|stats| stats.operators_run),
        );
        assert!(
            ratio <= BOUND,
            "{label}: work {} at {} pages against {} at {}, {ratio:.2}x, over {BOUND}; {counters}",
            large.work(),
            guard_support::A2_PAGES[1],
            small.work(),
            guard_support::A2_PAGES[0]
        );
        println!("guard-a2-objects: RAN {label} {ratio:.2}x within {BOUND}; {counters}");
    }
}

/// Counting changes nothing an edit writes: an editor that counts makes the
/// document one that does not makes. And what is counted is the editor's, not
/// the reading's: edits made to what was read before it was asked to count are
/// counted all the same, the streams they read again and the operators they run
/// again among them.
#[test]
fn a_counted_edit_writes_what_an_uncounted_one_does() {
    let input = many(2, &HELD, &HELD);
    let edits = [
        vec![
            Edit::Text {
                object: 1.into(),
                text: "Counted".to_string(),
            },
            written(2, "0 1 0 rg 9 9 9 9 re f"),
        ],
        changed_in(&3.into()).to_vec(),
        changed_in(&4.into()).to_vec(),
    ]
    .concat();
    let made = |before: bool, after: bool| {
        let mut editor = open(&input).editor();
        if before {
            editor.count_work();
        }
        let page = page_objects::read(&editor, 0).expect("the page reads");
        let count = |editor: &DocumentEditor| editor.work().map(|work| work.stats());
        let read = count(&editor);
        if after {
            editor.count_work();
        }
        page_objects::apply(&mut editor, &page, &edits).expect("it applies");
        let work = count(&editor).unwrap_or_default();
        let saved = editor.save(&WriteOptions::default());
        let handed = Handed::from(&saved).with_copies(editor.copies());
        written_support::rewritten("a counted edit", &input, handed);
        (saved, read.unwrap_or_default(), work)
    };
    let (uncounted, _, nothing) = made(false, false);
    assert_eq!(nothing, Stats::default());
    let (counted, read, all) = made(true, true);
    let (late, _, edit) = made(false, true);
    assert!(counted == uncounted && late == uncounted, "the same bytes");
    assert_eq!(read.work() + edit.work(), all.work());
    assert!(edit.content_tokens_read > 0 && edit.operators_run > 0);
    assert!(edit.streams_decoded > 0 && edit.page_walks > 0);
}
/// **An object put in a layer is drawn where that is shown and nowhere else, and everything drawn
/// after it as it was either way** (ED-40.2): every kind of object, alone and with everything else
/// that is asked of it, where it stands and where it is moved to. Hidden, the page draws as one
/// that the object is removed from; and an object that is in the layer already is put in it by
/// nothing.
#[test]
fn an_object_put_in_a_layer_is_drawn_where_that_is_shown() {
    let clips = "q 0 1 1 rg 100 60 60 40 re W* f 1 0 1 rg 90 50 40 40 re f Q";
    let each = EACH.into_iter().chain([("a path that clips", clips)]);
    let object = || ObjectId::from(2);
    for (thing, each) in each {
        let [on, off] = [true, false].map(|visible| {
            let mut editor = open(&page_of(&[BEFORE, each, AFTER])).editor();
            editor.add_layer("Layer", visible, &LayerUsage::default());
            editor.save(&WriteOptions::default())
        });
        let layer = open(&on).layers()[0].reference;
        let [a, b, c, d, e, f] = objects(&on, 0).objects()[2].matrix;
        let moves = Edit::Matrix {
            object: object(),
            matrix: [a, b, c, d, e + 30.0, f + 20.0],
        };
        let states = [
            Edit::Fill {
                object: object(),
                color: ObjectColor::Rgb([1.0, 0.0, 1.0]),
            },
            Edit::Stroke {
                object: object(),
                color: ObjectColor::Gray(0.5),
            },
            Edit::Blend {
                object: object(),
                mode: BlendMode::Multiply,
            },
            Edit::Dash {
                object: object(),
                dashes: vec![5.0, 2.0],
                phase: 1.0,
            },
        ];
        let first = Edit::Move {
            object: object(),
            before: 0.into(),
        };
        let removed = edited(thing, &off, &[Edit::Remove { object: object() }]);
        for (how, asked, place) in [
            ("alone", vec![], 2),
            ("moved along", vec![moves.clone()], 2),
            ("in another state", states.to_vec(), 2),
            ("drawn first", vec![first.clone()], 0),
            (
                "with all of it",
                [&states[..], &[moves.clone(), first.clone()]].concat(),
                0,
            ),
        ] {
            let label = format!("{thing}, {how}");
            let expected = match asked.is_empty() {
                true => open(&on),
                false => edited(&label, &on, &asked),
            };
            let puts = Edit::Layer {
                object: object(),
                layer,
            };
            let edits = [&asked[..], &[puts]].concat();
            let shown = edited(&label, &on, &edits);
            let hidden = edited(&label, &off, &edits);
            for (is, was) in [(&shown, &expected), (&hidden, &removed)] {
                for (is, was) in pictures(is, 0).into_iter().zip(pictures(was, 0)) {
                    assert!(render_support::ink(&was) > 0, "{label}: a blank page");
                    same_picture(was, is, &label);
                }
            }
            let of = |document: &Document| {
                let page = page_objects::read(&document.editor(), 0).expect("the page reads");
                page.objects().iter().map(kind).collect::<Vec<_>>()
            };
            assert_eq!(of(&shown), of(&expected), "{label}");
            assert_eq!(of(&hidden), of(&expected), "{label}");

            let mut editor = shown.editor();
            let page = page_objects::read(&editor, 0).expect("the page reads");
            let again = Edit::Layer {
                object: place.into(),
                layer: shown.layers()[0].reference,
            };
            let applied = page_objects::apply(&mut editor, &page, &[again]);
            assert_eq!(applied, Ok(Applied::default()), "{label}");
            assert!(!editor.is_dirty(), "{label}");
        }
    }
}

/// What is no layer of the document is refused by name, and nothing is written; and an object is
/// put in a layer where no graphics state can be saved any more, which a layer does not do.
#[test]
fn an_object_is_put_in_a_layer_of_the_document_and_in_nothing_else() {
    let deep = format!(
        "{} 0 0 1 rg 10 10 50 50 re f {}",
        "q ".repeat(64),
        "Q ".repeat(64)
    );
    let mut editor = open(&page_of(&[BEFORE, &deep, AFTER])).editor();
    editor.add_layer("Layer", true, &LayerUsage::default());
    let bytes = editor.save(&WriteOptions::default());
    let put = |layer| Edit::Layer {
        object: 2.into(),
        layer,
    };
    let mut editor = open(&bytes).editor();
    let page = page_objects::read(&editor, 0).expect("the page reads");
    let content = editor.page_contents(editor.page_ref(0).expect("a page"))[0];
    for other in [content, ObjRef::new(9_999, 0)] {
        let refused = page_objects::apply(&mut editor, &page, &[put(other)]);
        let expected = EditError::NoSuchLayer {
            object: 2.into(),
            layer: other,
        };
        assert_eq!(refused, Err(expected));
        assert!(!editor.is_dirty());
    }
    let blend = Edit::Blend {
        object: 2.into(),
        mode: BlendMode::Multiply,
    };
    let refused = page_objects::apply(&mut editor, &page, &[blend]);
    assert_eq!(refused, Err(EditError::TooDeep { object: 2.into() }));
    let layer = open(&bytes).layers()[0].reference;
    let document = edited("a layer sixty-four states deep", &bytes, &[put(layer)]);
    draws_as("a layer sixty-four states deep", &document, &bytes);
}
