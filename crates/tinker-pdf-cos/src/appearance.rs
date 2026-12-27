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
//!   `Link`, the seventh, draws nothing.
//! - `Text` (12.5.6.4), `FileAttachment` (12.5.6.15) and `Sound` (12.5.6.16),
//!   stated looks: the icon `/Name` names, its body in `/C`.
//! - `Stamp` (12.5.6.12), a stated look: `/Name`'s words lettered in a frame,
//!   in `/C`.
//! - `Popup` (12.5.6.14), a stated look: the window its parent's note is shown
//!   in. It is no annotation's `/AP`, which the clause forbids a pop-up
//!   ([`appearance_of`]).
//! - `Watermark` (12.5.6.22), a stated look: `/Contents` along the diagonal.
//! - `Redact` (12.5.6.23), stated looks: the mark, and as its rollover
//!   appearance the overlay that is left once the redaction is applied
//!   ([`redaction_overlay`]).
//! - `Movie` (12.5.6.17), `Screen` (12.5.6.18), `3D` (13.6.2) and `RichMedia`
//!   (ISO 32000-2 13.7.2), stated looks: a poster, which is the picture the
//!   dictionary holds, or a mark that says what plays there.
//! - `PrinterMark` (12.5.6.20), a stated look: the mark `/MN` names, in the
//!   `All` colorant or in process colours.
//! - `Projection` (ISO 32000-2 12.5.6.24), a stated look: its icon.
//! - `Line` (12.5.6.7): `/L`, Table 176's endings, Figure 60's leader lines, and
//!   the caption `/Cap` asks for, a stated look: `/RC` or `/Contents` in the line
//!   or on top of it.
//! - `Square` and `Circle` (12.5.6.8) read `/RD` too.
//! - `Polygon` and `PolyLine` (12.5.6.9): `/Vertices`, or ISO 32000-2's `/Path`
//!   in their place, closed and filled for a polygon, open with a line's endings
//!   for a polyline. One that is a dimension shows its `/RC` or its `/Contents`, a
//!   stated look: in the middle of a polygon, on top of the longest side of a
//!   polyline.
//! - `Squiggly` (12.5.6.10), the fourth text markup: a zigzag in each quad's
//!   own frame, at a cost per quad that does not grow with its length.
//! - `Caret` (12.5.6.11): the typographic caret, filled, inside `/RD`, and a
//!   pilcrow beside it where `/Sy` asks for one — stated looks, since 12.5.6.11
//!   names the symbols and not their outlines.
//! - `Ink` (12.5.6.13): each of `/InkList`'s paths, or ISO 32000-2's `/Path` in
//!   their place, stroked with round caps and joins.
//! - `FreeText` (12.5.6.6): the box, its border, its text laid out in it, and
//!   the callout.
//!
//! Text that `/RC` has is shown with its styles, set by whoever sets rich text for
//! the editor (`rich`), and where there is none, or none that can be set, it is
//! `/Contents`: in a text box, a caption and a pop-up's window.
//!
//! Text that is not rich is in the font its `/DA` names, and what that does not
//! draw in the next that does (`typeface`); where nothing draws some of it the
//! look is declined.
//!
//! Each carries 12.5.6.2's `/CA` in the graphics state it selects, and each
//! stroked border or line its `/BS` (or `/Border`) dash. The border of a box — a
//! `Square`, a `Circle`, a `FreeText`, a poster — is beveled, inset or an
//! underline where `/BS` says so (Table 166), stated looks, and has the corners
//! `/Border` rounds. The border of a `Square`, a `Circle`, a `Polygon` and a
//! `FreeText` box is a cloud where its `/BE` says so (12.5.4 Table 167), a stated
//! look.
//!
//! An entry is read only when it is what its table says it is. One that is
//! present and is not — a coordinate array holding something other than
//! finite numbers or the wrong count of them, an `/RD` Table 177 forbids, a
//! dash 8.4.3.6 refuses, an `/LE` name Table 176 does not list — declines the
//! appearance ([`entries::Malformed`]) rather than being read past, because what is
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
use crate::write::{StreamData, Written};

mod art;
mod border;
mod caption;
mod caret;
mod cloud;
mod entries;
mod extent;
mod face;
mod faces;
mod field;
mod free_text;
mod icons;
mod lettering;
mod line;
mod list_box;
mod markup;
mod own;
mod paint;
mod placed;
mod popup;
mod poster;
mod printer;
mod redact;
mod redrawn;
mod rich;
#[cfg(feature = "signing")]
mod seal;
mod shapes;
mod stamp;
mod text;
mod track;
mod turned;
mod typeface;
mod watermark;
mod widget;

#[cfg(test)]
pub(crate) mod tests;

pub use face::{ButtonFace, CaptionPlace};
pub use faces::codes_of_characters;
pub use field::{FieldBorder, FieldBorderStyle, FieldLook};
pub use own::{StandIn, StandInAsked, StandIns};
pub use placed::{form_space, streams_of, AppearanceKind};
pub use poster::IconFit;
pub(crate) use rich::{default_style, RichText};
pub use rich::{
    rich_text_of, RichTextAsked, RichTextFault, RichTextLine, RichTextLines, RichTextSet, RichTexts,
};
#[cfg(feature = "signing")]
pub(crate) use seal::{blank, layers, signature, Picture, Seal};
pub use turned::{turned, Turned};
pub use typeface::nearest_standard;
pub(crate) use widget::{button, ButtonStyle};

pub(crate) use art::{Art, Frame};
pub(crate) use entries::{blend_of, rect_of};
pub(crate) use face::{push_button, ButtonLook, Icon};
pub(crate) use field::{operator, FieldBox, FILLING};
pub(crate) use list_box::Rows;
pub(crate) use placed::{
    box_and_matrix, corners, covering, fit, is_blank, matrix_of, normal_form, painted_by,
    stands_in, then, unsaid, Matrix, PaintedBy, IDENTITY,
};
pub(crate) use redrawn::{asked, is_described, is_own, look_of, Asked};
#[cfg(test)]
pub(crate) use rich::tests::OneLine;
pub(crate) use text::{paragraphs, wrap, Measure, CAPITAL, LEADING, RISE};

use entries::{drawable, opacity_of, quads_of};
use extent::Extent;
use own::Objects;
use paint::Point;

/// The subtypes whose appearance their dictionary does not determine and no
/// design can state (12.5.6, and ISO 32000-2's additions), which [`synthesize`]
/// declines as it declines a subtype it does not know.
///
/// The list is the record of which subtypes are declined and why, kept
/// beside the feature doc's refusal table and checked by
/// `every_subtype_of_12_5_6_is_drawn_or_declined`; it changes nothing a
/// caller sees.
///
/// - `Widget` (12.5.6.19): a field's, which the form filler builds from its
///   value (`fill.rs`), in the box its `/MK` describes, not from the annotation
///   alone.
/// - `TrapNet` (12.5.6.21): its appearance is the traps themselves,
///   14.11.6.2's "graphics objects for painting the required traps", worked
///   out from the page and the inks it prints in, and printed over
///   everything; anything else drawn there is ink on the sheet.
///
/// Every other subtype whose dictionary does not say what it looks like is
/// drawn from a design this repository states (ruling 23, H-12;
/// `docs/design/annotation-looks.md`).
pub const UNDETERMINED_SUBTYPES: &[&str] = &["Widget", "TrapNet"];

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
    /// The indirect objects of its own those resources refer to.
    objects: Objects,
    /// The corners of the boxes a look placed by its own points sets text in, for
    /// [`extent`], which measures the rest from the content.
    lettered: Vec<Point>,
    /// What is drawn over that content in coordinates of its own, and so is no part of what is
    /// measured: a caption's rich text.
    over: Vec<u8>,
}

/// A form XObject this module drew, and the indirect objects it brings with it: the
/// fonts its text needs and no file has.
///
/// Those objects are numbered from the first number the view it was drawn over does
/// not use, which says which of the form's references are to them and nothing more:
/// [`crate::edit::DocumentEditor::add_drawn`] writes them under numbers of its own.
#[derive(Clone, Debug)]
pub struct Drawn {
    /// The form, complete.
    pub form: StreamData,
    /// Its own objects, each with the number its references name it by.
    pub objects: Vec<(ObjRef, Written)>,
}

impl From<StreamData> for Drawn {
    /// A form that brings nothing with it.
    fn from(form: StreamData) -> Drawn {
        let objects = Vec::new();
        Drawn { form, objects }
    }
}

/// A form XObject (8.10) of `content` over `rect`, its `/BBox`, whose `/Matrix` is the identity
/// and whose resources are `named`.
fn form_of(
    doc: &dyn Resolve,
    rect: Rect,
    content: Vec<u8>,
    named: Vec<(&'static [u8], Vec<u8>, Object)>,
) -> StreamData {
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
    dict.insert(Name::RESOURCES, Object::Dict(resources_of(doc, named)));
    StreamData {
        dict,
        data: content,
    }
}

/// The resource dictionary (7.8.3) of `named`, each object under its category and its name.
fn resources_of(doc: &dyn Resolve, named: Vec<(&'static [u8], Vec<u8>, Object)>) -> Dict {
    let mut resources = Dict::new();
    for (category, name, object) in named {
        let category = doc.intern(category);
        let mut named = resources.get_dict(category).cloned().unwrap_or_default();
        named.insert(doc.intern(&name), object);
        resources.insert(category, Object::Dict(named));
    }
    resources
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
    fn form(mut self, doc: &dyn Resolve, rect: Rect, opacity: Option<(f64, f64)>) -> Drawn {
        self.out.append(&mut self.over);
        // The opacity is the one graphics state this appearance selects. A
        // highlight already selects it for its blend mode, so the opacity
        // joins that state rather than adding a second.
        //
        // Rich text selects its own where some of it is seen through, and those say
        // how opaque it is by itself.
        if let Some(opacity) = opacity {
            let states = self.resources.iter_mut();
            for (_, _, state) in states.filter(|(category, ..)| *category == b"ExtGState") {
                fade(doc, state, opacity);
            }
        }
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

        Drawn {
            form: form_of(doc, rect, self.out, self.resources),
            objects: self.objects.made,
        }
    }
}

/// Has a graphics state set as much less opaque a pen and a fill (11.6.4.4) as `opacity`
/// says of what is stroked and of what is filled.
fn fade(doc: &dyn Resolve, state: &mut Object, (stroking, filling): (f64, f64)) {
    let Object::Dict(state) = state else {
        return;
    };
    for (key, by) in [(b"CA", stroking), (b"ca", filling)] {
        let key = doc.intern(key);
        if let Some(own) = doc.resolve_key(state, key).as_number() {
            state.insert(key, Object::Real(own * by));
        }
    }
}

/// What an annotation's appearance dictionary holds (12.5.5 Table 168).
pub(crate) struct Appearance {
    /// `/N`, the normal appearance.
    pub(crate) normal: Drawn,
    /// `/R`, shown while the pointer is over the annotation, where it is not
    /// the normal one.
    pub(crate) rollover: Option<Drawn>,
}

/// The appearances an annotation with no `/AP` is given, or `None` when it is
/// given none: a subtype [`synthesize`] declines, an entry that is malformed,
/// and a pop-up, which "shall have no appearance stream" (12.5.6.14).
pub(crate) fn appearance_of(doc: &dyn Resolve, annotation: &Dict) -> Option<Appearance> {
    let subtype = subtype_of(doc, annotation)?;
    if subtype.as_ref() == b"Popup" {
        return None;
    }
    let normal = synthesize_in(doc, annotation)?;
    let rollover = match subtype.as_ref() {
        b"Redact" => redaction_overlay(doc, annotation, rect_of(doc, annotation)?),
        _ => None,
    };
    Some(Appearance { normal, rollover })
}

/// Builds the appearance for an annotation, or `None` when its type needs
/// none — a link with no border draws nothing, and inventing something for it
/// would be worse than leaving it alone — when its dictionary does not say
/// what it looks like ([`UNDETERMINED_SUBTYPES`], and a subtype 12.5.6 does
/// not name), or when an entry it reads is malformed.
///
/// The returned form is a complete Form XObject, ready to be written as the
/// annotation's `/AP` `/N`. A pop-up's is its window, which is for whoever
/// shows one open: 12.5.6.14 has a pop-up have no `/AP`.
#[must_use]
pub fn synthesize(doc: &CosDocument, annotation: &Dict) -> Option<Drawn> {
    synthesize_in(doc, annotation)
}

/// The subtypes that are markup annotations (Table 169, and ISO 32000-2 12.5.6.24).
pub(crate) const MARKUP: [&[u8]; 18] = [
    b"Text",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Polygon",
    b"PolyLine",
    b"Highlight",
    b"Underline",
    b"Squiggly",
    b"StrikeOut",
    b"Stamp",
    b"Caret",
    b"Ink",
    b"FileAttachment",
    b"Sound",
    b"Redact",
    b"Projection",
];

/// Whether `name` is the subtype of a kind of annotation the standard has (ISO 32000-2
/// Table 171). One of any other is not seen where its `/F` has `Invisible` (12.5.3).
#[must_use]
pub fn is_standard_annotation(name: &[u8]) -> bool {
    const OTHERS: [&[u8]; 10] = [
        b"Link",
        b"Popup",
        b"Movie",
        b"Screen",
        b"Widget",
        b"PrinterMark",
        b"TrapNet",
        b"Watermark",
        b"3D",
        b"RichMedia",
    ];
    MARKUP.contains(&name) || OTHERS.contains(&name)
}

/// The name that is an annotation's `/Subtype`.
pub(crate) fn subtype_of(doc: &dyn Resolve, annotation: &Dict) -> Option<std::sync::Arc<[u8]>> {
    let subtype = doc.resolve_key(annotation, doc.intern(b"Subtype"));
    doc.name_bytes(subtype.as_name()?)
}

/// [`synthesize`] through a view of the document: what the dictionary refers
/// to, and the form whose `/DR` its text names a font in, are read as an
/// editor has them rather than as the file was opened.
pub(crate) fn synthesize_in(doc: &dyn Resolve, annotation: &Dict) -> Option<Drawn> {
    let rect = rect_of(doc, annotation)?;
    let subtype = subtype_of(doc, annotation)?;

    let mut look = Look::default();
    let out = &mut look.out;
    match subtype.as_ref() {
        b"Highlight" => markup::highlight(doc, annotation, &mut look)?,
        b"Underline" => markup::ruled(doc, annotation, markup::Ruled::Under, out)?,
        b"StrikeOut" => markup::ruled(doc, annotation, markup::Ruled::Through, out)?,
        b"Squiggly" => markup::squiggly(doc, annotation, out)?,
        b"Square" => shapes::square(doc, annotation, rect, out)?,
        b"Circle" => shapes::ellipse(doc, annotation, rect, out)?,
        b"Text" => icons::text(doc, annotation, rect, out)?,
        b"FileAttachment" => icons::attachment(doc, annotation, rect, out)?,
        b"Sound" => icons::sound(doc, annotation, rect, out)?,
        b"Stamp" => stamp::stamp(doc, annotation, rect, out)?,
        b"Line" => line::line(doc, annotation, &mut look)?,
        b"Polygon" => line::polygon(doc, annotation, rect, &mut look, true)?,
        b"PolyLine" => line::polygon(doc, annotation, rect, &mut look, false)?,
        b"Ink" => line::ink(doc, annotation, out)?,
        b"Caret" => caret::caret(doc, annotation, rect, out)?,
        b"FreeText" => free_text::free_text(doc, annotation, rect, &mut look)?,
        b"Watermark" => watermark::watermark(doc, annotation, rect, &mut look)?,
        b"Movie" => poster::movie(doc, annotation, rect, &mut look)?,
        b"Screen" => poster::screen(doc, annotation, rect, &mut look)?,
        b"3D" => poster::artwork(doc, annotation, rect, &mut look)?,
        b"RichMedia" => poster::rich(doc, annotation, rect, &mut look)?,
        b"PrinterMark" => printer::mark(doc, annotation, rect, &mut look)?,
        b"Projection" => icons::projection(doc, annotation, rect, out)?,
        b"Redact" => redact::mark(doc, annotation, rect, out)?,
        // Table 170: an annotation's opacity is not its pop-up window's, so
        // the window reads none.
        b"Popup" => {
            popup::window(doc, annotation, rect, &mut look)?;
            return Some(look.form(doc, rect, None));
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

/// What stands in the place of a redaction's content once it is gone
/// (12.5.6.23), as a form XObject whose `/BBox` is `rect` and whose `/Matrix`
/// is the identity: drawn on the page as it is, it lands on `rect`.
///
/// `redaction` is a redaction annotation's dictionary, or any with a
/// redaction's entries: `/RO`, the form drawn with its origin at the lower left
/// of `rect`, or else `/IC`, the regions' fill, and `/OverlayText` over it, set
/// by `/DA`, `/Q` and `/Repeat`. The regions are its `/QuadPoints`, or all of
/// `rect` where it has none. An annotation's own opacity is not read: what is
/// left once a redaction is applied is the page's.
///
/// `None` where the entries leave the regions bare, where one is malformed, and
/// where `rect` encloses nothing or a corner of it is not a finite number.
#[must_use]
pub fn redaction_overlay(doc: &dyn Resolve, redaction: &Dict, rect: Rect) -> Option<Drawn> {
    let rect = drawable(rect)?;
    Some(redact::overlay(doc, redaction, rect)?.form(doc, rect, None))
}

/// How far what an annotation's own points place goes: the least upright
/// rectangle that holds a line with its leader lines, its endings and its caption;
/// a polygon with its border and its cloud; a polyline with its endings; the caption of
/// either that is a dimension; an ink annotation's strokes; the quadrilaterals of a text
/// markup, of a redaction and of a link; and a free text's callout, without the box it
/// leads to.
///
/// `/Rect` is not read: this is what an annotation's `/Rect` has to hold, for
/// whoever writes one ([`crate::edit::annot::place`]).
///
/// `None` for an annotation that is placed by its `/Rect`, which is every other
/// one, and where the entry that places it is absent or malformed.
#[must_use]
pub fn extent(doc: &dyn Resolve, annotation: &Dict) -> Option<Rect> {
    let subtype = subtype_of(doc, annotation)?;
    match subtype.as_ref() {
        b"Line" => line::line_extent(doc, annotation)?,
        b"Polygon" => line::polygon_extent(doc, annotation, true)?,
        b"PolyLine" => line::polygon_extent(doc, annotation, false)?,
        b"Ink" => line::ink_extent(doc, annotation)?,
        b"Highlight" | b"Underline" | b"StrikeOut" | b"Squiggly" | b"Redact" | b"Link" => {
            let quads = quads_of(doc, annotation).ok()?;
            Extent::of(quads.iter().flat_map(|[ax, ay, bx, by, cx, cy, dx, dy]| {
                [(*ax, *ay), (*bx, *by), (*cx, *cy), (*dx, *dy)]
            }))
        }
        b"FreeText" => free_text::callout_extent(doc, annotation)?,
        _ => return None,
    }
    .rect()
}

/// How much more room than the box of its text, `around`, a free text annotation's
/// border needs on each side of it: a cloud's, and else none.
pub(crate) fn box_room(doc: &dyn Resolve, annotation: &Dict, around: Rect) -> f64 {
    let width = entries::border_width(doc, annotation);
    width
        .and_then(|width| cloud::reach(doc, annotation, around, width))
        .unwrap_or(0.0)
}

/// The appearance of a rubber stamp that is the image XObject `image` (ISO
/// 32000-2 12.5.6.12, `/IT /StampImage`): the annotation has no entry for one,
/// so whoever adds the stamp hands it over.
///
/// `None` when `image` is not an image XObject or an entry read is malformed.
pub(crate) fn image_stamp(doc: &dyn Resolve, annotation: &Dict, image: ObjRef) -> Option<Drawn> {
    let rect = rect_of(doc, annotation)?;
    let mut look = Look::default();
    stamp::image(doc, annotation, rect, image, &mut look)?;
    let opacity = opacity_of(doc, annotation).ok()?;
    Some(look.form(doc, rect, opacity))
}
