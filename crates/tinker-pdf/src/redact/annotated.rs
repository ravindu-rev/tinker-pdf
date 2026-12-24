//! The annotations of a page under its rectangles, and what those say beside what they show.
//!
//! What an annotation looks like is cut as the content of its page is (12.5.5). It says the
//! same once more in its own dictionary: the words of a note, the value of a field, where a
//! link leads. So one that is all under the rectangles goes whole, and a link where any of it
//! is, which has no words to cut; and one that something went of otherwise is left with what
//! is seen of it yet, and says nothing of what it showed.

use std::collections::{BTreeMap, HashSet};

use tinker_pdf_cos::{
    decode_text_string, encode_text_string, Dict, DocumentEditor, Name, ObjRef, Object, Rect,
    Resolve,
};

use super::elsewhere::GONE;
use super::line_art::SLIVER;
use super::residue::shed;
use super::{put_annotations, AnnotationAt, AppearanceAt, Redaction, Residue, Scrubbed};
use crate::content_filter::{bounds_of, Bounds};

/// How deep a field is looked for above a widget.
const MOST_FIELDS: usize = 64;

/// How many parts of an annotation's rectangle are looked for under the areas. One that is not
/// known by then to be under them all is taken for one that is not, and cut.
const MOST_PARTS: usize = 1 << 12;

/// The annotations of a page that its rectangles ask more of than to be cut.
#[derive(Default)]
pub(super) struct Under {
    /// Those that go, by their places in the page's list.
    pub(super) gone: Vec<usize>,
    /// The objects those are.
    pub(super) spoken: Vec<ObjRef>,
    /// Those that are partly under one or go and that have nothing to be cut: what they show
    /// is what a viewer makes of what is written in their dictionaries.
    pub(super) silent: HashSet<AnnotationAt>,
    /// What that is.
    pub(super) said: Vec<String>,
}

/// The annotations that `page` lists, each with where it is.
fn listed(editor: &DocumentEditor, page: ObjRef) -> Vec<(AnnotationAt, Dict)> {
    let page = editor.get(page);
    let Some(page) = page.as_ref().and_then(Object::as_dict) else {
        return Vec::new();
    };
    let list = Resolve::resolve_key(editor, page, editor.intern(b"Annots"));
    let entries = list.as_array().unwrap_or_default().iter().enumerate();
    let entries = entries.map(|(index, entry)| {
        let at = match editor.object_named(entry) {
            Some(object) => AnnotationAt::Object(object),
            None => AnnotationAt::Inline(index),
        };
        let annotation = Resolve::resolve(editor, entry);
        (at, annotation.as_dict().cloned().unwrap_or_default())
    });
    entries.collect()
}

/// The annotations of `page` that `areas` ask more of than to be cut, of which `appearances`
/// are there to be, but for what `leave` has stay.
pub(super) fn under(
    editor: &DocumentEditor,
    page: ObjRef,
    (areas, appearances): (&[Redaction], &[AppearanceAt]),
    leave: &Residue,
) -> Under {
    let mut under = Under::default();
    if areas.is_empty() {
        return under;
    }
    let areas: Vec<Bounds> = areas
        .iter()
        .map(|area| {
            let Rect { x0, y0, x1, y1 } = area.rect();
            [x0, y0, x1, y1]
        })
        .collect();
    let is_over = |[x0, y0, x1, y1]: Bounds| {
        let mut areas = areas.iter();
        areas.any(|area| x0 < area[2] && area[0] < x1 && y0 < area[3] && area[1] < y1)
    };
    let looks: HashSet<AnnotationAt> = appearances.iter().map(|look| look.annotation).collect();
    let [subtype, rect] = [&b"Subtype"[..], b"Rect"].map(|key| editor.intern(key));
    for (index, (at, annotation)) in listed(editor, page).into_iter().enumerate() {
        let kind = Resolve::resolve_key(editor, &annotation, subtype).as_name();
        let kind = kind.and_then(|kind| Resolve::name_bytes(editor, kind));
        let kind = kind.as_deref().unwrap_or_default();
        let Some(Rect { x0, y0, x1, y1 }) = Rect::read(editor, &annotation, rect) else {
            continue;
        };
        let place = [x0, y0, x1, y1];
        let is_under = match kind {
            // The window of another, which goes with that.
            b"Popup" => continue,
            b"Link" => {
                let mut regions = regions(editor, &annotation, place).into_iter();
                regions.any(|region| is_over(region) || is_all_under(region, &areas))
            }
            _ => is_all_under(place, &areas),
        };
        if is_under && !leave.annotations {
            under.gone.push(index);
            under.spoken.extend(at.object());
        }
        let shows = !looks.contains(&at) && shows_itself(editor, kind, &annotation);
        if shows && (is_under || is_over(place)) {
            under.silent.insert(at);
            under.said.extend(shown_by(editor, &annotation));
        }
    }
    under
}

/// Whether an annotation of the kind `kind` that has no appearance shows words of its own: a
/// viewer writes a free text and the caption of a line by itself, and the value of a field.
fn shows_itself(editor: &DocumentEditor, kind: &[u8], annotation: &Dict) -> bool {
    let caption = || Resolve::resolve_key(editor, annotation, editor.intern(b"Cap"));
    match kind {
        b"FreeText" | b"Widget" => true,
        b"Line" => *caption() == Object::Bool(true),
        _ => false,
    }
}

/// The words of `annotation`, and of the field it is of.
fn shown_by(editor: &DocumentEditor, annotation: &Dict) -> Vec<String> {
    let text = |dict: &Dict, key: &[u8]| {
        let held = Resolve::resolve_key(editor, dict, editor.intern(key));
        held.as_string().map(|text| decode_text_string(&text.bytes))
    };
    let fields = fields_of(editor, annotation);
    let own = text(annotation, b"Contents").into_iter();
    let value = std::iter::once(annotation).chain(fields.iter().map(|(_, field)| field));
    let value = value.filter_map(|field| text(field, b"V")).next();
    own.chain(value).collect()
}

/// The fields that the widget `annotation` is under, the nearest first.
fn fields_of(editor: &DocumentEditor, annotation: &Dict) -> Vec<(ObjRef, Dict)> {
    let is_widget = |dict: &Dict| {
        let subtype = Resolve::resolve_key(editor, dict, Name::SUBTYPE);
        subtype.as_name() == Some(editor.intern(b"Widget"))
    };
    let mut fields: Vec<(ObjRef, Dict)> = Vec::new();
    let mut above = annotation
        .get(Name::PARENT)
        .cloned()
        .filter(|_| is_widget(annotation));
    while let Some(named) = above.as_ref().and_then(|above| editor.object_named(above)) {
        let is_known = fields.iter().any(|(field, _)| *field == named);
        let field = editor.get(named).and_then(|field| field.as_dict().cloned());
        let Some(field) = field.filter(|_| !is_known && fields.len() < MOST_FIELDS) else {
            break;
        };
        above = field.get(Name::PARENT).cloned();
        fields.push((named, field));
    }
    fields
}

/// The boxes of a link that a click follows it in (12.5.6.5): the regions it states, or all of
/// `place`, where it states none.
fn regions(editor: &DocumentEditor, link: &Dict, place: Bounds) -> Vec<Bounds> {
    let points = Resolve::resolve_key(editor, link, editor.intern(b"QuadPoints"));
    let points = points.as_array().unwrap_or_default().iter();
    let points: Vec<f64> = points
        .map_while(|point| Resolve::resolve(editor, point).as_number())
        .collect();
    let quads = points.chunks_exact(8).map(|quad| {
        let corners = quad.chunks_exact(2).map(|point| (point[0], point[1]));
        bounds_of(corners).unwrap_or(place)
    });
    let quads: Vec<Bounds> = quads.collect();
    if quads.is_empty() {
        vec![place]
    } else {
        quads
    }
}

/// Whether all of `place` is in `areas` together.
fn is_all_under(place: Bounds, areas: &[Bounds]) -> bool {
    // One that is a line, or a point, has sides all the same.
    let side = |low: f64, high: f64| ((SLIVER - (high - low)) / 2.0).max(0.0);
    let (x, y) = (side(place[0], place[2]), side(place[1], place[3]));
    let place = [place[0] - x, place[1] - y, place[2] + x, place[3] + y];
    // What is left to look for, and how many of the areas it is known to be beside.
    let mut left = vec![(place, 0)];
    let mut looked = 0;
    while let Some((part, beside)) = left.pop() {
        looked += 1;
        if looked > MOST_PARTS {
            return false;
        }
        let grown = areas.iter().enumerate().skip(beside).map(|(at, area)| {
            let [x0, y0, x1, y1] = *area;
            (at, [x0 - SLIVER, y0 - SLIVER, x1 + SLIVER, y1 + SLIVER])
        });
        let mut over = grown.filter(|(_, area)| {
            let is_across = part[0] < area[2] && area[0] < part[2];
            is_across && part[1] < area[3] && area[1] < part[3]
        });
        let Some((at, area)) = over.next() else {
            return false;
        };
        // Below it, above it, and between those on either side.
        let (low, high) = (part[1].max(area[1]), part[3].min(area[3]));
        let parts = [
            [part[0], part[1], part[2], low],
            [part[0], high, part[2], part[3]],
            [part[0], low, area[0], high],
            [area[2], low, part[2], high],
        ];
        let has_some = |part: &Bounds| part[0] < part[2] && part[1] < part[3];
        let parts = parts.into_iter().filter(has_some);
        left.extend(parts.map(|part| (part, at + 1)));
    }
    true
}

/// What a widget shows by itself of what its appearance is drawn from: its captions and its
/// icons (Table 192).
const OF_ITS_LOOK: [&[u8]; 6] = [b"CA", b"RC", b"AC", b"I", b"RI", b"IX"];

/// What a field has its value by, and by default (Table 226, Table 228), and which of its
/// options that is (Table 234).
const OF_ITS_VALUE: [&[u8]; 4] = [b"V", b"RV", b"DV", b"I"];

/// Has those of the annotations of `page` that `which` has say nothing of what they showed:
/// they have no words of their own any more (Table 166, Table 172), but for what stands for
/// some, and the fields they are of no value. A box that is ticked is not.
pub(super) fn silence(
    editor: &mut DocumentEditor,
    page: ObjRef,
    which: &HashSet<AnnotationAt>,
    (leave, scrubbed): (&Residue, &mut Scrubbed),
) {
    let mut edited: Vec<(AnnotationAt, Dict)> = Vec::new();
    let mut fields: BTreeMap<ObjRef, Dict> = BTreeMap::new();
    let [state, look, contents] = [&b"AS"[..], b"MK", b"Contents"].map(|key| editor.intern(key));
    let gone = encode_text_string(GONE, editor.text_version());
    let off = editor.intern(b"Off");
    let mut met: HashSet<AnnotationAt> = HashSet::new();
    for (at, mut annotation) in listed(editor, page) {
        if !which.contains(&at) || !met.insert(at) {
            continue;
        }
        let before = annotation.clone();
        if !leave.annotation_text {
            let said = Resolve::resolve_key(editor, &annotation, contents);
            if said
                .as_string()
                .is_some_and(|said| said.bytes != gone.bytes)
            {
                annotation.insert(contents, Object::String(gone.clone()));
                scrubbed.annotation_text += 1;
            }
            scrubbed.annotation_text += shed(editor, &mut annotation, &[b"RC"]);
        }
        if !leave.field_values {
            let of_look = Resolve::resolve_key(editor, &annotation, look);
            let mut of_look = of_look.as_dict().cloned().unwrap_or_default();
            let mut less = shed(editor, &mut of_look, &OF_ITS_LOOK);
            if less > 0 {
                annotation.insert(look, Object::Dict(of_look));
            }
            let above = fields_of(editor, &annotation);
            less += shed(editor, &mut annotation, &OF_ITS_VALUE);
            for (named, field) in above {
                let mut field = fields.remove(&named).unwrap_or(field);
                less += shed(editor, &mut field, &OF_ITS_VALUE);
                fields.insert(named, field);
            }
            scrubbed.field_values += less;
            let shows = Resolve::resolve_key(editor, &annotation, state).as_name();
            if shows.is_some_and(|shows| shows != off) {
                annotation.insert(state, Object::Name(off));
            }
        }
        if annotation != before {
            edited.push((at, annotation));
        }
    }
    put_annotations(editor, page, edited);
    for (named, field) in fields {
        editor.put_stated(named, Object::Dict(field));
    }
}
