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
    annotated_in(label, size, "", objects, annotations)
}

/// [`annotated`] in a document whose form has `form` besides the test's face.
pub fn annotated_in(
    label: &str,
    size: (f64, f64),
    form: &str,
    objects: &[Vec<u8>],
    annotations: &[String],
) -> Document {
    let mut all = objects.to_vec();
    all.extend(annotations.iter().map(|a| a.clone().into_bytes()));
    let first = FIRST_OBJECT + objects.len() as u32;
    let document = edited(label, page_file(size, form, &all), |editor| {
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

    /// Reads every pixel of the page that no edge goes through or near against
    /// `shown`, which has a point's colour, or `None` where a test does not say what
    /// is there. How many were paper, and how many were not.
    pub fn shows(&self, shown: impl Fn(Point) -> Option<[f64; 3]>, what: &str) -> [usize; 2] {
        let pixels = self.pixels([0.0, 0.0, f64::INFINITY, f64::INFINITY]);
        let wanted: Vec<_> = pixels.iter().map(|(at, _)| shown(*at)).collect();
        let across = self.bitmap.width as usize;
        let mut read = [0usize; 2];
        for (index, &(at, got)) in pixels.iter().enumerate() {
            // An edge is somewhere between two pixels that are not to be the same.
            let is_clear = [across + 1, across, across - 1, 1].iter().all(|by| {
                let beside = [index.checked_sub(*by), index.checked_add(*by)];
                let mut beside = beside.iter().flatten().filter_map(|at| wanted.get(*at));
                beside.all(|want| *want == wanted[index])
            });
            let Some(want) = wanted[index].filter(|_| is_clear) else {
                continue;
            };
            // A corner can end between them, and not between many more points.
            let is_clear = || {
                let far = |step: i32| 0.02 * f64::from(step);
                (-10..=10)
                    .flat_map(|x| (-10..=10).map(move |y| (far(x), far(y))))
                    .all(|(x, y)| shown((at.0 + x, at.1 + y)) == Some(want))
            };
            assert!(
                near(got, bytes(want), 1) || !is_clear(),
                "{what}: {at:?} is {got:?}, and it is {want:?}"
            );
            read[usize::from(want != [1.0; 3])] += 1;
        }
        read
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

/// A point of default user space.
pub type Point = (f64, f64);

/// How far each character of `/Cv` moves the pen, in ems, and its `A`: a wedge that
/// stands on the baseline and is solid towards its lower left.
pub const ADVANCE: f64 = 0.64;
pub const WEDGE: (f64, f64) = (0.56, 0.70);

/// Whether a point, in ems from the pen, is in the wedge: under the curve from its
/// foot's right end to its top, a quadratic by way of its upper right.
pub fn in_wedge((x, y): Point) -> bool {
    let (x, y) = (x / WEDGE.0, y / WEDGE.1);
    x >= 0.0 && y >= 0.0 && x <= 1.0 && y <= 1.0 && (1.0 - x).sqrt() + (1.0 - y).sqrt() >= 1.0
}

/// A stroke from a point as far as a length along a unit vector, cut square at its
/// ends.
pub struct Stroke {
    from: Point,
    along: Point,
    length: f64,
}

impl Stroke {
    pub fn between(a: Point, b: Point) -> Self {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        Self {
            from: a,
            along: (dx / length, dy / length),
            length,
        }
    }

    /// How far along the stroke's middle a point is, and how far to the right of it.
    pub fn place(&self, at: Point) -> (f64, f64) {
        let (x, y) = (at.0 - self.from.0, at.1 - self.from.1);
        (
            x * self.along.0 + y * self.along.1,
            x * self.along.1 - y * self.along.0,
        )
    }

    /// Whether a point is in the stroke, `half` of whose width is given.
    pub fn has(&self, at: Point, half: f64) -> bool {
        let (far, off) = self.place(at);
        off.abs() <= half && (0.0..=self.length).contains(&far)
    }
}

/// Whether a point is in the stroke along `points`, `half` of whose width is given:
/// square at its ends, and mitred where it turns.
pub fn along(points: &[Point], at: Point, half: f64) -> bool {
    let strokes: Vec<Stroke> = points
        .windows(2)
        .map(|ends| Stroke::between(ends[0], ends[1]))
        .collect();
    let turns = |pair: &[Stroke]| {
        let ((past, off), (before, across)) = (pair[0].place(at), pair[1].place(at));
        past >= pair[0].length && before <= 0.0 && off.abs() <= half && across.abs() <= half
    };
    strokes.iter().any(|stroke| stroke.has(at, half)) || strokes.windows(2).any(turns)
}

/// How far a point is outside the convex shape with these corners: past the side it is
/// the most past, and so less than nothing within it.
pub fn outside(corners: &[Point], at: Point) -> f64 {
    let next = corners.iter().cycle().skip(1);
    let sides = corners.iter().zip(next);
    let turn: f64 = sides.clone().map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    sides
        .map(|(a, b)| Stroke::between(*a, *b).place(at).1 * turn.signum())
        .fold(f64::NEG_INFINITY, f64::max)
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
