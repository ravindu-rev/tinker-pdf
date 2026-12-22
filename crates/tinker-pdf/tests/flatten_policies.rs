//! Flattening: annotations painted into what their page draws (12.5.5).

mod look_support;
mod render_support;
mod written_support;

use look_support::{edited, pdf_file, stream_object};
use tinker_pdf::{Document, RenderOptions};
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
/// the space scaled and a colour set outside any `q`, a save open, and a sequence open
/// whose layer is hidden. The annotation's rectangle is an object of its own that the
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
                b"0.9 0.9 0.5 rg 0 0 100 50 re f /TpdfFlat0 Do 2 0 0 2 0 0 cm 0 0 1 rg",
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
