//! A document that is there already, saved as one of ISO 19005's (PDF/A), by the profile that
//! the caller states.
//!
//! Feature documentation: `docs/features/pdfa.md`.
//!
//! The builder refuses what its profile does not have at the call that would have written it. A
//! document that is saved was drawn before, so it is the save that refuses: it writes the file as
//! the profile has it, reads it again and holds it to the part with the validator. What the
//! builder would have refused is named as the builder names it ([`ArchivalRefusal`]), with what
//! it never meets at the end of the same list, and the rest as the validator does. So a file that
//! this hands over says that it is of a flavour, and this build read it to its end and finds
//! nothing against it. One that it did not read to its end is no file either: a claim is one of
//! the whole ([`crate::judged`]).
//!
//! The rules the validator has of its own are asked of it and not written again here
//! ([`refusal_of`]). What stands beside them are those that `PDFA_STAGED` says it does not run,
//! and that the builder does ([`Reading`]).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::sync::Arc;

use tinker_pdf_cos::{
    decode_text_string, number_tree_lookup_of, pages, parse_date, ArchivalLevel, ArchivalPart,
    ArchivalProfile, ArchivalRefusal, CosDocument, CosError, DeviceSpace, Dict, DocumentEditor,
    Name, ObjRef, Object, Resolve,
};

use tinker_pdf_content::{Token, Tokenizer};

use crate::judged::{Judging, Unreached, UnreachedPart};
use crate::pdfa::{self, clauses, content, ConformanceFinding, FindingKind, Part, Raw};
use crate::write::{SaveOptions, Saved};
use crate::Document;

/// Why [`save_archival`] wrote no file: every reason there is, those of the standard's each with
/// its clause.
///
/// [`save_archival`]: crate::write::save_archival
///
/// A document whose fonts are not in it cannot be made one for an archive by a
/// save:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::write::{save_archival, NotArchival, SaveOptions};
/// use tinker_pdf::ArchivalRefusal;
/// # use tinker_pdf::{ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace, SRGB_PROFILE};
/// # let profile = ArchivalProfile {
/// #     part: ArchivalPart::Two,
/// #     level: Some(ArchivalLevel::B),
/// #     destination_profile: SRGB_PROFILE.to_vec(),
/// #     destination_space: DeviceSpace::Rgb,
/// #     output_condition: "sRGB".to_owned(),
/// #     language: None,
/// # };
///
/// let saved = save_archival(&mut document.editor(), &SaveOptions::default(), &profile);
/// let why: NotArchival = saved.err().ok_or("it was saved")?;
/// assert!(matches!(why.refusals[..], [ArchivalRefusal::UnembeddedFont { .. }]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotArchival {
    /// What the builder refuses to write under the profile ([`ArchivalRefusal`]), and what it
    /// never meets that the save refuses, each reason once. Where the profile has something
    /// against itself, a level that its part does not define for one, that alone.
    pub refusals: Vec<ArchivalRefusal>,
    /// What else [`Document::validate_pdfa`] finds against the file that was to be written.
    ///
    /// [`Document::validate_pdfa`]: crate::Document::validate_pdfa
    pub findings: Vec<ConformanceFinding>,
    /// What of the file that was to be written no rule was held to: it has its pages read more
    /// than a verdict does ([`MAX_JUDGED_MULTIPLE`]), or a stream whose filters do not give its
    /// data. It says nothing against the document, and the file would claim what nobody has
    /// looked at.
    ///
    /// [`MAX_JUDGED_MULTIPLE`]: crate::MAX_JUDGED_MULTIPLE
    pub unreached: Vec<Unreached>,
}

impl fmt::Display for NotArchival {
    /// Each reason on a line of its own, those that have a clause behind it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let refusals = self.refusals.iter().map(ToString::to_string);
        let findings = self.findings.iter().map(ToString::to_string);
        let unreached = self.unreached.iter();
        let unreached = unreached.map(|unreached| format!("no rule was held to {unreached}"));
        for (at, reason) in refusals.chain(findings).chain(unreached).enumerate() {
            let end = if at == 0 { "" } else { "\n" };
            write!(f, "{end}{reason}")?;
        }
        Ok(())
    }
}

impl std::error::Error for NotArchival {}

/// What has been found against a file so far.
#[derive(Default)]
struct Against {
    found: NotArchival,
    /// The refusals among it, for a document may bring about as many as it has pages.
    refused: HashSet<ArchivalRefusal>,
    /// Whether the document says it is of a later version than the part's files are of.
    is_later: bool,
}

impl Against {
    fn refuse(&mut self, refusal: ArchivalRefusal) {
        if self.refused.insert(refusal.clone()) {
            self.found.refusals.push(refusal);
        }
    }

    fn is_nothing(&self) -> bool {
        self.found.refusals.is_empty()
            && self.found.findings.is_empty()
            && self.found.unreached.is_empty()
    }
}

/// What a save under a profile hands the writer beside what every save does.
pub(crate) struct Claim<'a> {
    pub(crate) profile: &'a ArchivalProfile,
    /// The document's metadata, as the profile has it.
    pub(crate) packet: &'a [u8],
}

/// [`crate::write::save_archival`].
pub(crate) fn save(
    editor: &mut DocumentEditor,
    options: &SaveOptions,
    profile: &ArchivalProfile,
) -> Result<Saved, NotArchival> {
    save_within(editor, options, profile, None)
}

/// [`save`], where each walk of what holds the file to the part reads `most` bytes at most, where
/// that is given, and as many as a verdict's does where it is not.
fn save_within(
    editor: &mut DocumentEditor,
    options: &SaveOptions,
    profile: &ArchivalProfile,
    most: Option<u64>,
) -> Result<Saved, NotArchival> {
    let mut against = Against::default();
    if let Some(refusal) = profile.refusal() {
        against.refuse(refusal);
        return Err(against.found);
    }
    // What the passes of a save that is refused did to the document is taken back.
    editor.transaction(|editor| {
        if options.write.encrypts() {
            against.refuse(ArchivalRefusal::Encrypted);
        }
        let version = editor.declared_version();
        against.is_later = !has_version(profile.part, version);
        if against.is_later {
            against.refuse(ArchivalRefusal::LaterVersion { version });
        }
        let claim = editor.archival_packet(profile);
        let own = metadata(editor);
        let limits = &crate::limits::of(editor.document()).xml;
        let joined = |own: Vec<u8>| pdfa::xmp_joined::joined(&own, limits, &claim, profile.part);
        let packet = match own.map(joined) {
            None => claim,
            Some(Some(both)) => both,
            Some(None) => {
                against.refuse(ArchivalRefusal::UnreadableMetadata);
                claim
            }
        };
        let options = SaveOptions {
            write: profile.options(&options.write),
            ..options.clone()
        };
        let claim = Claim {
            profile,
            packet: &packet,
        };
        let saved = crate::write::save_claiming(editor, &options, Some(&claim));
        hold(&saved.bytes, profile, most, &mut against);
        match against.is_nothing() {
            true => Ok(saved),
            false => Err(against.found),
        }
    })
}

/// Whether a file of `part` may say that it is of PDF `version` (6.1.2): one of the versions 1.0
/// to 1.7 under parts 1 to 3, and of PDF 2.0 under part 4, which a document of an earlier one is
/// written as.
fn has_version(part: ArchivalPart, version: (u8, u8)) -> bool {
    match part {
        ArchivalPart::One | ArchivalPart::Two | ArchivalPart::Three => version <= (1, 7),
        ArchivalPart::Four => version <= (2, 0),
    }
}

/// The document's own packet, as the editor has it (14.3.2): empty where it is there and its
/// filters do not undo, which is no packet, and `None` where there is none.
fn metadata(editor: &DocumentEditor) -> Option<Vec<u8>> {
    let catalog = editor.catalog()?;
    let named = catalog.get(editor.intern(b"Metadata"))?;
    match editor.stream_decoded(editor.object_named(named)?) {
        Ok(packet) => Some(packet),
        Err(CosError::NotAStream(_)) => None,
        Err(_) => Some(Vec::new()),
    }
}

/// Adds to `against` what a file that was written under `profile`, `bytes`, has that it may not,
/// and what of it was not got to, by walks that read `most` bytes each where that is given.
fn hold(bytes: &[u8], profile: &ArchivalProfile, most: Option<u64>, against: &mut Against) {
    let Ok(document) = Document::open(bytes) else {
        // What cannot be read says nothing of itself, a flavour least of all.
        let part = Part::from_number(profile.part.number().into());
        let unread = Raw::file(clauses::METADATA, FindingKind::MetadataMissing);
        against.found.findings.push(unread.resolve(part));
        return;
    };
    let judging = match most {
        Some(most) => Judging::within(most, None),
        None => Judging::of(&document.inner, None),
    };
    let reading = Reading {
        doc: &document.inner,
        profile,
        judging: &judging,
    };
    reading.rest(against);
    let mut fonts = None;
    let mut dated = None;
    let (verdict, _) = pdfa::judge(&document, pdfa::Coverage::IMPLEMENTED, &judging);
    for finding in verdict.findings {
        let is_refused = match refusal_of(&finding.kind) {
            Refused::As(refusal) => {
                against.refuse(refusal);
                true
            }
            Refused::Fonts => {
                let fonts =
                    fonts.get_or_insert_with(|| pdfa::fonts::unembedded(&document.inner, &judging));
                let names = fonts.get_mut(&finding.object);
                // Two fonts that are no objects share the one whose content draws with them, and
                // the first finding of it is of the names of both.
                let refuse = |names: &mut BTreeSet<Vec<u8>>| {
                    for resource in std::mem::take(names) {
                        against.refuse(ArchivalRefusal::UnembeddedFont { resource });
                    }
                };
                names.map(refuse).is_some()
            }
            Refused::Information => *dated.get_or_insert_with(|| reading.dated(against)),
            Refused::Version => against.is_later,
            Refused::Not => false,
        };
        // What the builder has no name for is as the validator says it.
        if !is_refused {
            against.found.findings.push(finding);
        }
    }
    against.found.unreached = judging.unreached();
}

/// What a finding of the validator's is among the builder's refusals.
enum Refused {
    /// This one.
    As(ArchivalRefusal),
    /// One for each name that the font which is drawn with and has no program in the file has.
    Fonts,
    /// One for each entry of the information dictionary that part 4 does not have.
    Information,
    /// The document's version, where that is what the header says.
    Version,
    /// None: the builder writes nothing of the kind.
    Not,
}

fn refusal_of(kind: &FindingKind) -> Refused {
    let refusal = match kind {
        FindingKind::FontNotEmbedded { .. } => return Refused::Fonts,
        FindingKind::InfoDictionaryForbidden | FindingKind::InfoEntryForbidden { .. } => {
            return Refused::Information;
        }
        FindingKind::HeaderVersionNotInPart { .. } => return Refused::Version,
        FindingKind::TransparencyForbidden { feature } => {
            let features = ["Group", "SMask", "BM", "CA", "ca"];
            let feature = features.into_iter().find(|name| name == feature);
            feature.map(|feature| ArchivalRefusal::Transparency { feature })
        }
        FindingKind::DeviceColourNotInOutputIntent { space, .. } => match &**space {
            "DeviceGray" => Some(DeviceSpace::Gray),
            "DeviceRGB" => Some(DeviceSpace::Rgb),
            "DeviceCMYK" => Some(DeviceSpace::Cmyk),
            _ => None,
        }
        .map(|space| ArchivalRefusal::DeviceColour { space }),
        FindingKind::OptionalContentForbidden => Some(ArchivalRefusal::OptionalContent),
        FindingKind::EmbeddedFileForbidden => Some(ArchivalRefusal::AssociatedFile),
        FindingKind::SeparationsDisagree { colorant } => {
            let colorant = colorant.clone().into_bytes();
            Some(ArchivalRefusal::InconsistentSeparation { colorant })
        }
        FindingKind::ColorantUndescribed { colorant } => {
            let colorant = colorant.clone().into_bytes();
            Some(ArchivalRefusal::UndescribedColorant { colorant })
        }
        _ => None,
    };
    refusal.map_or(Refused::Not, Refused::As)
}

/// A file that was written under a profile, read for what the validator does not say of it yet.
struct Reading<'a> {
    doc: &'a Arc<CosDocument>,
    profile: &'a ArchivalProfile,
    /// How far its walks go, which is as far as the validator's do.
    judging: &'a Judging<'a>,
}

impl Reading<'_> {
    /// Every reason that the validator has no rule for yet, the document's as a whole before
    /// those of its pages.
    fn rest(&self, against: &mut Against) {
        let catalog = self.doc.catalog();
        let empty = Dict::new();
        let catalog = catalog.as_deref().unwrap_or(&empty);
        self.language(catalog, against);
        self.information(against);
        self.files(catalog, against);
        self.layers(catalog, against);
        self.images(against);
        self.tagging(catalog, against);
    }

    fn entry(&self, dict: &Dict, key: &[u8]) -> Arc<Object> {
        self.doc.resolve_key(dict, self.doc.intern(key))
    }

    /// 6.8.4: level A has the document's natural language.
    fn language(&self, catalog: &Dict, against: &mut Against) {
        let language = self.entry(catalog, b"Lang");
        let is_said = language
            .as_string()
            .is_some_and(|text| !text.bytes.is_empty());
        if self.profile.level == Some(ArchivalLevel::A) && !is_said {
            against.refuse(ArchivalRefusal::LanguageMissing);
        }
    }

    /// The information dictionary and its entries, by their keys.
    fn info(&self) -> Vec<(Vec<u8>, Arc<Object>)> {
        let info = self.doc.resolve_key(self.doc.trailer(), Name::INFO);
        let entries = info.as_dict().into_iter().flat_map(Dict::iter);
        let named = entries.filter_map(|(key, value)| {
            let value = self.doc.resolve(value);
            let key = self.doc.name_bytes(*key)?.to_vec();
            (!value.is_null()).then_some((key, value))
        });
        named.collect()
    }

    /// 6.7.3: what the packet says too it says of a text, and of a date that can be read. The
    /// builder is given no other.
    fn information(&self, against: &mut Against) {
        const TEXTS: [&[u8]; 6] = [
            b"Title",
            b"Author",
            b"Subject",
            b"Keywords",
            b"Creator",
            b"Producer",
        ];
        for (key, value) in self.info() {
            let text = value
                .as_string()
                .map(|text| decode_text_string(&text.bytes));
            let is_said = match key.as_slice() {
                b"CreationDate" | b"ModDate" => {
                    text.is_some_and(|text| text.is_empty() || parse_date(&text).is_some())
                }
                key => text.is_some() || !TEXTS.contains(&key),
            };
            if !is_said {
                against.refuse(ArchivalRefusal::InfoEntry { key });
            }
        }
    }

    /// ISO 19005-4 6.1.3: part 4 leaves the dictionary the date of the last change alone.
    /// Whether there is more in it.
    fn dated(&self, against: &mut Against) -> bool {
        let mut entries = self.info();
        entries.retain(|(key, _)| key != b"ModDate");
        let has_more = !entries.is_empty();
        for (key, _) in entries {
            against.refuse(ArchivalRefusal::InfoEntry { key });
        }
        has_more
    }

    /// 6.1.11: a file within the file, which part 3 has, and level F of part 4 where the
    /// document lists its files; part 2 and the rest of part 4 have one that is a PDF/A file
    /// itself, which nothing here looks at.
    fn files(&self, catalog: &Dict, against: &mut Against) {
        let names = self.entry(catalog, b"Names");
        let listed = names
            .as_dict()
            .map(|names| self.entry(names, b"EmbeddedFiles"));
        let is_listed = listed.is_some_and(|tree| !tree.is_null());
        let has_room = match self.profile.part {
            ArchivalPart::Three => true,
            ArchivalPart::Four => is_listed && self.profile.level == Some(ArchivalLevel::F),
            ArchivalPart::One | ArchivalPart::Two => false,
        };
        if !has_room && (is_listed || self.has_a_file()) {
            against.refuse(ArchivalRefusal::AssociatedFile);
        }
    }

    /// Whether a file specification anywhere has its file in the document (7.11.4).
    fn has_a_file(&self) -> bool {
        let mut is_there = false;
        self.each_dictionary(b"EF", |files| {
            is_there |= self.doc.resolve(files).as_dict().is_some();
        });
        is_there
    }

    /// Hands `read` what each dictionary of the file has for `key`, wherever it stands.
    fn each_dictionary(&self, key: &[u8], mut read: impl FnMut(&Object)) {
        let key = self.doc.intern(key);
        for (num, _) in self.doc.xref().iter() {
            let Ok(object) = self.doc.get(ObjRef::new(num, 0)) else {
                continue;
            };
            let mut within: Vec<&Object> = vec![&object];
            while let Some(object) = within.pop() {
                if let Some(dict) = object.as_dict() {
                    dict.get(key).into_iter().for_each(&mut read);
                    within.extend(dict.iter().map(|(_, value)| value));
                } else if let Some(items) = object.as_array() {
                    within.extend(items);
                }
            }
        }
    }

    /// ISO 19005-2 6.9: every way of showing the layers has a name that no other has, and an
    /// order that is there names each of them. Part 1 has no layers, which the validator says.
    fn layers(&self, catalog: &Dict, against: &mut Against) {
        let properties = self.entry(catalog, b"OCProperties");
        let Some(properties) = properties.as_dict() else {
            return;
        };
        if self.profile.part == ArchivalPart::One {
            return;
        }
        let mut left = MOST_LISTED;
        let layers = self.dictionaries_in(&self.entry(properties, b"OCGs"), &mut left);
        let layers = layers.unwrap_or_default();
        let others = self.entry(properties, b"Configs");
        let others = others.as_array().unwrap_or_default().iter();
        let others = others.map(|other| self.doc.resolve(other));
        let mut names = BTreeSet::new();
        let configurations = std::iter::once(self.entry(properties, b"D")).chain(others);
        for (at, configuration) in configurations.enumerate() {
            let Some(configuration) = configuration.as_dict() else {
                continue;
            };
            let name = self.entry(configuration, b"Name");
            let name = name.as_string().map(|name| decode_text_string(&name.bytes));
            let name = name.unwrap_or_default();
            if name.is_empty() || !names.insert(name.clone()) {
                against.refuse(ArchivalRefusal::LayerConfigurationName { name });
            }
            let order = self.entry(configuration, b"Order");
            if order.as_array().is_none() {
                continue;
            }
            let ordered = self.dictionaries_in(&order, &mut left);
            if ordered.is_none_or(|ordered| !layers.is_subset(&ordered)) {
                let configuration = at.checked_sub(1);
                against.refuse(ArchivalRefusal::LayerOrder { configuration });
            }
        }
    }

    /// The objects that `list` and the lists in it name, but for lists. `None` where there is
    /// no room `left` for as many as they have.
    fn dictionaries_in(&self, list: &Object, left: &mut usize) -> Option<BTreeSet<ObjRef>> {
        let (mut found, mut lists) = (BTreeSet::new(), BTreeSet::new());
        let mut within = vec![list.clone()];
        while let Some(object) = within.pop() {
            *left = left.checked_sub(1)?;
            let named = self.doc.object_named(&object);
            match &*self.doc.resolve(&object) {
                // A list that lists itself is followed once.
                Object::Array(items) if named.is_none_or(|named| lists.insert(named)) => {
                    within.extend(items.iter().cloned());
                }
                Object::Dict(_) => found.extend(named),
                _ => {}
            }
        }
        Some(found)
    }

    /// 6.2.4, and ISO 19005-2 6.2.8.3: an image as deep as the part has them, and one of JPEG
    /// 2000 that the part has as its file. What could be written as its samples has been.
    fn images(&self, against: &mut Against) {
        let is_first = self.profile.part == ArchivalPart::One;
        let is = |value: &Object, wanted: &[u8]| {
            let name = value.as_name().and_then(|name| self.doc.name_bytes(name));
            name.is_some_and(|name| *name == *wanted)
        };
        self.judging.begin();
        for (num, _) in self.doc.xref().iter() {
            let at = ObjRef::new(num, 0);
            if !self.judging.looks() {
                self.judging.miss(UnreachedPart::Objects, None, Some(at));
                break;
            }
            let object = self.doc.get(at);
            let Some(image) = object.as_deref().ok().and_then(Object::as_stream) else {
                continue;
            };
            if !is(&self.entry(&image.dict, b"Subtype"), b"Image") {
                continue;
            }
            let bits = self.entry(&image.dict, b"BitsPerComponent").as_int();
            if let Some(bits) = bits.filter(|bits| is_first && *bits > 8) {
                let bits = u8::try_from(bits).unwrap_or(u8::MAX);
                against.refuse(ArchivalRefusal::SampleDepth { bits });
            }
            let chain = self.entry(&image.dict, b"Filter");
            let last = match &*chain {
                Object::Array(items) => items.last().map(|last| self.doc.resolve(last)),
                _ => Some(Arc::clone(&chain)),
            };
            if last.is_some_and(|last| is(&last, b"JPXDecode")) {
                let file = self.doc.stream_image_input(at).unwrap_or_default();
                if !self.judging.takes(file.len()) {
                    self.judging.miss(UnreachedPart::Objects, None, Some(at));
                    break;
                }
                let refusal = self.profile.refusal_of_jpeg2000(&file);
                refusal
                    .into_iter()
                    .for_each(|refusal| against.refuse(refusal));
            }
        }
        if is_first {
            self.judging.begin();
            for content in self.contents() {
                let bytes = self.judging.decoded(self.doc, content, None);
                if self.judging.is_spent() {
                    self.judging
                        .miss(UnreachedPart::Content, None, Some(content));
                    break;
                }
                for bits in bytes
                    .map(|bytes| deep_inline_images(&bytes))
                    .unwrap_or_default()
                {
                    against.refuse(ArchivalRefusal::SampleDepth { bits });
                }
            }
        }
    }

    /// Every stream of content: what the pages draw, and what each form, tile and glyph of a Type
    /// 3 font does (7.8.2). Each is here once, whatever draws it.
    fn contents(&self) -> BTreeSet<ObjRef> {
        let mut streams: BTreeSet<ObjRef> = BTreeSet::new();
        let mut lists: BTreeSet<ObjRef> = BTreeSet::new();
        for page in pages::references(self.doc) {
            let page = self.doc.get(page).ok();
            let page = page.as_deref().and_then(Object::as_dict);
            let Some(contents) = page.and_then(|page| page.get(Name::CONTENTS)) else {
                continue;
            };
            let named = self.doc.object_named(contents);
            if named.is_some_and(|named| !lists.insert(named)) {
                continue;
            }
            match &*self.doc.resolve(contents) {
                Object::Array(items) => {
                    let items = items.iter();
                    streams.extend(items.filter_map(|item| self.doc.object_named(item)));
                }
                _ => streams.extend(named),
            }
        }
        for (num, _) in self.doc.xref().iter() {
            let at = ObjRef::new(num, 0);
            let object = self.doc.get(at).ok();
            let Some(stream) = object.as_deref().and_then(Object::as_stream) else {
                continue;
            };
            let kind = self.entry(&stream.dict, b"Subtype");
            let kind = kind.as_name().and_then(|kind| self.doc.name_bytes(kind));
            let is_a_tile = stream.dict.contains_key(self.doc.intern(b"PatternType"));
            if is_a_tile || kind.as_deref() == Some(b"Form") {
                streams.insert(at);
            }
        }
        self.each_dictionary(b"CharProcs", |glyphs| {
            let named = self.doc.object_named(glyphs);
            if named.is_some_and(|named| !lists.insert(named)) {
                return;
            }
            let glyphs = self.doc.resolve(glyphs);
            let glyphs = glyphs.as_dict().into_iter().flat_map(Dict::iter);
            streams.extend(glyphs.filter_map(|(_, glyph)| self.doc.object_named(glyph)));
        });
        streams
    }

    /// 6.8.2: at level A a page that shows something has a part in the document's structure,
    /// but for one that says that all it shows is no part of the document (14.8.2.2).
    fn tagging(&self, catalog: &Dict, against: &mut Against) {
        if self.profile.level != Some(ArchivalLevel::A) {
            return;
        }
        let root = self.entry(catalog, b"StructTreeRoot");
        let key = self.doc.intern(b"ParentTree");
        let parents = root.as_dict().and_then(|root| root.get(key));
        let mut parts = Parts {
            reading: self,
            parents: parents.unwrap_or(&Object::Null),
            numbers: BTreeMap::new(),
            lists: BTreeMap::new(),
        };
        // Whether a list of properties that content names has an item's number.
        let mut lists: content::Known<bool> = content::Known::default();

        let pages = pages::references(self.doc);
        let is_page: BTreeSet<ObjRef> = pages.iter().copied().collect();
        // The pages that something is painted on outside of what they mark.
        let mut loose: BTreeSet<ObjRef> = BTreeSet::new();
        // What is marked around an operator, and how much of it is an item or an artifact.
        let mut within: Vec<bool> = Vec::new();
        let mut marked = 0usize;
        let mut here = None;
        content::walk(self.doc, self.judging, &mut |op| {
            if here != Some(op.container) {
                // What a form paints, the page does with the operator that draws the form.
                if !is_page.contains(&op.container) {
                    return;
                }
                here = Some(op.container);
                within.clear();
                marked = 0;
            }
            match op.operator {
                b"BMC" | b"BDC" => {
                    let is_marked = self.is_marked(op, &mut lists);
                    within.push(is_marked);
                    marked += usize::from(is_marked);
                }
                b"EMC" => marked -= usize::from(within.pop() == Some(true)),
                name if paints(name)
                    && marked == 0
                    && !loose.contains(&op.container)
                    && (name != b"Do" || !parts.draws_an_item(op)) =>
                {
                    loose.insert(op.container);
                }
                _ => {}
            }
        });
        for (page, at) in pages.iter().enumerate() {
            if loose.contains(at) && !parts.has_a_part(*at) {
                against.refuse(ArchivalRefusal::UntaggedPage { page });
            }
        }
    }

    /// Whether what `op` marks is an item of the structure or an artifact, `lists` being what is
    /// known of the lists of properties.
    fn is_marked(&self, op: &content::Op<'_>, lists: &mut content::Known<bool>) -> bool {
        let is_name =
            |token: &Token, wanted: &[u8]| matches!(token, Token::Name(name) if name == wanted);
        let tag = op
            .operands
            .iter()
            .find(|token| matches!(token, Token::Name(_)));
        if tag.is_some_and(|tag| is_name(tag, b"Artifact")) {
            return true;
        }
        if op.operands.iter().any(|token| is_name(token, b"MCID")) {
            return true;
        }
        // The properties may be a resource, by its name.
        let known = op.name().and_then(|name| {
            lists.of(self.doc, op, Name::PROPERTIES, name, |list| {
                let list = self.doc.resolve(list);
                Some(list.as_dict()?.contains_key(self.doc.intern(b"MCID")))
            })
        });
        known == Some(&true)
    }
}

/// How many entries of the lists of layers are gone through: the orders of any number of
/// configurations may name one list.
const MOST_LISTED: usize = 1 << 22;

/// What of a document has a part in its structure, each question asked of it once.
struct Parts<'a> {
    reading: &'a Reading<'a>,
    /// The structure's parent tree (14.7.4.4).
    parents: &'a Object,
    /// Whether it has an element for a number.
    numbers: BTreeMap<i64, bool>,
    /// Whether it has one for an annotation of a list that is an object of its own.
    lists: BTreeMap<ObjRef, bool>,
}

impl Parts<'_> {
    /// Whether `op` draws an XObject that is an item of the structure itself, or whose own
    /// content marks some (14.7.4.3).
    fn draws_an_item(&mut self, op: &content::Op<'_>) -> bool {
        let drawn = op.drawn.map(|drawn| self.reading.doc.get(drawn.object));
        let drawn = drawn.and_then(Result::ok);
        let drawn = drawn.as_deref().and_then(Object::as_dict);
        drawn.is_some_and(|drawn| {
            self.is_an_item(drawn, b"StructParent") || self.is_an_item(drawn, b"StructParents")
        })
    }

    /// Whether the structure tree has a parent for something of the page `at`: for what it
    /// marks, or for an annotation of it (14.7.4.4).
    fn has_a_part(&mut self, at: ObjRef) -> bool {
        let doc = self.reading.doc;
        let page = doc.get(at).ok();
        let Some(page) = page.as_deref().and_then(Object::as_dict) else {
            return false;
        };
        if self.is_an_item(page, b"StructParents") {
            return true;
        }
        let Some(annotations) = page.get(doc.intern(b"Annots")) else {
            return false;
        };
        let named = doc.object_named(annotations);
        if let Some(known) = named.and_then(|named| self.lists.get(&named)) {
            return *known;
        }
        let annotations = doc.resolve(annotations);
        let mut annotations = annotations.as_array().unwrap_or_default().iter();
        let is_one = annotations.any(|annotation| {
            let annotation = doc.resolve(annotation);
            let annotation = annotation.as_dict();
            annotation.is_some_and(|own| self.is_an_item(own, b"StructParent"))
        });
        self.lists.extend(named.map(|named| (named, is_one)));
        is_one
    }

    /// Whether the number that `holder` has for `key` is one that the parent tree has an element
    /// for.
    fn is_an_item(&mut self, holder: &Dict, key: &[u8]) -> bool {
        let (doc, parents) = (self.reading.doc, self.parents);
        let Some(number) = self.reading.entry(holder, key).as_int() else {
            return false;
        };
        *self.numbers.entry(number).or_insert_with(|| {
            let parent = number_tree_lookup_of(&**doc, parents, number);
            parent.is_some_and(|parent| match &*doc.resolve(&parent) {
                Object::Array(items) => {
                    let mut items = items.iter();
                    items.any(|item| !doc.resolve(item).is_null())
                }
                Object::Dict(_) => true,
                _ => false,
            })
        })
    }
}

/// The bits of a sample of the images that stand in `content` itself (8.9.7) and that state more
/// than eight.
fn deep_inline_images(content: &[u8]) -> BTreeSet<u8> {
    let mut tokens = Tokenizer::new(content);
    let mut deep = BTreeSet::new();
    // What the parameters before an `ID` say.
    let (mut is_depth, mut stated) = (false, None);
    while let Some(token) = tokens.next_token() {
        match &token {
            Token::Operator(operator) => {
                if operator == b"ID" {
                    deep.extend(stated);
                    // Its data is none of the content's words.
                    let past = tokens.position() + content::skip_inline_image(tokens.rest());
                    tokens.seek(past);
                }
                stated = None;
            }
            Token::Number(bits) if is_depth && *bits > 8.0 => {
                stated = Some(if *bits < 255.0 { *bits as u8 } else { u8::MAX });
            }
            _ => {}
        }
        is_depth =
            matches!(&token, Token::Name(name) if name == b"BPC" || name == b"BitsPerComponent");
    }
    deep
}

/// Whether an operator puts something on the page (Table 51).
fn paints(operator: &[u8]) -> bool {
    matches!(
        operator,
        b"f" | b"F"
            | b"f*"
            | b"B"
            | b"B*"
            | b"b"
            | b"b*"
            | b"S"
            | b"s"
            | b"sh"
            | b"Do"
            | b"BI"
            | b"Tj"
            | b"TJ"
            | b"'"
            | b"\""
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::subset::tests_support::written_support::authored;
    use crate::DocumentBuilder;

    /// **A file that was not judged to its end is not handed over**, though nothing is wrong with
    /// it: the walks that hold it to the part are let read less here than its ten pages show, and
    /// the save says what they did not get to. As far as they go otherwise it is written.
    #[test]
    fn a_claim_that_was_not_judged_to_its_end_is_not_handed_over() {
        let mut builder = DocumentBuilder::new();
        for _ in 0..10 {
            builder.add_page(100.0, 100.0, |page| {
                page.raw("0.5 g 10 10 20 20 re f ".repeat(20).as_bytes());
            });
        }
        let document = Document::open(builder.finish()).expect("it opens");
        let profile = ArchivalProfile {
            part: ArchivalPart::Two,
            level: Some(ArchivalLevel::B),
            destination_profile: crate::SRGB_PROFILE.to_vec(),
            destination_space: DeviceSpace::Rgb,
            output_condition: "sRGB IEC 61966-2-1".to_string(),
            language: None,
        };
        let options = SaveOptions::default();
        let save = |most| save_within(&mut document.editor(), &options, &profile, most);
        let saved = save(None).expect("nothing is wrong with it");
        authored("a document of ten grey pages, archived", &saved.bytes);

        let refused = save(Some(1_500)).expect_err("it was not judged to its end");
        assert_eq!((&refused.refusals, &refused.findings), (&vec![], &vec![]));
        let content = Unreached {
            what: UnreachedPart::Content,
            page: Some(2),
            object: None,
        };
        assert!(refused.unreached.contains(&content), "{refused:?}");
        let told = refused.to_string();
        let line = "no rule was held to what page 3 and those after it draw";
        assert!(told.lines().any(|told| told == line), "{told}");
        assert_eq!(told.lines().count(), refused.unreached.len());
    }
}
