//! What a page draws, taken out of its document to be drawn in another: the
//! content of the form XObject (8.10) it becomes there.
//!
//! One module for the two that ask: a builder places a page on the pages it
//! makes, and an editor stamps one on the pages it has.
//!
//! Feature documentation: `docs/features/creation.md`, *Placed pages*, and
//! `docs/features/editing.md`, *Stamps and watermarks*.

use std::collections::BTreeMap;

use crate::appearance::{painted_by, unsaid, PaintedBy};
use crate::build::BlendMode;
use crate::copy::{Copies, CopyInto};
use crate::doc::CosDocument;
use crate::object::{Dict, Object};
use crate::on_page;
use crate::operators::{contained, contained_with_artifacts};
use crate::pages::{self, Page};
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
        let mut resources = copies.dict(into, source, &resources, 0)?;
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
            let name = name_among(into, &mut resources, b"XObject", b"Annotation", form);
            let known = states.iter().position(|(mode, _)| *mode == shown.mode);
            if blends && known.is_none() {
                let state = on_page::blend_state(shown.mode, |name| into.symbol(name));
                let state = name_among(into, &mut resources, b"ExtGState", b"Blend", state);
                states.push((shown.mode, state));
            }
            let state = states.iter().find(|(mode, _)| *mode == shown.mode);
            let state = state.map(|(_, name)| name.as_slice());
            let layer = match &shown.layer {
                Some(layer) => {
                    let layer = copies.value(into, source, layer, 0)?;
                    let layer = name_among(into, &mut resources, b"Properties", b"Layer", layer);
                    Some(layer)
                }
                None => None,
            };
            data.push(b'\n');
            on_page::draw(&mut data, &shown.matrix, &name, state, layer.as_deref());
        }
        Some(PageContent {
            data,
            resources,
            group: own.and_then(|own| copies.group_of(into, source, own)),
        })
    }
}

/// What takes what `page` draws to the page as it is shown, in points from the
/// corner at its lower left.
pub(crate) fn upright(page: &Page) -> [f64; 6] {
    let crop = page.crop_box;
    // `/Rotate` turns the page clockwise (7.7.3.3), and a unit of its space is
    // `/UserUnit` points.
    let matrix = match page.rotation {
        90 => [0.0, -1.0, 1.0, 0.0, -crop.y0, crop.x1],
        180 => [-1.0, 0.0, 0.0, -1.0, crop.x1, crop.y1],
        270 => [0.0, 1.0, -1.0, 0.0, crop.y1, -crop.x0],
        _ => [1.0, 0.0, 0.0, 1.0, -crop.x0, -crop.y0],
    };
    matrix.map(|number| number * page.user_unit)
}

/// Puts `value` into a category of `resources` under a name nothing in it
/// has: `prefix` and the smallest number that makes it new.
fn name_among<T: CopyInto>(
    into: &T,
    resources: &mut Dict,
    category: &[u8],
    prefix: &[u8],
    value: Object,
) -> Vec<u8> {
    let key = into.symbol(category);
    // One the page names by reference was copied to a number of its own.
    let table = match resources.get(key) {
        Some(Object::Ref(at)) => into.written(*at).cloned(),
        Some(Object::Dict(table)) => Some(table.clone()),
        _ => None,
    };
    let mut table = table.unwrap_or_default();
    let numbered = |n: usize| [prefix, n.to_string().as_bytes()].concat();
    let taken = |name: &[u8]| table.get(into.symbol(name)).is_some();
    let free = (0..=table.len()).map(numbered).find(|name| !taken(name));
    let name = free.unwrap_or_default();
    table.insert(into.symbol(&name), value);
    resources.insert(key, Object::Dict(table));
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::DocumentBuilder;

    /// A name a page already draws by is not taken for something else.
    #[test]
    fn what_is_added_takes_a_name_of_its_own() {
        let builder = DocumentBuilder::new();
        let mut resources = Dict::new();
        let mut taken = Dict::new();
        taken.insert(builder.symbol(b"Layer0"), Object::Null);
        resources.insert(builder.symbol(b"Properties"), Object::Dict(taken));
        let mut add = || {
            name_among(
                &builder,
                &mut resources,
                b"Properties",
                b"Layer",
                Object::Null,
            )
        };
        assert_eq!(add(), b"Layer1");
        assert_eq!(add(), b"Layer2");
    }
}
