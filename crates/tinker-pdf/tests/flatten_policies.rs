//! Flattening: annotations painted into what their page draws (12.5.5).

mod look_support;
mod render_support;
mod written_support;

use std::collections::BTreeSet;

use look_support::{edited, pdf_file, stream_object};
use tinker_pdf::{Document, LayerOptions, RenderOptions, Usage};
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object};

/// The pixels of a page with its annotations drawn, at scales that put edges on the
/// lines between pixels and across them.
fn pixels(document: &Document) -> Vec<Vec<u8>> {
    let page = document.page(0).expect("the page");
    let at = |scale: f64| page.render(&RenderOptions::at_dpi(72.0 * scale)).data;
    [1.0, 1.5, 4.0].map(at).to_vec()
}

/// An array of a rectangle's corners.
fn rectangle(corners: [f64; 4]) -> Object {
    Object::Array(corners.map(Object::Real).to_vec())
}

/// **A page draws the same once its annotations are part of its content.** This one
/// draws with resources it inherits, one of them under a name flattening gives; its
/// `/Contents` is an array that is an object of its own; and its content ends with
/// a clip, the space scaled and a colour set outside any `q`, a save open, and a sequence
/// open whose layer is hidden. The annotation's rectangle is an object of its own that the
/// editor has moved, and a second annotation is added and flattened after the first.
#[test]
fn a_flattened_page_draws_what_it_drew() {
    const RECT: ObjRef = ObjRef { num: 7, gen: 0 };
    const LOOK: ObjRef = ObjRef { num: 10, gen: 0 };
    let file = || {
        let object = |text: &str| text.as_bytes().to_vec();
        pdf_file(&[
            object(
                "<< /Type /Catalog /Pages 2 0 R \
                 /OCProperties << /OCGs [11 0 R] /D << /OFF [11 0 R] >> >> >>",
            ),
            object(
                "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 100 100] /Resources \
                 << /XObject << /TpdfFlat0 8 0 R >> /Properties << /Off 11 0 R >> >> >>",
            ),
            object("<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Annots 12 0 R >>"),
            object("[5 0 R 6 0 R]"),
            stream_object(
                "",
                b"0.9 0.9 0.5 rg 0 0 100 50 re f /TpdfFlat0 Do 0 0 35 100 re W n \
                  2 0 0 2 0 0 cm 0 0 1 rg",
            ),
            stream_object("", b"q 5 5 10 10 re f /OC /Off BDC"),
            object("[10 60 50 90]"),
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [0 0 100 100]",
                b"1 0 0 rg 40 40 20 20 re f",
            ),
            object("<< /Type /Annot /Subtype /Square /Rect 7 0 R /F 4 /AP << /N 10 0 R >> >>"),
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [0 0 20 10]",
                b"0 0.6 0 rg 0 0 20 10 re f 1 1 1 rg 5 2.5 10 5 re f",
            ),
            object("<< /Type /OCG /Name (Off) >>"),
            object("[9 0 R]"),
        ])
    };
    let second = |editor: &DocumentEditor| {
        let mut look = Dict::new();
        look.insert(Name::N, Object::Ref(LOOK));
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(editor.intern(b"Annot")));
        let subtype = Object::Name(editor.intern(b"Square"));
        dict.insert(editor.intern(b"Subtype"), subtype);
        dict.insert(editor.intern(b"Rect"), rectangle([55.0, 45.0, 95.0, 75.0]));
        dict.insert(editor.intern(b"AP"), Object::Dict(look));
        dict
    };
    let [kept, flattened] = [false, true].map(|flattens| {
        edited("a page of two annotations", file(), |editor| {
            editor.put(RECT, rectangle([20.0, 60.0, 60.0, 80.0]));
            if flattens {
                assert_eq!(editor.flatten_annotations(0), Some(1), "the first");
            }
            let annotation = second(editor);
            editor.add_annotation(0, annotation).expect("it is added");
            if flattens {
                assert_eq!(editor.flatten_annotations(0), Some(1), "the second");
            }
        })
    });
    let count = |document: &Document| document.page(0).expect("the page").annotations().len();
    assert_eq!((count(&kept), count(&flattened)), (2, 0));
    assert!(pixels(&kept) == pixels(&flattened), "the pixels differ");
}

/// **A flattened annotation is still painted in its blend mode** (ISO 32000-2
/// 12.5.5), as the group its form's `/Group` makes it, or the one a form without one
/// is. Annotations share an appearance that paints past its box and over itself, at
/// rectangles that lie over one another, fitted as they are and turned and scaled: two
/// in one mode, one in another, and after them one with none and one with `Normal`'s
/// other name. Those two are painted an object at a time where the group is neither
/// isolated nor a knockout group, which it comes to but for how it rounds.
#[test]
fn a_flattened_annotation_keeps_its_blend_mode() {
    const ANNOTATIONS: [(&str, &str); 5] = [
        ("10 10 50 30", "/BM /Multiply"),
        ("30.3 20.7 88.1 61.9", "/BM /Screen"),
        ("5 40 45 90", "/BM /Multiply"),
        ("60 5 95 45", ""),
        ("40 50 70 95", "/BM /Compatible"),
    ];
    // The form's group, how many of the annotations are on the page, how many forms
    // they are painted by, and how many levels of a colour rounding may make.
    let kinds = [
        ("", 5, 2, 0),
        ("/Group << /S /Transparency >>", 3, 1, 0),
        ("/Group << /S /Transparency >>", 5, 1, 2),
        ("/Group << /S /Transparency /I true >>", 5, 1, 0),
        ("/Group << /S /Transparency /K true >>", 5, 1, 0),
    ];
    for (group, count, forms, levels) in kinds {
        for matrix in ["", "/Matrix [0 2 -2 0 3 1]"] {
            let what = format!("{group} {matrix}");
            let annotations = &ANNOTATIONS[..count];
            let annots: Vec<_> = (0..count).map(|at| format!("{} 0 R", 6 + at)).collect();
            let mut objects = vec![
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
                     /Contents 4 0 R /Annots [{}] >>",
                    annots.join(" ")
                )
                .into_bytes(),
                stream_object(
                    "",
                    b"0.4 0.8 0.6 rg 0 0 100 55 re f 0.9 0.7 0.2 rg 35 0 30 100 re f",
                ),
                stream_object(
                    &format!(
                        "/Type /XObject /Subtype /Form /BBox [4 2 44 22] {group} {matrix} \
                         /Resources << /ExtGState << /GS << /BM /Multiply /ca 0.5 >> >> >>"
                    ),
                    b"0.6 0.4 0.8 rg -30 -30 60 200 re f /GS gs 0.2 1 0.4 rg 20 -30 200 200 re f",
                ),
            ];
            objects.extend(annotations.iter().map(|(rect, mode)| {
                format!(
                    "<< /Type /Annot /Subtype /Square /Rect [{rect}] {mode} /AP << /N 5 0 R >> >>"
                )
                .into_bytes()
            }));
            let file = pdf_file(&objects);
            let kept = Document::open(file.clone()).expect("it opens");
            let flattened = edited(&what, file, |editor| {
                assert_eq!(editor.flatten_annotations(0), Some(count), "{what}");
            });
            for (kept, flattened) in pixels(&kept).iter().zip(pixels(&flattened)) {
                let differ = kept.iter().zip(&flattened).map(|(a, b)| a.abs_diff(*b));
                assert!(differ.max() <= Some(levels), "{what}: the pixels");
            }

            // One graphics state a mode, and one copy at most of the form.
            let cos = flattened.cos();
            let page = &tinker_pdf_cos::pages::collect(cos)[0];
            let resources = page.resources.clone().expect("the page's resources");
            let table = |category: &[u8]| {
                let table = cos.resolve_key(&resources, cos.intern(category));
                table.as_dict().cloned().expect("its table")
            };
            assert_eq!(table(b"ExtGState").len(), 2, "{what}");
            let table = table(b"XObject");
            let drawn: BTreeSet<_> = table.iter().filter_map(|(_, r)| r.as_objref()).collect();
            assert_eq!((table.len(), drawn.len()), (count, forms), "{what}");
        }
    }
}

/// **What is flattened is what is drawn**, of an appearance a file says less of than the
/// tables ask, or more: a stream that does not say it is a form, a form without a box,
/// the one state there is where no `/AS` chooses, a matrix that is no matrix; and what
/// nothing is drawn of is not painted. What the page then draws with says all a form is
/// asked to.
#[test]
fn an_appearance_is_flattened_as_it_is_drawn() {
    let one = "<< /N 5 0 R >>";
    let boxed = "/Subtype /Form /BBox [0 0 40 20]";
    // What each is painted by: its own object, a copy that says the rest, or nothing.
    let (own, copy) = (Some(true), Some(false));
    for (appearance, form, painted) in [
        (one, "/Subtype /Form", copy),
        (one, "/Subtype /Form /Matrix [1.5 1 -1 1.5 30.5 -20]", copy),
        (one, "/BBox [0 0 40 20]", copy),
        (one, "/Subtype /Image /Matrix [1 0 0 1 20 30]", copy),
        ("<< /N << /On 5 0 R >> >>", boxed, own),
        ("<< /N << /On 5 0 R /Off 5 0 R >> >>", boxed, None),
        (one, &format!("{boxed} /Matrix [0 1 -1 0 0 0 9]"), copy),
        (one, &format!("{boxed} /Matrix [0 1 -1 0 0 0]"), own),
        (one, "/Subtype /Form /BBox [0 0 40 0]", None),
        (one, &format!("{boxed} /Matrix [1 0 0 0 0 0]"), None),
        (one, "/Subtype /Form /Matrix [1 0 0 0 0 0]", None),
    ] {
        let what = format!("{appearance} {form}");
        let object = |text: String| text.into_bytes();
        let file = pdf_file(&[
            object("<< /Type /Catalog /Pages 2 0 R >>".into()),
            object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>".into()),
            object(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
                 /Contents 4 0 R /Annots [6 0 R] >>"
                    .into(),
            ),
            stream_object("", b"0.9 g 0 0 100 50 re f"),
            stream_object(
                &format!("/Type /XObject {form}"),
                b"0 0 1 rg -9 0 60 20 re f 1 0 0 rg 0 0 10 5 re f",
            ),
            object(format!(
                "<< /Type /Annot /Subtype /Square /Rect [40 10 80 70] /AP {appearance} >>"
            )),
        ]);
        let kept = Document::open(file.clone()).expect("it opens");
        let flattened = edited(&what, file, |editor| {
            let count = usize::from(painted.is_some());
            assert_eq!(editor.flatten_annotations(0), Some(count), "{what}");
        });
        let kept = pixels(&kept);
        assert!(kept == pixels(&flattened), "{what}: the pixels differ");
        let bare = kept[0].chunks_exact(3).all(|pixel| pixel[0] == pixel[2]);
        assert_eq!(bare, painted.is_none(), "{what}: what is drawn");
        let cos = flattened.cos();
        let page = &tinker_pdf_cos::pages::collect(cos)[0];
        let resources = page.resources.clone().expect("the page's resources");
        let drawn = cos.resolve_key(&resources, cos.intern(b"XObject"));
        let mut drawn = drawn.as_dict().into_iter().flat_map(Dict::iter);
        let form = drawn.next().and_then(|(_, form)| form.as_objref());
        assert_eq!(form.map(|form| form.num == 5), painted, "{what}");
    }
}

/// **What says how an annotation is drawn may be an object of its own** (7.3.10), and it
/// is flattened by what that says: the state it is in, the corners of its `/Rect` and of
/// its form's `/BBox`, and the flag that hides the second of the two there are.
#[test]
fn an_annotation_is_flattened_as_objects_of_their_own_describe_it() {
    let object = |text: &str| text.as_bytes().to_vec();
    let form = |colour: &str| {
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 9 0 R 20]",
            format!("{colour} rg -9 -9 99 99 re f 0 0 1 rg 0 0 3 4 re f").as_bytes(),
        )
    };
    let file = pdf_file(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
             /Contents 4 0 R /Annots [5 0 R 6 0 R] >>",
        ),
        stream_object("", b"0.9 g 0 0 100 50 re f"),
        object(
            "<< /Type /Annot /Subtype /Square /Rect [40 9 0 R 80 70] /F 4 /AS 10 0 R \
             /AP << /N << /On 7 0 R /Off 8 0 R >> >> >>",
        ),
        object(
            "<< /Type /Annot /Subtype /Square /Rect [10 40 60 60] /F 11 0 R \
             /AP << /N 8 0 R >> >>",
        ),
        form("1 0 0"),
        form("0 1 0"),
        object("12"),
        object("/On"),
        object("2"),
    ]);
    let kept = Document::open(file.clone()).expect("it opens");
    let flattened = edited("entries that are objects", file, |editor| {
        assert_eq!(
            editor.flatten_annotations(0),
            Some(1),
            "the one that is seen"
        );
    });
    let kept = pixels(&kept);
    assert!(kept == pixels(&flattened), "the pixels differ");
    let has = |colour: [u8; 3]| {
        let mut pixels = kept[0].chunks_exact(3);
        pixels.any(|pixel| pixel == colour)
    };
    assert!(
        has([255, 0, 0]) && !has([0, 255, 0]),
        "what is seen of them"
    );
}

/// **An appearance that is in a layer stays in it** (Table 95, 8.11.3.3): what content
/// paints it by is the form it was, so the page draws the same for whoever sees it,
/// whether the file has the layer on or off and whatever a render is told of it.
#[test]
fn an_appearance_in_a_layer_is_flattened_in_it() {
    let object = |text: &str| text.as_bytes().to_vec();
    let form = |group: u32, colour: &str| {
        stream_object(
            &format!("/Type /XObject /Subtype /Form /BBox [0 0 20 10] /OC {group} 0 R"),
            format!("{colour} rg 0 0 20 10 re f").as_bytes(),
        )
    };
    let file = pdf_file(&[
        object(
            "<< /Type /Catalog /Pages 2 0 R \
             /OCProperties << /OCGs [7 0 R 8 0 R] /D << /OFF [8 0 R] >> >> >>",
        ),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
             /Contents 4 0 R /Annots [5 0 R 6 0 R] >>",
        ),
        stream_object("", b"0.9 g 0 0 100 50 re f"),
        object("<< /Type /Annot /Subtype /Square /Rect [10 40 60 60] /F 4 /AP << /N 9 0 R >> >>"),
        object("<< /Type /Annot /Subtype /Square /Rect [40 45 90 70] /F 4 /AP << /N 10 0 R >> >>"),
        object("<< /Type /OCG /Name (On) >>"),
        object("<< /Type /OCG /Name (Off) >>"),
        form(7, "1 0 0"),
        form(8, "0 0 1"),
    ]);
    let kept = Document::open(file.clone()).expect("it opens");
    let flattened = edited("appearances in layers", file, |editor| {
        assert_eq!(editor.flatten_annotations(0), Some(2));
    });
    let mut seen = BTreeSet::new();
    for turned in [
        [None, None],
        [Some(false), None],
        [None, Some(true)],
        [Some(false), Some(true)],
    ] {
        let groups = [7, 8].map(|num| ObjRef { num, gen: 0 });
        let turned = groups.into_iter().zip(turned);
        let overrides: Vec<_> = turned.filter_map(|(r, on)| Some((r, on?))).collect();
        for usage in [
            None,
            Some(Usage::View),
            Some(Usage::Print),
            Some(Usage::Export),
        ] {
            let options = RenderOptions {
                usage,
                layers: LayerOptions {
                    overrides: overrides.clone(),
                    ..LayerOptions::default()
                },
                ..RenderOptions::at_dpi(108.0)
            };
            let draw = |document: &Document| document.page(0).expect("the page").render(&options);
            let (before, after) = (draw(&kept), draw(&flattened));
            assert!(before.data == after.data, "{overrides:?}, {usage:?}");
            seen.insert(before.data);
        }
    }
    assert_eq!(
        seen.len(),
        4,
        "each choice of layers is a picture of its own"
    );
}
