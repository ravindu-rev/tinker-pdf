//! Where the bytes of a file go: how many its images take, its fonts, its content, what its
//! revisions left behind, and which objects take the most.
//!
//! Feature documentation: `docs/features/inspection.md`.
//!
//! The file is walked from its first byte to its last (`crates/tinker-pdf-cos/src/stretches.rs`),
//! and each stretch of it counted once, so the uses add up to the length of the file, of a damaged
//! one too. What an object is for is told by what it says it is, and where it does not say by what
//! leads to it in the fewest steps: a stream that a page names as its `/Contents` is content, and
//! a number that a font names as its program's length is the font's.
//!
//! # Where the bytes of a file go
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
//! # let picture = std::fs::read(path)?;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_image(b"Im", &tinker_pdf::PictureFile::read(&picture)?.picture(0)?.image());
//! # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 12.0, 8.0));
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::space_audit::{audit, ObjectSpace, SpaceAudit, SpaceTaken, SpaceUse};
//!
//! let audited: SpaceAudit = audit(&document, 1);
//! let all: u64 = audited.uses.iter().map(|one: &SpaceTaken| one.bytes).sum();
//! assert_eq!(all, audited.length);
//! // The picture is the most of it, and there is no font.
//! let largest: &ObjectSpace = &audited.largest[0];
//! assert_eq!(largest.of, SpaceUse::Images);
//! assert!(audited.bytes(SpaceUse::Images) > audited.length / 2);
//! assert_eq!(audited.bytes(SpaceUse::Fonts), 0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use tinker_pdf_cos::{
    packed, stretches, CosDocument, Dict, Name, ObjRef, Object, StretchOf, XrefEntry,
};

use crate::Document;

/// What bytes of a file are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SpaceUse {
    /// Images, their masks, and what their decoders read beside them (8.9).
    Images,
    /// Fonts: their dictionaries, programs, widths, encodings and character maps (9.5 to 9.10).
    Fonts,
    /// What pages, forms and patterns draw, and the lists of what they draw it with (7.8, 8.10,
    /// 8.7.3).
    Content,
    /// Colours and their profiles, shadings, functions and graphics states (8.4, 8.6, 8.7.4, 7.10).
    Graphics,
    /// The logical structure (14.7).
    Structure,
    /// The interactive form: its fields, and the looks of its widgets (12.7).
    Forms,
    /// The other annotations, their looks, and what they play (12.5, 13).
    Annotations,
    /// The metadata of the document and of its parts, and the information dictionary (14.3).
    Metadata,
    /// The pages in small (12.3.4).
    Thumbnails,
    /// The files in the file, and what is said of them (7.11).
    Attachments,
    /// The rest of the document: its catalog, its pages, its outline, its names, its actions and
    /// its layers.
    Document,
    /// Where the objects are: tables, their streams and trailers, and what a linearized file says
    /// of itself (7.5.4, 7.5.5, 7.5.8, Annex F).
    CrossReference,
    /// Objects of the file that nothing in the document leads to, as far as it can be read: of
    /// one that is locked, those too that only an object stream leads to.
    Unreferenced,
    /// Objects that a later revision replaced or freed (7.5.6).
    OldRevisions,
    /// The header, comments, and the white space between objects.
    Spacing,
    /// Bytes that are none of these, and object streams that cannot be read.
    Unknown,
}

/// How much of a file one use takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceTaken {
    /// The use.
    pub of: SpaceUse,
    /// The bytes, of the file as it is: compressed, and encrypted where it is.
    pub bytes: u64,
    /// The objects.
    pub objects: u32,
}

/// An object, and how much of the file it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectSpace {
    /// The object. [`Labels`](crate::inspect::Labels) says what leads to it.
    pub object: ObjRef,
    /// What it is for.
    pub of: SpaceUse,
    /// Its bytes, from its number to its `endobj`. One in an object stream takes as large a part
    /// of that as of what it holds.
    pub bytes: u64,
}

/// Where the bytes of a file go ([`audit`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpaceAudit {
    /// The length of the file.
    pub length: u64,
    /// Each use that takes some of it, the largest first. They add up to the length.
    pub uses: Vec<SpaceTaken>,
    /// The objects that take the most, the largest first.
    pub largest: Vec<ObjectSpace>,
}

impl SpaceAudit {
    /// The bytes that `of` takes, zero where it takes none.
    #[must_use]
    pub fn bytes(&self, of: SpaceUse) -> u64 {
        let taken = self.uses.iter().find(|taken| taken.of == of);
        taken.map_or(0, |taken| taken.bytes)
    }
}

/// Where the bytes of the file `document` was opened from go, and the `largest` objects of it. A
/// document that was no PDF is the one it was written as.
///
/// The whole file is read for it, and every object of it.
#[must_use]
pub fn audit(document: &Document, largest: usize) -> SpaceAudit {
    let doc = &document.inner;
    let uses = Uses::of(doc);
    let mut taken: BTreeMap<SpaceUse, (u64, u32)> = BTreeMap::new();
    let mut objects: Vec<ObjectSpace> = Vec::new();
    let mut add = |of: SpaceUse, bytes: u64, object: Option<ObjRef>| {
        let entry = taken.entry(of).or_default();
        entry.0 += bytes;
        if let Some(object) = object {
            entry.1 = entry.1.saturating_add(1);
            objects.push(ObjectSpace { object, of, bytes });
        }
    };
    let mut length = 0;
    for stretch in stretches(doc) {
        let bytes = stretch.bytes.end - stretch.bytes.start;
        length += bytes;
        match stretch.of {
            StretchOf::CrossReference(object) => add(SpaceUse::CrossReference, bytes, object),
            StretchOf::Between => add(SpaceUse::Spacing, bytes, None),
            StretchOf::Unknown => add(SpaceUse::Unknown, bytes, None),
            StretchOf::Former(object) => add(SpaceUse::OldRevisions, bytes, Some(object)),
            StretchOf::Unlisted(object) => add(SpaceUse::Unreferenced, bytes, Some(object)),
            StretchOf::Object(object) if is_container(doc, object) => {
                for (of, bytes, object) in shares(doc, &uses, object, bytes) {
                    add(of, bytes, object);
                }
            }
            StretchOf::Object(object) => add(uses.of_object(object.num), bytes, Some(object)),
        }
    }
    let mut uses: Vec<SpaceTaken> = taken
        .into_iter()
        .map(|(of, (bytes, objects))| SpaceTaken { of, bytes, objects })
        .collect();
    crate::sort::by_key(&mut uses, |taken| (Reverse(taken.bytes), taken.of));
    crate::sort::by_key(&mut objects, |space| (Reverse(space.bytes), space.object));
    objects.truncate(largest);
    SpaceAudit {
        length,
        uses,
        largest: objects,
    }
}

/// Whether `object` is an object stream that the document has objects in (7.5.7).
fn is_container(doc: &CosDocument, object: ObjRef) -> bool {
    let read = doc.get(object).ok();
    let kind = read.as_deref().and_then(Object::as_stream);
    let kind = kind.map(|stream| doc.resolve_key(&stream.dict, Name::TYPE));
    let kind = kind.and_then(|kind| doc.name_bytes(kind.as_name()?));
    kind.as_deref() == Some(b"ObjStm")
}

/// The `bytes` of the object stream `container` given to the objects in it, each by how much of
/// what is in there is its: what the stream says of itself is shared as they are. No byte is lost
/// to a fraction.
fn shares(
    doc: &CosDocument,
    uses: &Uses<'_>,
    container: ObjRef,
    bytes: u64,
) -> Vec<(SpaceUse, u64, Option<ObjRef>)> {
    let held = packed(doc, container.num);
    let whole: u64 = held.iter().map(|(_, long)| long).sum();
    if whole == 0 {
        // Nothing is in it, or nothing that can be read.
        return vec![(SpaceUse::Unknown, bytes, Some(container))];
    }
    let part = |upto: u64| {
        let part = u128::from(bytes) * u128::from(upto) / u128::from(whole);
        u64::try_from(part).unwrap_or(bytes)
    };
    // Which of those of one number a reader takes: the one that the index is of, and where it is
    // of another the first (7.5.7).
    let mut first: HashMap<u32, usize> = HashMap::new();
    for (at, (num, _)) in held.iter().enumerate() {
        first.entry(*num).or_insert(at);
    }
    let taken = |num: u32| {
        let entry = doc.xref().get(num);
        let index = match entry {
            Some(XrefEntry::InStream { stream_num, idx }) if stream_num == container.num => idx,
            _ => return None,
        };
        let is_of_it = held.get(index as usize).is_some_and(|(own, _)| *own == num);
        match is_of_it {
            true => Some(index as usize),
            false => first.get(&num).copied(),
        }
    };
    let mut upto = 0;
    let of = |(at, (num, long)): (usize, (u32, u64))| {
        let before = part(upto);
        upto += long;
        let of = match taken(num) == Some(at) {
            true => uses.of_object(num),
            false => SpaceUse::OldRevisions,
        };
        (of, part(upto) - before, Some(ObjRef::new(num, 0)))
    };
    held.iter().copied().enumerate().map(of).collect()
}

/// What every object of a document is for that the trailer leads to.
struct Uses<'a> {
    doc: &'a Arc<CosDocument>,
    of: HashMap<u32, SpaceUse>,
}

/// The values that are yet to be gone into, each with what it is for: a dictionary or an array,
/// or the reference to one.
type Waiting = VecDeque<(Object, SpaceUse)>;

impl Uses<'_> {
    /// Goes from the trailer to all that it leads to, in the order of how many steps there are to
    /// it. A reference is none, for a value is what it is wherever it is written (7.3.10).
    fn of(doc: &Arc<CosDocument>) -> Uses<'_> {
        let mut uses = Uses {
            doc,
            of: HashMap::new(),
        };
        let mut waiting = Waiting::new();
        for (key, value) in doc.trailer().iter() {
            let key = doc.name_bytes(*key);
            let of = match key.as_deref() {
                Some(b"Info") => SpaceUse::Metadata,
                _ => SpaceUse::Document,
            };
            uses.follow(value.clone(), of, &mut waiting);
        }
        while let Some((value, of)) = waiting.pop_front() {
            match value {
                Object::Ref(named) => {
                    let value = doc.get(named).map(|value| (*value).clone());
                    uses.enter(value.unwrap_or(Object::Null), of, &mut waiting);
                }
                value => uses.enter(value, of, &mut waiting),
            }
        }
        uses
    }

    /// What the object numbered `num` is for.
    fn of_object(&self, num: u32) -> SpaceUse {
        self.of.get(&num).copied().unwrap_or(SpaceUse::Unreferenced)
    }

    /// Goes one step on from `value`, which is for `of`.
    fn enter(&mut self, value: Object, of: SpaceUse, waiting: &mut Waiting) {
        let mut dict = match value {
            Object::Array(items) => {
                for item in items {
                    self.follow(item, of, waiting);
                }
                return;
            }
            Object::Dict(dict) => dict,
            Object::Stream(stream) => stream.dict,
            _ => return,
        };
        let keys: Vec<Name> = dict.iter().map(|(key, _)| *key).collect();
        for (key, value) in keys.into_iter().zip(dict.values_mut()) {
            let key = self.doc.name_bytes(key);
            let of = by_key(key.as_deref().unwrap_or_default(), of);
            self.follow(std::mem::replace(value, Object::Null), of, waiting);
        }
    }

    /// Has `value` gone into in its turn, `of` being what leads to it, where it is no object that
    /// has been.
    fn follow(&mut self, value: Object, of: SpaceUse, waiting: &mut Waiting) {
        let Object::Ref(first) = value else {
            let of = self.by_kind(&value, of);
            if matches!(value, Object::Dict(_) | Object::Array(_)) {
                waiting.push_back((value, of));
            }
            return;
        };
        // An object may be the reference to another, and is for what that is for.
        let mut named = vec![first];
        let mut last = first;
        let of = loop {
            if let Some(of) = self.of.get(&last.num) {
                break *of;
            }
            // Until it is known, so that a way that leads round ends.
            self.of.insert(last.num, of);
            match self.doc.get(last).ok().as_deref() {
                Some(Object::Ref(next)) => {
                    named.push(*next);
                    last = *next;
                }
                Some(value) => {
                    let of = self.by_kind(value, of);
                    waiting.push_back((Object::Ref(last), of));
                    break of;
                }
                None => break of,
            }
        };
        self.of
            .extend(named.into_iter().map(|object| (object.num, of)));
    }

    /// What `value` is for: what its dictionary says that it is, and where that does not say, or
    /// it has none, `of`, which is what leads to it.
    fn by_kind(&self, value: &Object, of: SpaceUse) -> SpaceUse {
        value
            .as_dict()
            .and_then(|own| self.said(own, of))
            .unwrap_or(of)
    }

    /// What a dictionary, or the stream it is of, says that it is, `of` being what leads to it.
    fn said(&self, own: &Dict, of: SpaceUse) -> Option<SpaceUse> {
        // A page in small is an image, and no other.
        if of == SpaceUse::Thumbnails {
            return None;
        }
        let entry = |key: &[u8]| self.doc.resolve_key(own, self.doc.intern(key));
        let name = |key: &[u8]| {
            let value = entry(key);
            value.as_name().and_then(|name| self.doc.name_bytes(name))
        };
        let is_there = |key: &[u8]| own.contains_key(self.doc.intern(key));
        let kind = name(b"Type");
        match kind.as_deref().unwrap_or_default() {
            b"Font" | b"FontDescriptor" | b"CMap" | b"Encoding" => return Some(SpaceUse::Fonts),
            b"Metadata" => return Some(SpaceUse::Metadata),
            b"StructTreeRoot" | b"StructElem" => return Some(SpaceUse::Structure),
            b"Filespec" | b"F" | b"EmbeddedFile" => return Some(SpaceUse::Attachments),
            b"ExtGState" | b"Halftone" | b"OutputIntent" => return Some(SpaceUse::Graphics),
            b"Page" | b"Pages" | b"Catalog" | b"Outlines" | b"OCG" | b"OCMD" | b"Action" => {
                return Some(SpaceUse::Document);
            }
            _ => {}
        }
        if is_there(b"ShadingType") || is_there(b"FunctionType") || is_there(b"HalftoneType") {
            return Some(SpaceUse::Graphics);
        }
        match name(b"Subtype").as_deref().unwrap_or_default() {
            b"Image" => return Some(SpaceUse::Images),
            b"Widget" => return Some(SpaceUse::Forms),
            // The look of an annotation is a form too.
            b"Form" => {
                let is_a_look = matches!(of, SpaceUse::Annotations | SpaceUse::Forms);
                return Some(if is_a_look { of } else { SpaceUse::Content });
            }
            _ => {}
        }
        if is_there(b"FT") {
            return Some(SpaceUse::Forms);
        }
        match kind.as_deref() {
            Some(b"Annot") => Some(SpaceUse::Annotations),
            _ if is_there(b"PatternType") => Some(SpaceUse::Content),
            _ => None,
        }
    }
}

/// What the entry `key` of a dictionary that is for `of` is for, before it is known what stands
/// there.
fn by_key(key: &[u8], of: SpaceUse) -> SpaceUse {
    // What is in a font, in a page in small or in the structure is that, whatever it is called.
    if matches!(
        of,
        SpaceUse::Fonts | SpaceUse::Thumbnails | SpaceUse::Structure | SpaceUse::Attachments
    ) {
        return of;
    }
    match key {
        b"Thumb" => SpaceUse::Thumbnails,
        b"Contents" if of == SpaceUse::Document => SpaceUse::Content,
        b"Resources" if of == SpaceUse::Document => SpaceUse::Content,
        b"Font" => SpaceUse::Fonts,
        b"ColorSpace" | b"CS" | b"ExtGState" | b"Shading" | b"OutputIntents" | b"DefaultGray"
        | b"DefaultRGB" | b"DefaultCMYK" => SpaceUse::Graphics,
        b"Annots" => SpaceUse::Annotations,
        b"AcroForm" => SpaceUse::Forms,
        b"StructTreeRoot" => SpaceUse::Structure,
        b"EmbeddedFiles" | b"AF" | b"EF" => SpaceUse::Attachments,
        b"Metadata" => SpaceUse::Metadata,
        _ => of,
    }
}
