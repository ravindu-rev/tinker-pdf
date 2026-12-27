//! Media overlays: a book's narration, and which part of its text each clip of
//! it reads (EPUB 3.3 §9).
//!
//! Feature documentation: `docs/features/epub.md`, *Media overlays*.
//!
//! A content document names an overlay document in its manifest item, and that is
//! a sequence of `par`s: a reference to an element of the text, and a clip of an
//! audio file that is heard while it is shown. [`MediaOverlays::read`] gives them
//! in the order that they are played in, their times in seconds and their
//! references as paths in the container, each with whether the book has what it
//! names, and says of all that it could not read or find which overlay it is in.
//!
//! Nothing here plays anything, and no page of a book says what is in its
//! overlays: they are for a host that has both.
//!
//! # A narration, read
//!
//! What is heard, and from when to when, while a part of a chapter is shown:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # fn rewritten(
//! #     file: &[u8],
//! #     change: impl Fn(&str, &str) -> String,
//! #     more: &[(&str, &[u8])],
//! # ) -> Vec<u8> {
//! #     let limits = tinker_pdf_zip::Limits::DEFAULT;
//! #     let mut from = tinker_pdf_zip::Archive::open(file, &limits).expect("a ZIP");
//! #     let mut to = Writer::new(Vec::new());
//! #     for at in 0..from.entries().len() {
//! #         let name = from.entries()[at].name.clone();
//! #         let data = from.read(at).expect("an entry").into_owned();
//! #         let data = match std::str::from_utf8(&data) {
//! #             Ok(text) => change(&name, text).into_bytes(),
//! #             Err(_) => data,
//! #         };
//! #         to.add(&name, &data, &EntryOptions::STORED).expect("it is added");
//! #     }
//! #     for (name, data) in more {
//! #         to.add(name, data, &EntryOptions::STORED).expect("it is added");
//! #     }
//! #     to.finish().expect("it is written")
//! # }
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
//! # let file = std::fs::read(path)?;
//! # let file = rewritten(
//! #     &file,
//! #     |name, text| match name {
//! #         "EPUB/package.opf" => text
//! #             .replace(r#"id="two""#, r#"id="two" media-overlay="read""#)
//! #             .replace(
//! #                 "</manifest>",
//! #                 concat!(
//! #                     r#"<item id="read" href="two.smil" "#,
//! #                     r#"media-type="application/smil+xml"/></manifest>"#,
//! #                 ),
//! #             ),
//! #         "EPUB/two.xhtml" => text
//! #             .replace("<h1>", r#"<h1 id="title">"#),
//! #         _ => text.to_owned(),
//! #     },
//! #     &[
//! #         (
//! #             "EPUB/two.smil",
//! #             concat!(
//! #                 r#"<smil xmlns="http://www.w3.org/ns/SMIL" version="3.0" "#,
//! #                 r#"xmlns:epub="http://www.idpf.org/2007/ops"><body>"#,
//! #                 r#"<par id="a"><text src="two.xhtml#title"/>"#,
//! #                 r#"<audio src="two.mp3" clipBegin="0s" clipEnd="2.5s"/></par>"#,
//! #                 r#"<seq epub:type="footnote"><par id="b"><text src="two.xhtml#figure"/>"#,
//! #                 r#"<audio src="two.mp3" clipBegin="2.5s" clipEnd="0:00:06"/></par></seq>"#,
//! #                 r#"<par id="c"><text src="two.xhtml#title"/>"#,
//! #                 r#"<audio src="two.mp3" clipBegin="6s" clipEnd="9s"/></par></body></smil>"#,
//! #             )
//! #             .as_bytes(),
//! #         ),
//! #         (
//! #             "EPUB/two.mp3",
//! #             b"a sound",
//! #         ),
//! #     ],
//! # );
//! use tinker_pdf::epub::overlays::{MediaOverlay, MediaOverlays, OverlayClip, OverlayPhrase};
//!
//! let narration = MediaOverlays::read(&file).map_err(|why| why.to_string())?;
//! let of_chapter: &MediaOverlay = &narration.overlays[0];
//! assert_eq!(of_chapter.documents, ["EPUB/two.xhtml"]);
//! let cue = |phrase: &OverlayPhrase| {
//!     let clip: &OverlayClip = phrase.audio.as_ref()?;
//!     let shown = phrase.text.as_ref()?.fragment.as_deref()?;
//!     Some(format!("{} to {} s: #{shown}", clip.begin, clip.end?))
//! };
//! let cues: Vec<String> = of_chapter.phrases.iter().filter_map(cue).collect();
//! assert_eq!(cues, ["0 to 2.5 s: #title", "2.5 to 6 s: #figure", "6 to 9 s: #title"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A listener who wants no footnotes hears what is in none of their sequences:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # fn rewritten(
//! #     file: &[u8],
//! #     change: impl Fn(&str, &str) -> String,
//! #     more: &[(&str, &[u8])],
//! # ) -> Vec<u8> {
//! #     let limits = tinker_pdf_zip::Limits::DEFAULT;
//! #     let mut from = tinker_pdf_zip::Archive::open(file, &limits).expect("a ZIP");
//! #     let mut to = Writer::new(Vec::new());
//! #     for at in 0..from.entries().len() {
//! #         let name = from.entries()[at].name.clone();
//! #         let data = from.read(at).expect("an entry").into_owned();
//! #         let data = match std::str::from_utf8(&data) {
//! #             Ok(text) => change(&name, text).into_bytes(),
//! #             Err(_) => data,
//! #         };
//! #         to.add(&name, &data, &EntryOptions::STORED).expect("it is added");
//! #     }
//! #     for (name, data) in more {
//! #         to.add(name, data, &EntryOptions::STORED).expect("it is added");
//! #     }
//! #     to.finish().expect("it is written")
//! # }
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
//! # let file = std::fs::read(path)?;
//! # let file = rewritten(
//! #     &file,
//! #     |name, text| match name {
//! #         "EPUB/package.opf" => text
//! #             .replace(r#"id="two""#, r#"id="two" media-overlay="read""#)
//! #             .replace(
//! #                 "</manifest>",
//! #                 concat!(
//! #                     r#"<item id="read" href="two.smil" "#,
//! #                     r#"media-type="application/smil+xml"/></manifest>"#,
//! #                 ),
//! #             ),
//! #         "EPUB/two.xhtml" => text
//! #             .replace("<h1>", r#"<h1 id="title">"#),
//! #         _ => text.to_owned(),
//! #     },
//! #     &[
//! #         (
//! #             "EPUB/two.smil",
//! #             concat!(
//! #                 r#"<smil xmlns="http://www.w3.org/ns/SMIL" version="3.0" "#,
//! #                 r#"xmlns:epub="http://www.idpf.org/2007/ops"><body>"#,
//! #                 r#"<par id="a"><text src="two.xhtml#title"/>"#,
//! #                 r#"<audio src="two.mp3" clipBegin="0s" clipEnd="2.5s"/></par>"#,
//! #                 r#"<seq epub:type="footnote"><par id="b"><text src="two.xhtml#figure"/>"#,
//! #                 r#"<audio src="two.mp3" clipBegin="2.5s" clipEnd="0:00:06"/></par></seq>"#,
//! #                 r#"<par id="c"><text src="two.xhtml#title"/>"#,
//! #                 r#"<audio src="two.mp3" clipBegin="6s" clipEnd="9s"/></par></body></smil>"#,
//! #             )
//! #             .as_bytes(),
//! #         ),
//! #         (
//! #             "EPUB/two.mp3",
//! #             b"a sound",
//! #         ),
//! #     ],
//! # );
//! use tinker_pdf::epub::overlays::{MediaOverlays, OverlaySequence};
//!
//! let narration = MediaOverlays::read(&file).map_err(|why| why.to_string())?;
//! let of_chapter = &narration.overlays[0];
//! let is_note = |one: &&OverlaySequence| one.semantics.iter().any(|kind| kind == "footnote");
//! let notes: Vec<_> = of_chapter.sequences.iter().filter(is_note).collect();
//! let is_heard = |at: &usize| !notes.iter().any(|note| (note.first..note.after).contains(at));
//! let heard = (0..of_chapter.phrases.len()).filter(is_heard);
//! let heard: Vec<_> = heard.filter_map(|at| of_chapter.phrases[at].id.as_deref()).collect();
//! assert_eq!(heard, ["a", "c"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What an overlay names and the book has not got is told of, and the rest is
//! read all the same:
//!
//! ```
//! # use tinker_pdf_zip::write::{EntryOptions, Writer};
//! # fn rewritten(
//! #     file: &[u8],
//! #     change: impl Fn(&str, &str) -> String,
//! #     more: &[(&str, &[u8])],
//! # ) -> Vec<u8> {
//! #     let limits = tinker_pdf_zip::Limits::DEFAULT;
//! #     let mut from = tinker_pdf_zip::Archive::open(file, &limits).expect("a ZIP");
//! #     let mut to = Writer::new(Vec::new());
//! #     for at in 0..from.entries().len() {
//! #         let name = from.entries()[at].name.clone();
//! #         let data = from.read(at).expect("an entry").into_owned();
//! #         let data = match std::str::from_utf8(&data) {
//! #             Ok(text) => change(&name, text).into_bytes(),
//! #             Err(_) => data,
//! #         };
//! #         to.add(&name, &data, &EntryOptions::STORED).expect("it is added");
//! #     }
//! #     for (name, data) in more {
//! #         to.add(name, data, &EntryOptions::STORED).expect("it is added");
//! #     }
//! #     to.finish().expect("it is written")
//! # }
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
//! # let file = std::fs::read(path)?;
//! # let file = rewritten(
//! #     &file,
//! #     |name, text| match name {
//! #         "EPUB/package.opf" => text
//! #             .replace(r#"id="two""#, r#"id="two" media-overlay="read""#)
//! #             .replace(
//! #                 "</manifest>",
//! #                 concat!(
//! #                     r#"<item id="read" href="two.smil" "#,
//! #                     r#"media-type="application/smil+xml"/></manifest>"#,
//! #                 ),
//! #             ),
//! #         "EPUB/two.xhtml" => text
//! #             .replace("<h1>", r#"<h1 id="title">"#),
//! #         _ => text.to_owned(),
//! #     },
//! #     &[
//! #         (
//! #             "EPUB/two.smil",
//! #             concat!(
//! #                 r#"<smil xmlns="http://www.w3.org/ns/SMIL" version="3.0" "#,
//! #                 r#"xmlns:epub="http://www.idpf.org/2007/ops"><body>"#,
//! #                 r#"<par id="a"><text src="two.xhtml#title"/>"#,
//! #                 r#"<audio src="two.mp3" clipBegin="0s" clipEnd="2.5s"/></par>"#,
//! #                 r#"<seq epub:type="footnote"><par id="b"><text src="two.xhtml#figure"/>"#,
//! #                 r#"<audio src="two.mp3" clipBegin="2.5s" clipEnd="0:00:06"/></par></seq>"#,
//! #                 r#"<par id="c"><text src="two.xhtml#title"/>"#,
//! #                 r#"<audio src="two.mp3" clipBegin="6s" clipEnd="9s"/></par></body></smil>"#,
//! #             )
//! #             .as_bytes(),
//! #         ),
//! #     ],
//! # );
//! use tinker_pdf::epub::overlays::{MediaOverlays, OverlayDefect, OverlayProblem, OverlayText};
//!
//! // This is the same book without its sound.
//! let narration = MediaOverlays::read(&file).map_err(|why| why.to_string())?;
//! let told: &OverlayDefect = &narration.defects[0];
//! assert_eq!((told.item.as_str(), told.count), ("EPUB/two.smil", 3));
//! assert_eq!(told.problem, OverlayProblem::AudioMissing);
//! let texts = narration.overlays[0].phrases.iter().filter_map(|phrase| phrase.text.as_ref());
//! assert!(texts.into_iter().all(|text: &OverlayText| text.found));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{HashMap, HashSet};

use tinker_pdf_xml::{Doctype, Element, Event, Source};
use tinker_pdf_zip::Limits as ZipLimits;

use super::ocf::{self, resolve_reference, Ocf};
use super::package::{Item, OverlayMetadata, Package};
use super::xhtml::OPS_NAMESPACE;
use super::Limits;
use crate::cbz::{open_archive, ArchiveRefusal};
use crate::paths::percent_decode;

/// SMIL 3.0's namespace, which every element of an overlay document is in (§9.2.2):
/// as the example of that section and the books spell it, and as its text does.
const SMIL_NAMESPACES: [&str; 2] = ["http://www.w3.org/ns/SMIL", "https://www.w3.org/ns/SMIL"];

/// The narration of a book: its media overlays, and what its package says of them
/// (EPUB 3.3 §9.3.5).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaOverlays {
    /// The overlay documents, in the order that a reader comes to the text of each: that
    /// of the spine, and after it that of the manifest for one whose content document the
    /// spine does not name, as the navigation document may be.
    pub overlays: Vec<MediaOverlay>,
    /// How long all of it is, in seconds, by the package (`media:duration`).
    pub duration: Option<f64>,
    /// Who reads it (`media:narrator`).
    pub narrators: Vec<String>,
    /// The class that the style sheets have for the element that is being read
    /// (`media:active-class`).
    pub active_class: Option<String>,
    /// The class that they have for the root of a document that is being read
    /// (`media:playback-active-class`).
    pub playback_active_class: Option<String>,
    /// What of it was not read or names what is not there, in the order that it was met,
    /// each thing once for the document that it is of.
    pub defects: Vec<OverlayDefect>,
}

/// One media overlay document (EPUB 3.3 §9.2).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaOverlay {
    /// Its path in the container.
    pub path: String,
    /// The paths of the content documents whose manifest items name it.
    pub documents: Vec<String>,
    /// How long it is, in seconds, by the package.
    pub duration: Option<f64>,
    /// Its sequences, the `body` first and each before those that are in it.
    pub sequences: Vec<OverlaySequence>,
    /// Its phrases, in the order that they are played in.
    pub phrases: Vec<OverlayPhrase>,
}

/// A sequence of an overlay, a `body` or a `seq`: a part of the text with a structure of
/// its own, such as a table or a footnote, which a reader may offer to skip.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlaySequence {
    /// Its `id`.
    pub id: Option<String>,
    /// The place in [`MediaOverlay::sequences`] of the one it is in: of none for the body.
    pub parent: Option<usize>,
    /// The part of the text that it is of (`epub:textref`).
    pub text: Option<OverlayText>,
    /// What it is, by the tokens of its `epub:type`.
    pub semantics: Vec<String>,
    /// The place in [`MediaOverlay::phrases`] of the first phrase that is in it.
    pub first: usize,
    /// The place of the first phrase after it, which is where playing goes on where it is
    /// skipped.
    pub after: usize,
}

/// A phrase of an overlay, a `par`: a part of the text and what is heard while it is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlayPhrase {
    /// Its `id`.
    pub id: Option<String>,
    /// The place in [`MediaOverlay::sequences`] of the innermost sequence it is in.
    pub sequence: usize,
    /// The part of the text. Each phrase is to have one.
    pub text: Option<OverlayText>,
    /// What is heard. A phrase with none may be spoken by the reader itself (§9.3.2.4).
    pub audio: Option<OverlayClip>,
    /// What it is, by the tokens of its `epub:type`.
    pub semantics: Vec<String>,
}

/// A part of a content document that an overlay names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayText {
    /// The content document's path in the container.
    pub path: String,
    /// What is after the `#`: the `id` of an element, as a rule. Without one it is all of
    /// the document.
    pub fragment: Option<String>,
    /// Whether the container has the document, and the document an element with the `id`.
    pub found: bool,
}

/// A clip of an audio file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlayClip {
    /// The reference to the file, as it is written.
    pub href: String,
    /// The file's path in the container, or `None` for one that is not in one: an overlay
    /// may name a remote resource (§3.6).
    pub path: Option<String>,
    /// Where it begins in the file, in seconds.
    pub begin: f64,
    /// Where it ends, in seconds, or `None` where it goes on to the end of the file.
    pub end: Option<f64>,
    /// Whether the container has the file. Of one that is not in it this says nothing.
    pub found: bool,
}

/// Something of a book's narration that is not as it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayDefect {
    /// The path of the overlay document that it is in, or, for one that names no overlay
    /// ([`OverlayProblem::NoOverlay`]), of the content document.
    pub item: String,
    /// What is wrong.
    pub problem: OverlayProblem,
    /// How many times it is.
    pub count: usize,
}

/// What can be wrong with a book's narration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OverlayProblem {
    /// A content document's `media-overlay` names no item of the manifest.
    ///
    /// Remedy: have the chapter's `media-overlay` name an item of the book's
    /// `manifest`.
    NoOverlay,
    /// The container has not got the overlay document, or it cannot be read out of it.
    ///
    /// Remedy: put the overlay into the book at the path that its `manifest`
    /// names.
    Missing,
    /// It is no SMIL document, or its markup ends in the middle: what comes before that is
    /// read.
    ///
    /// Remedy: write the overlay again as SMIL that is well formed.
    Unreadable,
    /// A phrase has no text, or names nothing that a container could hold.
    ///
    /// Remedy: have each phrase name the text that it is read with.
    NoText,
    /// A phrase or a sequence names a content document that the container has not got.
    ///
    /// Remedy: put the chapter into the book at the path that the overlay
    /// names.
    DocumentMissing,
    /// It names an element that is not in the document.
    ///
    /// Remedy: give the element of the chapter the `id` that the overlay names.
    ElementMissing,
    /// A clip names an audio file that the container has not got, or none.
    ///
    /// Remedy: put the sound into the book at the path that the overlay names.
    AudioMissing,
    /// A time is none that SMIL has: the clip is as it would be without it.
    ///
    /// Remedy: write the time as SMIL has it, as `0:01:30.5` or `90.5s`.
    Clock,
    /// A clip ends where it begins, or before that: it goes on to the end of the file.
    ///
    /// Remedy: have the clip end after it begins.
    ClipEndsFirst,
}

impl core::fmt::Display for OverlayProblem {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            OverlayProblem::NoOverlay => "the manifest has no item for the media overlay",
            OverlayProblem::Missing => "the media overlay cannot be read out of the container",
            OverlayProblem::Unreadable => "the media overlay is no SMIL document to its end",
            OverlayProblem::NoText => "a phrase names no part of the text",
            OverlayProblem::DocumentMissing => "a content document is not in the container",
            OverlayProblem::ElementMissing => "an element is not in its content document",
            OverlayProblem::AudioMissing => "an audio file is not in the container",
            OverlayProblem::Clock => "a time is written as none is",
            OverlayProblem::ClipEndsFirst => "a clip ends before it begins",
        })
    }
}

impl MediaOverlays {
    /// Reads the narration of the book that these are the bytes of.
    ///
    /// A book with none has no overlays and no defect. Only markup is read: whether an
    /// audio file is one, and how long, is for who plays it.
    ///
    /// # Errors
    ///
    /// What the book itself is refused for: that it is no container, or that its package
    /// document does not read. Whatever is wrong with an overlay is a
    /// [defect](MediaOverlays::defects).
    pub fn read(book: &[u8]) -> Result<MediaOverlays, ArchiveRefusal> {
        let limits = Limits::DEFAULT;
        let archive = open_archive(book, &ZipLimits::DEFAULT)?;
        if !ocf::is_container(&archive) {
            return Err(ArchiveRefusal::UnreadableContainer);
        }
        let mut book = Ocf::open(archive, &limits);
        let package = super::package_of(&mut book, &limits)?;
        Ok(MediaOverlays::of(&mut book, &package, &limits))
    }

    /// That of a book that is open.
    pub(crate) fn of(book: &mut Ocf<'_>, package: &Package, limits: &Limits) -> MediaOverlays {
        let said = package.overlay_metadata();
        let mut reading = Reading {
            book,
            package,
            limits,
            elements: HashMap::new(),
            defects: Vec::new(),
        };
        let duration = reading.duration(package.path(), said, |refined| refined.is_none());
        let overlays = reading.overlays(said);
        MediaOverlays {
            overlays,
            duration,
            narrators: said.narrators.clone(),
            active_class: said.active_class.clone(),
            playback_active_class: said.playback_active_class.clone(),
            defects: reading.defects,
        }
    }
}

/// A book whose overlays are being read.
struct Reading<'r, 'a> {
    book: &'r mut Ocf<'a>,
    package: &'r Package,
    limits: &'r Limits,
    /// The `id`s in each content document that something names an element of, or `None`
    /// for one that is not there.
    elements: HashMap<String, Option<HashSet<String>>>,
    defects: Vec<OverlayDefect>,
}

impl<'r> Reading<'r, '_> {
    fn note(&mut self, item: &str, problem: OverlayProblem) {
        let mut defects = self.defects.iter_mut();
        match defects.find(|defect| defect.problem == problem && defect.item == item) {
            Some(defect) => defect.count += 1,
            None => self.defects.push(OverlayDefect {
                item: item.to_owned(),
                problem,
                count: 1,
            }),
        }
    }

    /// The first duration that the package states for what `is_of` says is meant by what it
    /// refines.
    fn duration(
        &mut self,
        item: &str,
        said: &OverlayMetadata,
        is_of: impl Fn(Option<&str>) -> bool,
    ) -> Option<f64> {
        let mut durations = said.durations.iter();
        let (_, stated) = durations.find(|(refined, _)| is_of(refined.as_deref()))?;
        let seconds = clock(stated);
        if seconds.is_none() {
            self.note(item, OverlayProblem::Clock);
        }
        seconds
    }

    /// Every overlay that a content document names, with what the package says of it.
    fn overlays(&mut self, said: &OverlayMetadata) -> Vec<MediaOverlay> {
        let package = self.package;
        // The items in the order of the spine, each as the content document that it is
        // drawn as, and then all there are.
        let spine = package.spine().iter();
        let spine = spine.filter_map(|itemref| package.item_by_id(&itemref.idref));
        let spine = spine.map(|item| package.content_document(item).unwrap_or(item));
        let mut asked: HashSet<&str> = HashSet::new();
        let mut read: HashMap<&str, usize> = HashMap::new();
        let mut overlays: Vec<MediaOverlay> = Vec::new();
        for item in spine.chain(package.items()) {
            let Some(names) = package.media_overlay(&item.id) else {
                continue;
            };
            if !asked.insert(&item.id) {
                continue;
            }
            let document = name_of(item);
            let Some(overlay) = package.item_by_id(names) else {
                self.note(document, OverlayProblem::NoOverlay);
                continue;
            };
            let at = *read.entry(&overlay.id).or_insert_with(|| {
                overlays.push(self.overlay(overlay, said));
                overlays.len() - 1
            });
            if let Some(overlay) = overlays.get_mut(at) {
                overlay.documents.push(document.to_owned());
            }
        }
        overlays
    }

    /// One overlay document.
    fn overlay(&mut self, item: &Item, said: &OverlayMetadata) -> MediaOverlay {
        let path = name_of(item);
        let (package, limits) = (self.package, self.limits);
        let refines = |refined: &str| match refined.strip_prefix('#') {
            Some(id) => id == item.id,
            None => resolve_reference(package.path(), refined, limits).is_ok_and(|at| at == path),
        };
        let duration = self.duration(path, said, |refined| refined.is_some_and(refines));
        let mut overlay = MediaOverlay {
            path: path.to_owned(),
            duration,
            ..MediaOverlay::default()
        };
        let index = self.book.index_of(path);
        let bytes = index.and_then(|index| self.book.read(index).ok().map(<[u8]>::to_vec));
        let Some(bytes) = bytes else {
            self.note(path, OverlayProblem::Missing);
            return overlay;
        };
        let mut problems = Vec::new();
        parse(&bytes, self.limits, &mut overlay, &mut problems);
        for sequence in &mut overlay.sequences {
            if let Some(text) = &mut sequence.text {
                self.find_text(text, &mut problems);
            }
        }
        for phrase in &mut overlay.phrases {
            if let Some(text) = &mut phrase.text {
                self.find_text(text, &mut problems);
            }
            if let Some(clip) = &mut phrase.audio {
                let path = clip.path.as_deref();
                clip.found = path.is_some_and(|path| self.book.index_of(path).is_some());
                if path.is_some() && !clip.found {
                    problems.push(OverlayProblem::AudioMissing);
                }
            }
        }
        for problem in problems {
            self.note(path, problem);
        }
        overlay
    }

    /// Says whether the book has a part of the text.
    fn find_text(&mut self, text: &mut OverlayText, problems: &mut Vec<OverlayProblem>) {
        let Some(index) = self.book.index_of(&text.path) else {
            problems.push(OverlayProblem::DocumentMissing);
            return;
        };
        let Some(fragment) = &text.fragment else {
            text.found = true;
            return;
        };
        let elements = self.elements.entry(text.path.clone()).or_insert_with(|| {
            let bytes = self.book.read(index).ok()?;
            Some(ids(bytes, self.limits))
        });
        text.found = match elements {
            Some(elements) => elements.contains(fragment),
            None => false,
        };
        if !text.found {
            problems.push(match elements {
                Some(_) => OverlayProblem::ElementMissing,
                None => OverlayProblem::DocumentMissing,
            });
        }
    }
}

/// What an item is called: its path in the container, or what names it where it has none.
fn name_of(item: &Item) -> &str {
    item.path.as_deref().unwrap_or(&item.href)
}

/// The `id` of every element of a content document, as far as its markup reads.
fn ids(bytes: &[u8], limits: &Limits) -> HashSet<String> {
    let mut ids = HashSet::new();
    let Ok(source) = Source::new(bytes) else {
        return ids;
    };
    for event in source.reader_with(&limits.xml, Doctype::SkipExternalId) {
        match event {
            Ok(Event::Start(element)) => {
                ids.extend(element.attribute(None, "id").map(str::to_owned));
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    ids
}

/// Which element of an overlay document the reader is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Inside {
    Smil,
    /// The body or a `seq`, by its place among the sequences.
    Sequence(usize),
    /// A `par`, whose phrase is the last there is.
    Phrase,
}

/// Reads an overlay document (§9.2.2) into `overlay`, whose path its references are
/// relative to, noting what is wrong in it. What it holds that the section does not name is
/// passed over, with all that is in it.
fn parse(
    bytes: &[u8],
    limits: &Limits,
    overlay: &mut MediaOverlay,
    problems: &mut Vec<OverlayProblem>,
) {
    let Ok(source) = Source::new(bytes) else {
        problems.push(OverlayProblem::Unreadable);
        return;
    };
    let mut inside: Vec<Inside> = Vec::new();
    // How deep the reader is in something that is passed over.
    let mut passed = 0usize;
    let mut is_smil = false;
    for event in source.reader_with(&limits.xml, Doctype::SkipExternalId) {
        let element = match event {
            Ok(Event::Start(element)) => element,
            Ok(Event::End(_)) => {
                if passed > 0 {
                    passed -= 1;
                } else if let Some(Inside::Sequence(at)) = inside.pop() {
                    if let Some(sequence) = overlay.sequences.get_mut(at) {
                        sequence.after = overlay.phrases.len();
                    }
                }
                continue;
            }
            Ok(_) => continue,
            Err(_) => {
                problems.push(OverlayProblem::Unreadable);
                break;
            }
        };
        let namespace = element.namespace();
        let is_known = passed == 0 && namespace.is_none_or(|name| SMIL_NAMESPACES.contains(&name));
        let now = match (inside.last(), element.local()) {
            _ if !is_known => None,
            (None, "smil") => {
                is_smil = true;
                Some(Inside::Smil)
            }
            (Some(Inside::Smil), "body") if overlay.sequences.is_empty() => {
                Some(sequence(&element, None, limits, overlay))
            }
            (Some(Inside::Sequence(parent)), "seq") => {
                let parent = *parent;
                Some(sequence(&element, Some(parent), limits, overlay))
            }
            (Some(Inside::Sequence(at)), "par") => {
                overlay.phrases.push(OverlayPhrase {
                    id: element.attribute(None, "id").map(str::to_owned),
                    sequence: *at,
                    text: None,
                    audio: None,
                    semantics: semantics(&element),
                });
                Some(Inside::Phrase)
            }
            (Some(Inside::Phrase), kind @ ("text" | "audio")) => {
                if let Some(phrase) = overlay.phrases.last_mut() {
                    let source = element.attribute(None, "src").unwrap_or_default();
                    // One of each is what a `par` has: the first is it.
                    if kind == "text" {
                        let text = || text_at(&overlay.path, source, limits);
                        phrase.text = phrase.text.take().or_else(text);
                    } else if phrase.audio.is_none() {
                        phrase.audio = clip(&element, &overlay.path, source, limits, problems);
                    }
                }
                None
            }
            _ => None,
        };
        match now {
            Some(now) => inside.push(now),
            None => passed += 1,
        }
    }
    // What the markup stopped in goes as far as what was read.
    for within in inside {
        if let Inside::Sequence(at) = within {
            if let Some(sequence) = overlay.sequences.get_mut(at) {
                sequence.after = overlay.phrases.len();
            }
        }
    }
    if !is_smil && !problems.contains(&OverlayProblem::Unreadable) {
        problems.push(OverlayProblem::Unreadable);
    }
    let without = overlay
        .phrases
        .iter()
        .filter(|phrase| phrase.text.is_none());
    problems.extend(without.map(|_| OverlayProblem::NoText));
}

/// Begins a sequence of an overlay, inside `parent`.
fn sequence(
    element: &Element<'_>,
    parent: Option<usize>,
    limits: &Limits,
    overlay: &mut MediaOverlay,
) -> Inside {
    let named = element.attribute(Some(OPS_NAMESPACE), "textref");
    overlay.sequences.push(OverlaySequence {
        id: element.attribute(None, "id").map(str::to_owned),
        parent,
        text: named.and_then(|named| text_at(&overlay.path, named, limits)),
        semantics: semantics(element),
        first: overlay.phrases.len(),
        after: overlay.phrases.len(),
    });
    Inside::Sequence(overlay.sequences.len() - 1)
}

/// The tokens of an element's `epub:type` (§9.3.3).
fn semantics(element: &Element<'_>) -> Vec<String> {
    let stated = element.attribute(Some(OPS_NAMESPACE), "type");
    let tokens = stated.unwrap_or_default().split_whitespace();
    tokens.map(str::to_owned).collect()
}

/// The part of the text that a reference in the overlay document at `overlay` names, not
/// looked for yet.
fn text_at(overlay: &str, reference: &str, limits: &Limits) -> Option<OverlayText> {
    let reference = reference.trim();
    let path = resolve_reference(overlay, reference, limits).ok()?;
    let fragment = reference.split_once('#').map(|(_, fragment)| fragment);
    let fragment = fragment.filter(|fragment| !fragment.is_empty());
    Some(OverlayText {
        path,
        fragment: fragment.map(|fragment| percent_decode(fragment).into_owned()),
        found: false,
    })
}

/// The clip that an `audio` is (§9.2.2.8), or `None` for one that names no file.
///
/// Without a `clipBegin` it begins where the file does, and without a `clipEnd` it goes on
/// to the end of that (EPUB Reading Systems 3.3 §9.2.2). A value that is no time is as good
/// as none (SMIL 3.0, Timing and Synchronization §5.4.1).
fn clip(
    element: &Element<'_>,
    overlay: &str,
    source: &str,
    limits: &Limits,
    problems: &mut Vec<OverlayProblem>,
) -> Option<OverlayClip> {
    let href = source.trim();
    if href.is_empty() {
        problems.push(OverlayProblem::AudioMissing);
        return None;
    }
    // SMIL 1.0's names of the two, which 4.8.1 of SMIL 3.0's media objects still has.
    let mut time = |names: [&str; 2]| {
        let stated = names
            .iter()
            .find_map(|name| element.attribute(None, name))?;
        let stated = stated.trim();
        let time = clock(stated.strip_prefix("npt=").unwrap_or(stated));
        if time.is_none() {
            problems.push(OverlayProblem::Clock);
        }
        time
    };
    let begin = time(["clipBegin", "clip-begin"]).unwrap_or(0.0);
    let end = time(["clipEnd", "clip-end"]);
    let (end, ends_first) = match end {
        Some(end) if end <= begin => (None, true),
        end => (end, false),
    };
    if ends_first {
        problems.push(OverlayProblem::ClipEndsFirst);
    }
    Some(OverlayClip {
        href: href.to_owned(),
        path: resolve_reference(overlay, href, limits).ok(),
        begin,
        end,
        found: false,
    })
}

/// A SMIL clock value (SMIL 3.0, Timing and Synchronization, *Clock values*) in seconds, or
/// `None` for what is none: `5:34:31.396`, `09:58`, `7.75h`, `13min`, `76.2s`, `2345ms` or
/// `12.345`, with white space round it or without.
fn clock(value: &str) -> Option<f64> {
    /// The nanoseconds that a number of digits, a full stop and digits comes to in units of
    /// so many of them. What is less than one is dropped.
    fn nanoseconds(number: &str, unit: u128) -> Option<u128> {
        let (whole, fraction) = match number.split_once('.') {
            Some((whole, fraction)) => (whole, Some(fraction)),
            None => (number, None),
        };
        let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        if !is_digits(whole) || !fraction.is_none_or(is_digits) {
            return None;
        }
        let whole = u128::from(whole.parse::<u64>().ok()?) * unit;
        // More digits than these say nothing of a nanosecond of any unit.
        let digits = fraction.unwrap_or("0");
        let digits = digits.get(..digits.len().min(15))?;
        let of = 10u128.pow(u32::try_from(digits.len()).ok()?);
        Some(whole + u128::from(digits.parse::<u64>().ok()?) * unit / of)
    }
    /// Minutes or seconds after a colon: two digits, below sixty.
    fn sixtieth(text: &str) -> Option<&str> {
        let whole = text.split('.').next().unwrap_or_default();
        (whole.len() == 2 && whole < "60").then_some(text)
    }
    const SECOND: u128 = 1_000_000_000;
    let value = value.trim_matches([' ', '\t', '\n', '\r']);
    let sum = match value.rsplit_once(':') {
        Some((before, seconds)) => {
            let (hours, minutes) = match before.split_once(':') {
                Some((hours, minutes)) => (Some(hours), minutes),
                None => (None, before),
            };
            let hours = match hours {
                Some(hours) if !hours.contains('.') => nanoseconds(hours, 3600 * SECOND)?,
                Some(_) => return None,
                None => 0,
            };
            let minutes = Some(minutes).filter(|minutes| !minutes.contains('.'));
            hours
                + nanoseconds(sixtieth(minutes?)?, 60 * SECOND)?
                + nanoseconds(sixtieth(seconds)?, SECOND)?
        }
        None => {
            let is_number = |c: char| c.is_ascii_digit() || c == '.';
            let end = value.find(|c| !is_number(c)).unwrap_or(value.len());
            let (number, metric) = value.split_at(end);
            let unit = match metric {
                "h" => 3600 * SECOND,
                "min" => 60 * SECOND,
                "s" | "" => SECOND,
                "ms" => SECOND / 1000,
                _ => return None,
            };
            nanoseconds(number, unit)?
        }
    };
    Some(sum as f64 / 1e9)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every form that a clock value has: the examples of EPUB 3.3 H.4 and of SMIL 3.0, and
    /// what is next to each and is none.
    #[test]
    fn a_clock_value_is_read_in_every_form_it_has() {
        for (value, seconds) in [
            ("5:34:31.396", 20_071.396),
            ("124:59:36", 449_976.0),
            ("0:05:01.2", 301.2),
            ("0:00:04", 4.0),
            ("09:58", 598.0),
            ("00:56.78", 56.78),
            ("76.2s", 76.2),
            ("7.75h", 27_900.0),
            ("13min", 780.0),
            ("2345ms", 2.345),
            ("12.345", 12.345),
            ("02:30:03", 9003.0),
            ("50:00:10.25", 180_010.25),
            ("02:33", 153.0),
            ("00:10.5", 10.5),
            ("3.2h", 11_520.0),
            ("45min", 2700.0),
            ("30s", 30.0),
            ("5ms", 0.005),
            ("12.467", 12.467),
            ("00.5s", 0.5),
            ("00:00.005", 0.005),
            (" 7s\n", 7.0),
            ("0", 0.0),
            ("0.1234567890123456789s", 0.123456789),
        ] {
            assert_eq!(clock(value), Some(seconds), "{value}");
        }
        for value in [
            "",
            " ",
            ".",
            ":",
            "s",
            "1.",
            ".5",
            "1.s",
            "1 s",
            "-1s",
            "+1",
            "1e3",
            "1S",
            "1sec",
            "1:2",
            "1:02:3",
            "00:60",
            "60:00",
            "0:60:00",
            "1:2:03",
            "1:02:03:04",
            "1.5:00:00",
            "1:0.5:00",
            "00:1.5",
            "12:34s",
            "1,5",
            "99999999999999999999999s",
            "\u{661}s",
        ] {
            assert_eq!(clock(value), None, "{value}");
        }
    }
}
