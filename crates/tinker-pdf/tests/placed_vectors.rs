//! SVGs and pages of opened documents placed as vector content
//! (`docs/features/creation.md`, *Placed pages*): on a page of a new document
//! and on a page of an opened one.
//!
//! What is placed is compared with the document it came from, pixel for pixel:
//! on a page as large as it is, at its own size, at half of it and at twice.
//! The scales are powers of two, so both sides reach the rasteriser with the
//! same coordinates and nothing is left to a tolerance.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use std::sync::Arc;

use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, Artwork, BlendMode, DeviceSpace,
    Document, DocumentBuilder, ExtGState, FormXObject, ImageData, Object, RenderOptions,
    StampPlacement, Stamps, WriteOptions,
};

mod render_support;
use render_support::{ink, same_picture};
mod written_support;
use written_support::{authored, rewritten};

/// A picture with something of everything an SVG is drawn with: fills and
/// strokes, a gradient, a clip, a group at half opacity, and text.
const PICTURE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="96">
  <defs>
    <linearGradient id="g"><stop offset="0" stop-color="#c22"/><stop offset="1" stop-color="#22c"/></linearGradient>
    <clipPath id="c"><circle cx="40" cy="48" r="30"/></clipPath>
  </defs>
  <rect width="160" height="96" fill="#eef"/>
  <g clip-path="url(#c)"><rect x="8" y="16" width="64" height="64" fill="url(#g)"/></g>
  <path d="M80 80 C 90 20 130 20 152 80" fill="none" stroke="#083" stroke-width="6"/>
  <g opacity="0.5"><rect x="88" y="8" width="40" height="40" fill="#000"/>
    <rect x="108" y="28" width="40" height="40" fill="#fa0"/></g>
  <text x="84" y="92" font-size="12">Placed</text>
</svg>"##;

/// Page `index` of `document` at `scale` pixels a point.
fn drawn(document: &Document, index: u32, scale: f64) -> tinker_pdf::Bitmap {
    let page = document.page(index).expect("the page");
    page.render(&RenderOptions {
        scale,
        ..RenderOptions::default()
    })
}

/// A page `scale` times as large as `artwork` with it drawn all over it.
fn on_a_new_page(artwork: &Artwork, scale: f64) -> DocumentBuilder {
    let (width, height) = artwork.size();
    let (width, height) = (width * scale, height * scale);
    let mut builder = DocumentBuilder::new();
    assert!(artwork.add_to(&mut builder, b"Art"));
    builder.add_page(width, height, |page| {
        page.image(b"Art", 0.0, 0.0, width, height);
    });
    builder
}

/// A page shown `scale` times as large as `artwork`, turned by `turn` and with
/// a crop box away from the origin, with `artwork` drawn all over it through
/// the editor.
fn on_an_old_page(label: &str, artwork: &Artwork, scale: f64, turn: i64) -> Document {
    let (width, height) = artwork.size();
    let (width, height) = (width * scale, height * scale);
    let (across, up) = match turn {
        90 | 270 => (height, width),
        _ => (width, height),
    };
    let mut builder = DocumentBuilder::new();
    builder.add_page(across + 32.0, up + 32.0, |_| {});
    let blank = Document::open(builder.finish()).expect("it opens");
    let mut editor = blank.editor();
    assert!(editor.set_crop_box(0, 8.0, 16.0, across + 8.0, up + 16.0));
    assert!(editor.rotate_page(0, turn));
    let mut stamps = Stamps::new(&editor).expect("it reads");
    assert_eq!(stamps.page_size(0), Some((width, height)));
    assert!(artwork.add_to(stamps.builder(), b"Art"));
    assert!(stamps.draw(0, StampPlacement::Over, |_, page| {
        page.image(b"Art", 0.0, 0.0, width, height);
    }));
    assert!(stamps.apply(&mut editor));
    authored(label, editor.save(&WriteOptions::default()))
}

/// `artwork`, page `index` of `source`, drawn on new pages and old ones at
/// three sizes, is `source`'s own page at those sizes.
fn holds(what: &str, artwork: &Artwork, source: &Document, index: u32) {
    assert!(ink(&drawn(source, index, 1.0)) > 0, "{what}: it draws");
    for scale in [0.5, 1.0, 2.0] {
        let expected = drawn(source, index, scale);
        let new = authored(what, on_a_new_page(artwork, scale).finish());
        let at = format!("{what}, on a new page at {scale}");
        same_picture(drawn(&new, 0, 1.0), expected, &at);
    }
    for (scale, turn) in [(1.0, 0), (2.0, 90), (1.0, 180), (0.5, 270)] {
        let expected = drawn(source, index, scale);
        let old = on_an_old_page(what, artwork, scale, turn);
        let at = format!("{what}, on an old page at {scale} turned by {turn}");
        same_picture(drawn(&old, 0, 1.0), expected, &at);
    }
}

#[cfg(feature = "svg")]
#[test]
fn a_placed_svg_renders_as_the_opened_svg() {
    let source = Document::open(PICTURE.as_bytes()).expect("it opens");
    let artwork = Artwork::svg(PICTURE.as_bytes()).expect("an SVG");
    assert_eq!(artwork.size(), source.page(0).expect("a page").size());
    assert_eq!(artwork.size(), (120.0, 72.0), "160 by 96 CSS pixels");
    let report = artwork.report().expect("what reading it met");
    assert!(report.warnings().is_empty(), "{:?}", report.warnings());
    holds("an svg", &artwork, &source, 0);
    let placed = authored("a placed svg", on_a_new_page(&artwork, 1.0).finish());
    let text = placed.page(0).expect("the page").text().plain_text();
    assert_eq!(text.trim(), "Placed", "its text is text");
}

/// A clip of shapes that no one outline is, a ring under a square and a bar cut by a
/// clip of its own (SVG 1.1 §14.3.5), is the same placed as opened: what is inside any
/// of them is there and nothing else.
#[cfg(feature = "svg")]
#[test]
fn a_placed_svg_is_clipped_by_the_union_of_its_clips_shapes() {
    const CLIPPED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160">
      <clipPath id="left"><rect width="40" height="160"/></clipPath>
      <clipPath id="c">
        <path d="M0 0H96V96H0ZM32 32H64V64H32Z" clip-rule="evenodd"/>
        <rect x="48" y="48" width="80" height="80"/>
        <rect y="136" width="160" height="24" clip-path="url(#left)"/>
      </clipPath>
      <rect width="160" height="160" fill="#c22" clip-path="url(#c)"/></svg>"##;
    let source = Document::open(CLIPPED.as_bytes()).expect("it opens");
    let artwork = Artwork::svg(CLIPPED.as_bytes()).expect("an SVG");
    holds("a clip of several shapes", &artwork, &source, 0);
    // At a pixel a point, three quarters of a CSS pixel.
    let page = drawn(&source, 0, 1.0);
    let red = page.data.chunks_exact(page.components());
    let red = red.filter(|pixel| pixel[1] < 128).count();
    // In units of eight CSS pixels, six points: the ring's 144 less 16 for its hole,
    // the square's 100 less the 36 it lies on the ring with, but for the 4 of those
    // that are in the hole, and 15 of the bar.
    assert_eq!(red, (144 - 16 + 100 - 32 + 15) * 36);
}

/// An SVG placed as an image is as large as it says it is, by whichever of
/// its root's three ways of saying it.
#[cfg(feature = "svg")]
#[test]
fn an_svg_is_as_large_as_its_root_says() {
    let sized = |root: &str| {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" {root}><path d="M0 0h9v9z"/></svg>"#
        );
        Artwork::svg(svg.as_bytes()).map(|artwork| artwork.size())
    };
    for (root, size) in [
        (r#"width="80" height="40""#, (60.0, 30.0)),
        (
            r#"width="96" height="100%" viewBox="0 0 40 20""#,
            (72.0, 36.0),
        ),
        (r#"height="192px" viewBox="3 4 10 20""#, (72.0, 144.0)),
        (r#"width="2in" height="6pc""#, (144.0, 72.0)),
        (r#"height="72pt" viewBox="0 0 8 4""#, (144.0, 72.0)),
        (r#"viewBox="0 0 64 32""#, (48.0, 24.0)),
        (
            r#"width="100%" height="100%" viewBox="0 0 64 32""#,
            (48.0, 24.0),
        ),
        ("", (225.0, 112.5)),
    ] {
        assert_eq!(sized(root), Some(size), "{root}");
    }
    assert!(Artwork::svg(b"<html/>").is_none(), "no SVG");
    assert!(Artwork::svg(b"").is_none());
    let unread = br#"<!DOCTYPE svg [<!ENTITY a "b">]><svg xmlns="http://www.w3.org/2000/svg"/>"#;
    assert!(Artwork::svg(unread).is_none(), "one that cannot be read");
}

/// An SVG is drawn by the call that draws an image of pixels, beside one.
#[cfg(feature = "svg")]
#[test]
fn an_svg_is_an_image_source() {
    let square = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
      <rect width="8" height="8" fill="#ff0000"/></svg>"##;
    let mut builder = DocumentBuilder::new();
    let pixels = ImageData::Rgb8 {
        width: 1,
        height: 1,
        data: &[0, 0, 255],
    };
    assert!(builder.add_image(b"Pixels", &pixels));
    let square = Artwork::svg(square.as_bytes()).expect("an SVG");
    assert!(square.add_to(&mut builder, b"Vectors"));
    builder.add_page(40.0, 20.0, |page| {
        for (at, resource) in [(0.0, &b"Vectors"[..]), (20.0, b"Pixels")] {
            page.image(resource, at, 0.0, 20.0, 20.0);
        }
    });
    let document = authored("an svg beside an image", builder.finish());
    let bitmap = drawn(&document, 0, 1.0);
    for x in 0..40 {
        let expected = if x < 20 { (255, 0, 0) } else { (0, 0, 255) };
        assert_eq!(render_support::pixel(&bitmap, x, 10), expected, "{x}");
    }
}

/// What a page is drawn on is not what it looks like: the colour, the line
/// and the text parameters in force there are none of its own.
#[test]
fn a_placed_page_starts_in_the_state_a_page_starts_in() {
    let mut source = DocumentBuilder::new();
    source.add_page(40.0, 40.0, |page| {
        // Nothing here says a colour, a width, a cap or a dash.
        page.raw(b"4 4 12 12 re f 24 8 m 36 32 l S");
    });
    let source = authored("a page that says nothing", source.finish());
    let artwork = Artwork::page(&source, 0).expect("the page");
    let mut builder = DocumentBuilder::new();
    assert!(artwork.add_to(&mut builder, b"Art"));
    builder.add_page(40.0, 40.0, |page| {
        page.raw(b"1 0 0 rg 0 1 0 RG 7 w 1 J [3 2] 0 d 5 Tc");
        page.image(b"Art", 0.0, 0.0, 40.0, 40.0);
    });
    let placed = authored("a page placed in another state", builder.finish());
    same_picture(
        drawn(&placed, 0, 1.0),
        drawn(&source, 0, 1.0),
        "a page placed in another state",
    );
}

/// A two-page document whose first page is one kind of page after another:
/// see [`placed_pages_render_as_their_source`].
fn pages() -> Vec<(&'static str, Vec<u8>)> {
    let mut out = Vec::new();
    let mut add = |what, builder: DocumentBuilder| out.push((what, builder.finish()));

    let mut builder = DocumentBuilder::new();
    let translucent = ExtGState {
        fill_alpha: Some(0.5),
        blend_mode: Some(BlendMode::Multiply),
        ..ExtGState::default()
    };
    assert!(builder.add_ext_gstate(b"Half", &translucent));
    builder.add_page(64.0, 48.0, |page| {
        page.raw(b"0 0 1 rg 8 8 32 32 re f /Half gs 1 0.5 0 rg 24 4 32 32 re f");
    });
    add("a page with transparency", builder);

    // Content that leaves everything open and closes what it did not.
    let mut builder = DocumentBuilder::new();
    builder.add_page(64.0, 48.0, |page| {
        page.raw(
            b"Q EMC 2 0 0 2 0 0 cm q 0 0.6 0 rg 2 2 12 12 re f /P BMC q 0 0 0 rg 9 9 8 8 re f",
        );
    });
    add("a page with content left open", builder);

    let mut builder = DocumentBuilder::new();
    builder.add_page(64.0, 48.0, |page| {
        page.tagged(b"P", |page| page.fill_rect(4.0, 4.0, 20.0, 20.0, 0.3));
        page.raw(b"/Artifact <</Type /Layout>> BDC 0.8 0 0 rg 30 10 20 20 re f EMC");
    });
    add("a tagged page", builder);

    let mut builder = DocumentBuilder::new();
    let shown = builder.add_layer("Shown", true).expect("a layer");
    let hidden = builder.add_layer("Hidden", false).expect("a layer");
    builder.add_page(64.0, 48.0, |page| {
        page.optional(shown, |page| page.fill_rect(4.0, 4.0, 20.0, 20.0, 0.3));
        page.optional(hidden, |page| page.fill_rect(20.0, 4.0, 40.0, 40.0, 0.0));
    });
    add("a page with a hidden layer", builder);
    out
}

/// A page with annotations: one shown, one hidden, one in a layer that is off,
/// one that stands upright however the page is turned, three with a blend mode over
/// those, two of them with one appearance, and three more with one that says neither
/// that it is a form nor how large it is, two of them upright.
fn annotated() -> Vec<u8> {
    let appearance = |colour: &str| {
        let content = format!("{colour} rg 0 0 10 10 re f 1 g 0 0 5 5 re f");
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length {} >>\n\
             stream\n{content}\nendstream",
            content.len()
        )
    };
    let annotation = |rect: &str, form: u32, more: &str| {
        format!("<< /Type /Annot /Subtype /Square /Rect [{rect}] /AP << /N {form} 0 R >> {more} >>")
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [12 0 R] \
         /D << /OFF [12 0 R] >> >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /Rotate 90 /MediaBox [0 0 48 64] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> /Annots 4 0 R >>".into(),
        "[5 0 R 6 0 R 7 0 R 8 0 R 13 0 R 14 0 R 15 0 R 17 0 R 18 0 R 19 0 R]".into(),
        annotation("4 4 24 16", 9, "/F 4"),
        annotation("0 0 48 64", 10, "/F 2"),
        annotation("10 10 40 60", 10, "/F 4 /OC 12 0 R"),
        annotation("20 30 40 50", 11, "/F 20"),
        appearance("0 0 1"),
        appearance("1 0 0"),
        appearance("0 0.5 0"),
        "<< /Type /OCG /Name (Off) >>".into(),
        annotation("10 8 30 44", 9, "/F 4 /BM /Multiply"),
        annotation("2 12 44 34", 11, "/BM /Difference"),
        annotation("16 20 46 60", 9, "/BM /Screen"),
        appearance("0.6 0 0.6")
            .replace("/Subtype /Form /BBox [0 0 10 10]", "/Matrix [1 0 0 1 6 4]"),
        annotation("30 2 44 14", 16, "/F 4"),
        annotation("2 44 20 60", 16, "/F 20"),
        annotation("20 6 32 24", 16, "/F 20 /BM /Multiply"),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", at + 1).as_bytes());
    }
    let table = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let size = objects.len() + 1;
    let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n");
    out.extend_from_slice(trailer.as_bytes());
    out
}

#[test]
fn placed_pages_render_as_their_source() {
    for (what, bytes) in pages() {
        let source = authored(what, bytes);
        let artwork = Artwork::page(&source, 0).expect("the page");
        assert!(artwork.report().is_none(), "a page of a PDF");
        holds(what, &artwork, &source, 0);
        // The page turned, and shown in part.
        for turn in [90, 180, 270] {
            let mut editor = source.editor();
            assert!(editor.rotate_page(0, turn));
            assert!(editor.set_crop_box(0, 8.0, 4.0, 56.0, 44.0));
            let turned = rewritten(
                what,
                source.cos().bytes().to_vec(),
                editor.save(&WriteOptions::default()),
            );
            let artwork = Artwork::page(&turned, 0).expect("the page");
            assert_eq!(artwork.size(), turned.page(0).expect("the page").size());
            holds(&format!("{what}, turned by {turn}"), &artwork, &turned, 0);
        }
    }
    let source = Document::open(annotated()).expect("it opens");
    let artwork = Artwork::page(&source, 0).expect("the page");
    holds("a turned page with annotations", &artwork, &source, 0);
    for name in ["simple-text.pdf", "form-fields.pdf", "outline-3level.pdf"] {
        let path = format!("{}/../../testdata/{name}", env!("CARGO_MANIFEST_DIR"));
        let source = Document::open(std::fs::read(path).expect("a fixture")).expect("it opens");
        for index in 0..source.page_count() {
            let artwork = Artwork::page(&source, index).expect("the page");
            let new = authored(name, on_a_new_page(&artwork, 1.0).finish());
            let what = format!("{name} page {index}");
            same_picture(drawn(&new, 0, 1.0), drawn(&source, index, 1.0), &what);
        }
    }
    let past = Document::open(annotated()).expect("it opens");
    assert!(Artwork::page(&past, 1).is_none(), "past the last page");
}

/// Pages of one document bring what they share once, and a page placed under
/// two names is one form.
#[test]
fn pages_placed_from_one_document_share_what_they_are_drawn_with() {
    let mut source = DocumentBuilder::new();
    let samples: Vec<u8> = (0..64 * 64 * 3).map(|n| (n % 251) as u8).collect();
    let pixels = ImageData::Rgb8 {
        width: 64,
        height: 64,
        data: &samples,
    };
    assert!(source.add_image(b"Shared", &pixels));
    for at in [0.0, 8.0] {
        source.add_page(64.0, 64.0, |page| {
            page.image(b"Shared", at, at, 32.0, 32.0);
        });
    }
    let source = authored("two pages of one image", source.finish());
    let first = Artwork::page(&source, 0).expect("the page");
    let second = Artwork::page(&source, 1).expect("the page");
    let mut builder = DocumentBuilder::new();
    for (artwork, name) in [(&first, &b"A"[..]), (&second, b"B"), (&first, b"C")] {
        assert!(artwork.add_to(&mut builder, name));
    }
    builder.add_page(192.0, 64.0, |page| {
        for (at, name) in [(0.0, &b"A"[..]), (64.0, b"B"), (128.0, b"C")] {
            page.image(name, at, 0.0, 64.0, 64.0);
        }
    });
    let document = authored(
        "two pages of one image, placed three times",
        builder.finish(),
    );
    let cos = document.cos();
    let subtype = cos.intern(b"Subtype");
    let of = |kind: &[u8]| {
        let kind = Object::Name(cos.intern(kind));
        let numbers = 1..=cos.max_object_number();
        numbers
            .filter_map(|n| cos.get(tinker_pdf::ObjRef::new(n, 0)).ok())
            .filter(|object| {
                let stream = object.as_stream();
                stream.is_some_and(|stream| stream.dict.get(subtype) == Some(&kind))
            })
            .count()
    };
    assert_eq!(of(b"Image"), 1);
    assert_eq!(of(b"Form"), 2);
}

/// Under an archival profile a placed page is held to what the builder is: a
/// font that is not embedded, a colour the output intent gives no meaning,
/// transparency and layers in part 1.
#[cfg(feature = "svg")]
#[test]
fn a_placed_page_is_held_to_the_profile() {
    let profile = |part, space| ArchivalProfile {
        part,
        level: Some(ArchivalLevel::B),
        destination_profile: vec![0; 128],
        destination_space: space,
        output_condition: "a condition".to_owned(),
        language: None,
    };
    let refused = |source: &Artwork, part, space| {
        let mut builder = DocumentBuilder::archival(profile(part, space));
        let placed = source.add_to(&mut builder, b"Art");
        let refusals = builder.refusals().to_vec();
        assert_eq!(placed, refusals.is_empty());
        refusals
    };
    let picture = Artwork::svg(PICTURE.as_bytes()).expect("an SVG");
    let unembedded = ArchivalRefusal::UnembeddedFont {
        resource: b"Art".to_vec(),
    };
    let found = refused(&picture, ArchivalPart::Two, DeviceSpace::Rgb);
    assert_eq!(found, std::slice::from_ref(&unembedded), "the text's font");
    let found = refused(&picture, ArchivalPart::Two, DeviceSpace::Cmyk);
    let rgb = ArchivalRefusal::DeviceColour {
        space: DeviceSpace::Rgb,
    };
    assert!(found.contains(&rgb), "{found:?}");
    let found = refused(&picture, ArchivalPart::One, DeviceSpace::Rgb);
    let transparent =
        |refusal: &ArchivalRefusal| matches!(refusal, ArchivalRefusal::Transparency { .. });
    assert!(found.contains(&unembedded), "{found:?}");
    assert!(found.iter().any(transparent), "{found:?}");

    let mut layered = DocumentBuilder::new();
    let layer = layered.add_layer("A layer", true).expect("a layer");
    layered.add_page(20.0, 20.0, |page| {
        page.optional(layer, |page| page.fill_rect(0.0, 0.0, 9.0, 9.0, 0.5));
    });
    let layered = authored("a page with a layer", layered.finish());
    let layered = Artwork::page(&layered, 0).expect("the page");
    let found = refused(&layered, ArchivalPart::One, DeviceSpace::Gray);
    assert_eq!(found, [ArchivalRefusal::OptionalContent]);
    assert!(refused(&layered, ArchivalPart::Two, DeviceSpace::Gray).is_empty());

    // An annotation's blend mode is transparency of the page it is on.
    let annotated = Document::open(annotated()).expect("it opens");
    let annotated = Artwork::page(&annotated, 0).expect("the page");
    let found = refused(&annotated, ArchivalPart::One, DeviceSpace::Rgb);
    let blended = ArchivalRefusal::Transparency { feature: "BM" };
    assert!(found.contains(&blended), "{found:?}");
    assert!(refused(&annotated, ArchivalPart::Two, DeviceSpace::Rgb).is_empty());
}

/// A form registered under a placed page's name is that form from then on, in
/// its own space.
#[cfg(feature = "svg")]
#[test]
fn a_form_under_a_placed_page_s_name_is_a_form() {
    let artwork = Artwork::svg(PICTURE.as_bytes()).expect("an SVG");
    let mut builder = DocumentBuilder::new();
    assert!(artwork.add_to(&mut builder, b"Art"));
    let form = FormXObject {
        bbox: [0.0, 0.0, 1.0, 1.0],
        matrix: None,
        group: None,
        content: b"0 0 1 rg 0 0 1 1 re f",
    };
    assert!(builder.add_form(b"Art", &form));
    builder.add_page(20.0, 20.0, |page| page.image(b"Art", 0.0, 0.0, 20.0, 20.0));
    let document = authored("a form under a placed page's name", builder.finish());
    let bitmap = drawn(&document, 0, 1.0);
    assert_eq!(render_support::pixel(&bitmap, 10, 10), (0, 0, 255));
}

/// `Artwork` is handed between threads and cloned for the price of a count.
#[cfg(feature = "svg")]
#[test]
fn artwork_is_shared() {
    fn shared<T: Clone + Send + Sync>(_: &T) {}
    let artwork = Artwork::svg(PICTURE.as_bytes()).expect("an SVG");
    shared(&Arc::new(artwork.clone()));
    shared(&artwork);
}
