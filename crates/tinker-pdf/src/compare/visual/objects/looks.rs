//! Whether two things look alike that have one shape: the colours they are painted in, their
//! lines, their fonts, their pictures and what is cut off them.
//!
//! A colour and an opacity are compared as the light they are, and by the threshold that the
//! pictures of the pages are ([`crate::VisualOptions::threshold`]). A font is its name, less the
//! tag of a subset. A picture, a pattern and a shading are what the files say of them, whatever
//! they call them and however they store it.

use std::collections::HashMap;
use std::ptr;
use std::sync::Arc;

use tinker_pdf_cos::{CosDocument, ObjRef, Object, WarningSink};
use tinker_pdf_crypto::sha2::sha256;

use super::drawn::{Drawn, Part};
use super::{both, Sides};
use crate::fontlist::untagged;
use crate::page_objects::{Leaf, ObjectColor, ObjectKind, ObjectPaint, PageObject, TextRun};
use crate::vector::LineJoin;
use crate::{BlendMode, Page};

/// The most pictures, patterns and shadings of the one page that are compared with those of the
/// other: past that two of them that are not one object are not alike.
const MOST_READ: usize = 4096;

/// What an image's dictionary says of its picture, beside its masks (8.9.5.1, Table 87; 11.6.5.3,
/// Table 144).
const PICTURE: [&[u8]; 9] = [
    b"Width",
    b"Height",
    b"ImageMask",
    b"BitsPerComponent",
    b"ColorSpace",
    b"Decode",
    b"Intent",
    b"SMaskInData",
    b"Matte",
];

/// An object of one of the two documents, the old one's first.
type Of = (usize, ObjRef);

/// Something that a page's resources name: which page's, the resources, the category and the
/// name.
type Named = (usize, usize, &'static [u8], Vec<u8>);

type Digest = [u8; 32];

/// Two pages whose things are compared.
pub(super) struct Looks<'c, 'o> {
    documents: [&'c Arc<CosDocument>; 2],
    drawn: [&'c Drawn<'o>; 2],
    /// How far two lengths may be from each other that are one.
    near: f64,
    threshold: u8,
    /// What both pages have room for.
    sheet: Option<Sides>,
    /// For each thing of the old page the last of the new one that it was compared with, and
    /// whether they are painted alike.
    last: Vec<Option<(usize, bool)>>,
    pictures: HashMap<[Of; 2], bool>,
    named: HashMap<[Named; 2], bool>,
    /// The digests of streams, as they are stored and as their filters undo them.
    streams: HashMap<(Of, bool), Option<Digest>>,
    /// The digests of inline images, by which page they are of and which thing.
    inline: HashMap<(usize, usize), Digest>,
    left: usize,
}

impl<'c, 'o> Looks<'c, 'o> {
    pub(super) fn of(
        pages: [&'c Page; 2],
        drawn: [&'c Drawn<'o>; 2],
        near: f64,
        threshold: u8,
    ) -> Looks<'c, 'o> {
        let [old, new] = drawn;
        Looks {
            documents: pages.map(|page| &page.doc),
            drawn,
            near,
            threshold,
            sheet: both(old.sheet, new.sheet),
            last: vec![None; old.things.len()],
            pictures: HashMap::new(),
            named: HashMap::new(),
            streams: HashMap::new(),
            inline: HashMap::new(),
            left: MOST_READ,
        }
    }

    /// Whether two parts that are at one place look alike, the first of the old page and the
    /// other of the new: their things are painted alike and as much of the one is cut off as of
    /// the other. What the sides of a page cut off is not looked at.
    pub(super) fn are_alike(&mut self, [old, new]: [&Part; 2]) -> bool {
        let shows = |part: &Part| self.sheet.and_then(|sheet| both(part.shows, sheet));
        let is_near = |one: f64, other: f64| (one - other).abs() <= self.near;
        let is_cut_alike = match (shows(old), shows(new)) {
            (Some(one), Some(other)) => {
                is_near(one.0, other.0)
                    && is_near(one.1, other.1)
                    && is_near(one.2, other.2)
                    && is_near(one.3, other.3)
            }
            (one, other) => one.is_none() == other.is_none(),
        };
        if !is_cut_alike {
            return false;
        }
        // The parts of two things follow each other.
        let last = self.last.get(old.thing).copied().flatten();
        if let Some((_, are_alike)) = last.filter(|(thing, _)| *thing == new.thing) {
            return are_alike;
        }
        let are_alike = self.are_painted_alike((0, old.thing), (1, new.thing));
        if let Some(last) = self.last.get_mut(old.thing) {
            *last = Some((new.thing, are_alike));
        }
        are_alike
    }

    /// Whether two things of one kind are painted alike, each said by which page it is on, the
    /// old one being the first, and which of its things it is.
    pub(super) fn are_painted_alike(&mut self, one: (usize, usize), other: (usize, usize)) -> bool {
        let (drawn_one, drawn_other) = (self.drawn.get(one.0), self.drawn.get(other.0));
        let Some((drawn_one, drawn_other)) = drawn_one.copied().zip(drawn_other.copied()) else {
            return false;
        };
        let leaves = drawn_one.leaf(one.1).zip(drawn_other.leaf(other.1));
        let Some((leaf, leaf_other)) = leaves else {
            return false;
        };
        let (a, b) = (leaf.object, leaf_other.object);
        let ends = [(one.0, leaf), (other.0, leaf_other)];
        if a.blend != b.blend || a.soft_masked != b.soft_masked || !self.are_grouped_alike(ends) {
            return false;
        }
        match (&a.kind, &b.kind) {
            (
                ObjectKind::Path { fill, stroke, .. },
                ObjectKind::Path {
                    fill: other_fill,
                    stroke: other_stroke,
                    ..
                },
            ) => {
                fill == other_fill
                    && stroke == other_stroke
                    && (fill.is_none() || self.is_one_paint(ends, |object| &object.fill))
                    && (!stroke
                        || self.is_one_paint(ends, |object| &object.stroke)
                            && self.is_one_line([(drawn_one, a), (drawn_other, b)]))
            }
            (ObjectKind::Text(run), ObjectKind::Text(run_other)) => {
                let (mode, mode_other) = (run.render_mode, run_other.render_mode);
                let font = |run: &TextRun| run.font.base_font.as_deref().map(untagged);
                mode.fills() == mode_other.fills()
                    && mode.strokes() == mode_other.strokes()
                    && font(run) == font(run_other)
                    && (!mode.fills() || self.is_one_paint(ends, |object| &object.fill))
                    && (!mode.strokes()
                        || self.is_one_paint(ends, |object| &object.stroke)
                            && self.is_one_line([(drawn_one, a), (drawn_other, b)]))
            }
            (ObjectKind::Shading { name }, ObjectKind::Shading { name: name_other }) => {
                let scale = |object: &PageObject| {
                    let [a, b, c, d, _, _] = object.placement;
                    [a, b, c, d]
                };
                let longest = scale(a).into_iter().map(f64::abs).fold(0.0, f64::max);
                let mut pairs = scale(a).into_iter().zip(scale(b));
                pairs.all(|(one, other)| (one - other).abs() <= longest / 1024.0)
                    && self.is_one_opacity(&a.fill, &b.fill)
                    && self.is_one_entry(b"Shading", ends, [name, name_other])
            }
            (ObjectKind::InlineImage, ObjectKind::InlineImage) => {
                self.is_one_opacity(&a.fill, &b.fill)
                    && self.inline_image(one, leaf) == self.inline_image(other, leaf_other)
                    && self.are_filled_alike(ends)
            }
            (
                ObjectKind::Image { reference, .. },
                ObjectKind::Image {
                    reference: reference_other,
                    ..
                },
            ) => {
                let pair = reference.zip(*reference_other);
                self.is_one_opacity(&a.fill, &b.fill)
                    && pair.is_some_and(|(image, image_other)| {
                        self.is_one_picture([(one.0, image), (other.0, image_other)], 0)
                    })
                    && self.are_filled_alike(ends)
            }
            _ => false,
        }
    }

    /// Whether the groups two things are in are composited alike, those left out that make
    /// nothing of what they hold.
    fn are_grouped_alike(&self, ends: [(usize, &Leaf<'_>); 2]) -> bool {
        let groups = |(page, leaf): (usize, &Leaf<'_>)| -> Vec<&PageObject> {
            let stream = self
                .drawn
                .get(page)
                .and_then(|of| of.leaves().streams.get(leaf.stream));
            let groups = stream.map(|stream| stream.groups.iter().copied());
            let makes_something = |group: &&PageObject| {
                group.fill.alpha < 1.0 || group.blend != BlendMode::Normal || group.soft_masked
            };
            groups
                .into_iter()
                .flatten()
                .filter(makes_something)
                .collect()
        };
        let [one, other] = ends.map(groups);
        let is_alike = |(one, other): (&&PageObject, &&PageObject)| {
            self.is_one_opacity(&one.fill, &other.fill)
                && one.blend == other.blend
                && one.soft_masked == other.soft_masked
        };
        one.len() == other.len() && one.iter().zip(&other).all(is_alike)
    }

    /// Whether two images are painted in one colour, where they are masks that are painted in the
    /// colour in force.
    fn are_filled_alike(&mut self, ends: [(usize, &Leaf<'_>); 2]) -> bool {
        let is_stencil = |(page, leaf): (usize, &Leaf<'_>)| {
            let ObjectKind::Image { name, .. } = &leaf.object.kind else {
                // An inline image is asked by what it says, which is the same of both.
                return true;
            };
            let stream = self
                .drawn
                .get(page)
                .and_then(|of| of.leaves().streams.get(leaf.stream));
            stream.is_some_and(|stream| stream.names.names_stencil(name))
        };
        !is_stencil(ends[0]) || self.is_one_paint(ends, |object| &object.fill)
    }

    fn is_one_opacity(&self, one: &ObjectPaint, other: &ObjectPaint) -> bool {
        (one.alpha - other.alpha).abs() * 255.0 <= f64::from(self.threshold)
    }

    /// Whether two things have one paint, of each of which `of` hands back that.
    fn is_one_paint(
        &mut self,
        ends: [(usize, &Leaf<'_>); 2],
        of: impl Fn(&PageObject) -> &ObjectPaint,
    ) -> bool {
        let [one, other] = ends.map(|(_, leaf)| of(leaf.object));
        let mut channels = one.light.into_iter().zip(other.light);
        if !self.is_one_opacity(one, other)
            || !channels.all(|(one, other)| one.abs_diff(other) <= self.threshold)
        {
            return false;
        }
        let pattern = |paint: &'_ ObjectPaint| match &paint.color {
            ObjectColor::In { pattern, .. } => pattern.clone(),
            _ => None,
        };
        match (pattern(one), pattern(other)) {
            (Some(one), Some(other)) => self.is_one_entry(b"Pattern", ends, [&one, &other]),
            (one, other) => one.is_none() && other.is_none(),
        }
    }

    /// Whether two things have one line, each measured as it is on the page as it is shown.
    fn is_one_line(
        &self,
        [(drawn, one), (drawn_other, other)]: [(&Drawn<'_>, &PageObject); 2],
    ) -> bool {
        let (by, by_other) = (drawn.expansion(one), drawn_other.expansion(other));
        let (one, other) = (&one.line, &other.line);
        let is_near = |a: f64, b: f64| (a.abs() * by - b.abs() * by_other).abs() <= self.near;
        let mut dashes = one.dashes.iter().zip(&other.dashes);
        is_near(one.width, other.width)
            && one.cap == other.cap
            && one.join == other.join
            && (one.join != LineJoin::Miter || (one.miter_limit - other.miter_limit).abs() < 0.01)
            && one.dashes.len() == other.dashes.len()
            && dashes.all(|(a, b)| is_near(*a, *b))
            && (one.dashes.is_empty() || is_near(one.dash_phase, other.dash_phase))
    }

    /// Whether what two streams call `names` in the `category` of their resources is one thing.
    fn is_one_entry(
        &mut self,
        category: &'static [u8],
        [(page, leaf), (page_other, leaf_other)]: [(usize, &Leaf<'_>); 2],
        [name, name_other]: [&[u8]; 2],
    ) -> bool {
        let of = |page: usize, leaf: &Leaf<'_>, name: &[u8]| {
            let (document, drawn) = self.documents.get(page).zip(self.drawn.get(page))?;
            let names = &drawn.leaves().streams.get(leaf.stream)?.names;
            // One place in memory is one dictionary, as long as the pages are held.
            let resources = names
                .dictionary()
                .map_or(0, |dict| ptr::from_ref(dict).addr());
            let entry = names.entry(category, name, &|bytes| document.intern(bytes));
            Some(((page, resources, category, name.to_vec()), entry, *document))
        };
        let one = of(page, leaf, name);
        let Some((one, other)) = one.zip(of(page_other, leaf_other, name_other)) else {
            return false;
        };
        let ((key, entry, document), (key_other, entry_other, document_other)) = (one, other);
        let (Some(entry), Some(entry_other)) = (entry, entry_other) else {
            // What is nothing in either paints nothing in both.
            return true;
        };
        if Arc::ptr_eq(document, document_other) && entry == entry_other {
            return true;
        }
        let key = [key, key_other];
        if let Some(known) = self.named.get(&key) {
            return *known;
        }
        let is_one = self.may_read()
            && document
                .difference(&entry, document_other, &entry_other)
                .is_none();
        self.named.insert(key, is_one);
        is_one
    }

    /// Whether one more may be read to compare it.
    fn may_read(&mut self) -> bool {
        let may = self.left > 0;
        self.left = self.left.saturating_sub(1);
        may
    }

    /// What an inline image is, by a digest of it as it is written.
    fn inline_image(&mut self, (page, thing): (usize, usize), leaf: &Leaf<'_>) -> Option<Digest> {
        if let Some(known) = self.inline.get(&(page, thing)) {
            return Some(*known);
        }
        let (document, drawn) = self.documents.get(page).zip(self.drawn.get(page))?;
        let digest = sha256(drawn.leaves().written(document, leaf));
        self.inline.insert((page, thing), digest);
        Some(digest)
    }

    /// Whether two images are one picture: what their dictionaries say of it, their data and
    /// their masks. `deep` is how many images they are the masks of.
    fn is_one_picture(&mut self, pair: [Of; 2], deep: usize) -> bool {
        let [(page, image), (page_other, image_other)] = pair;
        let documents = self.documents.get(page).zip(self.documents.get(page_other));
        let Some((document, document_other)) = documents.map(|(one, other)| (*one, *other)) else {
            return false;
        };
        if Arc::ptr_eq(document, document_other) && image == image_other {
            return true;
        }
        if let Some(known) = self.pictures.get(&pair) {
            return *known;
        }
        // A mask has none itself (11.6.5.3): one that does is no more than this deep.
        let is_one = deep < 4 && self.may_read() && self.is_read_as_one(pair, deep);
        self.pictures.insert(pair, is_one);
        is_one
    }

    /// [`Looks::is_one_picture`], of two that were not compared before.
    fn is_read_as_one(&mut self, pair: [Of; 2], deep: usize) -> bool {
        let [(page, image), (page_other, image_other)] = pair;
        let documents = self.documents.get(page).zip(self.documents.get(page_other));
        let Some((document, document_other)) = documents.map(|(one, other)| (*one, *other)) else {
            return false;
        };
        let (Ok(one), Ok(other)) = (document.get(image), document_other.get(image_other)) else {
            return false;
        };
        let (Some(one), Some(other)) = (one.as_dict(), other.as_dict()) else {
            return false;
        };
        let entries = |key: &[u8]| {
            let entry = one.get(document.intern(key)).cloned();
            let entry_other = other.get(document_other.intern(key)).cloned();
            [entry, entry_other].map(|entry| entry.unwrap_or(Object::Null))
        };
        let is_one = |key: &[u8]| {
            let [entry, entry_other] = entries(key);
            document
                .difference(&entry, document_other, &entry_other)
                .is_none()
        };
        if !PICTURE.iter().all(|key| is_one(key)) {
            return false;
        }
        for mask in [&b"SMask"[..], b"Mask"] {
            let [entry, entry_other] = entries(mask);
            let is_stream = |document: &CosDocument, entry: &Object| {
                let found = entry
                    .as_objref()
                    .and_then(|reference| document.get(reference).ok());
                found.is_some_and(|found| found.as_stream().is_some())
            };
            let is_one = match (entry.as_objref(), entry_other.as_objref()) {
                (Some(mask), Some(mask_other))
                    if is_stream(document, &entry) && is_stream(document_other, &entry_other) =>
                {
                    self.is_one_picture([(page, mask), (page_other, mask_other)], deep + 1)
                }
                _ => is_one(mask),
            };
            if !is_one {
                return false;
            }
        }
        // The data is the same as it is stored, or as its filters undo it, but for the codec of
        // an image, which is to undo the same then.
        let filters = is_one(b"Filter") && is_one(b"DecodeParms");
        if filters && self.digest(pair[0], false) == self.digest(pair[1], false) {
            return true;
        }
        let has_codec = |document: &CosDocument, dict| {
            let chain = document.filter_chain(dict, &mut WarningSink::new());
            chain.iter().any(|spec| spec.filter.image_codec().is_some())
        };
        (filters || !has_codec(document, one) && !has_codec(document_other, other))
            && self.digest(pair[0], true) == self.digest(pair[1], true)
    }

    /// The digest of the data of a stream: as its filters undo it where `undone` says so, and
    /// else as it is stored.
    fn digest(&mut self, of: Of, undone: bool) -> Option<Digest> {
        if let Some(known) = self.streams.get(&(of, undone)) {
            return *known;
        }
        let (page, stream) = of;
        let document = self.documents.get(page)?;
        let data = if undone {
            document.stream_decoded_unrecorded(stream)
        } else {
            document.stream_raw(stream)
        };
        let digest = data.ok().map(|data| sha256(&data));
        self.streams.insert((of, undone), digest);
        digest
    }
}
