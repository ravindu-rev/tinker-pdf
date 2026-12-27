//! What a document has, category by category ([`Document::feature_report`]).
//!
//! A validator holds a document to a standard and says what is wrong with it. This says what
//! there is, right or wrong: what the document sets off and when, how it is locked, which files
//! it carries, its form, what it says of itself, its outline, its output intents, its pages and
//! its signatures. It is for whoever decides by that whether a file is taken in, what is taken
//! out of it, or which of a thousand are unlike the others, and does not want to know where in a
//! PDF each of those is kept.
//!
//! Each category is read by the reader the engine has for it, so an entry here is what
//! [`Document::form_fields`], [`Document::signatures`] and the others give of it. What the
//! report adds is where a thing is, its object and its page, and that it is told once however
//! many pages name it. Nothing is judged and nothing is run.
//!
//! ```
//! use tinker_pdf::feature_report::ActionTrigger;
//! use tinker_pdf::{Action, Document};
//!
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R /OpenAction << /S /JavaScript /JS (app.beep(0);) >> >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>
//! # endobj
//! # trailer
//! # << /Size 4 /Root 1 0 R >>
//! # %%EOF";
//! let report = Document::open(file)?.feature_report();
//! assert!(report.incomplete.is_empty(), "all of the document was read");
//! assert!(report.security.encryption.is_none());
//! assert_eq!(report.metadata.info.title, None);
//!
//! let [first] = &report.actions[..] else {
//!     panic!("one thing is set off");
//! };
//! assert_eq!(first.trigger, ActionTrigger::DocumentOpened);
//! assert!(matches!(first.actions[..], [Action::JavaScript(_)]));
//! # Ok::<(), tinker_pdf::OpenError>(())
//! ```
//!
//! # A document that is locked
//!
//! One that nothing has opened yet ([`Document::readable`]) is told no further than how it is
//! locked, which is in clear. Its texts are not what they say and its streams cannot be read, so
//! the report has nothing else of it, and says of every other category that it is incomplete.
//!
//! # How much of it is read
//!
//! Each reader has its own bounds, and what the report itself goes through is held as a verdict
//! is ([`MAX_JUDGED_MULTIPLE`](crate::MAX_JUDGED_MULTIPLE)). It copies as much of what its files
//! say, and of the entries of `/Info`, as a listing of associated files may
//! (`MAX_ASSOCIATED_FILE_BYTES`), and as much of its output intents as a listing of those
//! (`MAX_OUTPUT_INTENT_BYTES`). A category that is not all there is of it is in
//! [`FeatureReport::incomplete`].
//!
//! Feature documentation: `docs/features/document-model.md`.
//!
//! # What a document has
//!
//! A mail server lets no document through that does something by itself when it
//! is opened, or that carries a file:
//!
//! ```
//! # let file = br#"%PDF-1.7
//! # 1 0 obj <</Type/Catalog/Pages 2 0 R/OpenAction<</S/URI/URI(https://a.example/)>>
//! # /Names<</EmbeddedFiles<</Names[(plan.txt) 4 0 R]>>>>>> endobj
//! # 2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
//! # 3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Rotate 90>> endobj
//! # 4 0 obj <</Type/Filespec/F(plan.txt)/EF<</F 5 0 R>>>> endobj
//! # 5 0 obj <</Type/EmbeddedFile/Length 4>> stream
//! # Plan
//! # endstream endobj
//! # 6 0 obj <</Title(A plan)/Office(Rates)>> endobj
//! # trailer <</Root 1 0 R/Info 6 0 R>>"#;
//! # let document = tinker_pdf::Document::open(&file[..])?;
//! use tinker_pdf::feature_report::{ActionFeature, ActionTrigger, EmbeddedFileFeature};
//! use tinker_pdf::feature_report::{FeatureReport, FilePlace};
//!
//! let report: FeatureReport = document.feature_report();
//! let opens = |one: &&ActionFeature| one.trigger == ActionTrigger::DocumentOpened;
//! let opened = report.actions.iter().find(opens).ok_or("nothing happens")?;
//! assert_eq!(opened.actions.len(), 1);
//! let file: &EmbeddedFileFeature = &report.embedded_files[0];
//! assert_eq!(file.places, [FilePlace::Attached("plan.txt".to_owned())]);
//! // Nothing was left out for being too much.
//! assert!(report.incomplete.is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! An archive looks at what a document says of itself, and at how large its
//! pages are:
//!
//! ```
//! # let profile = tinker_pdf::ArchivalProfile {
//! #     part: tinker_pdf::ArchivalPart::Two,
//! #     level: Some(tinker_pdf::ArchivalLevel::B),
//! #     destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
//! #     destination_space: tinker_pdf::DeviceSpace::Rgb,
//! #     output_condition: "sRGB".to_owned(),
//! #     language: None,
//! # };
//! # let mut builder = tinker_pdf::DocumentBuilder::archival(profile);
//! # builder.set_info(b"Office", "Rates");
//! # builder.add_page(300.0, 200.0, |page| page.fill_rect(20.0, 20.0, 100.0, 60.0, 0.4));
//! # let document = tinker_pdf::Document::open(builder.finish_archival()?)?;
//! use tinker_pdf::feature_report::{InfoEntry, MetadataFeatures, OutputIntentFeature};
//! use tinker_pdf::feature_report::{PageFeature, XmpFeatures};
//!
//! let report = document.feature_report();
//! let said: &MetadataFeatures = &report.metadata;
//! let own: &InfoEntry = &said.other_info[0];
//! assert_eq!((own.key.as_str(), own.value.as_str()), ("Office", "Rates"));
//! let packet: &XmpFeatures = said.xmp.as_ref().ok_or("a packet")?;
//! let part = packet.properties.iter().find(|one| one.name.local == "part");
//! assert_eq!(part.and_then(|one| one.value.as_text()), Some("2"));
//! // Its colours are of no page's own, but of one space for all of it.
//! let colours: &OutputIntentFeature = &report.output_intents[0];
//! assert_eq!(colours.page, None);
//! let page: &PageFeature = &report.pages[0];
//! assert_eq!((page.media_box, page.rotation), ((0.0, 0.0, 300.0, 200.0), 0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A form and a table of contents, for a program that shows either beside the
//! pages:
//!
//! ```
//! # let open = |name: &str| {
//! #     let path = format!("{}/../../testdata/{name}", env!("CARGO_MANIFEST_DIR"));
//! #     let bytes = std::fs::read(path).expect("it is there");
//! #     tinker_pdf::Document::open(bytes).expect("it opens")
//! # };
//! # let (application, book) = (open("form-fields.pdf"), open("outline-3level.pdf"));
//! use tinker_pdf::feature_report::{FormFeatures, OutlineFeature};
//!
//! let report = application.feature_report();
//! let form: &FormFeatures = report.form.as_ref().ok_or("it has fields")?;
//! assert_eq!((form.fields.len(), form.has_xfa), (4, false));
//! let line = |one: &OutlineFeature| format!("{}{}", "  ".repeat(one.depth as usize), one.title);
//! let lines: Vec<String> = book.feature_report().outline.iter().map(line).collect();
//! assert_eq!(lines, ["Part One", "  Chapter 1", "    Section 1.1", "Part Two"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Of a document that is locked there is little to say, and the report has what
//! is missing:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
//! # let document = tinker_pdf::Document::open(std::fs::read(path)?)?;
//! use tinker_pdf::feature_report::{FeatureCategory, SecurityFeatures};
//!
//! let report = document.feature_report();
//! let security: &SecurityFeatures = &report.security;
//! assert!(security.encryption.is_some());
//! assert!(report.incomplete.contains(&FeatureCategory::Pages));
//! assert!(!report.incomplete.contains(&FeatureCategory::Security));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::mem::size_of;

use tinker_pdf_cos::pages::{self, PageBoundary};
use tinker_pdf_cos::{
    embedded_file_info, form, limits, outline, trees, Action, CosDocument, Date, Destination, Dict,
    EncryptedPayload, EncryptionReport, Field, FieldEvent, MarkInfo, Metadata, ObjRef, Object,
    OutlineItem, OutlineStyle, PageTransition, Rect, Resolver,
};

use crate::annotations::Annots;
use crate::associated_files::{file_of, AssociatedFile};
use crate::copies::{followed, value, Copies};
use crate::judged::Judging;
use crate::media::{AnnotationEvent, EVENTS};
use crate::output_intents::{self, intent_of, OutputIntent};
use crate::resources::PageResources;
use crate::signature::Signature;
use crate::structure::StructureWarning;
use crate::xmp::{XmpDefect, XmpEntry};
use crate::{Document, Permissions};

/// What a document has ([`Document::feature_report`]).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct FeatureReport {
    /// The version of PDF that it is of, as [`Document::pdf_version`] has it.
    pub version: String,
    /// What it sets off, and when (12.6): what is of the document first, then what its outline
    /// does, then page by page what the page and its annotations do, and then its fields.
    pub actions: Vec<ActionFeature>,
    /// How it is locked (7.6).
    pub security: SecurityFeatures,
    /// The files that it carries (7.11.4), in the order of the first place that has each.
    pub embedded_files: Vec<EmbeddedFileFeature>,
    /// Its interactive form (12.7), or `None` where it has none.
    pub form: Option<FormFeatures>,
    /// What it says of itself (14.3).
    pub metadata: MetadataFeatures,
    /// The entries of its outline (12.3.3), each before those under it.
    pub outline: Vec<OutlineFeature>,
    /// Its output intents (14.11.5), the document's before those of its pages.
    pub output_intents: Vec<OutputIntentFeature>,
    /// Its pages (7.7.3).
    pub pages: Vec<PageFeature>,
    /// Its signatures (12.8), as [`Document::signatures`] has them.
    pub signatures: Vec<Signature>,
    /// The categories that have not all there is, in a document that is locked or has more than
    /// is read of one. Where such a category has nothing of what is looked for, the document may
    /// still have it.
    pub incomplete: Vec<FeatureCategory>,
}

/// A category of a [`FeatureReport`], which each has a field for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum FeatureCategory {
    /// [`FeatureReport::actions`].
    Actions,
    /// [`FeatureReport::security`].
    Security,
    /// [`FeatureReport::embedded_files`].
    EmbeddedFiles,
    /// [`FeatureReport::form`].
    Form,
    /// [`FeatureReport::metadata`].
    Metadata,
    /// [`FeatureReport::outline`].
    Outline,
    /// [`FeatureReport::output_intents`].
    OutputIntents,
    /// [`FeatureReport::pages`].
    Pages,
    /// [`FeatureReport::signatures`].
    Signatures,
}

/// An action that a document has, with all that follows it (12.6.2).
///
/// It is told wherever the document has one, also where a viewer would do something else in its
/// place: the `/A` of a link that has a `/Dest` too, or the `/U` of a widget that has an `/A`. A
/// destination is no action, and is told only as what opening the document goes to; those of the
/// outline are in [`OutlineFeature::destination`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ActionFeature {
    /// What sets it off.
    pub trigger: ActionTrigger,
    /// What has it: the catalog, a page, an annotation, a field or an entry of the outline.
    /// `None` for one that is no object of its own, an annotation written into `/Annots`.
    pub reference: Option<ObjRef>,
    /// The page that it is on, from zero, of a page or of an annotation. An annotation that
    /// several pages list is on the first.
    pub page: Option<u32>,
    /// The actions, in the order in which they are performed ([`Document::action_chain`]).
    pub actions: Vec<Action>,
}

/// What sets an action off (12.6.3).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ActionTrigger {
    /// The document is opened: the catalog's `/OpenAction`.
    DocumentOpened,
    /// The document is opened, and its scripts are run in the order of their names: the one it
    /// has under this one in `/Names /JavaScript` (7.7.4).
    DocumentScript(String),
    /// The document is about to be closed: `/WC` of the catalog's `/AA` (Table 197).
    DocumentCloses,
    /// It is about to be saved: `/WS`.
    DocumentSaves,
    /// It has been saved: `/DS`.
    DocumentSaved,
    /// It is about to be printed: `/WP`.
    DocumentPrints,
    /// It has been printed: `/DP`.
    DocumentPrinted,
    /// An entry of the outline is activated: its `/A`.
    OutlineEntry,
    /// A page is opened: `/O` of its `/AA` (Table 195).
    PageOpened,
    /// It is closed: `/C`.
    PageClosed,
    /// Something happens at an annotation: its `/A` or its `/AA` (Table 194).
    Annotation(AnnotationEvent),
    /// Something is done to a field: its `/AA` (Table 196).
    Field(FieldEvent),
}

/// How a document is locked (7.6).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SecurityFeatures {
    /// How it is encrypted, or `None` where it is not.
    pub encryption: Option<EncryptionReport>,
    /// What whoever has it open may do with it, which is everything where nothing is encrypted.
    pub permissions: Permissions,
    /// The encrypted document that this one is the wrapper of ([`crate::wrapper`]).
    pub payload: Option<EncryptedPayload>,
}

/// A file that a document carries, or says that it does (7.11.4).
///
/// The files of the document's own list, those associated with it, with its structure, a page
/// or an annotation (ISO 32000-2, 14.13), and those of its file attachment annotations. A
/// medium's is [`Page::media`](crate::Page::media)'s, and one associated with what a page draws
/// [`Page::marked_content_associated_files`](crate::Page::marked_content_associated_files)'s.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EmbeddedFileFeature {
    /// Everywhere that the document has it, which is by one file specification.
    pub places: Vec<FilePlace>,
    /// What that says of it, and the stream that it is.
    /// [`Document::embedded_file_data`] has its bytes.
    pub file: AssociatedFile,
    /// When it was made: `/CreationDate` of the stream's `/Params`.
    pub created: Option<Date>,
    /// When it was last changed: `/ModDate`.
    pub modified: Option<Date>,
    /// The MD5 the stream states of it: `/CheckSum`.
    pub checksum: Option<Vec<u8>>,
}

/// Where a document has a file.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FilePlace {
    /// It is attached to the document, under this name of `/Names /EmbeddedFiles`.
    Attached(String),
    /// It is associated with the document: the catalog's `/AF`.
    Document,
    /// It is associated with the structure of the document: the structure tree root's `/AF`.
    Structure,
    /// It is associated with an element of the structure, which is no object of its own where
    /// this is `None`.
    StructureElement(Option<ObjRef>),
    /// It is associated with a page.
    Page {
        /// Which, from zero.
        index: u32,
    },
    /// It is associated with an annotation.
    Annotation {
        /// The page, from zero.
        page: u32,
        /// The annotation, or `None` for one written into `/Annots` itself.
        reference: Option<ObjRef>,
    },
    /// It is what a file attachment annotation has (12.5.6.15).
    FileAttachment {
        /// The page, from zero.
        page: u32,
        /// The annotation, or `None` for one written into `/Annots` itself.
        reference: Option<ObjRef>,
    },
}

/// The interactive form of a document (12.7.2).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct FormFeatures {
    /// Its fields, as [`Document::form_fields`] has them.
    pub fields: Vec<Field>,
    /// The fields that are calculated, in the order in which they are: `/CO`.
    pub calculation_order: Vec<ObjRef>,
    /// Whether it asks that every appearance be made again: `/NeedAppearances`.
    pub needs_appearances: bool,
    /// Whether it has a form in XML beside its fields, or in their place: `/XFA`.
    pub has_xfa: bool,
    /// Whether it says that the document has a signature field: bit 1 of `/SigFlags`.
    pub states_signatures: bool,
    /// Whether it says that a save has to append to the file, for the sake of its signatures:
    /// bit 2.
    pub is_append_only: bool,
}

/// What a document says of itself.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct MetadataFeatures {
    /// Its information dictionary (14.3.3), as [`Document::metadata`] has it.
    pub info: Metadata,
    /// What a producer put into that beside the entries that Table 317 has.
    pub other_info: Vec<InfoEntry>,
    /// Its XMP packet (14.3.2), or `None` where it has none.
    pub xmp: Option<XmpFeatures>,
    /// The language of its content, as [`Document::language`] has it.
    pub language: Option<String>,
    /// What it says of its tags, as [`Document::mark_info`] has it.
    pub mark_info: MarkInfo,
}

/// An entry of the information dictionary that the standard does not name (14.3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InfoEntry {
    /// Its key.
    pub key: String,
    /// Its value, which has to be a text: one that is none is not told.
    pub value: String,
}

/// What the XMP packet of a document says ([`Document::xmp`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct XmpFeatures {
    /// What it says that it is about, which is mostly nothing.
    pub about: String,
    /// Its properties, in their order.
    pub properties: Vec<XmpEntry>,
    /// What is not as XMP has it.
    pub defects: Vec<XmpDefect>,
}

/// An entry of the outline (12.3.3 Table 153).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct OutlineFeature {
    /// How many entries it is under.
    pub depth: u32,
    /// Its own object, by which [`FeatureReport::actions`] has the action that it is.
    pub reference: ObjRef,
    /// Its text.
    pub title: String,
    /// Where it goes, by its `/Dest` or its action. `None` where that is nowhere.
    pub destination: Option<Destination>,
    /// How its text is shown.
    pub style: OutlineStyle,
    /// Whether those under it are shown.
    pub open: bool,
}

/// An output intent of a document or of a page (14.11.5).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct OutputIntentFeature {
    /// The page that has it, from zero, or `None` for the document.
    pub page: Option<u32>,
    /// What it says.
    pub intent: OutputIntent,
}

/// A page (7.7.3.3 Table 30).
///
/// Its boxes are `(x0, y0, x1, y1)` in its default user space, before it is turned.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PageFeature {
    /// Its place among the pages, from zero.
    pub index: u32,
    /// Its own object.
    pub reference: ObjRef,
    /// Its label (12.4.2), or `None` in a document that labels no page.
    pub label: Option<String>,
    /// `/MediaBox`.
    pub media_box: (f64, f64, f64, f64),
    /// `/CropBox`, as much of it as is in the media box, which it is where there is none.
    pub crop_box: (f64, f64, f64, f64),
    /// `/BleedBox` (14.11.2), as much of it as is in the media box. `None`, as for the two after
    /// it, where the page states none, and it is the crop box.
    pub bleed_box: Option<(f64, f64, f64, f64)>,
    /// `/TrimBox`.
    pub trim_box: Option<(f64, f64, f64, f64)>,
    /// `/ArtBox`.
    pub art_box: Option<(f64, f64, f64, f64)>,
    /// How far it is turned clockwise to be shown: 0, 90, 180 or 270.
    pub rotation: u16,
    /// How many points one unit of its default user space is.
    pub user_unit: f64,
    /// How it comes to the screen in a presentation (12.4.4).
    pub transition: Option<PageTransition>,
    /// How many seconds it stays there.
    pub display_duration: Option<f64>,
    /// The picture that stands for it, its `/Thumb` (12.3.4).
    pub thumbnail: Option<ObjRef>,
}

impl Document {
    /// What the document has: what it sets off and when, how it is locked, which files it
    /// carries, its form, what it says of itself, its outline, its output intents, its pages
    /// and its signatures.
    ///
    /// The document is read for it, from its first page to its last. What there is more of than
    /// is read, and all but the first two of a document that is locked, is named in
    /// [`FeatureReport::incomplete`].
    ///
    /// ```
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = tinker_pdf::Document::open(std::fs::read(path)?)?;
    /// let report = document.feature_report();
    /// // A form that is to be filled in, and nothing that does something by itself.
    /// let form = report.form.as_ref().ok_or("it has a form")?;
    /// assert!(!form.fields.is_empty() && report.actions.is_empty());
    /// assert_eq!(report.pages.len() as u32, document.page_count());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn feature_report(&self) -> FeatureReport {
        Reading::of(self).report()
    }
}

/// What the catalog's `/AA` has something done at, and under which key (12.6.3 Table 197).
const OF_THE_DOCUMENT: [(ActionTrigger, &[u8]); 5] = [
    (ActionTrigger::DocumentCloses, b"WC"),
    (ActionTrigger::DocumentSaves, b"WS"),
    (ActionTrigger::DocumentSaved, b"DS"),
    (ActionTrigger::DocumentPrints, b"WP"),
    (ActionTrigger::DocumentPrinted, b"DP"),
];

/// What a page's `/AA` does (Table 195).
const OF_A_PAGE: [(ActionTrigger, &[u8]); 2] = [
    (ActionTrigger::PageOpened, b"O"),
    (ActionTrigger::PageClosed, b"C"),
];

/// What a document that is locked does not tell: everything but how it is.
const IN_CIPHER: [FeatureCategory; 8] = [
    FeatureCategory::Actions,
    FeatureCategory::EmbeddedFiles,
    FeatureCategory::Form,
    FeatureCategory::Metadata,
    FeatureCategory::Outline,
    FeatureCategory::OutputIntents,
    FeatureCategory::Pages,
    FeatureCategory::Signatures,
];

/// What the walk over the pages finds.
const PAGE_BY_PAGE: [FeatureCategory; 4] = [
    FeatureCategory::Actions,
    FeatureCategory::EmbeddedFiles,
    FeatureCategory::OutputIntents,
    FeatureCategory::Pages,
];

/// The entries of the information dictionary that [`Metadata`] has (Table 317).
const OF_THE_STANDARD: [&[u8]; 9] = [
    b"Title",
    b"Author",
    b"Subject",
    b"Keywords",
    b"Creator",
    b"Producer",
    b"CreationDate",
    b"ModDate",
    b"Trapped",
];

/// A report as it is read.
struct Reading<'d> {
    document: &'d Document,
    doc: &'d CosDocument,
    /// How much each walk may look at.
    judging: Judging<'d>,
    /// Reads every action, within one bound for all.
    resolver: Resolver<'d>,
    actions: Vec<ActionFeature>,
    files: Vec<EmbeddedFileFeature>,
    /// Which of the files a file specification is of that is an object of its own.
    specified: BTreeMap<ObjRef, usize>,
    /// What may be copied of the files, and of the entries of `/Info`.
    texts: Copies,
    intents: Vec<OutputIntentFeature>,
    /// What may be copied of the output intents.
    conditions: Copies,
    /// Where the functions are read that those name.
    functions: PageResources,
    incomplete: BTreeSet<FeatureCategory>,
}

impl<'d> Reading<'d> {
    fn of(document: &'d Document) -> Reading<'d> {
        let held = &crate::limits::of(&document.inner).reading;
        let copied = [held.max_associated_file_bytes, held.max_output_intent_bytes];
        Reading::within(document, Judging::of(&document.inner, None), copied)
    }

    /// One whose walks look at what `judging` lets them, and that copies as many bytes of the
    /// files and `/Info`, and as many of the output intents, as `copied` has.
    fn within(document: &'d Document, judging: Judging<'d>, copied: [usize; 2]) -> Reading<'d> {
        let doc = &*document.inner;
        let [texts, conditions] = copied.map(Copies::new);
        Reading {
            document,
            doc,
            judging,
            resolver: Resolver::new(doc),
            actions: Vec::new(),
            files: Vec::new(),
            specified: BTreeMap::new(),
            texts,
            intents: Vec::new(),
            conditions,
            functions: output_intents::scope(&document.inner),
            incomplete: BTreeSet::new(),
        }
    }

    fn report(mut self) -> FeatureReport {
        let document = self.document;
        let mut security = SecurityFeatures {
            encryption: document.encryption(),
            permissions: document.permissions(),
            payload: None,
        };
        if document.readable().is_err() {
            return FeatureReport {
                version: document.pdf_version(),
                actions: Vec::new(),
                security,
                embedded_files: Vec::new(),
                form: None,
                metadata: MetadataFeatures::default(),
                outline: Vec::new(),
                output_intents: Vec::new(),
                pages: Vec::new(),
                signatures: Vec::new(),
                incomplete: IN_CIPHER.to_vec(),
            };
        }
        security.payload = document.encrypted_payload();
        let metadata = self.metadata();
        self.document_wide();
        let outline = self.outline();
        let pages = self.pages();
        let form = self.form();
        self.structure();
        if self.resolver.is_cut() {
            self.cut(FeatureCategory::Actions);
        }
        if self.files.iter().any(|file| file.file.incomplete) {
            self.cut(FeatureCategory::EmbeddedFiles);
        }
        if self.intents.iter().any(|of| of.intent.incomplete) {
            self.cut(FeatureCategory::OutputIntents);
        }
        FeatureReport {
            version: document.pdf_version(),
            actions: self.actions,
            security,
            embedded_files: self.files,
            form,
            metadata,
            outline,
            output_intents: self.intents,
            pages,
            signatures: document.signatures(),
            incomplete: self.incomplete.into_iter().collect(),
        }
    }

    /// Says of a category that it has not all there is.
    fn cut(&mut self, category: FeatureCategory) {
        self.incomplete.insert(category);
    }

    /// Takes a look at one thing of the walk that is under way, which is for `categories`:
    /// whether it may.
    fn looks(&mut self, categories: &[FeatureCategory]) -> bool {
        let may = self.judging.looks();
        if !may {
            self.incomplete.extend(categories);
        }
        may
    }

    /// What the document says of itself.
    fn metadata(&mut self) -> MetadataFeatures {
        let document = self.document;
        let xmp = document.xmp().map(|packet| {
            if packet.is_cut() {
                self.cut(FeatureCategory::Metadata);
            }
            XmpFeatures {
                about: packet.about().to_owned(),
                properties: packet.properties().to_vec(),
                defects: packet.defects().to_vec(),
            }
        });
        MetadataFeatures {
            info: document.metadata(),
            other_info: self.other_info(),
            xmp,
            language: document.language(),
            mark_info: document.mark_info(),
        }
    }

    fn other_info(&mut self) -> Vec<InfoEntry> {
        let doc = self.doc;
        let mut entries = Vec::new();
        let info = outline::information_dictionary(doc);
        let info = info.as_ref().and_then(|info| info.as_dict());
        for (key, value) in info.into_iter().flat_map(Dict::iter) {
            let Some(key) = doc.name_bytes(*key) else {
                continue;
            };
            let mut held = None;
            let text = followed(doc, value, &mut held).as_string();
            let Some(text) = text.filter(|_| !OF_THE_STANDARD.contains(&&*key)) else {
                continue;
            };
            let size = size_of::<InfoEntry>() + key.len() + text.bytes.len();
            if !self.texts.charge(size) {
                self.cut(FeatureCategory::Metadata);
                break;
            }
            entries.push(InfoEntry {
                key: String::from_utf8_lossy(&key).into_owned(),
                value: tinker_pdf_cos::decode_text_string(&text.bytes),
            });
        }
        entries
    }

    /// What the catalog has: what it sets off, its files and its output intents.
    fn document_wide(&mut self) {
        let doc = self.doc;
        let Some(catalog) = doc.catalog() else {
            return;
        };
        let root = doc.trailer().get_ref(tinker_pdf_cos::Name::ROOT);
        if let Some(entry) = catalog.get(doc.intern(b"OpenAction")) {
            self.sets_off(ActionTrigger::DocumentOpened, root, None, entry);
        }
        self.judging.begin();
        let mut held = None;
        let names = value(doc, &catalog, b"Names", &mut held).and_then(Object::as_dict);
        if let Some(names) = names {
            for (name, entry) in self.named(names, b"JavaScript", FeatureCategory::Actions) {
                self.sets_off(ActionTrigger::DocumentScript(name), root, None, &entry);
            }
        }
        self.additional(&catalog, root, None, &OF_THE_DOCUMENT);
        if let Some(names) = names {
            for (name, entry) in self.named(names, b"EmbeddedFiles", FeatureCategory::EmbeddedFiles)
            {
                self.file(&entry, FilePlace::Attached(name));
            }
        }
        self.associated(&catalog, &FilePlace::Document);
        let mut held = None;
        let structure = value(doc, &catalog, b"StructTreeRoot", &mut held);
        if let Some(structure) = structure.and_then(Object::as_dict) {
            self.associated(structure, &FilePlace::Structure);
        }
        self.output_intents(&catalog, None);
    }

    /// The entries of the name tree that `names` has under `key` (7.7.4 Table 31), each looked
    /// at, for `category`.
    fn named(
        &mut self,
        names: &Dict,
        key: &[u8],
        category: FeatureCategory,
    ) -> Vec<(String, Object)> {
        let doc = self.doc;
        let Some(tree) = names.get(doc.intern(key)) else {
            return Vec::new();
        };
        let whole = trees::whole_name_tree_of(doc, tree);
        let entries = whole.unwrap_or_else(|| {
            self.cut(category);
            trees::name_tree_of(doc, tree)
        });
        let looked = entries.into_iter().take_while(|_| self.looks(&[category]));
        looked
            .map(|(name, entry)| (tinker_pdf_cos::decode_text_string(&name), entry))
            .collect()
    }

    /// Adds what `entry` is, an action, or a destination where the document is opened.
    fn sets_off(
        &mut self,
        trigger: ActionTrigger,
        reference: Option<ObjRef>,
        page: Option<u32>,
        entry: &Object,
    ) {
        let mut held = None;
        let is_action = followed(self.doc, entry, &mut held).as_dict().is_some();
        if !is_action && trigger != ActionTrigger::DocumentOpened {
            return;
        }
        let actions = self.resolver.chain(entry);
        if !actions.is_empty() {
            self.actions.push(ActionFeature {
                trigger,
                reference,
                page,
                actions,
            });
        }
    }

    /// Adds what the `/AA` of `holder`, which is `reference`, does at each of `events`.
    fn additional(
        &mut self,
        holder: &Dict,
        reference: Option<ObjRef>,
        page: Option<u32>,
        events: &[(ActionTrigger, &[u8])],
    ) {
        let doc = self.doc;
        let mut held = None;
        let Some(actions) = value(doc, holder, b"AA", &mut held).and_then(Object::as_dict) else {
            return;
        };
        for (trigger, key) in events {
            if let Some(entry) = actions.get(doc.intern(key)) {
                self.sets_off(trigger.clone(), reference, page, entry);
            }
        }
    }

    /// Adds the files of the `/AF` of `holder`, which has them at `place`.
    fn associated(&mut self, holder: &Dict, place: &FilePlace) {
        let mut held = None;
        let files = value(self.doc, holder, b"AF", &mut held).and_then(Object::as_array);
        for entry in files.unwrap_or_default().iter().take(limits::MAX_ARRAY_LEN) {
            if !self.looks(&[FeatureCategory::EmbeddedFiles]) {
                return;
            }
            self.file(entry, place.clone());
        }
    }

    /// Adds the file that `entry`, a file specification, is of, or says of one that is there
    /// already that it is at `place` too.
    fn file(&mut self, entry: &Object, place: FilePlace) {
        let known = entry.as_objref().and_then(|own| self.specified.get(&own));
        if let Some(file) = known.and_then(|at| self.files.get_mut(*at)) {
            file.places.push(place);
            return;
        }
        if !self.texts.charge(size_of::<EmbeddedFileFeature>()) {
            self.cut(FeatureCategory::EmbeddedFiles);
            return;
        }
        if let Some(file) = file_of(self.doc, entry, &mut self.texts) {
            self.is_at(file, place);
        }
    }

    /// Adds `file`, or says of it that it is at `place` too.
    fn is_at(&mut self, mut file: AssociatedFile, place: FilePlace) {
        let known = file.specification.and_then(|own| self.specified.get(&own));
        if let Some(file) = known.and_then(|at| self.files.get_mut(*at)) {
            file.places.push(place);
            return;
        }
        // What a stream says has no more room than the texts of its file have.
        let stream = file.stream.filter(|_| !self.texts.is_spent());
        let said = stream.and_then(|stream| embedded_file_info(self.doc, stream));
        let said = said.unwrap_or_default();
        let length = said.checksum.as_ref().map_or(0, Vec::len);
        let length = length + said.mime_type.as_ref().map_or(0, String::len);
        let is_paid = self.texts.spend(length);
        file.incomplete |= !is_paid || (file.stream.is_some() && stream.is_none());
        self.specified
            .extend(file.specification.map(|own| (own, self.files.len())));
        self.files.push(EmbeddedFileFeature {
            places: vec![place],
            file,
            created: said.created,
            modified: said.modified,
            checksum: said.checksum.filter(|_| is_paid),
        });
    }

    /// Adds the output intents that `holder` has, the catalog or a page.
    fn output_intents(&mut self, holder: &Dict, page: Option<u32>) {
        let doc = self.doc;
        let mut held = None;
        let intents = value(doc, holder, b"OutputIntents", &mut held).and_then(Object::as_array);
        for entry in intents
            .unwrap_or_default()
            .iter()
            .take(limits::MAX_ARRAY_LEN)
        {
            let may = self.looks(&[FeatureCategory::OutputIntents]);
            if !may || !self.conditions.charge(size_of::<OutputIntentFeature>()) {
                self.cut(FeatureCategory::OutputIntents);
                return;
            }
            let intent = intent_of(doc, entry, &mut self.conditions, Some(&self.functions));
            self.intents
                .extend(intent.map(|intent| OutputIntentFeature { page, intent }));
        }
    }

    /// The outline, and what its entries set off.
    fn outline(&mut self) -> Vec<OutlineFeature> {
        let doc = self.doc;
        let (items, references, is_cut) = outline::outline_and_cut(doc);
        if is_cut {
            self.cut(FeatureCategory::Actions);
            self.cut(FeatureCategory::Outline);
        }
        self.judging.begin();
        for reference in &references {
            if !self.looks(&[FeatureCategory::Actions]) {
                break;
            }
            let entry = doc.get(*reference).ok();
            let action = entry.as_ref().and_then(|entry| {
                let entry = entry.as_dict()?;
                entry.get(doc.intern(b"A"))
            });
            if let Some(action) = action {
                self.sets_off(ActionTrigger::OutlineEntry, Some(*reference), None, action);
            }
        }
        let mut entries = Vec::with_capacity(references.len());
        entries_of(items, 0, &mut references.into_iter(), &mut entries);
        entries
    }

    /// The pages, and what they and their annotations have.
    fn pages(&mut self) -> Vec<PageFeature> {
        let doc = self.doc;
        let (pages, is_cut) = pages::collect_and_cut(doc, None);
        if is_cut {
            self.incomplete.extend(PAGE_BY_PAGE);
        }
        let count = u32::try_from(pages.len()).unwrap_or(u32::MAX);
        let (labels, is_cut) = outline::page_labels_and_cut(doc, count);
        if is_cut {
            self.cut(FeatureCategory::Pages);
        }
        let mut labels = labels.into_iter();
        // An annotation is one page's (12.5.2), and is told once, of the first that lists it.
        let (mut lists, mut met) = (BTreeSet::new(), BTreeSet::new());
        let mut told = Vec::with_capacity(pages.len());
        self.judging.begin();
        for page in pages {
            let label = labels.next();
            if !self.looks(&PAGE_BY_PAGE) {
                break;
            }
            let (index, own) = (page.index, Some(page.reference));
            let object = doc.get(page.reference).ok();
            let none = Dict::default();
            let dict = object.as_ref().and_then(|object| object.as_dict());
            let dict = dict.unwrap_or(&none);
            told.push(page_feature(doc, &page, dict, label));
            self.additional(dict, own, Some(index), &OF_A_PAGE);
            self.associated(dict, &FilePlace::Page { index });
            self.output_intents(dict, Some(index));

            let annotations = Annots::of(doc, page.reference);
            let is_new = |list: ObjRef| lists.insert(list);
            if !annotations.object().is_none_or(is_new) {
                continue;
            }
            for entry in annotations.entries().iter().take(limits::MAX_ARRAY_LEN) {
                let may = self.looks(&[FeatureCategory::Actions, FeatureCategory::EmbeddedFiles]);
                if !may {
                    break;
                }
                let own = entry.as_objref();
                if own.is_none_or(|own| met.insert(own)) {
                    self.annotation(entry, own, index);
                }
            }
        }
        told
    }

    /// What the annotation that `entry` of a page's `/Annots` is sets off, and its files.
    fn annotation(&mut self, entry: &Object, reference: Option<ObjRef>, page: u32) {
        let doc = self.doc;
        let mut held = None;
        let Some(annotation) = followed(doc, entry, &mut held).as_dict() else {
            return;
        };
        if let Some(action) = annotation.get(doc.intern(b"A")) {
            let trigger = ActionTrigger::Annotation(AnnotationEvent::Activated);
            self.sets_off(trigger, reference, Some(page), action);
        }
        let events = EVENTS.map(|(event, key)| (ActionTrigger::Annotation(event), key));
        self.additional(annotation, reference, Some(page), &events);
        self.associated(annotation, &FilePlace::Annotation { page, reference });
        let subtype = doc.resolve_key(annotation, doc.intern(b"Subtype"));
        let subtype = subtype.as_name().and_then(|name| doc.name_bytes(name));
        if subtype.as_deref() == Some(b"FileAttachment") {
            if let Some(file) = annotation.get(doc.intern(b"FS")) {
                self.file(file, FilePlace::FileAttachment { page, reference });
            }
        }
    }

    /// The form, and what its fields set off.
    fn form(&mut self) -> Option<FormFeatures> {
        let doc = self.doc;
        let form = form::acro_form(doc)?;
        let (fields, is_cut) = form::fields_and_cut(doc);
        if is_cut {
            self.cut(FeatureCategory::Actions);
            self.cut(FeatureCategory::Form);
            self.cut(FeatureCategory::Signatures);
        }
        let events = FieldEvent::ALL.into_iter();
        let events = events.filter(|event| event.is_of_the_field());
        let events = events.map(|event| (ActionTrigger::Field(event), event.key()));
        let events: Vec<_> = events.collect();
        self.judging.begin();
        for field in &fields {
            if !self.looks(&[FeatureCategory::Actions]) {
                break;
            }
            let object = doc.get(field.reference).ok();
            if let Some(dict) = object.as_ref().and_then(|object| object.as_dict()) {
                self.additional(dict, Some(field.reference), None, &events);
            }
        }
        let flags = doc.resolve_key(&form, doc.intern(b"SigFlags")).as_int();
        let flags = flags.unwrap_or(0);
        Some(FormFeatures {
            fields,
            calculation_order: form::calculation_order(doc),
            needs_appearances: form::needs_appearances(doc),
            has_xfa: !doc.resolve_key(&form, doc.intern(b"XFA")).is_null(),
            states_signatures: flags & 1 != 0,
            is_append_only: flags & 2 != 0,
        })
    }

    /// The files that are associated with the elements of the structure.
    fn structure(&mut self) {
        let Some(tree) = self.document.structure() else {
            return;
        };
        let is_cut = |warning: &StructureWarning| {
            matches!(
                warning,
                StructureWarning::DepthCapped { .. }
                    | StructureWarning::ElementCapped
                    | StructureWarning::EntriesCapped
                    | StructureWarning::ValuesCapped
                    | StructureWarning::BytesCapped { .. }
                    | StructureWarning::KidsCapped { .. }
            )
        };
        if tree.warnings.iter().any(is_cut) {
            self.cut(FeatureCategory::EmbeddedFiles);
        }
        for element in tree.elements() {
            for file in &element.associated_files {
                let place = FilePlace::StructureElement(element.reference);
                self.is_at(file.clone(), place);
            }
        }
    }
}

/// Adds `items`, which are under `depth` others, to `out`, each with the next of `references` and
/// before those under it.
fn entries_of(
    items: Vec<OutlineItem>,
    depth: u32,
    references: &mut std::vec::IntoIter<ObjRef>,
    out: &mut Vec<OutlineFeature>,
) {
    for item in items {
        let Some(reference) = references.next() else {
            return;
        };
        out.push(OutlineFeature {
            depth,
            reference,
            title: item.title,
            destination: item.destination,
            style: item.style,
            open: item.open,
        });
        entries_of(item.children, depth + 1, references, out);
    }
}

/// What there is of `page`, whose own dictionary is `dict`.
fn page_feature(
    doc: &CosDocument,
    page: &pages::Page,
    dict: &Dict,
    label: Option<String>,
) -> PageFeature {
    let corners = |rect: Rect| (rect.x0, rect.y0, rect.x1, rect.y1);
    let stated = |boundary: PageBoundary| {
        let own = Rect::read(doc, dict, doc.intern(boundary.key()));
        own.map(|_| corners(page.boundary(boundary)))
    };
    PageFeature {
        index: page.index,
        reference: page.reference,
        label,
        media_box: corners(page.media_box),
        crop_box: corners(page.crop_box),
        bleed_box: stated(PageBoundary::BleedBox),
        trim_box: stated(PageBoundary::TrimBox),
        art_box: stated(PageBoundary::ArtBox),
        rotation: page.rotation,
        user_unit: page.user_unit,
        transition: tinker_pdf_cos::transition::page_transition(doc, page.reference),
        display_duration: tinker_pdf_cos::transition::page_duration(doc, page.reference),
        thumbnail: dict.get_ref(doc.intern(b"Thumb")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::associated_files::MAX_ASSOCIATED_FILE_BYTES;
    use crate::judged::LOOK;
    use crate::output_intents::MAX_OUTPUT_INTENT_BYTES;

    /// Everything that may be copied.
    const ALL: [usize; 2] = [MAX_ASSOCIATED_FILE_BYTES, MAX_OUTPUT_INTENT_BYTES];

    /// A document of four pages that each have a file, an output intent and an annotation that
    /// sets something off, and whose information dictionary has two entries of the producer's.
    /// What each of these says is a hundred bytes long and is one string for all.
    fn document() -> Document {
        let long = "x".repeat(100);
        let mut file = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Info 3 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [10 0 R 11 0 R 12 0 R 13 0 R] /Count 4 \
             /MediaBox [0 0 9 9] >>\nendobj\n\
             3 0 obj\n<< /First 4 0 R /Second 4 0 R >>\nendobj\n\
             4 0 obj\n({long})\nendobj\n"
        );
        for page in 10..14 {
            let (file_of_it, note) = (page + 10, page + 20);
            file += &format!(
                "{page} 0 obj\n<< /Type /Page /Parent 2 0 R /AF [{file_of_it} 0 R] \
                 /Annots [{note} 0 R] /OutputIntents [<< /S /GTS_PDFX /Info 4 0 R >>] >>\n\
                 endobj\n\
                 {file_of_it} 0 obj\n<< /Type /Filespec /F (f) /Desc 4 0 R >>\nendobj\n\
                 {note} 0 obj\n<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] \
                 /A << /S /Named /N /NextPage >> >>\nendobj\n"
            );
        }
        file += "trailer\n<< /Size 34 /Root 1 0 R >>\n%%EOF\n";
        Document::open(file.into_bytes()).expect("it opens")
    }

    /// How many pages, actions, files, output intents and entries of `/Info` a report has.
    fn counted(report: &FeatureReport) -> [usize; 5] {
        [
            report.pages.len(),
            report.actions.len(),
            report.embedded_files.len(),
            report.output_intents.len(),
            report.metadata.other_info.len(),
        ]
    }

    /// **A walk that has looked at all it may stops, and every category it was for says that it
    /// is incomplete.** A page here is looked at, and so are its file, its output intent and its
    /// annotation: four looks each, and sixteen for all that there is.
    #[test]
    fn a_report_that_stops_says_of_what_it_did() {
        let document = document();
        let report = |looks: usize| {
            let judging = Judging::within((looks * LOOK) as u64, None);
            Reading::within(&document, judging, ALL).report()
        };
        let whole = report(16);
        assert_eq!(
            (counted(&whole), &whole.incomplete[..]),
            ([4, 4, 4, 4, 2], &[][..])
        );
        assert_eq!(
            format!("{whole:?}"),
            format!("{:?}", document.feature_report())
        );

        for (looks, had) in [
            (15, [4, 3, 4, 4, 2]),
            (14, [4, 3, 4, 3, 2]),
            (13, [4, 3, 3, 3, 2]),
            (12, [3, 3, 3, 3, 2]),
            (1, [1, 0, 0, 0, 2]),
            (0, [0, 0, 0, 0, 2]),
        ] {
            let cut = report(looks);
            assert_eq!(counted(&cut), had, "{looks} looks");
            assert!(
                cut.incomplete.contains(&FeatureCategory::Actions),
                "{looks} looks"
            );
            // What a page has is looked at after it.
            let of_the_page = cut.incomplete.contains(&FeatureCategory::Pages);
            assert_eq!(of_the_page, looks < 13, "{looks} looks");
        }
    }

    /// **What many things say with one string is copied for each within a bound**, and what there
    /// was no room for is not taken for something that was not said.
    #[test]
    fn what_a_report_copies_is_bounded_and_told() {
        let document = document();
        let report = |copied: [usize; 2]| {
            Reading::within(&document, Judging::of(&document.inner, None), copied).report()
        };
        // Two entries of `/Info` with their keys, and one file with its name.
        let entries = 2 * (size_of::<InfoEntry>() + 100) + b"FirstSecond".len();
        let file = size_of::<EmbeddedFileFeature>() + 1;

        let one = report([entries + file + 100, ALL[1]]);
        assert_eq!(one.incomplete, [FeatureCategory::EmbeddedFiles]);
        assert_eq!(counted(&one), [4, 4, 1, 4, 2]);
        assert!(!one.embedded_files[0].file.incomplete);

        let nameless = report([entries + file + 99, ALL[1]]);
        assert_eq!(nameless.incomplete, [FeatureCategory::EmbeddedFiles]);
        let [first] = &nameless.embedded_files[..] else {
            panic!("{:?}", nameless.embedded_files);
        };
        assert_eq!(first.file.filename.as_deref(), Some("f"));
        assert_eq!(
            (&first.file.description, first.file.incomplete),
            (&None, true)
        );

        let one_entry = report([entries - 1, ALL[1]]);
        let metadata = FeatureCategory::Metadata;
        assert_eq!(one_entry.metadata.other_info.len(), 1);
        assert!(one_entry.incomplete.contains(&metadata));

        let intent = size_of::<OutputIntentFeature>() + b"GTS_PDFX".len();
        let intents = report([ALL[0], intent + 100]);
        assert_eq!(intents.incomplete, [FeatureCategory::OutputIntents]);
        assert_eq!(counted(&intents), [4, 4, 4, 1, 2]);
    }
}
