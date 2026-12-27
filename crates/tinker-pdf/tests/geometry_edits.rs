//! The geometry of a document's pages changed (`docs/features/editing.md`,
//! *Page geometry*).
//!
//! What a change leaves is held to a twin: the document as somebody would have
//! written it whose pages were that way from the start, with other numbers in
//! its content and nowhere a `cm` that makes up for them. One function writes
//! the document and its twin, each number on the page through the [`Space`] it
//! is given, so the two draw the same things or neither does, and they are
//! compared in all that is read of a page: its pictures at two sizes byte for
//! byte, its boxes, its text, its annotations, links and viewports, and what
//! leads to it.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod epub_support;
mod pagination_support;
mod render_support;
mod written_support;

use std::collections::BTreeSet;

use pagination_support::{band, style, DATE};
use render_support::{ink, naming_again, pixel, raw_pdf, raw_stream, same_picture};
use tinker_pdf::geometry::{
    add_bleed, add_margins, flatten_inherited, flatten_rotation, normalise_origins, resize, scale,
    set_boxes, Bleed, BoxExtent, GeometryError, Insets, PaperSize, Resize, Scale,
};
#[cfg(feature = "ocr")]
use tinker_pdf::ocr::{add_text_layer, import};
use tinker_pdf::page_ranges::PageRanges;
use tinker_pdf::pagination::{HeaderFooter, Tokens};
use tinker_pdf::toc::TableOfContents;
use tinker_pdf::watermark::{Carrier, Watermark, WatermarkSource};
use tinker_pdf::{
    Artwork, Bitmap, Dict, Document, DocumentEditor, ObjRef, Object, Page, PageBoundary, Quad,
    Rect, RenderOptions, StampPlacement, Stamps, WriteOptions,
};
use tinker_pdf_cos::{synthesize_appearance, StreamData};
use written_support::{rewritten, Handed};

/// Where on its page a document writes what stands at a place of the page as
/// it is drawn up, 200 by 160 from its lower left corner: that many times as
/// far from there, which is at `x`, `y`.
#[derive(Clone, Copy, Debug)]
struct Space {
    times: f64,
    x: f64,
    y: f64,
}

/// The page measured from its lower left corner, and a page that is not.
const PLAIN: Space = Space {
    times: 1.0,
    x: 0.0,
    y: 0.0,
};
const ASTRAY: Space = Space {
    times: 1.0,
    x: 30.0,
    y: -20.5,
};

/// How far within the page of a [`document`] the part of it is that is shown,
/// for one of which not all is ([`cropped`]).
const PART: [f64; 4] = [20.0, 10.0, 0.0, 7.5];

impl Space {
    /// Places, across and up in turns.
    fn at<const N: usize>(self, places: [f64; N]) -> String {
        let mut from = [self.x, self.y].into_iter().cycle();
        let placed = places.map(|place| place * self.times + from.next().unwrap_or_default());
        placed.map(|place| place.to_string()).join(" ")
    }

    /// Lengths.
    fn long<const N: usize>(self, lengths: [f64; N]) -> String {
        let lengths = lengths.map(|length| (length * self.times).to_string());
        lengths.join(" ")
    }

    /// The matrix that draws at `x`, `y` what is drawn up from a corner of its
    /// own.
    fn from(self, x: f64, y: f64) -> String {
        let Space { times, .. } = self;
        format!("{times} 0 0 {times} {}", self.at([x, y]))
    }
}

/// A page that draws and states whatever stands somewhere on a page or is so
/// large there, all of it in `space`, with `entries` as well, and a second one
/// it has its resources from.
///
/// What a page's content draws may draw with the resources of the page
/// (7.8.3): a form, a font of glyphs that are content, and a group that masks.
/// `had` is the space of the document this one is the twin of, and there they
/// state the ones that page has.
fn document(space: Space, had: Option<Space>, entries: &str) -> Vec<u8> {
    on_paper(space, had, entries, None)
}

/// Paper a page is on that is another than it was drawn up on, whatever its
/// [`Space`] is.
struct Paper {
    /// Its left side, its bottom, its right side and its top.
    media: [f64; 4],
    /// All of it that is drawn on, where that is not all: the left side, the
    /// bottom, the width and the height.
    drawn_on: Option<[f64; 4]>,
}

/// A [`document`] whose first page is on `paper`.
fn on_paper(space: Space, had: Option<Space>, entries: &str, paper: Option<Paper>) -> Vec<u8> {
    let list = |numbers: [f64; 4]| numbers.map(|number| number.to_string()).join(" ");
    let media = paper.as_ref().map(|paper| list(paper.media));
    let media = media.unwrap_or_else(|| space.at([0.0, 0.0, 200.0, 160.0]));
    let drawn_on = paper.and_then(|paper| paper.drawn_on);
    let at4 = |places: [f64; 4]| space.at(places);
    let resources = |space: Space, tiles: u32| {
        let shading = space.from(70.0, 10.0);
        format!(
            "<< /Pattern << /P {tiles} 0 R /S << /PatternType 2 /Shading 10 0 R \
             /Matrix [{shading}] >> >> /Shading << /Sh 10 0 R >> \
             /XObject << /Im 11 0 R /Own 12 0 R /Bare 13 0 R >> \
             /Font << /H 14 0 R /T 15 0 R >> \
             /ExtGState << /G << /SMask << /S /Luminosity /G 16 0 R >> >> >> >>"
        )
    };
    let tiles = |matrix: &str| {
        raw_stream(
            &format!(
                "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 8 6] /XStep 8 /YStep 6 \
                 /Resources << >> /Matrix [{matrix}]"
            ),
            b"1 0 0 rg 0 0 4 3 re f 0 0 1 rg 4 3 4 3 re f",
        )
    };
    let form = |entries: &str, content: &str| {
        let entries = format!("/Type /XObject /Subtype /Form {entries}");
        raw_stream(&entries, content.as_bytes())
    };
    let tiled = "/Pattern cs /P scn 0 0 40 30 re f";
    let (scope, second) = match had {
        Some(_) => ("/Resources 8 0 R", 8),
        None => ("", 7),
    };
    let had = had.unwrap_or(space);

    let content = [
        drawn_on.map_or_else(String::new, |on| format!("{} re W n\n", list(on))),
        format!(
            "q 0.8 0.9 1 rg {} {} re f Q\n",
            space.at([0.0, 0.0]),
            space.long([200.0, 160.0])
        ),
        format!(
            "/Pattern cs /P scn {} {} re f /S scn {} {} re f\n",
            space.at([10.0, 10.0]),
            space.long([50.0, 40.0]),
            space.at([70.0, 10.0]),
            space.long([60.0, 40.0]),
        ),
        format!(
            "q {} cm 0 0 50 40 re W n /Sh sh Q\n",
            space.from(140.0, 10.0)
        ),
        format!(
            "q {} 0 0 {} {} cm /Im Do Q\n",
            space.long([30.0]),
            space.long([20.0]),
            space.at([10.0, 60.0])
        ),
        format!("q {} cm /Own Do Q\n", space.from(50.0, 60.0)),
        format!("q {} cm /Bare Do Q\n", space.from(100.0, 60.0)),
        format!(
            "q {} cm /G gs 0 0.5 0 rg 0 0 40 30 re f Q\n",
            space.from(150.0, 60.0)
        ),
        format!(
            "BT /T {} Tf {} Td (aa) Tj ET\n",
            space.long([10.0]),
            space.at([10.0, 95.0])
        ),
        format!(
            "/Figure <</MCID 0 /BBox [{}]>> BDC BT 0 g /H {} Tf {} Td (Words) Tj ET EMC\n",
            at4([40.0, 95.0, 90.0, 105.0]),
            space.long([9.0]),
            space.at([40.0, 97.0]),
        ),
        format!(
            "/Artifact <</Type /Layout /BBox [{}]>> BDC [{}] {} d {} w {} m {} l S EMC [] 0 d\n",
            at4([10.0, 113.0, 90.0, 117.0]),
            space.long([4.0, 3.0]),
            space.long([1.0]),
            space.long([2.0]),
            space.at([10.0, 115.0]),
            space.at([90.0, 115.0]),
        ),
        // What follows goes by a space changed here and left so.
        format!("q 1 0 0 1 {} cm\n", space.long([3.0, 4.0])),
    ];
    let left = format!(
        "0 0.4 0.4 rg {} {} re f",
        space.at([97.0, 91.0]),
        space.long([20.0, 5.0])
    );

    let markup = |subtype: &str, rect: [f64; 4], more: &str| {
        format!(
            "<< /Type /Annot /Subtype /{subtype} /Rect [{}] /P 3 0 R /F 4 {more} >>",
            at4(rect)
        )
    };
    let quad = |[x0, y0, x1, y1]: [f64; 4]| space.at([x0, y1, x1, y1, x0, y0, x1, y0]);
    let wide = |width: f64| format!("/BS << /W {} >>", space.long([width]));
    let measured = format!(
        "<< /Type /Measure /Subtype /RL /R (1 in to 1 ft) /O [{}] \
         /X [<< /Type /NumberFormat /U (ft) /C {} >>] \
         /D [<< /Type /NumberFormat /U (ft) /C 1 >>] \
         /A [<< /Type /NumberFormat /U (sq ft) /C 1 >>] >>",
        space.at([120.0, 100.0]),
        0.0703125 / space.times
    );

    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [{media}] /Contents [5 0 R 6 0 R] /Resources 7 0 R \
         /Annots [20 0 R 21 0 R 22 0 R 23 0 R 24 0 R 25 0 R 26 0 R 27 0 R 28 0 R 29 0 R 30 0 R \
         31 0 R 32 0 R] /B [36 0 R] /StructParents 0 \
         /VP [<< /Type /Viewport /BBox [{}] /Name (plan) /Measure {measured} >>] {entries} >>",
        at4([120.0, 100.0, 190.0, 150.0]),
    );
    let beside = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 19 0 R \
         /Resources {second} 0 R >>"
    );

    let objects: Vec<Vec<u8>> = vec![
        // 1
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OpenAction [3 0 R /XYZ {} 0] /Outlines 39 0 R \
             /Names << /Dests << /Names [(here) [3 0 R /FitR {}]] >> >> /Threads [35 0 R] \
             /StructTreeRoot 37 0 R /MarkInfo << /Marked true >> /Lang (en) \
             /AcroForm << /Fields [32 0 R] /DA (/Helv {} Tf 0 g) \
             /DR << /Font << /Helv 14 0 R >> >> >> >>",
            space.at([20.0, 90.0]),
            at4([20.0, 30.0, 90.0, 80.0]),
            space.long([7.0]),
        )
        .into_bytes(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_vec(),
        page.into_bytes(),
        beside.into_bytes(),
        // 5
        raw_stream("", content.concat().as_bytes()),
        raw_stream("", left.as_bytes()),
        resources(space, 9).into_bytes(),
        resources(had, 17).into_bytes(),
        tiles(&space.from(0.0, 0.0)),
        // 10
        b"<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 50 40] /Extend [true true] \
          /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0.5 0] /C1 [0 0 1] /N 1 >> >>"
            .to_vec(),
        raw_stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8",
            &[0, 0, 0, 250, 40, 40, 40, 250, 40, 40, 40, 250],
        ),
        form(
            "/BBox [0 0 40 30] /Resources << /Pattern << /P 18 0 R >> >>",
            tiled,
        ),
        form(&format!("/BBox [0 0 40 30] {scope}"), tiled),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 15
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 20 20] \
             /FontMatrix [0.05 0 0 0.05 0 0] /FirstChar 97 /LastChar 97 /Widths [24] \
             /Encoding << /Differences [97 /a] >> /CharProcs << /a 33 0 R >> {scope} >>"
        )
        .into_bytes(),
        form(
            &format!("/BBox [0 0 40 30] /Group << /S /Transparency /CS /DeviceGray >> {scope}"),
            "1 g 0 0 20 30 re f /Pattern cs /P scn 20 0 20 30 re f",
        ),
        tiles(&had.from(0.0, 0.0)),
        tiles("1 0 0 1 1 2"),
        raw_stream(
            "",
            b"/Pattern cs /P scn 10 10 80 60 re f /S scn 10 75 80 15 re f",
        ),
        // 20: a look that is moved and turned itself, and one for each kind
        // that is drawn from what it states of itself.
        markup(
            "Square",
            [10.0, 125.0, 40.0, 145.0],
            &format!("/AP << /N 34 0 R >> /Border [0 0 {}]", space.long([1.0])),
        )
        .into_bytes(),
        markup(
            "Square",
            [45.0, 125.0, 75.0, 145.0],
            &format!(
                "/C [1 0 0] /IC [1 1 0] {} /RD [{}]",
                wide(2.0),
                space.long([1.0, 2.0, 3.0, 4.0])
            ),
        )
        .into_bytes(),
        markup(
            "Line",
            [80.0, 125.0, 115.0, 150.0],
            &format!(
                "/C [0 0.5 0] /L [{}] /LE [/OpenArrow /Circle] /LL {} /LLE {} {}",
                at4([83.0, 128.0, 110.0, 140.0]),
                space.long([5.0]),
                space.long([2.0]),
                wide(1.5),
            ),
        )
        .into_bytes(),
        markup(
            "Polygon",
            [120.0, 100.0, 150.0, 130.0],
            &format!(
                "/C [0 0 1] /IC [0.5 1 1] /Vertices [{}] {}",
                space.at([122.0, 102.0, 148.0, 104.0, 135.0, 127.0]),
                wide(2.0),
            ),
        )
        .into_bytes(),
        markup(
            "Ink",
            [155.0, 100.0, 195.0, 130.0],
            &format!(
                "/C [1 0 1] /InkList [[{}] [{}]] {}",
                space.at([157.0, 102.0, 170.0, 125.0, 192.0, 110.0]),
                space.at([160.0, 128.0, 190.0, 128.0]),
                wide(3.0),
            ),
        )
        .into_bytes(),
        // 25
        markup(
            "FreeText",
            [120.0, 134.0, 170.0, 156.0],
            &format!(
                "/C [1 1 0.8] /Contents (Note) /DA (0 0 1 rg /Helv {} Tf) /Border [0 0 {}]",
                space.long([8.0]),
                space.long([1.0]),
            ),
        )
        .into_bytes(),
        markup(
            "Highlight",
            [38.0, 94.0, 92.0, 106.0],
            &format!(
                "/C [1 1 0] /QuadPoints [{}]",
                quad([40.0, 95.0, 90.0, 105.0])
            ),
        )
        .into_bytes(),
        // It stands upright and is one size however the page is turned and
        // magnified, and hangs from its upper left corner (12.5.3).
        format!(
            "<< /Type /Annot /Subtype /Stamp /Rect [{}] /P 3 0 R /F 28 /Popup 28 0 R \
             /Contents (Upright) /AP << /N 34 0 R >> >>",
            at4([175.0, 134.0, 195.0, 154.0])
        )
        .into_bytes(),
        format!(
            "<< /Type /Annot /Subtype /Popup /Rect [{}] /P 3 0 R /Parent 27 0 R >>",
            at4([100.0, 60.0, 180.0, 90.0])
        )
        .into_bytes(),
        markup(
            "Link",
            [20.0, 20.0, 50.0, 40.0],
            &format!(
                "/Border [0 0 {}] /C [0 0 0] /QuadPoints [{}] /Dest [3 0 R /FitBV {}]",
                space.long([2.0]),
                quad([21.0, 21.0, 49.0, 39.0]),
                space.at([70.0]),
            ),
        )
        .into_bytes(),
        // 30
        markup(
            "Link",
            [80.0, 20.0, 110.0, 40.0],
            "/BS << /W 0 >> /A << /S /GoTo /D (here) /Next << /S /GoTo \
             /D [4 0 R /XYZ 5 6 0] >> >>",
        )
        .into_bytes(),
        markup(
            "PolyLine",
            [5.0, 50.0, 60.0, 58.0],
            &format!(
                "/C [0.5 0 0] /Vertices [{}] /Measure {measured} {}",
                space.at([8.0, 52.0, 30.0, 57.0, 58.0, 52.0]),
                wide(1.0),
            ),
        )
        .into_bytes(),
        markup(
            "Widget",
            [70.0, 52.0, 130.0, 66.0],
            &format!(
                "/T (field) /FT /Tx /V (Filled) /MK << /BC [0] /BG [1 0.9 0.9] >> {} \
                 /DA (/Helv {} Tf 0 g)",
                wide(1.0),
                space.long([7.0])
            ),
        )
        .into_bytes(),
        raw_stream("", b"24 0 d0 /Pattern cs /P scn 0 0 20 20 re f"),
        form(
            "/BBox [0 0 30 20] /Matrix [0 1 -1 0 3 4] /Resources << >>",
            "0 0.6 0.9 rg 0 0 30 20 re f 1 1 1 rg 0 0 12 6 re f",
        ),
        // 35
        b"<< /Type /Thread /F 36 0 R >>".to_vec(),
        format!(
            "<< /Type /Bead /T 35 0 R /N 36 0 R /V 36 0 R /P 3 0 R /R [{}] >>",
            at4([40.0, 95.0, 90.0, 105.0])
        )
        .into_bytes(),
        b"<< /Type /StructTreeRoot /K 38 0 R /ParentTree << /Nums [0 [38 0 R]] >> \
          /ParentTreeNextKey 1 >>"
            .to_vec(),
        format!(
            "<< /Type /StructElem /S /Figure /P 37 0 R /Pg 3 0 R /K 0 /Alt (Words) \
             /A << /O /Layout /BBox [{}] /Width {} /Placement /Block >> >>",
            at4([40.0, 95.0, 90.0, 105.0]),
            space.long([50.0]),
        )
        .into_bytes(),
        b"<< /Type /Outlines /First 40 0 R /Last 40 0 R /Count 1 >>".to_vec(),
        // 40
        format!(
            "<< /Title (Here) /Parent 39 0 R /Dest [3 0 R /FitH {}] >>",
            space.at([0.0, 88.0]).split(' ').nth(1).expect("how far up")
        )
        .into_bytes(),
    ];
    raw_pdf(&objects)
}

fn open(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("it opens")
}

/// `editor`'s document saved, and read again.
#[track_caller]
fn saved(label: &str, input: &[u8], editor: &DocumentEditor) -> Document {
    let output = editor.save(&WriteOptions::default());
    let output = Handed::from(output).with_copies(editor.copies());
    rewritten(label, input, output)
}

/// The numbers at `keys`, one in another, in the object `number`.
fn numbers(document: &Document, number: u32, keys: &[&str]) -> Vec<f64> {
    let cos = document.cos();
    let mut value = cos.get(ObjRef::new(number, 0)).expect("an object");
    for key in keys {
        let dict = value.as_dict().expect("a dictionary");
        let held = dict.get(cos.intern(key.as_bytes())).expect("an entry");
        value = cos.resolve(held);
    }
    let one = value.as_number().into_iter();
    let listed = value.as_array().into_iter().flatten();
    one.chain(listed.filter_map(Object::as_number)).collect()
}

/// `document` with a look for every annotation of its first page that has none,
/// made from what the annotation states, and its field filled in anew.
fn with_looks(document: &Document) -> Document {
    open(&looked(document, document))
}

/// The same, as it is written, the looks made from what the annotations state in
/// `of`: the document itself, or one that has it in units of another size. A look
/// is fitted to the rectangle of its annotation (12.5.5), so it is as large as
/// that is, and it is the same look then, where one made anew has the digits of
/// its numbers cut off elsewhere.
fn looked(document: &Document, of: &Document) -> Vec<u8> {
    let mut editor = document.editor();
    let looks = editor.intern(b"AP");
    let normal = editor.intern(b"N");
    let mut made = 0;
    for annotation in document.page(0).expect("a page").annotations() {
        let annotation = annotation.reference.expect("an object of its own");
        let Some(Object::Dict(mut dict)) = editor.get(annotation) else {
            panic!("an annotation");
        };
        if dict.contains_key(looks) {
            continue;
        }
        let [look, same] = [document, of].map(|document| {
            let states = document.cos().get(annotation).expect("the annotation");
            synthesize_appearance(document.cos(), states.as_dict().expect("its entries"))
        });
        if let (Some(mut look), Some(same)) = (look, same) {
            let around = numbers(of, annotation.num, &["Rect"]);
            let around = around.into_iter().map(Object::Real).collect();
            let form = &mut look.form;
            form.dict
                .insert(editor.intern(b"BBox"), Object::Array(around));
            form.data = same.form.data;
            let form = editor.add_drawn(look);
            let mut states = Dict::default();
            states.insert(normal, Object::Ref(form));
            dict.insert(looks, Object::Dict(states));
            editor.put(annotation, Object::Dict(dict));
            made += 1;
        }
    }
    assert_eq!(
        made, 8,
        "a square, three kinds of lines, ink, a note, a highlight and a pop-up"
    );
    // The field's is the same one, too: its text is two units of its page in from the
    // sides of its box, however large those are.
    let mut same = of.editor();
    for editor in [&mut editor, &mut same] {
        assert!(editor.set_field_value("field", "Filled again"));
    }
    let [(look, mut form), (same_look, same_form)] = [&editor, &same].map(|editor| {
        let entry = |held: Option<Object>, key: &[u8]| match held {
            Some(Object::Dict(held)) => held.get(editor.intern(key)).cloned(),
            _ => None,
        };
        let looks = entry(editor.get(ObjRef::new(32, 0)), b"AP");
        let Some(Object::Ref(look)) = entry(looks, b"N") else {
            panic!("the field has a look");
        };
        let Some(Object::Dict(form)) = editor.get(look) else {
            panic!("that is a form");
        };
        (look, form)
    });
    let around = same_form.get(same.intern(b"BBox")).expect("its box");
    form.insert(editor.intern(b"BBox"), around.clone());
    let data = same.stream_bytes(same_look).expect("its operators");
    editor.put_stream(look, StreamData { dict: form, data });
    editor.save(&WriteOptions::default())
}

/// Holds two pages to one another in what they draw, at two sizes that make a
/// point one pixel and two and a half: no place on a page here is rounded.
#[track_caller]
fn same_pictures(label: &str, one: &Page, other: &Page) {
    for dpi in [72.0, 180.0] {
        let options = RenderOptions::at_dpi(dpi);
        let drawn = one.render(&options);
        assert!(ink(&drawn) > 100, "{label}: a page that draws nothing");
        same_picture(drawn, other.render(&options), &format!("{label} at {dpi}"));
    }
}

/// How far apart the same text may be on two pages: where its characters stand
/// is a sum of advances that are no binary fractions, which is rounded by where
/// it begins.
const PLACE: f64 = 1e-9;

fn corners(quad: &Quad) -> [f64; 8] {
    let Quad { ul, ur, ll, lr } = quad;
    [ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1]
}

/// Holds two documents to one another in all that is read of their pages.
#[track_caller]
fn same(label: &str, changed: &Document, twin: &Document) {
    assert_eq!(changed.page_count(), twin.page_count(), "{label}");
    for index in 0..twin.page_count() {
        let what = format!("{label}, page {index}");
        let [one, other] = [changed, twin].map(|document| document.page(index).expect("a page"));
        for boundary in PageBoundary::ALL {
            let boxes = (one.boundary(boundary), other.boundary(boundary));
            assert_eq!(boxes.0, boxes.1, "{what}: {boundary:?}");
        }
        assert_eq!(one.rotation(), other.rotation(), "{what}");
        assert_eq!(one.size(), other.size(), "{what}");
        assert_eq!(one.annotations(), other.annotations(), "{what}");
        assert_eq!(one.links(), other.links(), "{what}");
        assert_eq!(one.viewports(), other.viewports(), "{what}");
        let (text, wanted) = (one.text(), other.text());
        assert_eq!(text.plain_text(), wanted.plain_text(), "{what}");
        for (line, wanted) in text.lines().iter().zip(wanted.lines()) {
            let (quad, wanted) = (corners(&line.quad), corners(&wanted.quad));
            for (at, wanted) in quad.iter().zip(wanted) {
                assert!((at - wanted).abs() < PLACE, "{what}: {quad:?}");
            }
        }
        same_pictures(&what, &one, &other);
    }
    // What an annotation without a look is drawn as is made from what it says
    // of itself.
    let [one, other] = [changed, twin].map(|document| {
        let document = with_looks(document);
        document.page(0).expect("a page")
    });
    same_pictures(&format!("{label}, with looks"), &one, &other);
    let outline = |document: &Document| format!("{:?}", document.outline());
    assert_eq!(outline(changed), outline(twin), "{label}");
    for (number, keys) in [
        (1, &["OpenAction"][..]),
        (36, &["R"]),
        (38, &["A", "BBox"]),
        (38, &["A", "Width"]),
    ] {
        let said = [changed, twin].map(|document| numbers(document, number, keys));
        assert_eq!(said[0], said[1], "{label}: {number} {keys:?}");
    }
}

/// What `/Rotate` and a crop box add to the page of a [`document`]: the box
/// within it, as far as its own sides say.
fn cropped(space: Space, [left, bottom, right, top]: [f64; 4], turn: u16) -> String {
    let bounds = space.at([left, bottom, 200.0 - right, 160.0 - top]);
    format!("/CropBox [{bounds}] /Rotate {turn}")
}

/// Pages, each a dictionary that states `own` of what a page may inherit, and
/// the nodes of the tree above them, which state the rest where `handed` says
/// so: two of the pages under a node of their own.
fn nested(handed: bool) -> Vec<u8> {
    const LARGE: &str = "/MediaBox [0 0 120 90.123456789]";
    const SMALL: &str = "/CropBox [10 10 100.5 80] /Rotate 90";
    const RED: &str = "/Resources << /ExtGState << /G << /ca 0.5 >> >> >>";
    const BLUE: &str = "/Resources << /ExtGState << /G << /ca 0.9 >> >> >>";
    let or = |stated: &'static str| if handed { "" } else { stated };
    let on = |handing: &'static str| if handed { handing } else { "" };
    let page = |parent: u32, own: &str, content: u32| {
        format!("<< /Type /Page /Parent {parent} 0 R /Contents {content} 0 R {own} >>")
    };
    let drawn = |color: &str| {
        let content = format!("/G gs {color} rg 5 5 60 70 re f 0 0 0 rg 20 20 9 30 re f");
        raw_stream("", content.as_bytes())
    };
    raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Count 4 /Kids [3 0 R 7 0 R] {} {} >>",
            on(LARGE),
            on(RED)
        )
        .into_bytes(),
        format!(
            "<< /Type /Pages /Parent 2 0 R /Count 3 /Kids [4 0 R 5 0 R 6 0 R] {} >>",
            on(SMALL)
        )
        .into_bytes(),
        page(3, &[or(LARGE), or(SMALL), or(RED)].join(" "), 8).into_bytes(),
        page(
            3,
            &format!("{} /CropBox [10 10 100.5 80] /Rotate 0 {BLUE}", or(LARGE)),
            9,
        )
        .into_bytes(),
        page(3, &[or(LARGE), or(SMALL), or(RED)].join(" "), 9).into_bytes(),
        page(2, &["/MediaBox [0 0 90 90]", or(RED)].join(" "), 8).into_bytes(),
        drawn("0.8 0 0"),
        drawn("0 0 0.8"),
    ])
}

/// Each operation on the pages of a document, held to the document that was
/// written that way: boxes stated and moved within others, the lower left
/// corner made the origin, and what the tree hands down written on the pages.
#[test]
fn boxes_origins_and_inheritance() {
    // Boxes, at a place and within another box, and the pages that were named.
    let input = document(ASTRAY, None, "/Rotate 270");
    let mut editor = open(&input).editor();
    let first = PageRanges::parse("1").expect("a list").pages(2);
    let inside = BoxExtent::Inside {
        boundary: PageBoundary::MediaBox,
        // The left side of the page as it is shown is what is its top.
        by: Insets {
            left: 8.0,
            bottom: 3.0,
            right: 6.5,
            top: 5.0,
        },
    };
    let changed = set_boxes(&mut editor, &first, PageBoundary::CropBox, inside);
    assert_eq!(changed.expect("a box"), [0]);
    let bled = BoxExtent::Inside {
        boundary: PageBoundary::CropBox,
        by: Insets::all(-2.0),
    };
    let both = PageRanges::default().pages(2);
    let changed = set_boxes(&mut editor, &both, PageBoundary::BleedBox, bled);
    assert_eq!(changed.expect("a box"), [0, 1]);
    let trimmed = BoxExtent::At([90.0, 40.5, 60.0, 9.0]);
    let changed = set_boxes(&mut editor, &[0, 0], PageBoundary::TrimBox, trimmed);
    assert_eq!(changed.expect("a box"), [0]);
    let boxed = saved("boxes", &input, &editor);
    let sides = [3.0, 6.5, 5.0, 8.0];
    let twin = document(
        ASTRAY,
        None,
        &format!(
            "{} /BleedBox [{}] /TrimBox [60 9 90 40.5]",
            cropped(ASTRAY, sides, 270),
            ASTRAY.at([1.0, 4.5, 197.0, 154.0]),
        ),
    );
    let mut twin = open(&twin).editor();
    assert!(twin.set_bleed_box(1, -2.0, -2.0, 102.0, 102.0));
    same("boxes", &boxed, &saved("their twin", &input, &twin));

    // Origins, on pages turned every way and cut to a part of themselves.
    for turn in [0, 90, 180, 270] {
        let label = format!("an origin, turned by {turn}");
        let entries = |space: Space| cropped(space, [20.0, 10.0, 0.0, 7.5], turn);
        let input = document(ASTRAY, None, &entries(ASTRAY));
        let before = open(&input);
        let mut editor = before.editor();
        assert_eq!(normalise_origins(&mut editor, &[0]).expect("a page"), [0]);
        // It is there by now, and the second page was from the start.
        assert_eq!(normalise_origins(&mut editor, &[1, 0]).expect("pages"), []);
        let moved = saved(&label, &input, &editor);
        let twin = open(&document(PLAIN, Some(ASTRAY), &entries(PLAIN)));
        same(&label, &moved, &twin);
        let [moved, before] = [&moved, &before].map(|of| of.page(0).expect("a page"));
        same_pictures(&label, &moved, &before);
    }

    // What the nodes hand down, on every page and then on no node.
    let input = nested(true);
    let mut editor = open(&input).editor();
    let all = PageRanges::default().pages(4);
    let changed = flatten_inherited(&mut editor, &all);
    assert_eq!(changed.expect("pages"), [0, 1, 2, 3]);
    assert_eq!(flatten_inherited(&mut editor, &all).expect("pages"), []);
    let stated = saved("inheritance", &input, &editor);
    let twin = open(&nested(false));
    same_pages("inheritance", &stated, &twin);
    let cos = stated.cos();
    let keys = ["MediaBox", "CropBox", "Rotate", "Resources"];
    let dict = |of: ObjRef| {
        let object = cos.get(of).expect("an object");
        object.as_dict().cloned().expect("a dictionary")
    };
    let mut editor = stated.editor();
    let mut nodes = BTreeSet::new();
    for index in 0..4 {
        let page = editor.page_ref(index).expect("a page");
        let page = dict(page);
        let mut above = page.get_ref(cos.intern(b"Parent"));
        while let Some(node) = above {
            nodes.insert(node.num);
            let handing = dict(node);
            for key in keys {
                let key_of = cos.intern(key.as_bytes());
                let inherits = handing.contains_key(key_of) && !page.contains_key(key_of);
                assert!(!inherits, "page {index} inherits its /{key}");
            }
            above = handing.get_ref(cos.intern(b"Parent"));
        }
    }
    assert_eq!(nodes.len(), 2);
    for node in nodes {
        let node = ObjRef::new(node, 0);
        let mut bare = Dict::default();
        for (key, value) in dict(node).iter() {
            if !keys
                .iter()
                .any(|named| cos.intern(named.as_bytes()) == *key)
            {
                bare.insert(*key, value.clone());
            }
        }
        editor.put(node, Object::Dict(bare));
    }
    let input = stated.cos().bytes().to_vec();
    same_pages(
        "with nodes that hand nothing down",
        &saved("bare nodes", &input, &editor),
        &twin,
    );
}

/// Pages made larger and smaller with all that is on them, put on other paper,
/// magnified on their own, and given margins and a bleed, each held to the
/// document that was written at that size: what is seen of a page that is shown
/// in part is what was, whatever it draws beyond that.
#[test]
fn scale_resize_and_margins() {
    for (times, turn) in [(2.0, 0), (0.5, 270)] {
        let label = format!("{times} times as large");
        let input = document(ASTRAY, None, &cropped(ASTRAY, PART, turn));
        let mut editor = open(&input).editor();
        assert_eq!(scale(&mut editor, &[0], times).expect("a page"), [0]);
        let space = Space {
            times,
            x: 30.0 * times,
            y: -20.5 * times,
        };
        let twin = document(space, Some(ASTRAY), &cropped(space, PART, turn));
        same(&label, &saved(&label, &input, &editor), &open(&twin));
    }

    // Paper is from the corner on that the media box had, 30, -20.5, and what
    // the page shows is 180 by 142.5 points of it from 50, -10.5, before it is
    // turned.
    let paper = |width: f64, height: f64| PaperSize { width, height };
    let space = |times: f64, x: f64, y: f64| Space { times, x, y };
    let cases = [
        Case {
            label: "as large as fits",
            turn: 0,
            boxes: "",
            change: Box::new(move |editor| resize(editor, &[0], &Resize::to(paper(360.0, 325.0)))),
            space: space(2.0, -10.0, -20.5),
            media: [30.0, -20.5, 390.0, 304.5],
            drawn_on: Some([30.0, -0.5, 360.0, 285.0]),
            now: "",
        },
        // A quarter of the forty points it leaves is at the side that is the
        // left one as the page is shown, which is the bottom of the paper.
        Case {
            label: "on paper that is turned as the page is",
            turn: 90,
            boxes: "",
            change: Box::new(move |editor| {
                let how = Resize {
                    at: [0.25, 1.0],
                    ..Resize::to(paper(360.0, 325.0))
                };
                resize(editor, &[0], &how)
            }),
            space: space(2.0, -10.0, -30.5),
            media: [30.0, -20.5, 390.0, 304.5],
            drawn_on: Some([30.0, -10.5, 360.0, 285.0]),
            now: "",
        },
        // Cut off at what is the right side as it is shown and the left one of
        // the paper, whose bottom is the top.
        Case {
            label: "as large as it was",
            turn: 180,
            boxes: "",
            change: Box::new(move |editor| {
                let how = Resize {
                    paper: Some(paper(160.0, 200.0)),
                    turns: false,
                    scale: Scale::Times(1.0),
                    at: [0.0, 1.0],
                };
                resize(editor, &[0], &how)
            }),
            space: space(1.0, -10.0, -30.5),
            media: [30.0, -20.5, 190.0, 179.5],
            drawn_on: Some([10.0, -20.5, 180.0, 142.5]),
            now: "",
        },
        Case {
            label: "as small as covers the paper",
            turn: 0,
            boxes: "",
            change: Box::new(move |editor| {
                let how = Resize {
                    scale: Scale::Cover,
                    ..Resize::to(paper(270.0, 71.25))
                };
                resize(editor, &[0], &how)
            }),
            space: space(1.5, 0.0, -106.75),
            media: [30.0, -20.5, 300.0, 50.75],
            drawn_on: None,
            now: "",
        },
        Case {
            label: "half as large on the page",
            turn: 0,
            boxes: "",
            change: Box::new(|editor| resize(editor, &[0], &Resize::zoom(0.5))),
            space: space(0.5, 65.0, 10.125),
            media: [30.0, -20.5, 210.0, 122.0],
            drawn_on: Some([75.0, 15.125, 90.0, 71.25]),
            now: "",
        },
        // The left side as the page is shown is the top of the paper, and the
        // bottom its left side. The box that took in all that was shown is the
        // paper, and the others are where they were on what is drawn.
        Case {
            label: "within margins",
            turn: 270,
            boxes: "/BleedBox [40 -15.5 230 139.5] /TrimBox [60 0 220 100] \
                    /ArtBox [40 -20.5 100 50]",
            change: Box::new(|editor| {
                let by = Insets {
                    left: 12.0,
                    bottom: 4.0,
                    right: -6.5,
                    top: 0.0,
                };
                add_margins(editor, &[0], by)
            }),
            space: space(1.0, 14.0, -37.0),
            media: [30.0, -20.5, 214.0, 127.5],
            drawn_on: Some([34.0, -27.0, 180.0, 142.5]),
            now: "/BleedBox [30 -20.5 214 127.5] /TrimBox [44 -16.5 204 83.5] \
                  /ArtBox [34 -27 84 33.5]",
        },
        // What is beside the part that was shown is what it bleeds.
        Case {
            label: "with what it drew for a bleed",
            turn: 0,
            boxes: "",
            change: Box::new(|editor| {
                let by = Insets {
                    left: 30.0,
                    ..Insets::all(5.0)
                };
                add_bleed(editor, &[0], by, Bleed::Drawn)
            }),
            space: space(1.0, 40.0, -20.5),
            media: [30.0, -20.5, 245.0, 139.5],
            drawn_on: None,
            now: "/CropBox [30 -15.5 245 137] /BleedBox [30 -15.5 245 137] \
                  /TrimBox [60 -10.5 240 132]",
        },
        Case {
            label: "enlarged into its bleed",
            turn: 0,
            boxes: "",
            change: Box::new(|editor| {
                let by = Insets {
                    left: 45.0,
                    bottom: 30.0,
                    right: 45.0,
                    top: 41.25,
                };
                add_bleed(editor, &[0], by, Bleed::Enlarged)
            }),
            space: space(1.5, 0.0, -35.5),
            media: [30.0, -20.5, 300.0, 193.25],
            drawn_on: None,
            now: "/BleedBox [30 -20.5 300 193.25] /TrimBox [75 9.5 255 152]",
        },
        // There is room for the bleed on the paper, and nothing on the rest.
        Case {
            label: "enlarged into a bleed there is room for",
            turn: 90,
            boxes: "/TrimBox [70 9.5 150 73.5] /ArtBox [110 41.5 130 49.5]",
            change: Box::new(|editor| {
                let by = Insets {
                    left: 8.0,
                    bottom: 10.0,
                    right: 8.0,
                    top: 10.0,
                };
                add_bleed(editor, &[0], by, Bleed::Enlarged)
            }),
            space: space(1.25, 10.0, -36.0),
            media: [30.0, -20.5, 230.0, 139.5],
            drawn_on: Some([60.0, 1.5, 100.0, 80.0]),
            now: "/CropBox [50 -10.5 230 132] /BleedBox [60 1.5 160 81.5] \
                  /TrimBox [70 9.5 150 73.5] /ArtBox [110 41.5 135 51.5]",
        },
    ];
    for case in cases {
        let Case { label, turn, .. } = case;
        let entries = format!("{} {}", cropped(ASTRAY, PART, turn), case.boxes);
        let input = document(ASTRAY, None, &entries);
        let mut editor = open(&input).editor();
        let changed = (case.change)(&mut editor);
        assert_eq!(changed.expect("a page"), [0], "{label}");
        let entries = format!("/Rotate {turn} {}", case.now);
        let paper = Paper {
            media: case.media,
            drawn_on: case.drawn_on,
        };
        let twin = on_paper(case.space, Some(ASTRAY), &entries, Some(paper));
        same(label, &saved(label, &input, &editor), &open(&twin));
    }
}

/// What a call answers with that changes pages.
type Changed = Result<Vec<u32>, GeometryError>;

/// One change of a page that is shown in part, and how it would have been
/// written to be so.
struct Case {
    label: &'static str,
    turn: u16,
    /// The boxes the page has besides, and the ones it has then.
    boxes: &'static str,
    change: Box<dyn Fn(&mut DocumentEditor) -> Changed>,
    space: Space,
    media: [f64; 4],
    drawn_on: Option<[f64; 4]>,
    now: &'static str,
}

/// Holds two pages to one another in all that is read of where something is
/// shown on them, whatever each has done to show it there.
#[track_caller]
fn same_as_shown(label: &str, one: &Page, other: &Page) {
    assert_eq!(one.size(), other.size(), "{label}");
    let shown = |page: &Page, (x0, y0, x1, y1): (f64, f64, f64, f64)| {
        let (a, b) = page.user_to_view(x0, y0, 72.0);
        let (c, d) = page.user_to_view(x1, y1, 72.0);
        [a.min(c), b.min(d), a.max(c), b.max(d)]
    };
    let of = |page: &Page, rect: Rect| shown(page, (rect.x0, rect.y0, rect.x1, rect.y1));
    for boundary in PageBoundary::ALL {
        let boxes = [one, other].map(|page| shown(page, page.boundary(boundary)));
        assert_eq!(boxes[0], boxes[1], "{label}: {boundary:?}");
    }
    let (links, wanted) = (one.links(), other.links());
    assert_eq!(links.len(), wanted.len(), "{label}");
    for (link, wanted) in links.iter().zip(&wanted) {
        assert_eq!(of(one, link.rect), of(other, wanted.rect), "{label}");
    }
    let (text, wanted) = (one.text(), other.text());
    assert_eq!(text.plain_text(), wanted.plain_text(), "{label}");
    let near = |numbers: &[f64], wanted: &[f64]| {
        let off = numbers.iter().zip(wanted).map(|(one, other)| one - other);
        let mut off = off.map(f64::abs);
        assert!(
            off.all(|off| off < PLACE),
            "{label}: {numbers:?} {wanted:?}"
        );
    };
    for (line, wanted) in text.lines().iter().zip(wanted.lines()) {
        // A line's box is upright in the space of its page, and so are the names
        // of its corners. A character's corners are its own.
        let around = |page: &Page, quad: &Quad| shown(page, quad.bounds());
        near(&around(one, &line.quad), &around(other, &wanted.quad));
        assert_eq!(line.chars.len(), wanted.chars.len(), "{label}");
        for (char, wanted) in line.chars.iter().zip(&wanted.chars) {
            let corners = |page: &Page, quad: &Quad| {
                let corners = [quad.ul, quad.ur, quad.ll, quad.lr];
                let corners = corners.map(|(x, y)| page.user_to_view(x, y, 72.0));
                corners.map(|(x, y)| [x, y]).concat()
            };
            near(&corners(one, &char.quad), &corners(other, &wanted.quad));
        }
    }
    same_pictures(label, one, other);
}

/// Pages that a reader is asked to turn are drawn turned, and shown as they
/// were with `/Rotate` 0: everything of every kind that stands on one, those
/// annotations among it that are not turned with their page.
#[test]
fn rotation_flattens_into_content() {
    let plain = document(ASTRAY, None, "");
    for turn in [90, 180, 270] {
        let label = format!("turned by {turn}");
        let input = document(ASTRAY, None, &cropped(ASTRAY, PART, turn));
        // With looks that are drawn as the page has them, and without.
        let document = open(&input);
        for input in [looked(&document, &document), input] {
            let before = open(&input);
            let mut editor = before.editor();
            let changed = flatten_rotation(&mut editor, &[0, 1]);
            assert_eq!(changed.expect("a page"), [0], "{label}");
            let after = saved(&label, &input, &editor);
            assert_eq!(numbers(&after, 3, &["Rotate"]), [0.0], "{label}");
            let pages = [&after, &before].map(|document| document.page(0).expect("a page"));
            let [page, had] = &pages;
            assert_eq!((page.rotation(), had.rotation()), (0, turn), "{label}");
            let (left, bottom, right, top) = page.media_box();
            let sides = match turn {
                180 => (200.0, 160.0),
                _ => (160.0, 200.0),
            };
            assert_eq!((left, bottom), (30.0, -20.5), "{label}");
            assert_eq!((right - left, top - bottom), sides, "{label}");
            same_as_shown(&label, page, had);
            let [second, had] = [&after, &before].map(|document| document.page(1));
            same_as_shown(&label, &second.expect("a page"), &had.expect("a page"));
        }
    }
    // One that asks for no turn is left alone.
    let mut editor = open(&plain).editor();
    assert_eq!(flatten_rotation(&mut editor, &[0, 1]).expect("pages"), []);
    assert!(!editor.is_dirty());
}

/// What is put on a page stands there as large on paper as what is asked for
/// says, in points, however many of them a unit of the page's space is, and
/// where a call takes places in that space they are in its units.
#[cfg(feature = "ocr")]
#[test]
fn placements_on_user_unit_pages() {
    let one = |size: [f64; 2], unit: f64, content: &str| {
        let [width, height] = size;
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /UserUnit {unit} \
             /Contents 4 0 R >>"
        );
        raw_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            page.into_bytes(),
            raw_stream("", content.as_bytes()),
        ])
    };
    // A page of 120 by 80 points, a unit of two, with a mark that is 40 by 20
    // of them from 20, 10, and one of 250 by 200, a unit of two and a half.
    let source = open(&one([60.0, 40.0], 2.0, "1 0 0 rg 10 5 20 10 re f"));
    let input = one([100.0, 80.0], 2.5, "");
    let red = |label: &str, editor: &DocumentEditor| {
        let page = saved(label, &input, editor).page(0).expect("a page");
        let picture = page.render(&RenderOptions::default());
        assert_eq!((picture.width, picture.height), (250, 200), "{label}");
        let red = |x: u32, y: u32| pixel(&picture, x, y) == (255, 0, 0);
        let red = (0..200).flat_map(|y| (0..250).filter(move |x| red(*x, y)).map(move |x| (x, y)));
        let red: Vec<(u32, u32)> = red.collect();
        let ends = red.first().copied().zip(red.last().copied());
        (red.len(), ends.expect("something red"))
    };
    // As it is, from the lower left corner of the page: a point of it is two
    // fifths of a unit there. And half as large as that from 30, 10, where the
    // mark is 8 by 4 units from 34, 12, which is 20 by 10 points from 85, 30.
    for (label, matrix, wanted) in [
        ("a page as it is", None, (40 * 20, ((20, 170), (59, 189)))),
        (
            "half as large, at a place",
            Some([0.2, 0.0, 0.0, 0.2, 30.0, 10.0]),
            (20 * 10, ((85, 160), (104, 169))),
        ),
    ] {
        let mut editor = open(&input).editor();
        let matrix = matrix.unwrap_or([0.4, 0.0, 0.0, 0.4, 0.0, 0.0]);
        let form = editor.import_page_as_form(source.cos(), 0, Some(matrix));
        let form = form.expect("a form");
        assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
        assert_eq!(red(label, &editor), wanted, "{label}");
    }
    // What is drawn on it is drawn in points.
    let mut editor = open(&input).editor();
    let mut stamps = Stamps::new(&editor).expect("a document");
    assert_eq!(stamps.page_size(0), Some((250.0, 200.0)));
    let drawn = stamps.draw(0, StampPlacement::Over, |_, page| {
        page.raw(b"1 0 0 rg 85 30 20 10 re f\n");
    });
    assert!(drawn && stamps.apply(&mut editor));
    let wanted = (20 * 10, ((85, 160), (104, 169)));
    assert_eq!(red("a drawing", &editor), wanted);

    // Everything that is put on a page or done to it, on one whose unit is two
    // points and on the one that is written in points.
    let twice = Space {
        times: 2.0,
        x: 60.0,
        y: -41.0,
    };
    let measured = document(
        ASTRAY,
        None,
        &format!("{} /UserUnit 2", cropped(ASTRAY, PART, 90)),
    );
    let twin = document(twice, Some(ASTRAY), &cropped(twice, PART, 90));
    let style = style();
    let header = |text: &str| {
        let mut header = HeaderFooter::new(Tokens::new(DATE));
        header.header = band(text, "", "{page}");
        header.footer = band("", "of {pages}", "");
        header
    };
    let draft = |carrier: Carrier| Watermark {
        carrier,
        scale: Scale::Within(0.5),
        at: [0.25, 1.0],
        offset: [3.0, -6.0],
        rotation: 90.0,
        opacity: 0.5,
        ..Watermark::new(DATE)
    };
    let over = Carrier::Content {
        placement: StampPlacement::Over,
        layer: None,
    };
    let recognised = import(SCAN.as_bytes()).expect("a page of words");
    let paper = PaperSize {
        width: 720.0,
        height: 650.0,
    };
    let inset = Insets {
        left: 12.0,
        bottom: 4.0,
        right: 6.5,
        top: 1.0,
    };
    let all = |editor: &DocumentEditor| PageRanges::default().pages(editor.page_count());
    type Change<'a> = Box<dyn Fn(&mut DocumentEditor, &Document) + 'a>;
    let changes: Vec<(&str, Change<'_>)> = vec![
        ("as it is", Box::new(|_, _| ())),
        (
            "a drawing",
            Box::new(|editor, _| {
                let mut stamps = Stamps::new(editor).expect("a document");
                assert_eq!(stamps.page_size(0), Some((285.0, 360.0)));
                stamps.draw(0, StampPlacement::Under, |_, page| {
                    page.raw(b"0 0.6 0 rg 15 25 60 130 re f 3 w 100 200 m 170 310 l S\n");
                });
                assert!(stamps.apply(editor));
            }),
        ),
        (
            "a header and a footer",
            Box::new(|editor, _| {
                header("Header").add(editor, &style).expect("a header");
            }),
        ),
        (
            "a header in place of another",
            Box::new(|editor, _| {
                header("Header").add(editor, &style).expect("a header");
                let had = HeaderFooter::recorded(editor);
                let [had] = <[_; 1]>::try_from(had).expect("one header");
                had.replace(editor, &header("Another"), &style)
                    .expect("another");
            }),
        ),
        (
            "a watermark",
            Box::new(|editor, _| {
                let text = WatermarkSource::Text {
                    text: "DRAFT",
                    style: &style,
                    color: Some([0.8, 0.0, 0.0]),
                };
                draft(over.clone()).add(editor, text).expect("a watermark");
            }),
        ),
        (
            "the page itself, as an annotation",
            Box::new(|editor, document| {
                let artwork = Artwork::page(document, 0).expect("a page");
                assert_eq!(artwork.size(), (285.0, 360.0));
                draft(Carrier::Annotation)
                    .add(editor, WatermarkSource::Artwork(&artwork))
                    .expect("a watermark");
            }),
        ),
        (
            "the words of a scan",
            Box::new(|editor, _| {
                let words = recognised.pages.first().expect("a page");
                let layered = add_text_layer(editor, 0, words, None).expect("a layer");
                assert_eq!(layered.drawn, 2);
            }),
        ),
        (
            "contents before it",
            Box::new(|editor, _| {
                let contents = TableOfContents::new(&style);
                let inserted = contents.insert(editor, 0).expect("an outline");
                assert_eq!(inserted.pages, 0..1);
            }),
        ),
        (
            "scaled",
            Box::new(|editor, _| {
                scale(editor, &all(editor), 1.5).expect("pages");
            }),
        ),
        (
            "on other paper",
            Box::new(|editor, _| {
                resize(editor, &[0], &Resize::to(paper)).expect("a page");
            }),
        ),
        (
            "with margins",
            Box::new(|editor, _| {
                add_margins(editor, &[0], inset).expect("a page");
            }),
        ),
        (
            "with a bleed",
            Box::new(|editor, _| {
                add_bleed(editor, &[0], inset, Bleed::Drawn).expect("a page");
            }),
        ),
        (
            "from its corner",
            Box::new(|editor, _| {
                normalise_origins(editor, &[0]).expect("a page");
            }),
        ),
        (
            "without its turn",
            Box::new(|editor, _| {
                flatten_rotation(editor, &[0]).expect("a page");
            }),
        ),
        (
            "trimmed",
            Box::new(|editor, _| {
                let boundary = PageBoundary::CropBox;
                let inside = BoxExtent::Inside {
                    boundary,
                    by: inset,
                };
                set_boxes(editor, &[0], PageBoundary::TrimBox, inside).expect("a page");
            }),
        ),
    ];
    for (label, change) in changes {
        let [one, other] = [&measured, &twin].map(|input| {
            // With a look for every annotation, which are drawn then.
            let input = looked(&open(input), &open(&measured));
            let document = open(&input);
            let mut editor = document.editor();
            change(&mut editor, &document);
            saved(label, &input, &editor)
        });
        assert_eq!(one.page_count(), other.page_count(), "{label}");
        for index in 0..one.page_count() {
            let [one, other] = [&one, &other].map(|of| of.page(index).expect("a page"));
            let label = format!("{label}, page {index}");
            same_as_shown(&label, &one, &other);
        }
    }
}

/// What a recogniser read off a scan: two words of a line.
const SCAN: &str = "<html><body>\
    <div class='ocr_page' title='bbox 0 0 570 720'>\
    <span class='ocr_line' title='bbox 60 80 400 120'>\
    <span class='ocrx_word' title='bbox 60 80 200 120'>Scanned</span> \
    <span class='ocrx_word' title='bbox 240 80 400 120'>words</span>\
    </span></div></body></html>";

/// The pages of two documents of which nothing else is read: what [`same`]
/// says of a document and its twin.
#[track_caller]
fn same_pages(label: &str, one: &Document, other: &Document) {
    assert_eq!(one.page_count(), other.page_count(), "{label}");
    for index in 0..other.page_count() {
        let what = format!("{label}, page {index}");
        let [one, other] = [one, other].map(|document| document.page(index).expect("a page"));
        for boundary in PageBoundary::ALL {
            let boxes = (one.boundary(boundary), other.boundary(boundary));
            assert_eq!(boxes.0, boxes.1, "{what}: {boundary:?}");
        }
        assert_eq!(one.rotation(), other.rotation(), "{what}");
        same_pictures(&what, &one, &other);
    }
}

/// How far within a page is as far within it as it is shown, however it is
/// turned and whatever a unit of its space is: what is left of the picture is
/// the part of it that is so far from its sides, in points.
#[test]
fn insets_are_those_of_the_page_as_it_is_shown() {
    let turns = [0, 90, 180, 270].into_iter();
    for (turn, unit) in turns.flat_map(|turn| [(turn, 1), (turn, 2)]) {
        let entries = format!("/Rotate {turn} /UserUnit {unit}");
        let input = document(PLAIN, None, &entries);
        let before = open(&input);
        let mut editor = before.editor();
        let by = Insets {
            left: 3.0,
            bottom: 14.0,
            right: 15.0,
            top: 9.0,
        };
        let boundary = PageBoundary::MediaBox;
        let inside = BoxExtent::Inside { boundary, by };
        let changed = set_boxes(&mut editor, &[0], PageBoundary::CropBox, inside);
        assert_eq!(changed.expect("a box"), [0]);
        let after = saved(&format!("insets, {entries}"), &input, &editor);
        let drawn = |document: &Document| {
            let page = document.page(0).expect("a page");
            page.render(&RenderOptions::default())
        };
        let (whole, part) = (drawn(&before), drawn(&after));
        assert_eq!(
            (part.width, part.height),
            (whole.width - 18, whole.height - 23)
        );
        let row = |bitmap: &Bitmap, x: u32, y: u32| {
            let from = y as usize * bitmap.stride + x as usize * bitmap.components();
            bitmap.data[from..from + part.width as usize * bitmap.components()].to_vec()
        };
        for y in 0..part.height {
            assert_eq!(
                row(&part, 0, y),
                row(&whole, 3, y + 9),
                "{entries}: row {y}"
            );
        }
    }
}

/// A page that is at two places in a document is changed at the one that is
/// named, and stays as it is at the other.
#[test]
fn a_page_at_two_places_is_changed_at_the_one() {
    let input = naming_again(&open(&document(ASTRAY, None, "")), &[0, 1, 0]);
    let mut editor = input.editor();
    assert_eq!(normalise_origins(&mut editor, &[2]).expect("a page"), [2]);
    let inside = BoxExtent::Inside {
        boundary: PageBoundary::MediaBox,
        by: Insets::all(5.0),
    };
    let changed = set_boxes(&mut editor, &[2], PageBoundary::CropBox, inside);
    assert_eq!(changed.expect("a box"), [2]);
    let input = input.cos().bytes().to_vec();
    let after = saved("a page at two places", &input, &editor);
    let boxes = [0, 2].map(|index| {
        let page = after.page(index).expect("a page");
        (page.media_box(), page.crop_box())
    });
    let whole = (30.0, -20.5, 230.0, 139.5);
    assert_eq!(boxes[0], (whole, whole));
    assert_eq!(
        boxes[1],
        ((0.0, 0.0, 200.0, 160.0), (5.0, 5.0, 195.0, 155.0))
    );
    // The first is the one its annotations and what leads to it are on.
    let page = after.page(0).expect("a page");
    assert_eq!(page.links(), open(&input).page(0).expect("a page").links());
}

/// Headers that were put on a page before it was changed are found, replaced
/// and taken off afterwards, as they are where they were put there since: where
/// it is measured from its corner by then, and where it is on larger paper, on
/// which what it drew is cut to where it was.
#[test]
fn what_is_on_a_page_can_be_replaced_after_a_change() {
    let input = document(ASTRAY, None, "/Rotate 90");
    let header = |text: &str| {
        let mut header = HeaderFooter::new(Tokens::new(DATE));
        header.header = band(text, "", "{page}");
        header
    };
    let style = style();
    let changed = |change: Change, header_first: bool| {
        let mut editor = open(&input).editor();
        if header_first {
            header("before").add(&mut editor, &style).expect("a header");
        }
        assert_eq!(change(&mut editor).expect("a page"), [0]);
        let output = editor.save(&WriteOptions::default());
        (editor, output)
    };
    type Change = fn(&mut DocumentEditor) -> Changed;
    let normalised: Change = |editor| normalise_origins(editor, &[0]);
    let widened: Change = |editor| add_margins(editor, &[0], Insets::all(20.0));
    let within = Space {
        times: 1.0,
        x: 50.0,
        y: -0.5,
    };
    let paper = Paper {
        media: [30.0, -20.5, 270.0, 179.5],
        drawn_on: Some([50.0, -0.5, 200.0, 160.0]),
    };
    let twins = [
        document(PLAIN, Some(ASTRAY), "/Rotate 90"),
        on_paper(within, Some(ASTRAY), "/Rotate 90", Some(paper)),
    ];
    for (change, twin) in [normalised, widened].into_iter().zip(twins) {
        // In the editor that changed the page, and in one of the file it wrote.
        let (editor, output) = changed(change, true);
        for (label, input, editor) in [
            ("at once", &input, editor),
            ("later", &output, open(&output).editor()),
        ] {
            let mut replaced = editor;
            let had = HeaderFooter::recorded(&replaced);
            let [had] = <[_; 1]>::try_from(had).expect("one header");
            let with = header("after");
            had.replace(&mut replaced, &with, &style).expect("another");
            let (mut added, _) = changed(change, false);
            with.add(&mut added, &style).expect("a header");
            let what = "a header on a page that was changed";
            let added = saved(what, &self::input(), &added);
            let after = saved(&format!("a header replaced {label}"), input, &replaced);
            for index in 0..2 {
                let [after, added] = [&after, &added].map(|of| of.page(index).expect("a page"));
                same_pictures(&format!("{label}, page {index}"), &after, &added);
            }

            let had = HeaderFooter::recorded(&replaced);
            let [had] = <[_; 1]>::try_from(had).expect("one header");
            had.remove(&mut replaced);
            let bare = saved(&format!("a header taken off {label}"), input, &replaced);
            same(label, &bare, &open(&twin));
        }
    }
}

fn input() -> Vec<u8> {
    document(ASTRAY, None, "/Rotate 90")
}

/// What a page draws beyond its edge, where nobody sees it, is not seen beside
/// it on larger paper, and is what a bleed shows.
#[test]
fn what_a_page_draws_beyond_its_edge_is_its_bleed_and_no_margin() {
    let input = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 80] /Contents 4 0 R >>".to_vec(),
        raw_stream("", b"0 0 1 rg -50 -50 200 200 re f"),
    ]);
    let blue_from = |label: &str, change: &dyn Fn(&mut DocumentEditor)| {
        let mut editor = open(&input).editor();
        change(&mut editor);
        let page = saved(label, &input, &editor).page(0).expect("a page");
        let picture = page.render(&RenderOptions::default());
        assert_eq!((picture.width, picture.height), (120, 100), "{label}");
        let blue = |x: u32, y: u32| pixel(&picture, x, y) == (0, 0, 255);
        let blue =
            (0..100).flat_map(|y| (0..120).filter(move |x| blue(*x, y)).map(move |x| (x, y)));
        let blue: Vec<(u32, u32)> = blue.collect();
        let last = blue.last().copied().expect("something blue");
        (blue.len(), blue[0], last)
    };
    let inside = (100 * 80, (10, 10), (109, 89));
    for (label, change) in [
        (
            "margins",
            (|editor| {
                add_margins(editor, &[0], Insets::all(10.0)).expect("a page");
            }) as fn(&mut DocumentEditor),
        ),
        ("on larger paper", |editor| {
            let how = Resize {
                scale: Scale::Times(1.0),
                ..Resize::to(PaperSize {
                    width: 120.0,
                    height: 100.0,
                })
            };
            resize(editor, &[0], &how).expect("a page");
        }),
    ] {
        assert_eq!(blue_from(label, &change), inside, "{label}");
    }
    let bled = blue_from("a bleed", &|editor| {
        add_bleed(editor, &[0], Insets::all(10.0), Bleed::Drawn).expect("a page");
    });
    assert_eq!(bled, (120 * 100, (0, 0), (119, 99)));
}

#[test]
fn what_cannot_be_done_changes_nothing() {
    let input = open(&document(ASTRAY, None, ""));
    let mut editor = input.editor();
    let missing = normalise_origins(&mut editor, &[0, 2]);
    assert!(matches!(
        missing,
        Err(GeometryError::NoPage { page: 2, count: 2 })
    ));
    let missing = flatten_inherited(&mut editor, &[7, 1]);
    assert!(matches!(
        missing,
        Err(GeometryError::NoPage { page: 7, count: 2 })
    ));
    let boundary = PageBoundary::CropBox;
    let inside = |by: f64| BoxExtent::Inside {
        boundary: PageBoundary::MediaBox,
        by: Insets::all(by),
    };
    // Half as wide as the second page is.
    let none = set_boxes(&mut editor, &[0, 1], boundary, inside(50.0));
    assert!(matches!(none, Err(GeometryError::NoRoom { page: 1 })));
    for extent in [
        inside(f64::NAN),
        BoxExtent::At([0.0, 0.0, f64::INFINITY, 9.0]),
    ] {
        let error = set_boxes(&mut editor, &[0], boundary, extent).expect_err("no number");
        assert!(matches!(error, GeometryError::Setting(_)));
        assert_eq!(error.to_string(), "no page can be changed by this extent");
    }
    let refused = |result: Changed, which: &str| {
        let refused = matches!(result, Err(GeometryError::Setting(setting)) if setting == which);
        assert!(refused, "{which}: {result:?}");
    };
    for times in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        refused(scale(&mut editor, &[0], times), "scale");
        refused(resize(&mut editor, &[0], &Resize::zoom(times)), "scale");
        let paper = PaperSize {
            width: 100.0,
            height: times,
        };
        refused(resize(&mut editor, &[0], &Resize::to(paper)), "paper");
    }
    let how = Resize {
        at: [0.5, 1.5],
        ..Resize::zoom(2.0)
    };
    refused(resize(&mut editor, &[0], &how), "place");
    let margins = add_margins(&mut editor, &[0], Insets::all(f64::NAN));
    refused(margins, "margin");
    let within = add_bleed(&mut editor, &[0], Insets::all(-1.0), Bleed::Drawn);
    refused(within, "bleed");
    // As much off as the second page has.
    let none = add_margins(&mut editor, &[0, 1], Insets::all(-50.0));
    assert!(matches!(none, Err(GeometryError::NoRoom { page: 1 })));
    // What is as large as it is to be is left alone.
    let same = Resize::to(PaperSize {
        width: 160.0,
        height: 200.0,
    });
    assert_eq!(resize(&mut editor, &[0], &same).expect("a page"), []);
    assert_eq!(scale(&mut editor, &[0, 1], 1.0).expect("pages"), []);
    let none = add_margins(&mut editor, &[0, 1], Insets::default());
    assert_eq!(none.expect("pages"), []);
    assert!(!editor.is_dirty());
    // So is what is on paper whose sides no file states to their last digit.
    let mut resized = input.editor();
    let a4 = Resize::to(PaperSize::A4);
    assert_eq!(resize(&mut resized, &[0, 1], &a4).expect("pages"), [0, 1]);
    let resized = saved("on A4", input.cos().bytes(), &resized);
    let mut resized = resized.editor();
    assert_eq!(resize(&mut resized, &[0, 1], &a4).expect("pages"), []);
    assert!(!resized.is_dirty());
    // No page is none to change.
    assert_eq!(normalise_origins(&mut editor, &[]).expect("nothing"), []);
    assert!(!editor.is_dirty());
}
