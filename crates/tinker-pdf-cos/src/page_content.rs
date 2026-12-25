//! What a page draws, taken out of its document to be drawn in another: the
//! content of the form XObject (8.10) it becomes there.
//!
//! One module for the two that ask: a builder places a page on the pages it
//! makes, and an editor stamps one on the pages it has.
//!
//! Feature documentation: `docs/features/creation.md`, *Placed pages*, and
//! `docs/features/editing.md`, *Stamps and watermarks*.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::appearance::{painted_by, unsaid, PaintedBy};
use crate::build::BlendMode;
use crate::copy::{Copies, CopyInto};
use crate::doc::CosDocument;
use crate::object::{Dict, Object};
use crate::on_page;
use crate::operators::{contained, contained_with_artifacts};
use crate::pages::{self, Page, Rect};
use crate::replies::{Listed, Replies};

/// The graphics state a page's content starts in (8.4.1 Table 52), said: a
/// form starts in the state it is drawn in (8.10.1), whose colour and text
/// parameters are the page's it is drawn on. The flatness is 0, which is the
/// output device's own (Table 56) and what a page that asks for none is drawn
/// at. The parameters that are transparency's, and the clip, are left as they
/// are: a placed page is drawn as faint, and cut as short, as an image is
/// there.
pub(crate) const INITIAL: &[u8] = b"0 g 0 G 1 w 0 J 0 j 10 M [] 0 d /RelativeColorimetric ri 0 i \
0 Tc 0 Tw 100 Tz 0 TL 0 Tr 0 Ts\n";

/// What a page draws, in the names and by the objects of the document it was
/// taken into.
pub(crate) struct PageContent {
    /// Its content streams, joined, and closed where they leave something open.
    pub(crate) data: Vec<u8>,
    /// What they draw with.
    pub(crate) resources: Dict,
    /// The page's transparency group (11.4.7), where it states one: a group
    /// like any other when the page is drawn on another.
    pub(crate) group: Option<Object>,
}

impl PageContent {
    /// What `page` of `source` draws, copied into `into`: its content, without
    /// what ties that to the structure of its own document. What is an artifact of the
    /// page stays one of it where it `keeps_artifacts`, and otherwise the whole is what
    /// whoever draws it says.
    pub(crate) fn drawn<T: CopyInto>(
        into: &mut T,
        copies: &mut Copies,
        source: &CosDocument,
        page: &Page,
        keeps_artifacts: bool,
    ) -> Option<PageContent> {
        let data = pages::content_bytes(source, page);
        let closed = if keeps_artifacts {
            contained_with_artifacts(&data)
        } else {
            contained(&data)
        };
        let data = closed.unwrap_or(data);
        let resources = page.resources.clone().unwrap_or_default();
        let resources = copies.dict(into, source, &resources, 0)?;
        let own = source.get(page.reference).ok();
        let own = own.as_deref().and_then(Object::as_dict);
        Some(PageContent {
            data,
            resources,
            group: own.and_then(|own| copies.group_of(into, source, own)),
        })
    }

    /// What `page` of `source` shows, copied into `into`: what it draws, from
    /// the state a page starts in whatever is in force where it is drawn, and
    /// what is seen of its annotations over that.
    pub(crate) fn shown<T: CopyInto>(
        into: &mut T,
        copies: &mut Copies,
        source: &CosDocument,
        page: &Page,
    ) -> Option<PageContent> {
        let mut data = INITIAL.to_vec();
        let content = pages::content_bytes(source, page);
        data.extend_from_slice(&contained(&content).unwrap_or(content));

        let resources = page.resources.clone().unwrap_or_default();
        let mut resources = Taken {
            copy: copies.dict(into, source, &resources, 0)?,
            source,
            own: resources,
        };
        let own = source.get(page.reference).ok();
        let own = own.as_deref().and_then(Object::as_dict);
        let annotations = own.map(|own| source.resolve_key(own, source.intern(b"Annots")));
        // The forms copied to say what theirs do not, and the names of the graphics states
        // that select the modes they are painted in.
        let mut painted: BTreeMap<PaintedBy, Object> = BTreeMap::new();
        let mut states: Vec<(BlendMode, Vec<u8>)> = Vec::new();
        let annotations = annotations.as_deref().and_then(Object::as_array);
        let annotations = annotations.unwrap_or_default();
        let replies = Replies::among(annotations);
        for (place, entry) in annotations.iter().enumerate() {
            let entry = source.resolve(entry);
            let shown = entry.as_dict().and_then(|dict| {
                let annotation = Listed {
                    dict,
                    place,
                    replies: &replies,
                };
                on_page::appearance(source, &annotation, page.rotation)
            });
            let Some(shown) = shown else {
                continue;
            };
            let (form, placed) = (shown.form, shown.matrix);
            let blends = shown.mode != BlendMode::Normal;
            let Some(unsaid) = unsaid(source, form, placed, page.crop_box, blends) else {
                continue;
            };
            let by = painted_by(source, form, placed, blends);
            let form = match painted.get(&by) {
                _ if unsaid.is_empty() => copies.value(into, source, &Object::Ref(form), 0)?,
                Some(copy) => copy.clone(),
                None => {
                    let copy = copies.saying(into, source, form, unsaid)?;
                    painted.insert(by, copy.clone());
                    copy
                }
            };
            let name = resources.name(into, copies, b"XObject", b"Annotation", form);
            let known = states.iter().position(|(mode, _)| *mode == shown.mode);
            if blends && known.is_none() {
                let state = on_page::blend_state(shown.mode, |name| into.symbol(name));
                let state = resources.name(into, copies, b"ExtGState", b"Blend", state);
                states.push((shown.mode, state));
            }
            let state = states.iter().find(|(mode, _)| *mode == shown.mode);
            let state = state.map(|(_, name)| name.as_slice());
            let layer = match &shown.layer {
                Some(layer) => {
                    let layer = copies.value(into, source, layer, 0)?;
                    let layer = resources.name(into, copies, b"Properties", b"Layer", layer);
                    Some(layer)
                }
                None => None,
            };
            data.push(b'\n');
            on_page::draw(&mut data, &shown.matrix, &name, state, layer.as_deref());
        }
        Some(PageContent {
            data,
            resources: resources.copy,
            group: own.and_then(|own| copies.group_of(into, source, own)),
        })
    }
}

/// What takes what `page` draws to the page as it is shown, in points from the
/// corner at its lower left.
pub(crate) fn upright(page: &Page) -> [f64; 6] {
    // A unit of its space is `/UserUnit` points.
    let matrix = turned(page.crop_box, page.rotation);
    matrix.map(|number| number * page.user_unit)
}

/// [`upright`] of a page that is shown within `crop` and turned by `rotation` degrees, in units of
/// its own space.
pub(crate) fn turned(crop: Rect, rotation: u16) -> [f64; 6] {
    // `/Rotate` turns the page clockwise (7.7.3.3).
    match rotation {
        90 => [0.0, -1.0, 1.0, 0.0, -crop.y0, crop.x1],
        180 => [-1.0, 0.0, 0.0, -1.0, crop.x1, crop.y1],
        270 => [0.0, 1.0, -1.0, 0.0, crop.y1, -crop.x0],
        _ => [1.0, 0.0, 0.0, 1.0, -crop.x0, -crop.y0],
    }
}

/// What a page draws with, as it is taken into another document.
struct Taken<'a> {
    source: &'a CosDocument,
    /// What the page has.
    own: Arc<Dict>,
    /// What the other document has of it.
    copy: Dict,
}

impl Taken<'_> {
    /// Puts `value` into a category of the copy under a name nothing in it
    /// has: `prefix` and the smallest number that makes it new.
    fn name<T: CopyInto>(
        &mut self,
        into: &mut T,
        copies: &mut Copies,
        category: &[u8],
        prefix: &[u8],
        value: Object,
    ) -> Vec<u8> {
        let key = into.symbol(category);
        let table = match self.copy.get(key) {
            // One the page names by reference was copied to a number of its own.
            // Where that is written and gone, it is the page's that is copied
            // again: what it refers to has its copies already.
            Some(Object::Ref(at)) => match into.written(*at) {
                Some(table) => Some(table.clone()),
                None => {
                    let own = self.source.intern(category);
                    match &*self.source.resolve_key(&self.own, own) {
                        Object::Dict(own) => copies.dict(into, self.source, own, 0),
                        _ => None,
                    }
                }
            },
            Some(Object::Dict(table)) => Some(table.clone()),
            _ => None,
        };
        let mut table = table.unwrap_or_default();
        let numbered = |n: usize| [prefix, n.to_string().as_bytes()].concat();
        let taken = |name: &[u8]| table.get(into.symbol(name)).is_some();
        let free = (0..=table.len()).map(numbered).find(|name| !taken(name));
        let name = free.unwrap_or_default();
        table.insert(into.symbol(&name), value);
        self.copy.insert(key, Object::Dict(table));
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::DocumentBuilder;

    /// A name a page already draws by is not taken for something else, whether the
    /// table that has it is the page's own, was copied to a number of its own, or was
    /// written from there and is gone.
    #[test]
    fn what_is_added_takes_a_name_of_its_own() {
        let bytes = b"%PDF-1.7\n1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n\
            2 0 obj\n<</Type/Pages/Count 0/Kids[]>>\nendobj\n\
            3 0 obj\n<</Layer0 null/Other 1>>\nendobj\n\
            trailer\n<</Size 4/Root 1 0 R>>\n";
        let source = CosDocument::open(bytes.to_vec()).expect("it is found again");
        let at = Object::Ref(crate::object::ObjRef::new(3, 0));
        let own = |table| {
            [(source.intern(b"Properties"), table)]
                .into_iter()
                .collect()
        };
        let direct = Object::clone(&source.resolve(&at));
        for (own, is_gone) in [
            (own(direct), false),
            (own(at.clone()), false),
            (own(at), true),
        ] {
            let mut builder = DocumentBuilder::new();
            let mut copies = Copies::default();
            let copy = copies.dict(&mut builder, &source, &own, 0).expect("a copy");
            if is_gone {
                builder.forget();
            }
            let mut resources = Taken {
                source: &source,
                own: Arc::new(own),
                copy,
            };
            let (into, copies) = (&mut builder, &mut copies);
            for expected in [&b"Layer1"[..], b"Layer2"] {
                let name = resources.name(into, copies, b"Properties", b"Layer", Object::Null);
                assert_eq!(name, expected, "{is_gone}");
            }
            let table = resources.copy.get(into.symbol(b"Properties"));
            let table = table.and_then(Object::as_dict).expect("the table");
            assert!(table.contains_key(into.symbol(b"Other")), "{is_gone}");
        }
    }
}
