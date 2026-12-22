//! Pages whose annotations came with no appearance: the file, what the editor
//! adds to it, and reading the page that makes. The tests of the looks
//! `docs/design/annotation-looks.md` states share it, and so do their goldens,
//! so a golden is over the same road the tests measure.
//!
//! # Why the allow
//!
//! Each test binary that takes this module compiles its own copy and uses a
//! different subset of it.

#![allow(
    dead_code,
    reason = "shared by several test binaries; each uses a different subset"
)]

use tinker_pdf::{Bitmap, Document, RenderOptions};
use tinker_pdf_cos::{Dict, DocumentEditor, ObjRef, WriteMode, WriteOptions};

use crate::render_support::curvy_font;
use crate::written_support;

/// The first object of a [`page_file`] that is the caller's.
pub const FIRST_OBJECT: u32 = 7;

/// A file of `bodies` as objects 1 onwards, object 1 its catalog, with a
/// cross-reference table.
pub fn pdf_file(bodies: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", bodies.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let size = bodies.len() + 1;
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    out
}

/// A stream object of `data` under the entries `dict`.
pub fn stream_object(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// `curvy_font` as a simple TrueType font, its descriptor and its program,
/// objects 4, 5 and 6: the face the form's `/DR` names `/Cv`, so text that an
/// appearance sets in it is drawn from an embedded program in every build.
pub fn curvy_objects() -> Vec<Vec<u8>> {
    let program = curvy_font();
    let widths: Vec<&str> = (32..=126)
        .map(|code| if code == 32 { "320" } else { "640" })
        .collect();
    let font = format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /Curvy /Encoding /WinAnsiEncoding \
         /FirstChar 32 /LastChar 126 /Widths [{}] /FontDescriptor 5 0 R >>",
        widths.join(" ")
    );
    let descriptor = "<< /Type /FontDescriptor /FontName /Curvy /Flags 32 \
                      /FontBBox [-500 -300 1500 1000] /ItalicAngle 0 /Ascent 750 \
                      /Descent -250 /CapHeight 700 /StemV 80 /FontFile2 6 0 R >>";
    let mut file = format!("<< /Length {0} /Length1 {0} >>\nstream\n", program.len()).into_bytes();
    file.extend_from_slice(&program);
    file.extend_from_slice(b"\nendstream");
    vec![font.into_bytes(), descriptor.as_bytes().to_vec(), file]
}

/// A one-page file `size` points in size: the catalog, whose form's `/DR`
/// holds the test's face and which has `form` besides, the page, the face's
/// three objects, and `objects` from [`FIRST_OBJECT`] on, on no page's
/// `/Annots`.
pub fn page_file(size: (f64, f64), form: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    form_file(size, "", form, objects)
}

/// [`page_file`] whose form's `/DR` holds `fonts` beside the test's face.
pub fn form_file(size: (f64, f64), fonts: &str, form: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let mut bodies: Vec<Vec<u8>> = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R \
             /AcroForm << /Fields [] /DR << /Font << /Cv 4 0 R {fonts} >> >> {form} >> >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << >> >>",
            size.0, size.1
        )
        .into_bytes(),
    ];
    bodies.extend(curvy_objects());
    bodies.extend(objects.iter().cloned());
    pdf_file(&bodies)
}

/// `file` with `edit` made to it through the facade's editor: saved, held as a save of
/// its input is (`written_support::rewritten`), and opened again.
pub fn edited(label: &str, file: Vec<u8>, edit: impl FnOnce(&mut DocumentEditor)) -> Document {
    let document = Document::open(file).expect("the fixture opens");
    let mut editor = document.editor();
    edit(&mut editor);
    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    });
    written_support::rewritten(label, document.cos().bytes(), &saved);
    Document::open(saved).expect("the saved file opens")
}

/// The dictionary that is object `num` of the file `editor` edits, which must
/// have no `/AP`: the fixture would then be testing nothing.
pub fn unlooked(editor: &DocumentEditor, num: u32) -> Dict {
    let dict = editor
        .get(ObjRef { num, gen: 0 })
        .and_then(|object| object.as_dict().cloned())
        .expect("the annotation is a dictionary");
    assert!(
        !dict.contains_key(editor.intern(b"AP")),
        "the fixture carries no /AP"
    );
    dict
}

/// A page of `annotations`, each its dictionary's text, added by the editor in
/// their order, which draws those it has a look for. `objects` are objects
/// [`FIRST_OBJECT`] on, for the annotations to refer to.
pub fn annotated(
    label: &str,
    size: (f64, f64),
    objects: &[Vec<u8>],
    annotations: &[String],
) -> Document {
    let mut all = objects.to_vec();
    all.extend(annotations.iter().map(|a| a.clone().into_bytes()));
    let first = FIRST_OBJECT + objects.len() as u32;
    let document = edited(label, page_file(size, "", &all), |editor| {
        for num in (first..).take(annotations.len()) {
            let dict = unlooked(editor, num);
            editor
                .add_annotation(0, dict)
                .expect("the annotation is added");
        }
    });
    let added = document.page(0).expect("the page").annotations().len();
    assert_eq!(added, annotations.len(), "every annotation is on the page");
    document
}

/// The dictionary of `document`'s one page, found through the tree: a rewrite
/// may renumber.
fn page_dict(document: &Document) -> Dict {
    let cos = document.cos();
    tinker_pdf_cos::pages::collect(cos)
        .first()
        .and_then(|p| cos.get(p.reference).ok())
        .and_then(|o| o.as_dict().cloned())
        .expect("the page dictionary")
}

/// The appearance a page's one annotation was given.
pub struct Look {
    /// Its `/BBox`.
    pub bbox: [f64; 4],
    /// Its content, decoded.
    pub content: String,
    /// The page it is on, at [`Look::SCALE`] pixels a point.
    pub bitmap: Bitmap,
}

impl Look {
    /// How many pixels a point is.
    pub const SCALE: f64 = 4.0;

    /// The look of the last annotation of `document`'s one page.
    pub fn of(document: &Document) -> Self {
        let cos = document.cos();
        let annotation = cos
            .resolve_key(&page_dict(document), cos.intern(b"Annots"))
            .as_array()
            .and_then(|annots| annots.last())
            .and_then(|r| cos.resolve(r).as_dict().cloned())
            .expect("the page's annotation");
        let form = annotation
            .get_dict(cos.intern(b"AP"))
            .and_then(|ap| ap.get_ref(cos.intern(b"N")))
            .expect("it was given an appearance");
        Self::of_form(document, form)
    }

    /// The look of the one form stamped on `document`'s one page: a pop-up's
    /// window, or the overlay a redaction leaves.
    pub fn stamped(document: &Document) -> Self {
        let cos = document.cos();
        let form = page_dict(document)
            .get_dict(cos.intern(b"Resources"))
            .and_then(|r| r.get_dict(cos.intern(b"XObject")))
            .and_then(|x| x.get_ref(cos.intern(b"Stamp0")))
            .expect("the page has a form stamped on it");
        Self::of_form(document, form)
    }

    /// The form `form` of `document`, on its one page.
    fn of_form(document: &Document, form: ObjRef) -> Self {
        let cos = document.cos();
        let dict = cos
            .get(form)
            .ok()
            .and_then(|o| o.as_dict().cloned())
            .expect("the appearance is a form");
        let numbers: Vec<f64> = cos
            .resolve_key(&dict, cos.intern(b"BBox"))
            .as_array()
            .map(|items| items.iter().filter_map(|v| v.as_number()).collect())
            .unwrap_or_default();
        Self {
            bbox: numbers.try_into().expect("a /BBox of four numbers"),
            content: String::from_utf8(cos.stream_decoded(form).expect("its content"))
                .expect("an appearance's operators are ASCII"),
            bitmap: document
                .page(0)
                .expect("the page")
                .render(&RenderOptions::at_dpi(72.0 * Self::SCALE)),
        }
    }

    /// One annotation, its dictionary's text given, alone on a page `size`
    /// points in size.
    pub fn alone(size: (f64, f64), objects: &[Vec<u8>], annotation: &str) -> Self {
        Self::of(&annotated(
            annotation,
            size,
            objects,
            &[annotation.to_owned()],
        ))
    }

    /// The colour at a point of default user space: the pixel that covers it.
    pub fn at(&self, x: f64, y: f64) -> [u8; 3] {
        let column = (x * Self::SCALE).floor() as usize;
        let row = f64::from(self.bitmap.height) - (y * Self::SCALE).floor() - 1.0;
        let at = row as usize * self.bitmap.stride + column * self.bitmap.components();
        let pixel = self.bitmap.data.get(at..at + 3).expect("on the page");
        [pixel[0], pixel[1], pixel[2]]
    }

    /// Every pixel of a box of default user space, `[x0, y0, x1, y1]`: its
    /// centre and its colour.
    pub fn pixels(&self, within: [f64; 4]) -> Vec<((f64, f64), [u8; 3])> {
        let [x0, y0, x1, y1] = within;
        let mut out = Vec::new();
        for row in 0..self.bitmap.height {
            let y = (f64::from(self.bitmap.height - row) - 0.5) / Self::SCALE;
            for column in 0..self.bitmap.width {
                let x = (f64::from(column) + 0.5) / Self::SCALE;
                if (x0..x1).contains(&x) && (y0..y1).contains(&y) {
                    out.push(((x, y), self.at(x, y)));
                }
            }
        }
        out
    }

    /// The box of default user space the pixels of `within` that are not
    /// `ground` cover, or `None` when there are none.
    pub fn drawn_in(&self, within: [f64; 4], ground: [u8; 3]) -> Option<[f64; 4]> {
        let half = 0.5 / Self::SCALE;
        self.pixels(within)
            .into_iter()
            .filter(|(_, colour)| *colour != ground)
            .map(|((x, y), _)| [x - half, y - half, x + half, y + half])
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
    }
}

/// Blank paper.
pub const WHITE: [u8; 3] = [255; 3];

/// The bytes a colour of components 0 to 1 is drawn as.
pub fn bytes(colour: [f64; 3]) -> [u8; 3] {
    colour.map(|v| (v * 255.0).round() as u8)
}

/// Whether two colours are within `tolerance` levels in every component.
pub fn near(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= tolerance)
}

/// Whether `colour` is `ink` over `ground` at some coverage: every
/// antialiased edge between the two is.
pub fn between(colour: [u8; 3], ground: [u8; 3], ink: [u8; 3]) -> bool {
    let coverage = (0..3)
        .max_by_key(|&i| ink[i].abs_diff(ground[i]))
        .map_or(0.0, |i| {
            (f64::from(colour[i]) - f64::from(ground[i]))
                / (f64::from(ink[i]) - f64::from(ground[i]))
        });
    (-0.01..=1.01).contains(&coverage)
        && (0..3).all(|i| {
            let want = f64::from(ground[i]) + coverage * (f64::from(ink[i]) - f64::from(ground[i]));
            (f64::from(colour[i]) - want).abs() <= 2.0
        })
}
