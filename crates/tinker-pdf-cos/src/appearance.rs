//! Appearance-stream synthesis for annotations (12.5.5).
//!
//! An annotation without an `/AP` entry is at the mercy of whatever the viewer
//! decides to draw, and viewers disagree — some invent a plausible appearance,
//! some draw nothing at all, and printing usually gets the worst of it. An
//! annotation with one looks the same everywhere, which is the whole point of
//! writing it.
//!
//! Every appearance here is a Form XObject whose `/BBox` equals the
//! annotation's `/Rect` and whose `/Matrix` is the identity. 12.5.5's
//! algorithm maps the transformed bounding box onto the rectangle, so those
//! two choices together make the mapping the identity and let the content be
//! written in ordinary page coordinates. Any other choice means computing that
//! map, getting it slightly wrong, and shipping annotations that drift.
//!
//! # What is drawn
//!
//! Most of these because their dictionary determines their appearance — the
//! geometry is in their own entries and 12.5.6 says what to do with it — and
//! the rest from a look this repository states
//! (`docs/design/annotation-looks.md`; ruling 23, H-12), where the standard
//! names a picture and draws none:
//!
//! - `Highlight`, `Underline`, `StrikeOut`, `Square`, `Circle` and `Text`, the
//!   first six. For a dictionary that carries none of the entries they did
//!   not read before — `/CA`, `/ca`, `/RD`, a `/BS /S /D` or a `/Border`
//!   dash — and none that is malformed, each is drawn byte for byte as it
//!   was before anything else was added
//!   (`the_seven_first_subtypes_are_drawn_exactly_as_they_were`, over the
//!   editor's own constructors' dictionaries); with one of those entries it
//!   is drawn as the entry says, and with a malformed one it is declined.
//!   `Link`, the seventh, draws nothing. `Text` is a stated look: 12.5.6.4's
//!   `/Name` names an icon the reader provides, and the sticky note drawn for
//!   it is this repository's.
//! - `Stamp` (12.5.6.12), a stated look: `/Name`'s words lettered in a frame,
//!   in `/C`.
//! - `Line` (12.5.6.7): `/L`, Table 176's endings, Figure 60's leader lines.
//! - `Square` and `Circle` (12.5.6.8) read `/RD` too, and draw their border
//!   dashed when `/BS` says so.
//! - `Polygon` and `PolyLine` (12.5.6.9): `/Vertices`, closed and filled for
//!   a polygon, open with a line's endings for a polyline.
//! - `Squiggly` (12.5.6.10), the fourth text markup: a zigzag in each quad's
//!   own frame, at a cost per quad that does not grow with its length.
//! - `Caret` (12.5.6.11): the typographic caret, filled, inside `/RD` — a
//!   stated look, since 12.5.6.11 names the symbol and not its outline.
//! - `Ink` (12.5.6.13): each of `/InkList`'s paths, stroked with round caps
//!   and joins.
//! - `FreeText` (12.5.6.6), when its `/DA` names a simple font the form's
//!   `/DR` holds and that font's encoding has a byte for every character of
//!   `/Contents`: the box, its border, `/Contents` laid out in it, and the
//!   callout.
//!
//! Each carries 12.5.6.2's `/CA` in the graphics state it selects, and each
//! stroked border or line its `/BS` (or `/Border`) dash.
//!
//! An entry is read only when it is what its table says it is. One that is
//! present and is not — a coordinate array holding something other than
//! finite numbers or the wrong count of them, an `/RD` Table 177 forbids, a
//! dash 8.4.3.6 refuses, an `/LE` name Table 176 does not list — declines the
//! appearance ([`Malformed`]) rather than being read past, because what is
//! drawn from what is left is a shape the producer never wrote.
//!
//! Every other subtype is declined. [`UNDETERMINED_SUBTYPES`] names those
//! 12.5.6 and ISO 32000-2 define, with the reason for each; a subtype in it is
//! declined exactly as one 12.5.6 does not name is, and the list is the record
//! of which were considered, not a different behaviour.

use crate::doc::CosDocument;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::write::StreamData;

mod caret;
mod entries;
mod free_text;
mod icons;
mod lettering;
mod line;
mod markup;
mod paint;
mod shapes;
mod stamp;
mod text;
mod widget;

#[cfg(test)]
mod tests;

pub(crate) use widget::{button, signature, ButtonStyle};

use entries::{opacity_of, rect_of};

/// The subtypes whose appearance their dictionary does not determine
/// (12.5.6, and ISO 32000-2's additions), which [`synthesize`] declines as it
/// declines a subtype it does not know: what each would show is a picture, a
/// medium, a viewer's window or a computation, and none of it is in the
/// dictionary.
///
/// The list is the record of which subtypes are declined and why, kept
/// beside the feature doc's refusal table and checked by
/// `every_subtype_of_12_5_6_is_drawn_or_declined`; it changes nothing a
/// caller sees.
///
/// Two are declined for what a clause says of them, and stay on it:
///
/// - `Widget` (12.5.6.19): a field's, which the form filler builds from its
///   value (`fill.rs`), not from the annotation.
/// - `TrapNet` (12.5.6.21): its appearance is the traps themselves,
///   14.11.6.2's "graphics objects for painting the required traps", worked
///   out from the page and the inks it prints in, and printed over
///   everything; anything else drawn there is ink on the sheet.
///
/// The rest are drawn from a design this repository states (ruling 23, H-12;
/// `docs/design/annotation-looks.md`), and each leaves the list as it is
/// drawn:
///
/// - `FileAttachment` (12.5.6.15) and `Sound` (12.5.6.16): `/Name` names an
///   icon — `PushPin`, `Speaker` — and 12.5.6 gives neither an outline.
/// - `Movie` (12.5.6.17), `Screen` (12.5.6.18), `3D` (13.6.2) and
///   `RichMedia` (ISO 32000-2 13.7.2): the medium's own frame, poster or
///   view.
/// - `Popup` (12.5.6.14): the viewer's window for its parent's text.
/// - `PrinterMark` (12.5.6.20) and `Watermark` (12.5.6.22): a mark and a
///   placement that exist only as the `/AP` their producer wrote.
/// - `Redact` (12.5.6.23): its entries say what replaces the content once
///   the redaction is applied — `/IC`, `/RO`, `/OverlayText` — and not what
///   the mark looks like before.
/// - `Projection` (ISO 32000-2 12.5.6.24), which adds no entry at all.
pub const UNDETERMINED_SUBTYPES: &[&str] = &[
    "FileAttachment",
    "Sound",
    "Movie",
    "Screen",
    "3D",
    "RichMedia",
    "Popup",
    "Widget",
    "PrinterMark",
    "TrapNet",
    "Watermark",
    "Redact",
    "Projection",
];

/// An appearance while it is drawn: its content, and what the content names.
#[derive(Default)]
struct Look {
    out: Vec<u8>,
    /// Whether what is drawn multiplies with what is under it (11.3.5). The
    /// content selects the state itself, as `/GS0`.
    multiply: bool,
    /// The resources the content names, each under its category's key
    /// (7.8.3), in the order they were named.
    resources: Vec<(&'static [u8], Vec<u8>, Object)>,
}

impl Look {
    /// Makes `object` a resource of the appearance, under `name` in
    /// `category`.
    fn resource(&mut self, category: &'static [u8], name: &[u8], object: Object) {
        self.resources.push((category, name.to_vec(), object));
    }

    /// The form XObject this draws, whose `/BBox` is the annotation's `/Rect`
    /// and whose `/Matrix` is the identity. `opacity` is 12.5.6.2's, for what
    /// is stroked and for what is filled.
    fn form(mut self, doc: &dyn Resolve, rect: Rect, opacity: Option<(f64, f64)>) -> StreamData {
        // The opacity is the one graphics state this appearance selects. A
        // highlight already selects it for its blend mode, so the opacity
        // joins that state rather than adding a second.
        if opacity.is_some() && !self.multiply {
            let mut selected = b"/GS0 gs\n".to_vec();
            selected.extend_from_slice(&self.out);
            self.out = selected;
        }
        if self.multiply || opacity.is_some() {
            let mut state = Dict::new();
            state.insert(Name::TYPE, Object::Name(doc.intern(b"ExtGState")));
            if self.multiply {
                state.insert(doc.intern(b"BM"), Object::Name(doc.intern(b"Multiply")));
            }
            if let Some((stroking, filling)) = opacity {
                state.insert(doc.intern(b"CA"), Object::Real(stroking));
                state.insert(doc.intern(b"ca"), Object::Real(filling));
            }
            self.resources
                .insert(0, (b"ExtGState", b"GS0".to_vec(), Object::Dict(state)));
        }

        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(doc.intern(b"XObject")));
        dict.insert(doc.intern(b"Subtype"), Object::Name(doc.intern(b"Form")));
        dict.insert(
            doc.intern(b"BBox"),
            Object::Array(vec![
                Object::Real(rect.x0),
                Object::Real(rect.y0),
                Object::Real(rect.x1),
                Object::Real(rect.y1),
            ]),
        );
        // Stated rather than left to default, because a viewer that reads
        // /Matrix from a previous object's leftovers is a bug that only shows
        // up in files that omit it.
        dict.insert(
            doc.intern(b"Matrix"),
            Object::Array(vec![
                Object::Int(1),
                Object::Int(0),
                Object::Int(0),
                Object::Int(1),
                Object::Int(0),
                Object::Int(0),
            ]),
        );
        let mut resources = Dict::new();
        for (category, name, object) in self.resources {
            let category = doc.intern(category);
            let mut named = resources.get_dict(category).cloned().unwrap_or_default();
            named.insert(doc.intern(&name), object);
            resources.insert(category, Object::Dict(named));
        }
        dict.insert(Name::RESOURCES, Object::Dict(resources));

        StreamData {
            dict,
            data: self.out,
        }
    }
}

/// Builds the appearance for an annotation, or `None` when its type needs
/// none — a link with no border draws nothing, and inventing something for it
/// would be worse than leaving it alone — when its dictionary does not say
/// what it looks like ([`UNDETERMINED_SUBTYPES`], and a subtype 12.5.6 does
/// not name), or when an entry it reads is malformed.
///
/// The returned stream is a complete Form XObject, ready to be written as the
/// annotation's `/AP` `/N`.
#[must_use]
pub fn synthesize(doc: &CosDocument, annotation: &Dict) -> Option<StreamData> {
    synthesize_in(doc, annotation)
}

/// [`synthesize`] through a view of the document: what the dictionary refers
/// to, and the form whose `/DR` its text names a font in, are read as an
/// editor has them rather than as the file was opened.
pub(crate) fn synthesize_in(doc: &dyn Resolve, annotation: &Dict) -> Option<StreamData> {
    let rect = rect_of(doc, annotation)?;
    let subtype = annotation
        .get_name(doc.intern(b"Subtype"))
        .and_then(|name| doc.name_bytes(name))?;

    let mut look = Look::default();
    let out = &mut look.out;
    match subtype.as_ref() {
        b"Highlight" => markup::highlight(doc, annotation, &mut look)?,
        b"Underline" => markup::ruled(doc, annotation, markup::Ruled::Under, out)?,
        b"StrikeOut" => markup::ruled(doc, annotation, markup::Ruled::Through, out)?,
        b"Squiggly" => markup::squiggly(doc, annotation, out)?,
        b"Square" => shapes::square(doc, annotation, rect, out)?,
        b"Circle" => shapes::ellipse(doc, annotation, rect, out)?,
        b"Text" => icons::note(doc, annotation, rect, out)?,
        b"Stamp" => stamp::stamp(doc, annotation, rect, out)?,
        b"Line" => line::line(doc, annotation, out)?,
        b"Polygon" => line::polygon(doc, annotation, out, true)?,
        b"PolyLine" => line::polygon(doc, annotation, out, false)?,
        b"Ink" => line::ink(doc, annotation, out)?,
        b"Caret" => caret::caret(doc, annotation, rect, out)?,
        b"FreeText" => {
            let (name, font) = free_text::free_text(doc, annotation, rect, out)?;
            look.resource(b"Font", &name, font);
        }
        // 12.5.6.5: a link's appearance is its border, and the convention is
        // not to have one. Drawing a box nobody asked for is worse than
        // drawing nothing.
        b"Link" => return None,
        // `UNDETERMINED_SUBTYPES`, whose appearance is not in their
        // dictionary, and a subtype 12.5.6 does not name.
        _ => return None,
    }

    if look.out.is_empty() {
        return None;
    }
    let opacity = opacity_of(doc, annotation).ok()?;
    Some(look.form(doc, rect, opacity))
}

/// The appearance of a rubber stamp that is the image XObject `image` (ISO
/// 32000-2 12.5.6.12, `/IT /StampImage`): the annotation has no entry for one,
/// so whoever adds the stamp hands it over.
///
/// `None` when `image` is not an image XObject or an entry read is malformed.
pub(crate) fn image_stamp(
    doc: &dyn Resolve,
    annotation: &Dict,
    image: ObjRef,
) -> Option<StreamData> {
    let rect = rect_of(doc, annotation)?;
    let mut look = Look::default();
    stamp::image(doc, annotation, rect, image, &mut look)?;
    let opacity = opacity_of(doc, annotation).ok()?;
    Some(look.form(doc, rect, opacity))
}
