//! A page read into the objects it draws, and edited
//! (`docs/design/page-objects.md`): what each reads as, held to what the
//! builder that made the page wrote, and what each edit writes, held to a page
//! built with the edit made.

use tinker_pdf::page_objects::{
    self, Applied, ClipShape, Edit, EditError, FillRule, ObjectColor, ObjectId, ObjectKind,
    PageObject, PageObjects, ReadError, Reader, TextRun,
};
use tinker_pdf::{
    Bitmap, BlendMode, CieSpace, DeviceSpace, Document, DocumentBuilder, ExtGState, FontKind,
    FormXObject, Function, Glyph, ImageData, ImagePath, LineCap, Object, Quad, RenderOptions,
    Shading, WriteMode, WriteOptions,
};
use tinker_pdf_content::interpret::skip_inline_image;
use tinker_pdf_content::{Token, Tokenizer};
use tinker_pdf_cos::StreamData;

mod content_grammar_support;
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

/// An object named twice, one the page does not draw, one inside a form and one
/// that cannot be taken apart are refused by name, and nothing is written.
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
            vec![remove(0.into()), remove(child.clone())],
            EditError::InsideForm { object: child },
            "object 2/0 is drawn inside a form",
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
    let object = || ObjectId::from(2);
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
    builder.add_page(300.0, 300.0, |page| {
        for part in parts {
            page.raw(part.as_bytes());
        }
    });
    builder.finish()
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
