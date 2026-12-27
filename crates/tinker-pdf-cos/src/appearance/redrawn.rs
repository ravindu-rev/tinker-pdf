//! When an appearance has to be drawn again: what of an annotation's dictionary its
//! look is drawn from, as one value to compare, and whether the appearance it has is
//! this engine's own drawing of it.

use tinker_pdf_crypto::sha2::Sha256;

use crate::limits::MAX_ARRAY_LEN;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::caption::is_dimension;
use super::entries::rect_of;
use super::paint::Point;
use super::placed::{box_and_matrix, corners};
use super::turned::{turned, Turned};
use super::{appearance_of, image_stamp, stamp, subtype_of, Appearance};

/// What an annotation's dictionary asks its look to be: a digest of the entries that is
/// drawn from. Two annotations with the same are drawn alike, wherever on the page each
/// of them is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    digest: [u8; 32],
    /// Whether all of the entries are in it, and not only as much as is read of one
    /// dictionary.
    whole: bool,
}

impl PartialEq for Asked {
    /// One that is not whole is like no other, itself included: what it has too much of
    /// may have changed.
    fn eq(&self, other: &Asked) -> bool {
        self.whole && other.whole && self.digest == other.digest
    }
}

impl Asked {
    /// What gives `digest` as [`Asked::digest`].
    pub(crate) fn of_digest(digest: Option<[u8; 32]>) -> Self {
        Asked {
            digest: digest.unwrap_or_default(),
            whole: digest.is_some(),
        }
    }

    /// What two that are the same have in common; `None` for one that is not whole.
    pub(crate) fn digest(&self) -> Option<[u8; 32]> {
        self.whole.then_some(self.digest)
    }
}

/// The entries that say where an annotation is, each a point after another. They are
/// taken from the lower left of its `/Rect`, so that one that is moved whole asks for
/// what it did.
const PLACES: [&[u8]; 6] = [b"L", b"Vertices", b"Path", b"InkList", b"QuadPoints", b"CL"];

/// The entries every look is drawn from: how large `/Rect` is, the colour, and how
/// opaque what is stroked and what is filled are.
const EVERY: [&[u8]; 4] = [b"Rect", b"C", b"CA", b"ca"];

/// The other entries an annotation of `subtype` is drawn from: those of its own table
/// (12.5.6) and of 12.5.4 that say what it looks like.
fn entries_of(subtype: &[u8]) -> &'static [&'static [u8]] {
    match subtype {
        // One multiplies by itself where the annotation names no blend mode.
        b"Highlight" => &[b"QuadPoints", b"BM"],
        b"Underline" | b"StrikeOut" | b"Squiggly" => &[b"QuadPoints"],
        b"Square" | b"Circle" => &[b"BS", b"Border", b"BE", b"RD", b"IC"],
        b"Text" | b"FileAttachment" | b"Sound" => &[b"Name"],
        b"Stamp" => &[b"Name", b"IT"],
        b"Line" => &[
            b"L", b"BS", b"Border", b"LE", b"IC", b"LL", b"LLE", b"LLO", b"Cap", b"CP", b"CO",
        ],
        b"Polygon" => &[b"Vertices", b"Path", b"BS", b"Border", b"BE", b"IC", b"IT"],
        b"PolyLine" => &[b"Vertices", b"Path", b"BS", b"Border", b"LE", b"IC", b"IT"],
        b"Ink" => &[b"InkList", b"Path", b"BS", b"Border"],
        b"Caret" => &[b"RD", b"Sy"],
        // Its rich text is what one shows that has any, whoever set it.
        b"FreeText" => &[
            b"DA",
            b"Contents",
            b"RC",
            b"DS",
            b"Q",
            b"CL",
            b"LE",
            b"IC",
            b"IT",
            b"BS",
            b"Border",
            b"BE",
            b"RD",
            b"Lang",
        ],
        b"Watermark" => &[b"Contents", b"DA", b"Lang"],
        b"Redact" => &[
            b"QuadPoints",
            b"IC",
            b"RO",
            b"OverlayText",
            b"Repeat",
            b"DA",
            b"Q",
            b"Lang",
        ],
        b"Movie" => &[b"Movie", b"BS", b"Border"],
        b"Screen" => &[b"MK", b"BS", b"Border"],
        b"3D" => &[b"3DD", b"3DV", b"3DB", b"BS", b"Border"],
        b"RichMedia" => &[b"RichMediaSettings", b"RichMediaContent", b"BS", b"Border"],
        b"PrinterMark" => &[b"MN"],
        _ => &[],
    }
}

/// The entries of a stream that a look which shows it is drawn from: how large it is,
/// and the views of an artwork (13.6.3.2). What it holds is no part of the look, which
/// refers to it; but for a text, which it shows ([`Digest::entry`]).
const OF_A_STREAM: [&[u8]; 7] = [
    b"Subtype", b"BBox", b"Matrix", b"Width", b"Height", b"VA", b"DV",
];

/// What a line's caption is set from (12.5.6.7), and that of a dimension, which one
/// without a caption does not show.
const CAPTION: [&[u8]; 5] = [b"Contents", b"RC", b"DS", b"DA", b"Lang"];

/// Whether an annotation has an appearance its dictionary says how to draw, so that one
/// it has can be out of date: not a widget, whose field's value it shows, nor what no
/// table says the look of.
pub(crate) fn is_described(doc: &dyn Resolve, annotation: &Dict) -> bool {
    matches!(
        subtype_of(doc, annotation).as_deref(),
        Some(
            b"Text"
                | b"FreeText"
                | b"Line"
                | b"Square"
                | b"Circle"
                | b"Polygon"
                | b"PolyLine"
                | b"Highlight"
                | b"Underline"
                | b"Squiggly"
                | b"StrikeOut"
                | b"Caret"
                | b"Stamp"
                | b"Ink"
                | b"FileAttachment"
                | b"Sound"
                | b"Movie"
                | b"Screen"
                | b"PrinterMark"
                | b"Watermark"
                | b"Redact"
                | b"3D"
                | b"Projection"
                | b"RichMedia"
        )
    )
}

/// What `annotation`'s dictionary asks its look to be, as it is before it is `turned`.
///
/// `own` for one this engine draws. Of an appearance somebody else drew only what it has
/// to show counts: an icon is as good at another size, which 12.5.5 scales it to, and a
/// stamp, a poster, a watermark and a printer's mark are pictures no entry describes,
/// which stand for as long as a stamp is of the same `/Name`.
pub(crate) fn asked(
    doc: &dyn Resolve,
    annotation: &Dict,
    turned: Option<&Turned>,
    own: bool,
) -> Asked {
    let upright = turned.map(|turned| turned.upright(doc, annotation));
    let annotation = upright.as_ref().unwrap_or(annotation);
    let subtype = subtype_of(doc, annotation);
    let subtype = subtype.as_deref().unwrap_or_default();
    let entries = entries_of(subtype);
    let captioned = match subtype {
        b"Line" => {
            let asks = doc.resolve_key(annotation, doc.intern(b"Cap"));
            asks.as_bool().unwrap_or(false)
        }
        _ => is_dimension(doc, annotation),
    };
    let (every, entries): (&[&[u8]], &[&[u8]]) = match subtype {
        b"Text" | b"FileAttachment" | b"Sound" if !own => (&EVERY[1..], entries),
        b"Stamp" if !own => (&[], entries),
        b"Movie" | b"Screen" | b"3D" | b"RichMedia" | b"PrinterMark" | b"Watermark"
        | b"Projection"
            if !own =>
        {
            (&[], &[])
        }
        _ => (&EVERY, entries),
    };
    let caption: &[&[u8]] = if captioned { &CAPTION } else { &[] };

    let origin = rect_of(doc, annotation).map_or((0.0, 0.0), |rect| (rect.x0, rect.y0));
    let mut digest = Digest {
        doc,
        hash: Sha256::new(),
        origin,
        left: MOST,
    };
    digest.bytes(b'/', subtype);
    for key in every.iter().chain(entries).chain(caption) {
        digest.bytes(b'/', key);
        digest.entry(annotation, subtype, key);
    }
    Asked {
        digest: digest.hash.finish(),
        whole: digest.left > 0,
    }
}

/// Whether an annotation of `subtype` whose intent is `intent` looks as one without
/// does: a text box, but for a callout's and what a typewriter typed (Table 174), a
/// polygon and a polyline but for a dimension (Table 178), and of stamps the one that
/// says it is no picture (ISO 32000-2 Table 184).
fn looks_plain(subtype: &[u8], intent: &[u8]) -> bool {
    match subtype {
        b"Stamp" => intent == b"Stamp",
        b"Polygon" => intent != b"PolygonDimension",
        b"PolyLine" => intent != b"PolyLineDimension",
        _ => !matches!(
            intent,
            b"FreeTextCallout" | b"FreeTextTypeWriter" | b"FreeTextTypewriter"
        ),
    }
}

/// How deep a value is read, which is past anything a table of 12.5 has.
const DEEPEST: u32 = 8;

/// How many values of one dictionary are read, however often it refers to them.
const MOST: usize = MAX_ARRAY_LEN;

/// The digest of [`Asked`] while it is taken: every value under a byte that says what it
/// is and, where it has a length, that.
struct Digest<'d> {
    doc: &'d dyn Resolve,
    hash: Sha256,
    /// What [`PLACES`] are taken from.
    origin: Point,
    /// How many more values are read.
    left: usize,
}

impl Digest<'_> {
    fn bytes(&mut self, kind: u8, bytes: &[u8]) {
        self.hash.update(&[kind]);
        self.hash.update(&(bytes.len() as u64).to_be_bytes());
        self.hash.update(bytes);
    }

    /// A number to a millionth, which is closer than anything is drawn.
    fn number(&mut self, value: f64) {
        // A zero has no sign.
        let value = (value * 1e6).round() / 1e6 + 0.0;
        self.bytes(b'n', &value.to_bits().to_be_bytes());
    }

    /// What `annotation`, which is of `subtype`, says under `key`.
    fn entry(&mut self, annotation: &Dict, subtype: &[u8], key: &[u8]) {
        let name = self.doc.intern(key);
        if key == b"Rect" {
            if let Some(rect) = rect_of(self.doc, annotation) {
                self.number(rect.width());
                self.number(rect.height());
            }
            return;
        }
        if key == b"IT" {
            let intent = self.doc.resolve_key(annotation, name);
            let intent = intent.as_name().and_then(|name| self.doc.name_bytes(name));
            if intent.is_some_and(|intent| looks_plain(subtype, &intent)) {
                return self.bytes(b'0', &[]);
            }
        }
        let value = annotation.get(name).unwrap_or(&Object::Null);
        // A rich text may be a stream (7.9.3), whose text is what is shown.
        if let Some(stream) = self.doc.stream_named(value).filter(|_| key == b"RC") {
            let text = self.doc.stream_decoded(stream).unwrap_or_default();
            return self.bytes(b's', &text);
        }
        self.value(value, PLACES.contains(&key), 0);
    }

    /// `value`, with what it refers to in its place: a stream by its number and by
    /// [`OF_A_STREAM`]. The numbers of an array in a value that is `placed` are an x and
    /// a y in turn.
    fn value(&mut self, value: &Object, placed: bool, depth: u32) {
        if let Some(stream) = self.doc.stream_named(value) {
            return self.stream(stream, depth);
        }
        if depth > DEEPEST {
            return self.bytes(b'-', &[]);
        }
        let value = self.doc.resolve(value);
        match &*value {
            Object::Bool(value) => self.bytes(b'b', &[u8::from(*value)]),
            Object::String(string) => self.bytes(b's', &string.bytes),
            Object::Name(name) => self.name(*name),
            Object::Array(items) => {
                self.bytes(b'[', &(items.len() as u64).to_be_bytes());
                let (x, y) = if placed { self.origin } else { (0.0, 0.0) };
                for (index, item) in items.iter().enumerate() {
                    if self.left == 0 {
                        return;
                    }
                    self.left -= 1;
                    let from = if index % 2 == 0 { x } else { y };
                    match number_in(self.doc, item) {
                        Some(number) => self.number(number - from),
                        None => self.value(item, placed, depth + 1),
                    }
                }
            }
            Object::Dict(dict) => {
                self.bytes(b'<', &(dict.len() as u64).to_be_bytes());
                let mut entries: Vec<_> = dict
                    .iter()
                    .map(|(name, value)| (self.doc.name_bytes(*name), name, value))
                    .collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                for (_, name, value) in entries {
                    if self.left == 0 {
                        return;
                    }
                    self.left -= 1;
                    self.name(*name);
                    self.value(value, false, depth + 1);
                }
            }
            other => match other.as_number() {
                Some(number) => self.number(number),
                None => self.bytes(b'0', &[]),
            },
        }
    }

    fn stream(&mut self, stream: ObjRef, depth: u32) {
        self.bytes(b'R', &stream.num.to_be_bytes());
        let Ok(object) = self.doc.get(stream) else {
            return;
        };
        let Some(dict) = object.as_dict().filter(|_| depth <= DEEPEST) else {
            return;
        };
        for key in OF_A_STREAM {
            let Some(value) = dict.get(self.doc.intern(key)) else {
                continue;
            };
            if self.left == 0 {
                return;
            }
            self.left -= 1;
            self.bytes(b'/', key);
            self.value(value, false, depth + 1);
        }
    }

    fn name(&mut self, name: Name) {
        let bytes = self.doc.name_bytes(name);
        self.bytes(b'/', bytes.as_deref().unwrap_or_default());
    }
}

/// `object` as a number, or the number it refers to.
fn number_in(doc: &dyn Resolve, object: &Object) -> Option<f64> {
    match object {
        Object::Ref(_) => doc.resolve(object).as_number(),
        object => object.as_number(),
    }
}

/// `annotation` moved by `by`, its `/Rect` and everything of it that says where it is,
/// or `None` for one that says so in more than [`MOST`] numbers.
fn moved(doc: &dyn Resolve, annotation: &Dict, by: Point) -> Option<Dict> {
    fn shifted(
        doc: &dyn Resolve,
        value: &Object,
        by: Point,
        depth: u32,
        left: &mut usize,
    ) -> Option<Object> {
        let value = doc.resolve(value);
        let Some(items) = value.as_array() else {
            return Some(Object::clone(&value));
        };
        *left = left.checked_sub(items.len()).filter(|_| depth <= DEEPEST)?;
        let items = items.iter().enumerate().map(|(index, item)| {
            let step = if index % 2 == 0 { by.0 } else { by.1 };
            match number_in(doc, item) {
                Some(number) => Some(Object::Real(number + step)),
                None => shifted(doc, item, by, depth + 1, left),
            }
        });
        items.collect::<Option<_>>().map(Object::Array)
    }
    let mut left = MOST;
    let mut moved = annotation.clone();
    if let Some(rect) = rect_of(doc, annotation) {
        let rect = Rect {
            x0: rect.x0 + by.0,
            y0: rect.y0 + by.1,
            x1: rect.x1 + by.0,
            y1: rect.y1 + by.1,
        };
        moved.insert(doc.intern(b"Rect"), corners(rect));
    }
    for key in PLACES {
        let name = doc.intern(key);
        if let Some(value) = annotation.get(name) {
            moved.insert(name, shifted(doc, value, by, 0, &mut left)?);
        }
    }
    Some(moved)
}

/// What this engine draws for `annotation`, whose normal appearance is `form` where it
/// has one: as [`appearance_of`], but for a stamp that is a picture, which has the
/// picture there and nowhere else.
pub(crate) fn look_of(
    doc: &dyn Resolve,
    annotation: &Dict,
    form: Option<ObjRef>,
) -> Option<Appearance> {
    if let Some(image) = form.and_then(|form| stamp::image_in(doc, annotation, form)) {
        return image_stamp(doc, annotation, image).map(|normal| Appearance {
            normal,
            rollover: None,
        });
    }
    appearance_of(doc, annotation)
}

/// Whether `form`, the normal appearance of `annotation`, is what this engine draws for
/// it, in this editor or in the one that wrote the file: its content is the same, byte
/// for byte, wherever the annotation has been moved to since.
pub(crate) fn is_own(doc: &dyn Resolve, annotation: &Dict, form: ObjRef) -> bool {
    let upright = match turned(doc, annotation) {
        Some(turned) => turned.upright(doc, annotation),
        None => annotation.clone(),
    };
    let (Some(bbox), _) = box_and_matrix(doc, form) else {
        return false;
    };
    let Some(rect) = rect_of(doc, &upright) else {
        return false;
    };
    // The box of a form is written to a millionth of a unit, and a `/Rect` as it was
    // given.
    let by = (bbox.x0 - rect.x0, bbox.y0 - rect.y0);
    let there = if by.0.abs().max(by.1.abs()) < 1e-5 {
        Some(upright)
    } else {
        moved(doc, &upright, by)
    };
    let Some(look) = there.and_then(|there| look_of(doc, &there, Some(form))) else {
        return false;
    };
    doc.stream_decoded(form)
        .is_ok_and(|content| content == look.normal.form.data)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::placed::tests::form;
    use super::super::rich::tests::OneLine;
    use super::super::tests::{form_doc, parsed};
    use super::*;
    use crate::doc::CosDocument;
    use crate::edit::DocumentEditor;

    /// A document whose form has Helvetica and Times, and whose objects 6 to 8 are an
    /// image, a form and a 3D artwork with two views.
    fn doc() -> CosDocument {
        form_doc(
            "/Helv 4 0 R /Times 5 0 R",
            &[
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
                "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>",
                "<< /Type /XObject /Subtype /Image /Width 200 /Height 100 /ColorSpace /DeviceGray \
                 /BitsPerComponent 1 /Length 1 >>\nstream\n0\nendstream",
                &form("/BBox [0 0 40 20]", "0 0 40 20 re f"),
                "<< /Subtype /U3D /VA [<< /BG << /C [1 0 0] >> >> << /BG << /C [0 1 0] >> >>] \
                 /Length 1 >>\nstream\n0\nendstream",
            ],
        )
    }

    /// Everything a look is made of, so that two that are the same compare the same.
    fn drawn(doc: &dyn Resolve, annotation: &Dict) -> String {
        match look_of(doc, annotation, None) {
            Some(Appearance { normal, rollover }) => format!("{normal:?} {rollover:?}"),
            None => "nothing".to_owned(),
        }
    }

    /// Annotations of every described subtype, in which between them each entry of its
    /// table shows, or would.
    const SHOWING: [(&str, &str); 32] = [
        ("Text", "/Name /Help"),
        ("FileAttachment", "/Name /Tag"),
        ("Sound", "/Name /Speaker"),
        ("Stamp", "/Name /Final"),
        ("Highlight", "/QuadPoints [30 80 90 80 30 60 90 60]"),
        ("Underline", "/QuadPoints [30 80 90 80 30 60 90 60]"),
        ("StrikeOut", "/QuadPoints [30 80 90 80 30 60 90 60]"),
        ("Squiggly", "/QuadPoints [30 80 90 80 30 60 90 60]"),
        ("Square", "/IC [1 1 0] /RD [9 9 9 9]"),
        ("Circle", "/IC [1 1 0] /RD [9 9 9 9]"),
        (
            "Line",
            "/L [30 30 90 60] /LE [/Circle /None] /LL 9 /LLE 4 /LLO 2",
        ),
        ("Line", "/L [30 30 150 60] /Cap true /Contents (Four)"),
        (
            "Line",
            "/L [30 30 150 60] /Cap true /Contents (Four) /RC (Rich) /DS (color:red)",
        ),
        ("Polygon", "/Vertices [30 30 90 30 90 90]"),
        (
            "PolyLine",
            "/Vertices [30 30 90 30 90 90] /LE [/Circle /None]",
        ),
        (
            "Polygon",
            "/Vertices [30 30 90 30 90 90] /IT /PolygonDimension /Contents (Four)",
        ),
        (
            "PolyLine",
            "/Vertices [30 30 90 30 90 90] /IT /PolyLineDimension /Contents (Four)",
        ),
        (
            "Polygon",
            "/Vertices [30 30 90 30 90 90] /IT /PolygonDimension /RC (Rich) /DS (color:red)",
        ),
        (
            "PolyLine",
            "/Vertices [30 30 90 30 90 90] /IT /PolyLineDimension /RC (Rich) /DS (color:red)",
        ),
        ("Ink", "/InkList [[30 30 90 90] [40 40]]"),
        ("Caret", "/RD [2 2 2 2]"),
        (
            "FreeText",
            "/DA (/Helv 9 Tf 0 g) /Contents (Four words of text) /RD [9 9 9 9]",
        ),
        (
            "FreeText",
            "/DA (/Helv 9 Tf 0 g) /Contents (A) /IT /FreeTextCallout /RD [40 0 0 0] \
             /CL [21 21 40 60 60 60] /LE /ClosedArrow",
        ),
        (
            "FreeText",
            "/DA (/Helv 9 Tf 0 g) /Contents (Plain) /RC (Rich) /DS (color:red)",
        ),
        ("Watermark", "/Contents (Draft) /DA (/Helv 9 Tf 0 g)"),
        (
            "Redact",
            "/QuadPoints [30 80 90 80 30 60 90 60] /IC [0 0 0] /OverlayText (Gone) \
             /DA (/Helv 9 Tf 1 g)",
        ),
        ("Movie", "/Movie << /F (a) >>"),
        ("Screen", ""),
        ("3D", "/3DD 8 0 R"),
        (
            "RichMedia",
            "/RichMediaContent << /Configurations [<< /Subtype /Video >>] >>",
        ),
        ("PrinterMark", "/MN /ColorBar"),
        ("Projection", ""),
    ];

    /// The looks that set an ideograph, whose font its language says: one that is read
    /// through the predefined CMaps.
    #[cfg(feature = "cmap-predefined")]
    const SPEAKING: [(&str, &str); 6] = [
        ("Line", "/L [30 30 150 60] /Cap true /Contents <FEFF4E2D>"),
        (
            "Polygon",
            "/Vertices [30 30 90 30 90 90] /IT /PolygonDimension /Contents <FEFF4E2D>",
        ),
        (
            "PolyLine",
            "/Vertices [30 30 90 30 90 90] /IT /PolyLineDimension /Contents <FEFF4E2D>",
        ),
        ("FreeText", "/DA (/Helv 9 Tf 0 g) /Contents <FEFF4E2D>"),
        ("Watermark", "/Contents <FEFF4E2D>"),
        ("Redact", "/OverlayText <FEFF4E2D> /DA (/Helv 9 Tf 1 g)"),
    ];
    #[cfg(not(feature = "cmap-predefined"))]
    const SPEAKING: [(&str, &str); 0] = [];

    /// An entry each of these looks is drawn from, as something else.
    const OTHERWISE: [(&str, &str); 42] = [
        ("Rect", "[20 20 160 120]"),
        ("C", "[0 0 1]"),
        ("CA", "0.5"),
        ("ca", "0.25"),
        ("BM", "/Darken"),
        ("QuadPoints", "[40 90 80 90 40 60 80 60]"),
        ("BS", "<< /W 4 >>"),
        ("BS", "<< /W 2 /S /D >>"),
        ("Border", "[0 0 5]"),
        ("BE", "<< /S /C /I 2 >>"),
        ("RD", "[5 6 7 8]"),
        ("IC", "[0 1 0]"),
        ("Name", "/Key"),
        ("Name", "/Paperclip"),
        ("Name", "/Mic"),
        ("IT", "/StampImage"),
        ("IT", "/LineDimension"),
        ("IT", "/FreeTextTypeWriter"),
        ("L", "[30 30 90 90]"),
        ("LE", "[/Square /Square]"),
        ("LE", "/Diamond"),
        ("LL", "20"),
        ("LLE", "7"),
        ("LLO", "5"),
        ("Cap", "true"),
        ("Cap", "null"),
        ("CP", "/Top"),
        ("CO", "[3 3]"),
        ("Vertices", "[30 30 90 40 90 90]"),
        ("Path", "[[30 30] [40 80 80 80 90 30]]"),
        ("InkList", "[[30 30 80 90]]"),
        ("Sy", "/P"),
        ("DA", "(/Times 11 Tf 1 0 0 rg)"),
        ("Contents", "(Something else)"),
        ("Q", "1"),
        ("RC", "(Otherwise)"),
        ("DS", "(color:blue)"),
        ("CL", "[25 21 40 60 60 60]"),
        ("OverlayText", "(Taken out)"),
        ("Repeat", "true"),
        ("RO", "7 0 R"),
        ("MK", "<< /BG [0 0 1] >>"),
    ];

    /// What the posters are drawn from besides, and the name of a mark.
    const POSTERS: [(&str, &str); 7] = [
        ("Movie", "<< /F (a) /Poster 6 0 R >>"),
        ("3DD", "<< /VA [<< /BG << /C [0 0 1] >> >>] >>"),
        ("3DV", "1"),
        ("3DB", "[-20 -20 20 20]"),
        (
            "RichMediaSettings",
            "<< /Activation << /Configuration << /Subtype /Sound >> >> >>",
        ),
        (
            "RichMediaContent",
            "<< /Configurations [<< /Subtype /Sound >>] >>",
        ),
        ("MN", "/RegistrationTarget"),
    ];

    /// What says something of an annotation and nothing of how it looks.
    const ELSE: [(&str, &str); 19] = [
        ("Type", "/Annot"),
        ("P", "3 0 R"),
        ("NM", "(name)"),
        ("M", "(D:20260101)"),
        ("F", "4"),
        ("OC", "7 0 R"),
        ("AF", "[7 0 R]"),
        ("StructParent", "3"),
        ("T", "(Somebody)"),
        ("Popup", "7 0 R"),
        ("CreationDate", "(D:20260101)"),
        ("IRT", "7 0 R"),
        ("RT", "/Group"),
        ("Subj", "(Subject)"),
        ("IT", "/Stamp"),
        ("ExData", "<< /Type /ExData >>"),
        ("Open", "true"),
        ("State", "(Accepted)"),
        ("Own", "[1 2 3]"),
    ];

    fn with(doc: &CosDocument, annotation: &Dict, (key, value): (&str, &str)) -> Dict {
        let mut changed = annotation.clone();
        let value = parsed(doc, &format!("<< /V {value} >>"));
        let value = value.get(doc.intern(b"V")).expect("a value").clone();
        changed.insert(doc.intern(key.as_bytes()), value);
        changed
    }

    /// An annotation's look is another only where what its dictionary asks for is, and
    /// there is no entry in that which no look shows: every entry of every annotation
    /// that shows something is changed in turn, and the look drawn again.
    #[test]
    fn a_look_is_asked_for_by_every_entry_it_is_drawn_from_and_by_no_other() {
        let mut doc = DocumentEditor::new(Arc::new(doc()));
        doc.set_rich_texts(Arc::new(OneLine));
        let doc = doc;
        let mut shows = std::collections::BTreeSet::new();
        let annotation_of = |(subtype, entries): (&str, &str)| {
            let annotation = parsed(
                doc.document(),
                &format!("<< /Subtype /{subtype} /Rect [20 20 180 100] /C [1 0 0] {entries} >>"),
            );
            assert!(is_described(&doc, &annotation), "{subtype}");
            let look = drawn(&doc, &annotation);
            assert_ne!(look, "nothing", "{subtype} {entries}");
            (annotation, look)
        };
        let mut change = |(subtype, entries), annotation: &Dict, look: &str, change| {
            let changed = with(doc.document(), annotation, change);
            if drawn(&doc, &changed) != look {
                assert_ne!(
                    asked(&doc, annotation, None, true),
                    asked(&doc, &changed, None, true),
                    "{subtype} {entries}: {change:?}"
                );
                shows.insert((subtype, change.0));
            }
        };
        for case in SPEAKING {
            let (annotation, look) = annotation_of(case);
            change(case, &annotation, &look, ("Lang", "(ja)"));
        }
        for (subtype, entries) in SHOWING {
            let (annotation, look) = annotation_of((subtype, entries));
            for other in OTHERWISE.into_iter().chain(POSTERS) {
                change((subtype, entries), &annotation, &look, other);
            }
            for change in ELSE {
                if annotation.contains_key(doc.intern(change.0.as_bytes())) {
                    continue;
                }
                let changed = with(doc.document(), &annotation, change);
                assert_eq!(
                    drawn(&doc, &changed),
                    look,
                    "{subtype} {entries}: {change:?}"
                );
                for own in [true, false] {
                    assert_eq!(
                        asked(&doc, &annotation, None, own),
                        asked(&doc, &changed, None, own),
                        "{subtype} {entries}: {change:?}"
                    );
                }
            }
        }
        for (subtype, _) in SHOWING {
            let entries = entries_of(subtype.as_bytes()).iter().chain(&EVERY);
            let captioned: &[&[u8]] = match subtype {
                "Line" | "Polygon" | "PolyLine" => &CAPTION,
                _ => &[],
            };
            for key in entries.chain(captioned) {
                let key = std::str::from_utf8(key).expect("a key");
                // A colour bar and an artwork's cube have their own colours; and a
                // printer's mark, being no more than ink, has none. A language is shown
                // by the font of an ideograph.
                let silent = matches!((subtype, key), ("PrinterMark" | "3D", "C"))
                    || (key == "Lang" && cfg!(not(feature = "cmap-predefined")));
                let shown = shows.contains(&(subtype, key));
                assert_ne!(shown, silent, "/{key} of a {subtype}");
            }
        }
    }

    /// A stream a look shows counts by its size and its views, which the look is drawn
    /// from; what it holds and what else it says do not, and are seen through the look.
    #[test]
    fn a_stream_counts_by_what_a_look_is_drawn_from() {
        let doc = std::sync::Arc::new(doc());
        let film = "/Subtype /Movie /Movie << /F (a) /Poster 6 0 R >>";
        let screen = "/Subtype /Screen /MK << /I 7 0 R >>";
        let artwork = "/Subtype /3D /3DD 8 0 R";
        for (annotation, num, entry, counts) in [
            (film, 6, ("Width", "100"), true),
            (film, 6, ("Height", "200"), true),
            (film, 6, ("Decode", "[1 0]"), false),
            (screen, 7, ("BBox", "[0 0 20 20]"), true),
            (screen, 7, ("Matrix", "[0 1 -1 0 0 0]"), true),
            (screen, 7, ("Resources", "<< >>"), false),
            (artwork, 8, ("VA", "[]"), true),
            (artwork, 8, ("DV", "1"), true),
            (artwork, 8, ("Resources", "<< >>"), false),
        ] {
            let what = format!("{annotation}, whose stream has {entry:?}");
            let text = format!("<< {annotation} /Rect [20 20 180 100] >>");
            let annotation = parsed(&doc, &text);
            let stream = ObjRef::new(num, 0);
            let dict = doc.get(stream).expect("a stream");
            let dict = dict.as_dict().expect("a stream").clone();
            let written = |dict: Dict| {
                let mut editor = crate::DocumentEditor::new(std::sync::Arc::clone(&doc));
                let data = b"1".to_vec();
                editor.put_stream(stream, crate::write::StreamData { dict, data });
                (
                    asked(&editor, &annotation, None, true),
                    drawn(&editor, &annotation),
                )
            };
            let was = (
                asked(&*doc, &annotation, None, true),
                drawn(&*doc, &annotation),
            );
            assert_eq!(written(dict.clone()), was, "{what}: what it holds");
            let is = written(with(&doc, &dict, entry));
            assert_eq!(is.0 != was.0, counts, "{what}: asked");
            assert_eq!(is.1 != was.1, counts, "{what}: drawn");
        }
    }

    /// A rich text that is a stream (7.9.3) counts by what it says, which is what is shown.
    #[test]
    fn a_rich_text_in_a_stream_counts_by_what_it_says() {
        let doc = Arc::new(doc());
        let annotation = parsed(
            &doc,
            "<< /Subtype /FreeText /Rect [20 20 180 100] /DA (/Helv 9 Tf 0 g) /RC 9 0 R >>",
        );
        let [one, other, again] = ["One", "Other", "One"].map(|said| {
            let mut editor = DocumentEditor::new(Arc::clone(&doc));
            editor.set_rich_texts(Arc::new(OneLine));
            let data = said.as_bytes().to_vec();
            let dict = Dict::new();
            editor.put_stream(ObjRef::new(9, 0), crate::write::StreamData { dict, data });
            (
                asked(&editor, &annotation, None, true),
                drawn(&editor, &annotation),
            )
        });
        assert_eq!(one, again);
        assert_ne!(one.0, other.0);
        assert_ne!(one.1, other.1);
    }

    /// One that is moved whole asks for the look it had, and the appearance drawn of it
    /// before is still what is drawn of it; one that is drawn otherwise since is not, nor
    /// is somebody else's.
    #[test]
    fn a_look_is_known_wherever_its_annotation_is() {
        let doc = std::sync::Arc::new(doc());
        for (subtype, entries) in SHOWING.into_iter().chain(SPEAKING) {
            let what = format!("{subtype} {entries}");
            let annotation = parsed(
                &doc,
                &format!("<< /Subtype /{subtype} /Rect [20 20 180 100] /CA 0.5 {entries} >>"),
            );
            let mut editor = crate::DocumentEditor::new(std::sync::Arc::clone(&doc));
            let look = look_of(&*doc, &annotation, None).expect("it has a look");
            let content = look.normal.form.data.clone();
            let form = editor.add_drawn(look.normal);
            assert!(is_own(&editor, &annotation, form), "{what}");

            let there = moved(&*doc, &annotation, (12.7, -7.3)).expect("it is moved");
            for own in [true, false] {
                let [was, is] = [&annotation, &there].map(|a| asked(&*doc, a, None, own));
                assert_eq!(was, is, "{what}");
            }
            let anew = look_of(&*doc, &there, None).expect("it has a look");
            assert_ne!(anew.normal.form.data, content, "{what}: it is drawn there");
            assert!(is_own(&editor, &there, form), "{what}");

            // An opacity is the graphics state's, and the content selects that.
            let otherwise = [("CA", "1"), ("Rect", "[20 20 180 101]")];
            for change in otherwise {
                let changed = with(&doc, &annotation, change);
                let anew = look_of(&*doc, &changed, None).expect("it has a look");
                let same = anew.normal.form.data == content;
                assert_eq!(is_own(&editor, &changed, form), same, "{what}: {change:?}");
            }
            let theirs = crate::write::StreamData {
                dict: parsed(&doc, "<< /Subtype /Form /BBox [20 20 180 100] >>"),
                data: b"0 0 1 rg 20 20 160 80 re f".to_vec(),
            };
            editor.put_stream(form, theirs);
            assert!(!is_own(&editor, &annotation, form), "{what}");
        }
    }

    /// One array that a dictionary names time and again is read no further than
    /// [`MOST`], and is not copied out to be moved; what was not all read is the same as
    /// nothing.
    #[test]
    fn what_is_read_of_a_dictionary_is_bounded() {
        let long = format!("[{}]", "1 ".repeat(1 << 10));
        let doc = form_doc("", &[&long]);
        let ink = |times: usize| {
            let mut ink = parsed(&doc, "<< /Subtype /Ink /Rect [0 0 9 9] >>");
            let strokes = vec![Object::Ref(ObjRef::new(4, 0)); times];
            ink.insert(doc.intern(b"InkList"), Object::Array(strokes));
            ink
        };
        let few = ink(16);
        assert!(moved(&doc, &few, (1.0, 1.0)).is_some());
        assert_eq!(asked(&doc, &few, None, true), asked(&doc, &few, None, true));
        let many = ink(1 << 20);
        assert_eq!(moved(&doc, &many, (1.0, 1.0)), None);
        assert_ne!(
            asked(&doc, &many, None, true),
            asked(&doc, &many, None, true)
        );
    }
}
