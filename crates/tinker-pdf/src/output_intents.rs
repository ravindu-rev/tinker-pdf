//! Output intents (ISO 32000-1 14.11.5): the catalog's, and since PDF 2.0 a
//! page's own.
//!
//! A reader of what the file says, and nothing more. The PDF/A validator
//! keeps its own reading in `pdfa/colour.rs`, which judges an intent against
//! the part it was claimed under; this one reports every intent whatever its
//! subtype, and judges none, so the two answer different questions and
//! neither is built on the other.
//!
//! Sources, since ISO 32000-2's text is not readable here: the Arlington
//! model's `PageObject` and `OutputIntents` tables (`tsv/latest`, at
//! `c48b363`) make `/OutputIntents` a 2.0 page entry, not inheritable, with
//! Table 401's keys; the PDF Association's `pdf20examples` (at `c20f2c1`)
//! carry a file whose page-level intent, in its own words, *"can override the
//! output intent for the document in the catalog"*. The keys that PDF 2.0 adds to an
//! intent are read by `output_intents/inks.rs`.

use std::sync::Arc;

use tinker_pdf_cos::{
    limits, CosDocument, Dict, MixingHints, ObjRef, Object, ProfileReference, Resolve,
};

use crate::copies::Copies;
use crate::resources::PageResources;
use crate::{Document, Page};

mod inks;

pub(crate) use inks::scope;
pub use inks::SpectralData;

/// How many bytes one [`Document::output_intents`] or
/// [`Page::output_intents`] listing may copy out of the document.
///
/// `MAX_ANNOTATION_BYTES`'s reason: `/OutputIntents` is read to
/// [`limits::MAX_ARRAY_LEN`] entries, every one of them may name the same
/// intent dictionary, and its `/Info` — or any of its four strings — may be
/// one indirect string as long as the file, copied once per entry. The
/// listing spends one budget, charged before each copy, and an entry it
/// cannot pay for reads as absent **and says so**:
/// [`OutputIntent::incomplete`].
///
/// A string costs its bytes before decoding and a name its bytes; of the lists
/// that PDF 2.0 adds an entry costs what it is held in as well, and a dot gain
/// what its function takes to work out.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 64 MiB |
/// | Any other fixture here: an archival intent's `/Info` and three names | under 1 KiB (estimate, not summed) |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **64 MiB** |
///
/// The three zeros are facts about what those paths write: none of them
/// writes an output intent unless it is asked for an archival profile, and
/// then one, whose strings are a condition's name and a sentence.
///
/// A document whose list was cut says so in its last intent, and this is what it was cut at:
///
/// ```
/// use tinker_pdf::{OutputIntent, MAX_OUTPUT_INTENT_BYTES};
///
/// let told = |intents: &[OutputIntent]| match intents.iter().any(|intent| intent.incomplete) {
///     true => format!("More than {} MB of them.", MAX_OUTPUT_INTENT_BYTES >> 20),
///     false => format!("{} of them.", intents.len()),
/// };
/// assert_eq!(told(&[]), "0 of them.");
/// ```
pub const MAX_OUTPUT_INTENT_BYTES: usize = 64 << 20;

/// One output intent dictionary (ISO 32000-1 14.11.5 Table 365).
///
/// Every field is what the dictionary says, or `None` where it says nothing
/// usable; nothing is defaulted, because an intent missing its required
/// `/OutputConditionIdentifier` and one stating it are different files.
///
/// What a document is made to be printed on:
///
/// ```
/// # use tinker_pdf::{ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace, Document};
/// # use tinker_pdf::{DocumentBuilder, SRGB_PROFILE};
/// use tinker_pdf::OutputIntent;
///
/// # let mut builder = DocumentBuilder::archival(ArchivalProfile {
/// #     part: ArchivalPart::Two,
/// #     level: Some(ArchivalLevel::B),
/// #     destination_profile: SRGB_PROFILE.to_vec(),
/// #     destination_space: DeviceSpace::Rgb,
/// #     output_condition: "sRGB".to_string(),
/// #     language: None,
/// # });
/// # builder.add_page(200.0, 100.0, |_| {});
/// let document = Document::open(builder.finish())?;
/// let intents: Vec<OutputIntent> = document.output_intents();
/// let intent = intents.first().ok_or("it does not say")?;
/// assert_eq!(intent.subtype.as_deref(), Some("GTS_PDFA1"));
/// assert_eq!(intent.output_condition_identifier.as_deref(), Some("sRGB"));
/// let profile = intent.destination_profile.ok_or("it only names it")?;
/// assert_eq!(document.cos().stream_decoded(profile)?, SRGB_PROFILE);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct OutputIntent {
    /// `/S`: `GTS_PDFX`, `GTS_PDFA1`, `ISO_PDFE1`, or another. `None` when
    /// it is absent or not a name.
    pub subtype: Option<String>,
    /// `/OutputConditionIdentifier`, which Table 365 requires.
    pub output_condition_identifier: Option<String>,
    /// `/OutputCondition`.
    pub output_condition: Option<String>,
    /// `/RegistryName`.
    pub registry_name: Option<String>,
    /// `/Info`.
    pub info: Option<String>,
    /// `/DestOutputProfile`, the ICC profile stream, by reference — read its
    /// bytes through [`Document::cos`]. A profile written directly rather
    /// than as Table 365's indirect stream names nothing and is `None`.
    pub destination_profile: Option<ObjRef>,
    /// That stream's `/N`: how many components its colour space has.
    pub components: Option<u32>,
    /// `/DestOutputProfileRef` (PDF 2.0): a profile that is not in the
    /// document, by what tells it from others.
    pub profile_reference: Option<ProfileReference>,
    /// `/MixingHints` (PDF 2.0): how the inks are laid over one another. The
    /// curve of a [`tinker_pdf_cos::DotGain`] has the function's own samples
    /// where it is a table of them along a tint, and otherwise what it gives
    /// for each tint of eight bits; one of no values is of a function that
    /// cannot be read. Nothing here that draws or proofs a page goes by them.
    pub mixing_hints: Option<MixingHints>,
    /// `/SpectralData` (PDF 2.0): what light each of some inks sends back.
    pub spectral_data: Vec<SpectralData>,
    /// Whether something this entry says was left unread because the listing
    /// had spent [`MAX_OUTPUT_INTENT_BYTES`]. The fields it would have filled
    /// read `None`, or are short of it; the profile and its `/N` are read
    /// regardless, because neither is a copy.
    pub incomplete: bool,
}

impl Document {
    /// The catalog's `/OutputIntents`, in the array's order (14.11.5).
    ///
    /// The document-wide intents: what every page's colours are meant for,
    /// unless a page says otherwise ([`Page::output_intents`]). An entry that
    /// is not a dictionary is skipped; empty when the catalog has none.
    ///
    /// A document that is made for no press at all:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// let document = Document::open(builder.finish())?;
    /// assert!(document.output_intents().is_empty(), "it is for whatever it is shown on");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn output_intents(&self) -> Vec<OutputIntent> {
        let doc = &self.inner;
        doc.catalog()
            .map(|catalog| all_of(doc, &catalog))
            .unwrap_or_default()
    }
}

impl Page {
    /// This page's own `/OutputIntents` (PDF 2.0), in the array's order.
    ///
    /// Empty for a page that states none, which is every page before 2.0:
    /// the page then has the catalog's ([`Document::output_intents`]).
    /// Read from the page itself only — the Arlington model does not make the
    /// entry inheritable, so a value on a `/Pages` node describes no page.
    ///
    /// **Not merged with the catalog's.** A page's intents override the
    /// document's for that page, as the PDF Association's example says; how
    /// the two combine when they name different subtypes is not in a source
    /// this build could read, so the two lists are handed back as written and
    /// the combination is the caller's.
    ///
    /// A cover that is printed on other paper than the pages in it:
    ///
    /// ```
    /// # use tinker_pdf::{DeviceSpace, Document, DocumentBuilder, NewOutputIntent, SRGB_PROFILE};
    /// # let mut builder = DocumentBuilder::with_version(2, 0);
    /// # let coated = NewOutputIntent::new(b"GTS_PDFX", "FOGRA51")
    /// #     .profile(SRGB_PROFILE.to_vec(), DeviceSpace::Rgb);
    /// # builder.add_page(200.0, 100.0, |page| assert!(page.output_intent(coated)));
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// let document = Document::open(builder.finish())?;
    /// let mut conditions = Vec::new();
    /// for page in document.pages() {
    ///     let intent = page.output_intents().into_iter().next();
    ///     conditions.push(intent.and_then(|intent| intent.output_condition_identifier));
    /// }
    /// assert_eq!(conditions, [Some("FOGRA51".to_string()), None]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn output_intents(&self) -> Vec<OutputIntent> {
        let doc = &self.doc;
        match doc.get(self.inner.reference) {
            Ok(object) => object
                .as_dict()
                .map(|dict| all_of(doc, dict))
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }
}

/// [`intents_in`], with what PDF 2.0 has an intent say of a profile elsewhere and
/// of its inks.
fn all_of(doc: &Arc<CosDocument>, holder: &Dict) -> Vec<OutputIntent> {
    if !holder.contains_key(doc.intern(b"OutputIntents")) {
        return Vec::new();
    }
    listed_in(doc, holder, Some(&scope(doc)))
}

/// The `/OutputIntents` array of `holder`, read, within
/// [`MAX_OUTPUT_INTENT_BYTES`], for what goes by the profiles: what an intent
/// says of a profile elsewhere and of its inks is left out.
pub(crate) fn intents_in(doc: &CosDocument, holder: &Dict) -> Vec<OutputIntent> {
    listed_in(doc, holder, None)
}

/// The intents of `holder`, and with a `scope` to read functions in all that they say.
fn listed_in(doc: &CosDocument, holder: &Dict, scope: Option<&PageResources>) -> Vec<OutputIntent> {
    let listed = doc.resolve_key(holder, doc.intern(b"OutputIntents"));
    let entries = listed.as_array().unwrap_or_default();
    let mut copies = Copies::new(crate::limits::of(doc).reading.max_output_intent_bytes);
    let entries = entries.iter().take(limits::MAX_ARRAY_LEN);
    entries
        .filter_map(|entry| intent_of(doc, entry, &mut copies, scope))
        .collect()
}

/// The output intent that `entry` of an `/OutputIntents` is, what it says charged to
/// `copies`. `None` for one that is no dictionary. What it says of a profile elsewhere and
/// of its inks is read with a `scope` ([`scope`]) to read functions in, and left out
/// without one.
pub(crate) fn intent_of(
    doc: &CosDocument,
    entry: &Object,
    copies: &mut Copies,
    scope: Option<&PageResources>,
) -> Option<OutputIntent> {
    let refused = copies.refused();
    let resolved = doc.resolve(entry);
    let intent = resolved.as_dict()?;
    let destination_profile = intent.get(doc.intern(b"DestOutputProfile"));
    let destination_profile = destination_profile.and_then(|profile| doc.object_named(profile));
    let components = destination_profile.and_then(|profile| {
        let stream = doc.get(profile).ok()?;
        let dict = stream.as_dict()?;
        let n = doc.resolve_key(dict, doc.intern(b"N")).as_int()?;
        u32::try_from(n).ok()
    });
    let subtype = copies.name(doc, intent, b"S");
    let output_condition_identifier = copies.text(doc, intent, b"OutputConditionIdentifier");
    let output_condition = copies.text(doc, intent, b"OutputCondition");
    let registry_name = copies.text(doc, intent, b"RegistryName");
    let info = copies.text(doc, intent, b"Info");
    let mut read = OutputIntent {
        subtype,
        output_condition_identifier,
        output_condition,
        registry_name,
        info,
        destination_profile,
        components,
        profile_reference: None,
        mixing_hints: None,
        spectral_data: Vec::new(),
        incomplete: copies.refused() > refused,
    };
    if let Some(scope) = scope {
        inks::Inks { doc, copies, scope }.add(intent, &mut read);
    }
    Some(read)
}

/// Which output intent proofs `page` for a workflow of `subtype`, or every
/// intent's workflow where none is named (`docs/design/icc.md`, "Which
/// output intent proofs a page"; 14.11.5), and its
/// `/OutputConditionIdentifier`.
///
/// The candidates of a list are its entries of that subtype, in array order.
/// The page's own `/OutputIntents` (PDF 2.0) are read first, and where they
/// hold a candidate they are the list used, the catalog's not read: "that
/// page-level output intent shall be used". A page whose intents are all of
/// other subtypes has none for this workflow, and the catalog's list is
/// used. In the list used, the first candidate carrying a
/// `/DestOutputProfile` proofs the page.
///
/// # Errors
///
/// With the first candidate's condition where there is one: no candidate in
/// either list ([`ProofUnavailable::NoOutputIntent`]), or none in the list
/// used carrying a profile ([`ProofUnavailable::NoDestinationProfile`]).
pub(crate) fn proofing(
    page: &Page,
    subtype: Option<&str>,
) -> Result<(ObjRef, Option<String>), (Option<String>, tinker_pdf_render::ProofUnavailable)> {
    let candidate = |intent: &OutputIntent| {
        subtype.is_none_or(|asked| intent.subtype.as_deref() == Some(asked))
    };
    let own = page.doc.get(page.inner.reference);
    let own = own.ok().and_then(|page| page.as_dict().cloned());
    let own = own
        .map(|own| intents_in(&page.doc, &own))
        .unwrap_or_default();
    let list = if own.iter().any(candidate) {
        own
    } else {
        let doc = &*page.doc;
        doc.catalog()
            .map(|catalog| intents_in(doc, &catalog))
            .unwrap_or_default()
    };
    let candidates: Vec<&OutputIntent> = list.iter().filter(|intent| candidate(intent)).collect();
    let Some(first) = candidates.first() else {
        return Err((None, tinker_pdf_render::ProofUnavailable::NoOutputIntent));
    };
    candidates
        .iter()
        .find_map(|intent| {
            intent
                .destination_profile
                .map(|profile| (profile, intent.output_condition_identifier.clone()))
        })
        .ok_or_else(|| {
            (
                first.output_condition_identifier.clone(),
                tinker_pdf_render::ProofUnavailable::NoDestinationProfile,
            )
        })
}
