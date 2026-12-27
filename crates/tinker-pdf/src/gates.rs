//! What a build is made of: the gates of this crate, each a part of the engine that a build may
//! be made without, and what says of a file that one of those would have opened it.
//!
//! Feature documentation: `docs/architecture.md`, "What a build leaves out".
//!
//! # Why a build still knows what it does not read
//!
//! `PK\x03\x04` is one signature over five formats, and each reader hands on what is none of its
//! own. So a build without the reader of books would hand a book to the reader of comics, which
//! would make a document of its pictures and lose every word of it. What a file is is therefore
//! asked before any reader is ([`left_out_of`]), of as little as says so, and a file of a format
//! that is left out is refused by the name of what would open it.

use tinker_pdf_xml::{Event, Limits as XmlLimits, Source};

use crate::cbz::{
    self, extension_claims_image, image_format, Container, ZipArchive, LONGEST_MAGIC,
};
use crate::standalone::{self, Standalone};

/// A part of the engine that a build may be made without: a format that is opened, read or made,
/// or a capability of its own. Each is a Cargo feature of this crate, on by default.
///
/// With the defaults off a build has none of them. What is a part's own goes with it, its code,
/// its tables and the crates that nothing else needs, and so do the items of this crate that are
/// its alone; the others are the same in every build. A file that only it would open is refused
/// by its name ([`OpenError::NotInThisBuild`]).
///
/// ```
/// use tinker_pdf::{BuildFeature, Document, OpenError};
///
/// // A tar, which this engine opens as the comic that it may be.
/// let mut tar = vec![0; 1024];
/// tar[257..262].copy_from_slice(b"ustar");
///
/// let refused = Document::open(tar).err();
/// let left_out = Some(OpenError::NotInThisBuild(BuildFeature::Comics));
/// assert_eq!(refused == left_out, !BuildFeature::Comics.is_on());
///
/// // What to turn on for the parts that a build has not, by the names Cargo has for them.
/// let missing = BuildFeature::ALL.iter().filter(|feature| !feature.is_on());
/// let names: Vec<&str> = missing.map(|feature| feature.name()).collect();
/// assert_eq!(names.contains(&"comics"), !BuildFeature::Comics.is_on());
/// ```
///
/// [`OpenError::NotInThisBuild`]: crate::OpenError::NotInThisBuild
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum BuildFeature {
    /// `comics`: a ZIP, a tar, a 7z or a RAR of pictures, opened as a document with a page for
    /// each.
    Comics,
    /// `epub`: EPUB books.
    Epub,
    /// `images`: a picture file opened as a document, with a page for each of its pictures.
    Images,
    /// `mobi`: the reader of Mobipocket books, `mobi`.
    Mobi,
    /// `ofd`: the reader of OFD files, `ofd`.
    Ofd,
    /// `xps`: XPS and OpenXPS documents.
    Xps,
    /// `fb2`: FictionBook 2 books, loose or in a ZIP of the one file.
    Fb2,
    /// `mail`: mails, by [`Document::open_mail`](crate::Document::open_mail).
    Mail,
    /// `markdown`: Markdown, by [`Document::open_markdown`](crate::Document::open_markdown) and
    /// [`FromHtml::from_markdown`](crate::FromHtml::from_markdown).
    Markdown,
    /// `text`: plain texts, by [`Document::open_text`](crate::Document::open_text).
    Text,
    /// `html`: HTML and CSS, opened and made into documents ([`FromHtml`](crate::FromHtml)), the
    /// layout API, HTML in a box on a page, and rich text shown in its own style.
    Html,
    /// `svg`: SVG, opened, placed on a page ([`Artwork`](crate::Artwork)) and drawn as the glyphs
    /// of a colour font.
    Svg,
    /// `ocr`: what a text recogniser found, read and laid over the pages it is of, `ocr`.
    Ocr,
    /// `scripts`: what runs the scripts of a form. Without it one that is to be run is refused as
    /// by a policy that runs none ([`CalcError::Refused`](crate::CalcError::Refused)).
    Scripts,
    /// `signing`: making a signature, a timestamp and the store that they are checked by
    /// ([`DocumentEditor::save_signed`](crate::DocumentEditor::save_signed)). Reading and checking
    /// them is in every build.
    Signing,
}

impl BuildFeature {
    /// Every one of them, those that this build has and those that it was made without.
    pub const ALL: &'static [BuildFeature] = &[
        BuildFeature::Comics,
        BuildFeature::Epub,
        BuildFeature::Images,
        BuildFeature::Mobi,
        BuildFeature::Ofd,
        BuildFeature::Xps,
        BuildFeature::Fb2,
        BuildFeature::Mail,
        BuildFeature::Markdown,
        BuildFeature::Text,
        BuildFeature::Html,
        BuildFeature::Svg,
        BuildFeature::Ocr,
        BuildFeature::Scripts,
        BuildFeature::Signing,
    ];

    /// The name that Cargo has for it, as `epub`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            BuildFeature::Comics => "comics",
            BuildFeature::Epub => "epub",
            BuildFeature::Images => "images",
            BuildFeature::Mobi => "mobi",
            BuildFeature::Ofd => "ofd",
            BuildFeature::Xps => "xps",
            BuildFeature::Fb2 => "fb2",
            BuildFeature::Mail => "mail",
            BuildFeature::Markdown => "markdown",
            BuildFeature::Text => "text",
            BuildFeature::Html => "html",
            BuildFeature::Svg => "svg",
            BuildFeature::Ocr => "ocr",
            BuildFeature::Scripts => "scripts",
            BuildFeature::Signing => "signing",
        }
    }

    /// Whether this build has it.
    #[must_use]
    pub const fn is_on(self) -> bool {
        match self {
            BuildFeature::Comics => cfg!(feature = "comics"),
            BuildFeature::Epub => cfg!(feature = "epub"),
            BuildFeature::Images => cfg!(feature = "images"),
            BuildFeature::Mobi => cfg!(feature = "mobi"),
            BuildFeature::Ofd => cfg!(feature = "ofd"),
            BuildFeature::Xps => cfg!(feature = "xps"),
            BuildFeature::Fb2 => cfg!(feature = "fb2"),
            BuildFeature::Mail => cfg!(feature = "mail"),
            BuildFeature::Markdown => cfg!(feature = "markdown"),
            BuildFeature::Text => cfg!(feature = "text"),
            BuildFeature::Html => cfg!(feature = "html"),
            BuildFeature::Svg => cfg!(feature = "svg"),
            BuildFeature::Ocr => cfg!(feature = "ocr"),
            BuildFeature::Scripts => cfg!(feature = "scripts"),
            BuildFeature::Signing => cfg!(feature = "signing"),
        }
    }

    /// What it is for, as a sentence about a build without it has it.
    pub(crate) const fn what(self) -> &'static str {
        match self {
            BuildFeature::Comics => "comic archives",
            BuildFeature::Epub => "EPUB books",
            BuildFeature::Images => "picture files",
            BuildFeature::Mobi => "Mobipocket books",
            BuildFeature::Ofd => "OFD files",
            BuildFeature::Xps => "XPS documents",
            BuildFeature::Fb2 => "FictionBook files",
            BuildFeature::Mail => "mails",
            BuildFeature::Markdown => "Markdown",
            BuildFeature::Text => "plain texts",
            BuildFeature::Html => "HTML",
            BuildFeature::Svg => "SVG drawings",
            BuildFeature::Ocr => "recognised text",
            BuildFeature::Scripts => "scripts",
            BuildFeature::Signing => "signatures to make",
        }
    }

    /// It, where this build was made without it.
    fn left_out(self) -> Option<BuildFeature> {
        (!self.is_on()).then_some(self)
    }
}

impl core::fmt::Display for BuildFeature {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

/// What this build was made without that opens a file of this signature. A ZIP is one over
/// several formats, and what it holds says which it is ([`left_out_of`]).
pub(crate) fn left_out_by(container: Container) -> Option<BuildFeature> {
    match container {
        Container::Zip => None,
        Container::Rar | Container::SevenZip | Container::Tar => BuildFeature::Comics.left_out(),
    }
}

/// What this build was made without that opens a document which is one file of this kind.
pub(crate) fn left_out_alone(kind: Standalone) -> Option<BuildFeature> {
    match kind {
        Standalone::Image(_) => BuildFeature::Images.left_out(),
        Standalone::Fb2 => BuildFeature::Fb2.left_out(),
        Standalone::Html => BuildFeature::Html.left_out(),
        Standalone::Svg => BuildFeature::Svg.left_out(),
    }
}

/// Whether this build was made without anything.
pub(crate) fn is_any_left_out() -> bool {
    !BuildFeature::ALL.iter().all(|feature| feature.is_on())
}

/// What this build was made without that opens a file which begins with `head`, where that much
/// of it says so: as many bytes as [`standalone::sniff_first`] reads.
pub(crate) fn left_out_at_sight(head: &[u8]) -> Option<BuildFeature> {
    match cbz::container(head) {
        Some(container) => left_out_by(container),
        None => left_out_alone(standalone::sniff_first(head)?),
    }
}

/// What this build was made without that opens this ZIP.
pub(crate) fn left_out_of(archive: &ZipArchive<'_>) -> Option<BuildFeature> {
    const OPENS_A_ZIP: [BuildFeature; 3] =
        [BuildFeature::Comics, BuildFeature::Epub, BuildFeature::Xps];
    if OPENS_A_ZIP.iter().all(|feature| feature.is_on()) {
        return None;
    }
    opened_by(archive).and_then(BuildFeature::left_out)
}

/// What opens a ZIP, in the order that [`crate::open_zip`] asks its readers in: told by its
/// directory and by no more of its entries than it takes to say so. `None` where nothing does.
fn opened_by(archive: &ZipArchive<'_>) -> Option<BuildFeature> {
    if is_fixed(archive) {
        Some(BuildFeature::Xps)
    } else if archive.entries().iter().any(|entry| entry.name == BOOK) {
        Some(BuildFeature::Epub)
    } else {
        has_a_picture(archive).then_some(BuildFeature::Comics)
    }
}

/// The one file that OCF has every container hold (OCF 3.3 §4.2.6.3), which tells a book.
const BOOK: &str = "META-INF/container.xml";

/// The two items that ECMA-388 E.3 tells a package by, and what the second of them names in
/// one that is an XPS document: the types of the relationship to its fixed pages, as XPS and as
/// OpenXPS spell it.
const CONTENT_TYPES: &str = "[Content_Types].xml";
const RELATIONSHIPS: &str = "_rels/.rels";
const FIXED_PAGES: [&str; 2] = [
    "http://schemas.microsoft.com/xps/2005/06/fixedrepresentation",
    "http://schemas.openxps.org/oxps/v1.0/fixedrepresentation",
];

/// Whether a ZIP is an XPS document, or a package that says so little of itself that its reader
/// is who refuses it: one with relationships that cannot be read.
fn is_fixed(archive: &ZipArchive<'_>) -> bool {
    let pieces = pieces_of(archive, RELATIONSHIPS);
    if pieces.is_empty() || pieces_of(archive, CONTENT_TYPES).is_empty() {
        return false;
    }
    // Of a copy, so that whoever opens the archive has its bounds to itself.
    let mut archive = archive.clone();
    let mut bytes = Vec::new();
    for at in pieces {
        match archive.read(at) {
            Ok(piece) => bytes.extend_from_slice(&piece),
            Err(_) => return true,
        }
    }
    let Ok(source) = Source::new(&bytes) else {
        return true;
    };
    for event in source.reader(&XmlLimits::DEFAULT) {
        match event {
            Ok(Event::Start(element)) if element.local() == "Relationship" => {
                let kind = element.attribute(None, "Type");
                if kind.is_some_and(|kind| FIXED_PAGES.contains(&kind)) {
                    return true;
                }
            }
            Ok(_) => {}
            Err(_) => return true,
        }
    }
    false
}

/// Where the item of a package is among the entries of its ZIP: whole, or in the pieces that
/// OPC 7.2.4 has one stored in, in their order.
fn pieces_of(archive: &ZipArchive<'_>, item: &str) -> Vec<usize> {
    let number = |name: &str| -> Option<u32> {
        let rest = name.strip_prefix(item)?;
        if rest.is_empty() {
            return Some(0);
        }
        rest.strip_prefix("/[")?.split_once(']')?.0.parse().ok()
    };
    let entries = archive.entries().iter().enumerate();
    let found = entries.filter_map(|(at, entry)| Some((number(&entry.name)?, at)));
    let mut found: Vec<(u32, usize)> = found.collect();
    crate::sort::ascending(&mut found);
    found.into_iter().map(|(_, at)| at).collect()
}

/// Whether a ZIP has an entry that is a page of a comic: a picture by what it begins with, or by
/// its name where that is not to be read.
fn has_a_picture(archive: &ZipArchive<'_>) -> bool {
    archive.entries().iter().enumerate().any(|(at, entry)| {
        !entry.is_directory()
            && match archive.peek(at, LONGEST_MAGIC) {
                Ok(Some(begins)) => image_format(&begins).is_some(),
                Ok(None) | Err(_) => extension_claims_image(&entry.name),
            }
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use tinker_pdf_zip::write::{EntryOptions, Writer};

    use super::*;
    use crate::cbz::{open_archive, ArchiveRefusal, ZipLimits};
    use crate::subset::tests_support::written_support::synthesised;
    use crate::{Document, OpenError};

    /// The gates are the features that `full` turns on, no more and no fewer, each by its name.
    #[test]
    fn every_gate_is_a_feature_of_full() {
        let manifest = include_str!("../Cargo.toml");
        let (_, list) = manifest.split_once("\nfull = [").expect("the feature");
        let (list, _) = list.split_once(']').expect("its end");
        let mut full: Vec<&str> = list.split(',').map(|name| name.trim()).collect();
        full.retain(|name| !name.is_empty());
        let full: Vec<&str> = full.iter().map(|name| name.trim_matches('"')).collect();
        let mut gates: Vec<&str> = BuildFeature::ALL.iter().map(|gate| gate.name()).collect();
        gates.sort_unstable();
        assert_eq!(gates, full, "in the order of their names in the manifest");
        for gate in BuildFeature::ALL {
            assert!(manifest.contains(&format!("\n{gate} = [")), "{gate}");
            assert_eq!(gate.to_string(), gate.name());
            assert!(!gate.what().is_empty());
        }
    }

    /// The committed containers, each with what opens it.
    fn containers() -> Vec<(String, Vec<u8>)> {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        let mut found = Vec::new();
        for folder in ["cbz", "epub", "xps", "xps_interleaved", "xps_rows"] {
            let entries = std::fs::read_dir(tests.join(folder)).expect("the committed fixtures");
            for path in entries.map(|entry| entry.expect("an entry").path()) {
                if path.is_file() {
                    let bytes = std::fs::read(&path).expect("it reads");
                    found.push((path.display().to_string(), bytes));
                }
            }
        }
        assert!(found.len() > 50, "{} fixtures", found.len());
        found
    }

    /// **What a build without a reader takes a ZIP for is what the reader opens it as**, on every
    /// container committed; and a build that has the readers never says that one is left out.
    #[test]
    fn a_zip_is_told_as_its_reader_opens_it() {
        let mut told = std::collections::BTreeMap::new();
        for (name, bytes) in containers() {
            if crate::cbz::container(&bytes) != Some(Container::Zip) {
                continue;
            }
            let Ok(archive) = open_archive(&bytes[..], &ZipLimits::DEFAULT) else {
                continue;
            };
            let by = opened_by(&archive);
            *told.entry(by).or_insert(0) += 1;
            assert_eq!(left_out_of(&archive), by.and_then(BuildFeature::left_out));
            let opened = Document::open(bytes.clone());
            let Some(by) = by.filter(|by| by.is_on()) else {
                let error = opened
                    .err()
                    .unwrap_or_else(|| panic!("{name} is not opened"));
                let left_out = by.map_or(
                    OpenError::UnsupportedArchive(ArchiveRefusal::NoImages),
                    OpenError::NotInThisBuild,
                );
                assert_eq!(error, left_out, "{name}");
                continue;
            };
            // A reader that takes a file for its own may refuse it, by a word of its own.
            let Ok(document) = opened else {
                continue;
            };
            let document = synthesised(&name, document);
            let report = document.archive().expect("it was synthesised");
            #[cfg(feature = "xps")]
            assert_eq!(
                report.xps_dialect().is_some(),
                by == BuildFeature::Xps,
                "{name}"
            );
            assert_eq!(
                report.layout().is_some(),
                by == BuildFeature::Epub,
                "{name}"
            );
        }
        assert!(told.keys().flatten().count() >= 3, "{told:?}");
    }

    /// A package that is told by its relationships: of a document of another kind it is none, and
    /// of one that they cannot be read of it is its reader's to refuse, as it is of one in pieces.
    #[test]
    fn a_package_is_an_xps_document_by_what_it_names() {
        let relationships = |kind: &str| {
            let of = "http://schemas.openxmlformats.org/package/2006/relationships";
            format!(
                "<Relationships xmlns='{of}'>\
                 <Relationship Id='a' Type='{kind}' Target='/a'/></Relationships>"
            )
        };
        let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/office";
        let zipped = |entries: &[(&str, &[u8])]| {
            let mut writer = Writer::new(Vec::new());
            for (name, bytes) in entries {
                let added = writer.add(name, bytes, &EntryOptions::STORED);
                added.expect("an entry");
            }
            writer.finish().expect("an archive")
        };
        let types: (&str, &[u8]) = (CONTENT_TYPES, b"<Types/>");
        let [xps, oxps] = FIXED_PAGES.map(relationships);
        let docx = relationships(office);
        let (front, back) = xps.as_bytes().split_at(xps.len() / 2);
        for (entries, is_one) in [
            (vec![types, (RELATIONSHIPS, xps.as_bytes())], true),
            (vec![types, (RELATIONSHIPS, oxps.as_bytes())], true),
            (vec![types, (RELATIONSHIPS, docx.as_bytes())], false),
            (
                vec![types, (RELATIONSHIPS, b"<Relationships".as_slice())],
                true,
            ),
            (vec![(RELATIONSHIPS, xps.as_bytes())], false),
            (vec![types], false),
            (
                vec![
                    ("_rels/.rels/[1].last.piece", back),
                    types,
                    ("_rels/.rels/[0].piece", front),
                ],
                true,
            ),
        ] {
            let bytes = zipped(&entries);
            let archive = open_archive(&bytes[..], &ZipLimits::DEFAULT).expect("an archive");
            let names: Vec<&str> = entries.iter().map(|(name, _)| *name).collect();
            assert_eq!(is_fixed(&archive), is_one, "{names:?}");
        }
    }
}
