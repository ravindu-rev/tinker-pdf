//! An EPUB is told from a comic, and becomes a book with pages (gap 31,
//! milestones 3 and 4).
//!
//! `PK\x03\x04` is one signature over five formats. Gap 29 read it as a comic
//! archive; gap 30 taught [`crate::Document::open`] to recognise an XPS first,
//! by ECMA-388 E.3's three steps, and named the rest of the list in the same
//! sentence — *"CBZ, XPS, EPUB, ODF, OOXML and every JAR ever built"*. This
//! module is the entry nobody went back for.
//!
//! # The route, and why gap 30's is untouched
//!
//! E.3's step 2 asks whether the archive holds `[Content_Types].xml` **and**
//! `_rels/.rels`. Gap 31's milestone 1 measured twenty-six real books and
//! **none** of them holds either, so an EPUB fails E.3 at step 2's first check
//! having read nothing, and the comic fallthrough is exactly what E.3's own
//! text asks for. [`ArchiveRefusal::UnreadablePackage`] is therefore
//! unreachable for an EPUB. **Gap 30 is not wrong; EPUB is a different question
//! it did not ask**, and the order in [`crate::Document::open`] says so: XPS
//! first, then this, then the comic path.
//!
//! # What the signature is, and what it deliberately is not
//!
//! **The signature is `META-INF/container.xml`.** OCF 3.3 §4.2.6.3 makes it the
//! one file every container must hold, and it is what tells this format from
//! every other ZIP: an ODF has `META-INF/manifest.xml` and no `container.xml`,
//! a JAR has `META-INF/MANIFEST.MF`, and a comic archive that happens to carry
//! a `META-INF/` directory record — which one of milestone 1's two producers
//! writes into every book — has no file in it at all.
//!
//! **The signature is not the `mimetype` rule.** §4.3.2 requires an entry
//! named `mimetype`, first in the archive, uncompressed and with no extra
//! field, holding exactly `application/epub+zip`. That is a `MUST` and this
//! engine degrades rather than fails (ruling 2), so a book that breaks it is
//! **warned about and read anyway**: refusing one would lose a book over a ZIP
//! field that changes nothing about its contents. The asymmetry — one clause
//! decides the format and the other only reports on it — is decided here rather
//! than by whoever writes the next layer.
//!
//! The comparison is byte-exact and case-sensitive, because §4.2.3 says
//! container paths are compared case-sensitively. `META-INF/Container.xml` is
//! not `META-INF/container.xml`, and a build that folded case would route a
//! comic archive holding the first into this module.
//!
//! # Where the pages come from, and why they are the caller's business
//!
//! **A PDF page is fixed and a reflowable book is not.** A comic's page size is
//! its image's pixels and an XPS states its own in 1/96 inch; a book states
//! nothing at all, so somebody has to choose — and the choice decides how many
//! pages there are. Three facts in this repository forced the shape:
//! `RenderOptions` is a parameter of `Page::render`, so it arrives *after*
//! pagination; [`crate::Document::with_fonts`] is a builder that arrives
//! *after* `open`; and line breaking needs advance widths, so a book laid out
//! at `open` with no provider is laid out with metrics the render then does not
//! use.
//!
//! So the page box and the base font size arrive at `open`, through
//! [`crate::OpenOptions`], and reach this module as a [`BookLayout`]. **For a
//! reflowable book the page count is a function of that number and is not a
//! property of the file**, which is stated on the type rather than left to be
//! discovered. `mutool draw`'s `-W`, `-H` and `-S` are the same three fields
//! from the implementation gap 28 is removing, which is evidence the seam is in
//! the right place rather than a coincidence worth hiding.
//!
//! # What is on those pages, since milestone 8
//!
//! **The book.** A spine item is read into an element tree by
//! [`xhtml`], cascaded against [`read::UA_STYLESHEET`] and the book's own
//! stylesheets by `tinker-pdf-css`, laid out and fragmented by
//! `tinker-pdf-layout`, and drawn by [`paint`]. A chapter takes as many pages
//! as its text needs, so **the page count is no longer the spine item count**
//! — which is milestone 4's own sentence read forwards: for a reflowable book
//! the page count is a function of the box the caller stated.
//!
//! What is still a placeholder is what a placeholder was always for: a spine
//! item this build cannot resolve, and an SVG content document, which is a
//! named non-goal. [`SpineDefect`] is the list, and it no longer has a variant
//! meaning *this build has no layout engine* — milestone 4 wrote that one down
//! in order to delete it here.
//!
//! # What the caller is told, and why the census is the number
//!
//! Every property a book asked for that this build does not implement reaches
//! the report as [`ArchiveWarning::UnimplementedProperty`], **counted by the
//! elements it affected** rather than by the declarations that asked. That is
//! the figure gap 31 says an `As built` is judged on: it is how much of
//! somebody else's format this build actually reads, measured on the book in
//! front of it rather than on a list of specifications.
//!
//! # A book, opened
//!
//! Most callers have [`crate::Document::open`] for it, and say with
//! [`crate::OpenOptions`] how large its pages are and its letters. A chapter
//! has as many pages as its text then needs:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
//! # let file = std::fs::read(path)?;
//! use tinker_pdf::epub::{DEFAULT_FONT_SIZE, DEFAULT_PAGE, PAGE_MARGIN};
//! use tinker_pdf::{Document, OpenOptions};
//!
//! let as_it_is = Document::open(file.clone())?;
//! assert_eq!(as_it_is.page(0).ok_or("a page")?.size(), DEFAULT_PAGE);
//!
//! // Lines of three inches between the margins, on a page of two inches and a half.
//! let mut options = OpenOptions::at_page(216.0 + 2.0 * PAGE_MARGIN, 180.0);
//! options.font_size = 1.5 * DEFAULT_FONT_SIZE;
//! let small = Document::open_with(file, &options)?;
//! assert_eq!(small.page(0).ok_or("a page")?.size(), (288.0, 180.0));
//! assert!(small.page_count() > as_it_is.page_count());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! An archive that is there already is told from a comic by [`route`], which
//! hands back what is no book:
//!
//! ```
//! # let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats");
//! # let read = |name: &str| std::fs::read(format!("{data}/{name}"));
//! # let files = [read("book.epub")?, read("comic.cbz")?];
//! use tinker_pdf::cbz::{ZipArchive, ZipLimits};
//! use tinker_pdf::epub::{route, BookLayout, Limits, Routing};
//!
//! let mut told = Vec::new();
//! for file in &files {
//!     let archive = ZipArchive::open(&file[..], &ZipLimits::DEFAULT)?;
//!     told.push(match route(archive, &Limits::DEFAULT, &BookLayout::default()) {
//!         Routing::Document(pdf, report) => {
//!             assert!(pdf.starts_with(b"%PDF-"));
//!             format!("a book of {} pages", report.pages().len())
//!         }
//!         Routing::Refused(why) => why.to_string(),
//!         Routing::NotEpub(archive) => format!("an archive of {} files", archive.entries().len()),
//!         _ => "something else".to_owned(),
//!     });
//! }
//! assert_eq!(told, ["a book of 2 pages", "an archive of 3 files"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A book may name what is not in it, by its address. The engine asks the host
//! for that, and fetches nothing itself:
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
//! #         "EPUB/one.xhtml" => text
//! #             .replace(
//! #                 "<p>There",
//! #                 concat!(
//! #                     r#"<p><img src="https://a.example/map.png" alt="A map"/></p>"#,
//! #                     "<p>There",
//! #                 ),
//! #             ),
//! #         _ => text.to_owned(),
//! #     },
//! #     &[],
//! # );
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
//! # let picture = std::fs::read(path)?;
//! use std::sync::Arc;
//! use tinker_pdf::cbz::{ZipArchive, ZipLimits};
//! use tinker_pdf::epub::{route_with, BookLayout, Limits, Routing};
//! use tinker_pdf::{HostResources, ResourceName};
//!
//! // This book has a picture by its address, and this host has it.
//! let map = move |name: &ResourceName| {
//!     (name.as_str() == "https://a.example/map.png").then(|| picture.clone())
//! };
//! let host = HostResources::new(Arc::new(map));
//! let archive = ZipArchive::open(&file[..], &ZipLimits::DEFAULT)?;
//! let routed = route_with(archive, &Limits::DEFAULT, &BookLayout::default(), Some(host));
//! let Routing::Document(_, report) = routed else { return Err("no book")? };
//! assert_eq!(report.host_tally().map(|tally| tally.answered), Some(1));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A caller that reads the container and the package itself can have the pages
//! made of them:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
//! # let file = std::fs::read(path)?;
//! use tinker_pdf::cbz::{ZipArchive, ZipLimits};
//! use tinker_pdf::epub::{ocf::Ocf, package, synthesise, BookLayout, Limits};
//! use tinker_pdf::Document;
//!
//! let limits = Limits::DEFAULT;
//! let mut book = Ocf::open(ZipArchive::open(&file[..], &ZipLimits::DEFAULT)?, &limits);
//! let root = book.default_rendition().map_err(|why| why.to_string())?.clone();
//! let package = package::parse(book.read(root.index)?, &root.path, &limits);
//! let package = package.map_err(|why| why.to_string())?;
//!
//! let made = synthesise(&mut book, &package, &limits, &BookLayout::default());
//! let (pdf, _) = made.map_err(|why| why.to_string())?;
//! let title = Document::open(pdf)?.metadata().title;
//! assert_eq!(title.as_deref(), package.title());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What it may cost
//!
//! A book says how much it was, beside the most that one may be:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
//! # let file = std::fs::read(path)?;
//! use tinker_pdf::epub::{BookCost, MAX_EPUB_MANIFEST_ITEMS, MAX_EPUB_SPINE_ITEMS};
//! use tinker_pdf::Document;
//!
//! let document = Document::open(file)?;
//! let cost: BookCost =
//!     document.archive().and_then(|report| report.book_cost()).ok_or("a book")?;
//! assert_eq!((cost.manifest_items, cost.spine_items, cost.pages), (5, 2, 2));
//! assert!(100 * cost.manifest_items < MAX_EPUB_MANIFEST_ITEMS);
//! assert!(100 * cost.spine_items < MAX_EPUB_SPINE_ITEMS);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A caller with little memory may hold it to less. A book that passes that is
//! refused, and no chapter of it is left out:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
//! # let file = std::fs::read(path)?;
//! use tinker_pdf::cbz::{ZipArchive, ZipLimits};
//! use tinker_pdf::epub::{route, BookLayout, Limits, Routing};
//! use tinker_pdf::epub::{MAX_EPUB_MANIFEST_ITEMS, MAX_EPUB_SPINE_ITEMS, MAX_OCF_PATH_LEN};
//! use tinker_pdf::ArchiveRefusal;
//!
//! let small = Limits {
//!     max_path_len: MAX_OCF_PATH_LEN / 64,
//!     max_manifest_items: MAX_EPUB_MANIFEST_ITEMS / 16,
//!     max_spine_items: MAX_EPUB_SPINE_ITEMS / 16,
//!     ..Limits::DEFAULT
//! };
//! let archive = ZipArchive::open(&file[..], &ZipLimits::DEFAULT)?;
//! assert!(matches!(route(archive, &small, &BookLayout::default()), Routing::Document(..)));
//! let archive = ZipArchive::open(&file[..], &ZipLimits::DEFAULT)?;
//! let less = Limits { max_spine_items: 1, ..small };
//! let routed = route(archive, &less, &BookLayout::default());
//! assert!(matches!(routed, Routing::Refused(ArchiveRefusal::TooLarge)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is not as it was asked for
//!
//! Sizes that no page has are not laid out in, and which they were is told:
//!
//! ```
//! use tinker_pdf::epub::{BookLayout, BookOptionDefect, DEFAULT_PAGE, MAX_PAGE_SIDE};
//!
//! let (layout, told) = BookLayout::sanitised((f64::NAN, 2.0 * MAX_PAGE_SIDE), 14.0);
//! assert_eq!(layout, BookLayout { page: DEFAULT_PAGE, font_size: 14.0 });
//! assert_eq!(told, [BookOptionDefect::PageWidth, BookOptionDefect::PageHeight]);
//! ```
//!
//! A chapter that cannot be read has a page in its place, so that those after
//! it keep their numbers:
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
//! #             .replace(r#"href="two.xhtml""#, r#"href="deux.xhtml""#),
//! #         _ => text.to_owned(),
//! #     },
//! #     &[],
//! # );
//! use tinker_pdf::epub::SpineDefect;
//! use tinker_pdf::{ArchiveWarning, Document};
//!
//! // This is a book that has no file of the name that its second chapter has.
//! let document = Document::open(file)?;
//! assert_eq!(document.page_count(), 2);
//! let warnings = document.archive().ok_or("a report")?.warnings();
//! let defect = SpineDefect::ResourceMissing;
//! assert_eq!(warnings, [ArchiveWarning::SpinePage { page: 1, defect }]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub(crate) mod controls;
mod formula;
mod math_face;
mod mathml;
#[cfg(feature = "epub")]
pub mod nav;
pub mod obfuscation;
pub mod ocf;
#[cfg(feature = "epub")]
pub mod overlays;
#[cfg(feature = "epub")]
pub mod package;
#[doc(hidden)]
pub mod paint;
pub(crate) mod parts;
pub(crate) mod places;
#[doc(hidden)]
pub mod read;
#[doc(hidden)]
pub mod svg;
mod tagging;
pub mod typeface;
pub mod xhtml;

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[cfg(feature = "epub")]
use tinker_pdf_cos::build::OutlineEntry;
use tinker_pdf_cos::build::{ImageData, Target, WrittenImage};
use tinker_pdf_cos::dest::uri_of;
use tinker_pdf_cos::DocumentBuilder;
use tinker_pdf_crypto::sha2::sha256;
use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::font_face::FontFace;
#[cfg(feature = "epub")]
use tinker_pdf_css::font_face::FontSource;
use tinker_pdf_css::media::MediaContext;
use tinker_pdf_css::parser::{parse as css_parse, Stylesheet};
#[cfg(feature = "epub")]
use tinker_pdf_css::property::FontFamily;
use tinker_pdf_css::property::ImageOrientation as Orienting;
use tinker_pdf_css::{Budget as CssBudget, Limits as CssLimits, NoImports};
use tinker_pdf_filters::ImageOrientation;
use tinker_pdf_layout::{
    layout_with, BoxNode, Budget as LayoutBudget, FrameFragment, FrameKind, Limits as LayoutLimits,
    Options as LayoutOptions, Page as LayoutPage, TextRun, Warning as LayoutWarning,
};
use tinker_pdf_svg::Limits as SvgLimits;
use tinker_pdf_xml::Limits as XmlLimits;
use tinker_pdf_zip::limits as zip_limits;
#[cfg(feature = "epub")]
use tinker_pdf_zip::{Archive, EntryError};

use crate::cbz::{
    image_format, ArchiveWarning, ImageDefect, ImageFormat, PageOrigin, MAX_SYNTHESISED_PDF,
    PLACEHOLDER_GREY,
};
#[cfg(feature = "epub")]
use crate::cbz::{
    ArchiveRefusal, ArchiveReport, ArchiveTotal, Refused, Routed, DOCUMENT_OVERHEAD, PAGE_OVERHEAD,
};
#[cfg(feature = "epub")]
use crate::host_resources::HostResources;
use crate::typography::Typography;
use crate::ImageLimits;
use ocf::resolve_reference;
#[cfg(feature = "epub")]
use package::{FallbackDefect, Package, RenditionLayout};
use paint::{draw_page_tagged, page_target, run_rect, BookMetrics, Fonts, Frame};
use parts::Tally;
use typeface::{FaceDefect, FaceSet};

/// Every `@font-face` that did not become a face, deduplicated by family and
/// defect with a count.
///
/// Sorted by count and then by family and defect, which is what
/// [`read::Census::ranked`] does for a property and for the same reason: a
/// report is read top-down and the entry a producer should act on first is the
/// one that cost the most faces. Sorting also makes the warning list a function
/// of the book rather than of the order the reader met its stylesheets in,
/// which a determinism fingerprint depends on.
fn ranked_face_defects(defects: &[(String, FaceDefect)]) -> Vec<(String, FaceDefect, usize)> {
    let mut out: Vec<(String, FaceDefect, usize)> = Vec::new();
    for (family, defect) in defects {
        match out.iter_mut().find(|(f, d, _)| f == family && d == defect) {
            Some(slot) => slot.2 += 1,
            None => out.push((family.clone(), defect.clone(), 1)),
        }
    }
    crate::sort::by(&mut out, |a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.0.cmp(&b.0))
            .then_with(|| a.1.describe().cmp(&b.1.describe()))
    });
    out
}

// ---- Bounds -----------------------------------------------------------------

/// The most bytes one container path may be.
///
/// OCF 3.3 §4.2.3's own number, taken rather than invented: *"content paths
/// MUST NOT exceed 65535 bytes"*. It is a bound in ruling 1's sense as well as
/// a validity rule, because a path is a `String` this engine builds out of an
/// attacker-chosen XML attribute value — and an attribute value may be as long
/// as the part that holds it.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends | 65 535 (the container built *past* this cap names a path of 65 536; the longest path in any real book here is 39) |
/// | A 200-page comic | 0 |
/// | A 200-page fixed document | 0 |
/// | **This cap** | **65 535** |
///
/// Charged against the reference **before** it is merged with a base and before
/// its dot segments are removed, which is `tinker-pdf-zip`'s own posture: a
/// permit is what has been promised, not what happened to arrive. Charging
/// afterwards would mean allocating the 128 MiB path first and refusing it
/// second.
///
/// **Not** a cap on a container path's *depth*, and that absence is argued
/// rather than overlooked: nothing here touches a filesystem, so depth bounds
/// no allocation and no recursion — `remove_dot_segments` is a loop over a
/// `Vec` — and length is what costs. It is `tinker-pdf-zip`'s stated reason for
/// having no such cap either.
///
/// **Not** a cap on one *segment*, and that is a different absence with a
/// different argument. §4.2.3 also says a file name must not exceed 255 bytes,
/// and that clause is enforced by nothing here: it is an interoperability rule
/// about somebody else's file system, this engine never writes a file, and
/// refusing a path that names an entry the container actually holds would lose
/// a book over it. See [`ocf::resolve_reference`].
///
/// Reachable: `a_content_path_past_the_length_cap_is_refused_by_name` builds
/// the real 65 536-byte reference rather than lowering the constant, because a
/// cap proved only against a lowered copy of itself has not been proved to
/// fire.
pub const MAX_OCF_PATH_LEN: usize = 65_535;

/// Manifest items admitted from one package document (§5.6).
///
/// | | Items |
/// | --- | --- |
/// | The most any fixture in this repository spends | 8 192 (the manifest built *past* this cap; the largest real book here has 96) |
/// | A 200-page comic | 0 |
/// | A 200-page fixed document | 0 |
/// | **This cap** | **8 192** |
///
/// A per-item cap and **not** a work cap, which is the distinction gap 31's
/// bounds table asks each of these to state: one manifest belongs to one
/// package document, one package document belongs to one book, and the count
/// here is the count in that one file. What the *product* of this and something
/// else would cost is milestone 6's `MAX_SELECTOR_MATCHES`, and it is named
/// there rather than pretended to be here.
///
/// Reachable: an `<item/>` is fourteen bytes, so a package document inside
/// `MAX_ZIP_ENTRY_BYTES` can name nine million of them.
pub const MAX_EPUB_MANIFEST_ITEMS: usize = 8_192;

/// Spine itemrefs admitted (§5.7), each of which is a page or more.
///
/// | | Itemrefs |
/// | --- | --- |
/// | The most any fixture in this repository spends | 4 096 (the spine built *past* this cap; the longest real spine here is 94) |
/// | A 200-page comic | 0 |
/// | A 200-page fixed document | 0 |
/// | **This cap** | **4 096** |
///
/// **The manifest cap does not bound this**, and that is worth stating because
/// the `const` relation below puts them in order and could be read as claiming
/// it does. `epubcheck` reports two itemrefs naming one manifest item as
/// `OPF-034`, which is an error and not a well-formedness failure — so a
/// hostile package document may name one item four thousand times, exactly as
/// gap 30 found four thousand `PageContent` elements naming one part. The
/// ordering is a policy, the cap is the bound.
///
/// Reachable: an `<itemref/>` is twelve bytes.
pub const MAX_EPUB_SPINE_ITEMS: usize = 4_096;

/// How far §3.5.1's manifest fallback chain is followed.
///
/// | | Links |
/// | --- | --- |
/// | The most any fixture in this repository spends | 17 (the chain built *past* this cap; **no real book in either corpus carries a `fallback` attribute at all**) |
/// | A 200-page comic | 0 |
/// | A 200-page fixed document | 0 |
/// | **This cap** | **16** |
///
/// **The depth cap and the cycle guard are two rules and not one**, and both
/// are in [`Package::content_document`] under different names. A chain of
/// twenty distinct ids is not a cycle and a cycle of two is not deep; a build
/// with only the guard walks every chain to its end and a build with only the
/// cap reports a cycle as depth. Gap 30's `MAX_XPS_RESOURCE_DEPTH` found the
/// same pair one format over.
///
/// Reachable: the longest acyclic chain is one link per manifest item, so
/// [`MAX_EPUB_MANIFEST_ITEMS`] is the ceiling in front of it.
///
/// A chapter that is so many links away from its text, and one that is a link
/// further:
///
/// ```
/// # let chain = |links: usize| {
/// #     let pdf = r#"href="a.pdf" media-type="application/pdf""#;
/// #     let item = |at: usize| format!(r#"<item id="i{at}" {pdf} fallback="i{}"/>"#, at + 1);
/// #     let items: String = (0..links).map(item).collect();
/// #     let text = r#"href="text.xhtml" media-type="application/xhtml+xml""#;
/// #     let markup = format!(
/// #         r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata/>
/// #         <manifest>{items}<item id="i{links}" {text}/></manifest>
/// #         <spine><itemref idref="i0"/></spine></package>"#
/// #     );
/// #     let limits = tinker_pdf::epub::Limits::DEFAULT;
/// #     tinker_pdf::epub::package::parse(markup.as_bytes(), "a.opf", &limits).expect("it reads")
/// # };
/// use tinker_pdf::epub::package::FallbackDefect;
/// use tinker_pdf::epub::MAX_EPUB_FALLBACK_DEPTH;
///
/// // `chain` is a package whose first item leads to its text by so many links.
/// let package = chain(MAX_EPUB_FALLBACK_DEPTH);
/// assert_eq!(package.content_document(&package.items()[0])?.href, "text.xhtml");
/// let package = chain(MAX_EPUB_FALLBACK_DEPTH + 1);
/// assert_eq!(package.content_document(&package.items()[0]), Err(FallbackDefect::TooDeep));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_EPUB_FALLBACK_DEPTH: usize = 16;

/// The relations, in a `const` block so a build that broke one **does not
/// compile**.
///
/// Gap 29's milestone 5 established the rung and gap 30's milestone 3 copied
/// it: a relation between constants is checked where the constants are, not in
/// a test that might not be run.
///
/// The bound on how many pages a book comes to is none of these: one spine item
/// of 128 MiB of text is as many pages as its length allows, so that is a bound
/// of layout's, [`tinker_pdf_layout::limits::MAX_LAYOUT_PAGES`].
const _: () = {
    assert!(
        MAX_EPUB_FALLBACK_DEPTH < MAX_EPUB_MANIFEST_ITEMS,
        "a fallback chain cannot be longer than the manifest it walks, so a \
         deeper cap could never fire"
    );
    assert!(
        MAX_EPUB_SPINE_ITEMS < MAX_EPUB_MANIFEST_ITEMS,
        "the spine cap is at or above the manifest cap"
    );
    assert!(
        MAX_EPUB_MANIFEST_ITEMS < zip_limits::MAX_ZIP_ENTRIES,
        "the manifest cap is at or above the archive reader's own entry cap, so \
         a book that reached it would have been refused first"
    );
};

/// Resource ceilings for reading an OCF container and its package document.
///
/// Separate from [`crate::cbz::Limits`] and from [`crate::xps::Limits`] for
/// their stated reason: they bound different things, and a caller that lowered
/// one should not silently lower another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of one container path. See [`MAX_OCF_PATH_LEN`].
    pub max_path_len: usize,
    /// Manifest items. See [`MAX_EPUB_MANIFEST_ITEMS`].
    pub max_manifest_items: usize,
    /// Spine itemrefs. See [`MAX_EPUB_SPINE_ITEMS`].
    pub max_spine_items: usize,
    /// Bytes of the document handed to the parser. See
    /// [`crate::cbz::MAX_SYNTHESISED_PDF`], reused rather than duplicated
    /// because it bounds the same thing for the same reason.
    pub max_synthesised: usize,
    /// What the markup reader is allowed to spend, per file.
    pub xml: XmlLimits,
    /// What the cascade is allowed to spend, per book.
    ///
    /// Held whole rather than flattened into fields here, because
    /// `tinker_pdf_css::Limits` already says what each of its numbers bounds
    /// and a copy of that reasoning in a second struct is a copy that goes out
    /// of date. The same argument [`XmlLimits`] is carried under, one crate
    /// over.
    pub css: CssLimits,
    /// What layout and fragmentation are allowed to spend, per book.
    pub layout: LayoutLimits,
    /// What one SVG content document may cost (Tier 4's SVG lane).
    ///
    /// Held whole for `css`'s reason exactly: `tinker_pdf_svg::Limits` already
    /// says what each of its five numbers bounds, and a copy of that reasoning
    /// in a second struct is a copy that goes out of date.
    pub svg: SvgLimits,
    /// Items that stand in for one another, one after another. See
    /// [`MAX_EPUB_FALLBACK_DEPTH`].
    pub max_fallback_depth: usize,
    /// Levels of the table of contents. See [`nav::MAX_NAV_DEPTH`].
    #[cfg(feature = "epub")]
    pub max_nav_depth: usize,
    /// Entries of one level of it. See [`nav::MAX_NAV_SIBLINGS`].
    #[cfg(feature = "epub")]
    pub max_nav_siblings: usize,
    /// Bytes of one font once it is out of its WOFF container.
    pub max_unpacked_face: usize,
    /// Bytes that one picture is decoded into: those of one entry of a container. See
    /// `tinker_pdf_zip::limits::MAX_ZIP_ENTRY_BYTES`.
    pub max_entry_bytes: usize,
    /// What a picture is decoded under besides, by its format.
    pub images: ImageLimits,
}

impl Limits {
    /// The constants above, which is what [`Default`] hands back.
    pub const DEFAULT: Self = Self {
        max_path_len: MAX_OCF_PATH_LEN,
        max_manifest_items: MAX_EPUB_MANIFEST_ITEMS,
        max_spine_items: MAX_EPUB_SPINE_ITEMS,
        max_synthesised: MAX_SYNTHESISED_PDF,
        xml: XmlLimits::DEFAULT,
        css: CssLimits::DEFAULT,
        layout: LayoutLimits::DEFAULT,
        svg: SvgLimits::DEFAULT,
        max_fallback_depth: MAX_EPUB_FALLBACK_DEPTH,
        #[cfg(feature = "epub")]
        max_nav_depth: nav::MAX_NAV_DEPTH,
        #[cfg(feature = "epub")]
        max_nav_siblings: nav::MAX_NAV_SIBLINGS,
        max_unpacked_face: tinker_pdf_font::container::MAX_UNPACKED_FACE,
        max_entry_bytes: zip_limits::MAX_ZIP_ENTRY_BYTES,
        images: ImageLimits::DEFAULT,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

// ---- The page box a book has no opinion about -------------------------------

/// The page box a reflowable book is laid out into when the caller states none:
/// **432 × 648 points, six inches by nine.**
///
/// A number has to be chosen and defended, exactly as gap 29 had to defend one
/// image pixel to one PDF point:
///
/// - It is the size the medium is printed at. A trade paperback is 6 × 9
///   inches, and an EPUB is a book rather than a report; US Letter would set
///   ninety-character lines no typographer would.
/// - `Page::size()` then reports a number a host can size a viewport with, and
///   `RenderOptions::default()` at 72 dpi renders it at 432 × 648 pixels.
/// - And it is **stated**, here, with the sentence that has to be said:
///   **for a reflowable book the page count is a function of this number and is
///   not a property of the file.** Two hosts that pass different boxes get
///   different books, on purpose.
pub const DEFAULT_PAGE: (f64, f64) = (432.0, 648.0);

/// The margin between the page box and the text, in points: **36, half an
/// inch**.
///
/// `tinker-pdf-layout`'s `Options` is a **content area** and not a page: that
/// crate says in as many words that page margins are the caller's, *"because a
/// reading system's margins are a presentation choice and this crate has no
/// opinion about them"*. This is the caller, and this is the opinion.
///
/// Half an inch is the smallest margin a trade paperback is set with, and the
/// number matters more than it looks: at 432 points wide it leaves 360 points
/// of measure, which at 12 point Times is about 66 characters a line — inside
/// the 45-to-75 band every typographic manual gives. A page with no margin at
/// all would set 79, and one with an inch would set 53 and add pages to every
/// book.
///
/// **It is not the `body` margin and does not replace it.** HTML's own
/// `body { margin: 8px }` is in `ua.css` and cascades like any other rule, so
/// a book that sets `body { margin: 0 }` gets its text 36 points from the page
/// edge rather than at it.
pub const PAGE_MARGIN: f64 = 36.0;

/// The base font size a reflowable book is laid out at, in points, when the
/// caller states none.
///
/// Twelve, which is what `1rem` and an unstyled paragraph resolve to. How many
/// pages a book has goes by it as it does by the page: larger letters break into
/// more lines.
pub const DEFAULT_FONT_SIZE: f64 = 12.0;

/// The largest page side this build will lay a book into, in points.
///
/// PDF 1.7 Annex C.2 fixes the maximum coordinate of a page at 14 400 units —
/// two hundred inches — so a caller asking for more is asking for a page no
/// conforming reader will display. The side is [`DEFAULT_PAGE`]'s then and the
/// book is not refused, because it is the *caller's* number rather than the
/// file's and a host that passes nonsense should still get its book.
pub const MAX_PAGE_SIDE: f64 = 14_400.0;

/// What one book spent against the caps that bound it (gap 31, milestone 13).
///
/// **A bound nobody can measure is a bound nobody can check**, which is the
/// argument [`crate::cbz::ArchiveReport::synthesised_bytes`] already carries
/// for one cap, generalised to the ten this format's own reading path spends
/// against. Milestone 13's ledger row asks for a **book yardstick** beside gap
/// 29's comic and gap 30's fixed document, and a yardstick written as arithmetic
/// alone is a guess that nothing contradicts: this is what turns it into a
/// figure a test can hold a real book against.
///
/// Every field is a **book total** rather than a per-document one, because
/// [`crate::epub::synthesise`] makes one CSS budget and one layout budget for
/// the whole spine and never refunds either. The two exceptions carry their own
/// sentence below. The last two count shaping work rather than a cap of this
/// format's: what the book's embedded faces built of their kept plans and
/// indexes, which a face builds once whatever the spine's length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BookCost {
    /// Manifest items admitted. See [`MAX_EPUB_MANIFEST_ITEMS`].
    pub manifest_items: usize,
    /// Spine `<itemref>`s admitted. See [`MAX_EPUB_SPINE_ITEMS`].
    pub spine_items: usize,
    /// CSS tokens charged across the book. See
    /// [`tinker_pdf_css::limits::MAX_CSS_TOKENS`].
    pub css_tokens: usize,
    /// Qualified rules admitted. See [`tinker_pdf_css::limits::MAX_CSS_RULES`].
    pub css_rules: usize,
    /// Declarations admitted. See
    /// [`tinker_pdf_css::limits::MAX_CSS_DECLARATIONS`].
    pub css_declarations: usize,
    /// Compound-against-element tests. See
    /// [`tinker_pdf_css::limits::MAX_SELECTOR_MATCHES`].
    pub selector_matches: usize,
    /// Boxes generated. See [`tinker_pdf_layout::limits::MAX_BOX_TREE_NODES`].
    pub boxes: usize,
    /// Break opportunities evaluated. See
    /// [`tinker_pdf_layout::limits::MAX_LINE_BREAK_WORK`].
    pub break_work: usize,
    /// Float examinations. See
    /// [`tinker_pdf_layout::limits::MAX_LAYOUT_WORK`].
    pub layout_work: usize,
    /// Pages the spine fragmented into. See
    /// [`tinker_pdf_layout::limits::MAX_LAYOUT_PAGES`].
    ///
    /// **The one figure here that is a function of the caller's page box rather
    /// than of the book**, which is [`DEFAULT_PAGE`]'s own sentence arriving in
    /// a measurement: two hosts that pass different boxes get different numbers
    /// out of the same file, on purpose.
    pub pages: usize,
    /// Shaping plans the book's embedded faces built: one for each distinct
    /// `(table, script, language, features)` a stage of its text asked for,
    /// each built once per face however many runs, lines and pages ask
    /// again (`tinker_pdf_shape::Plans::plans_built`), an instance of a
    /// variable face, and a face the build carries that its text was drawn
    /// in, counting as a face. Bounded per face by
    /// `tinker_pdf_shape::Limits::max_index_bytes`.
    pub shaping_plans: usize,
    /// Lookup coverage indexes the book's embedded faces built: once per
    /// lookup a plan names, per face (`tinker_pdf_shape::Plans::indexes_built`).
    pub shaping_indexes: usize,
}

/// What a book's embedded faces, the instances of its variable ones and the
/// faces the build carries that its text was drawn in built of their shaping
/// plans and indexes, summed:
/// [`BookCost::shaping_plans`] and [`BookCost::shaping_indexes`].
fn shaping_built(faces: &FaceSet) -> (usize, usize) {
    let (plans, indexes) = faces
        .drawn()
        .fold((0u64, 0u64), |(plans, indexes), (_, face)| {
            (
                plans.saturating_add(face.plans.plans_built()),
                indexes.saturating_add(face.plans.indexes_built()),
            )
        });
    (
        usize::try_from(plans).unwrap_or(usize::MAX),
        usize::try_from(indexes).unwrap_or(usize::MAX),
    )
}

/// What a reflowable book needs decided before it has any pages.
///
/// Built from [`crate::OpenOptions`] by [`BookLayout::sanitised`], which is
/// where a caller's number stops being arbitrary. It is a plain `Copy` struct
/// and holds no font provider: a provider decides *metrics*, which is milestone
/// 7's business, and keeping it in the facade is what keeps this module off
/// `crate::fonts`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BookLayout {
    /// The page box, in points.
    pub page: (f64, f64),
    /// The base font size, in points.
    pub font_size: f64,
}

impl Default for BookLayout {
    fn default() -> Self {
        BookLayout {
            page: DEFAULT_PAGE,
            font_size: DEFAULT_FONT_SIZE,
        }
    }
}

/// Which of a caller's numbers could not be used.
///
/// Three names and not one, because a caller that passed a bad width and a bad
/// font size has two bugs, and a report that said "the options were unusable"
/// tells it neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BookOptionDefect {
    /// The page width is not finite, is not positive, or is past
    /// [`MAX_PAGE_SIDE`].
    ///
    /// Remedy: give a finite width of more than 0 points.
    PageWidth,
    /// The page height, likewise.
    ///
    /// Remedy: give a finite height of more than 0 points.
    PageHeight,
    /// The base font size is not finite, is not positive, or is larger than the
    /// page it would be set on.
    ///
    /// Remedy: give a finite size of more than 0 points that fits the page.
    FontSize,
    /// The margin a creation call asked for is not finite, is negative, or
    /// leaves the page no content area ([`crate::FromHtml`]). A book's margin
    /// is [`PAGE_MARGIN`] and is never the caller's, so no book reports this.
    ///
    /// Remedy: give a margin that leaves room on the page.
    Margin,
    /// [`crate::OpenOptions::address`] is neither a path below the root its
    /// provider serves nor an absolute URL a reference can be resolved
    /// against, so the document was read as lying at the root.
    ///
    /// Remedy: give a path below the root, or an absolute URL.
    Address,
}

impl BookLayout {
    /// A usable layout, and what had to be replaced to get one.
    ///
    /// Each field is checked on its own and replaced with its default on its
    /// own, so a caller that passed a good box and a bad font size keeps the
    /// box. Nothing here refuses: a page box is the caller's number and a
    /// refusal would be an `OpenError` about the *file*, which would be a lie.
    #[must_use]
    pub fn sanitised(page: (f64, f64), font_size: f64) -> (BookLayout, Vec<BookOptionDefect>) {
        let usable = |value: f64| value.is_finite() && value > 0.0 && value <= MAX_PAGE_SIDE;
        let mut defects = Vec::new();
        let width = if usable(page.0) {
            page.0
        } else {
            defects.push(BookOptionDefect::PageWidth);
            DEFAULT_PAGE.0
        };
        let height = if usable(page.1) {
            page.1
        } else {
            defects.push(BookOptionDefect::PageHeight);
            DEFAULT_PAGE.1
        };
        // A font larger than the page it is set on paginates into one glyph per
        // page, or into none, and either way it is not a book. The bound is the
        // page rather than a constant, because a 14 400-point page can honestly
        // carry a 400-point heading.
        let font_size = if font_size.is_finite() && font_size > 0.0 && font_size <= height {
            font_size
        } else {
            defects.push(BookOptionDefect::FontSize);
            DEFAULT_FONT_SIZE
        };
        (
            BookLayout {
                page: (width, height),
                font_size,
            },
            defects,
        )
    }
}

// ---- What one spine item became ---------------------------------------------

/// Why a page is the neutral placeholder rather than the chapter it stands for:
/// what the book is wrong about, or which of this build's bounds the chapter
/// passed. A page that draws nothing and says nothing would be a blank one
/// reported as a success.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SpineDefect {
    /// The `idref` names no manifest item — or the attribute is absent, which
    /// §5.7.2 forbids.
    ///
    /// Remedy: have the book's `spine` name an item of its `manifest`.
    IdrefUnresolved,
    /// The manifest item's `href` is not a container path under §4.2.3.
    ///
    /// Remedy: have the book's `manifest` name a path inside the book.
    HrefUnusable,
    /// The `href` resolves to a container path the archive does not hold.
    ///
    /// Distinct from [`SpineDefect::HrefUnusable`] because the two blame
    /// different halves of the book: a reference that is not a path is the
    /// package document being wrong, and a path naming no entry is the
    /// container missing a file.
    ///
    /// Remedy: put the chapter into the book at the path that its `manifest`
    /// names.
    ResourceMissing,
    /// The content document is encrypted, and this build has no key to it
    /// ([`ocf::Ocf::is_encrypted`]). The pages of a book that are not encrypted are
    /// drawn all the same: OCF encrypts each file by itself (§4.2.6.3.2).
    ///
    /// Remedy: read the book with a program that has its key. The engine has
    /// none.
    Encrypted,
    /// An SVG content document (§6.2) that would not read at all.
    ///
    /// **Not "this build reads no SVG"** — it does, since Tier 4's SVG lane.
    /// This is one of `tinker_pdf_svg::Refusal`'s six: markup that is not XML,
    /// a root that is not an `<svg>`, a `<use>` that reaches its own ancestor,
    /// or one of the four ceilings. The refusal travels so a caller can tell a
    /// bomb from a truncated file, which is ruling 10 applied to the one place
    /// an SVG produces no picture at all.
    SvgUnreadable(tinker_pdf_svg::Refusal),
    /// §3.5.1's fallback chain does not reach an EPUB content document.
    #[cfg(feature = "epub")]
    Fallback(FallbackDefect),
    /// The cascade refused the document: one of `tinker-pdf-css`'s caps fired.
    ///
    /// **Named apart from [`SpineDefect::NotFragmented`]** because the two are
    /// different halves of the reader and a caller can act on the difference:
    /// a document with a million selectors is refused here and a document with
    /// a million line boxes is refused there, and a build that reported both as
    /// "the chapter did not lay out" would have merged the two things a bound
    /// exists to tell apart.
    ///
    /// Remedy: raise the limit of `css` that it passes, of
    /// `OpenOptions::limits`, or write fewer style rules, or split the chapter.
    NotStyled,
    /// Layout or fragmentation refused the document: one of
    /// `tinker-pdf-layout`'s caps fired, or the page box has no usable area.
    ///
    /// Remedy: raise the limit of `layout` that it passes, of
    /// `OpenOptions::limits`, or split the chapter, or give the page a size
    /// that has room.
    NotFragmented,
}

// ---- Routing ----------------------------------------------------------------

/// What one already-open archive turned out to be.
///
/// The archive travels **inside** this enum on the way out rather than being
/// opened twice, which is gap 30 milestone 3's exit criterion inherited whole:
/// opening it to sniff and again to read doubles the central-directory walk and
/// creates a window in which the two reads could disagree about the same bytes.
#[non_exhaustive]
#[cfg(feature = "epub")]
pub enum Routing<'a> {
    /// An OCF container that paginated: the synthesised PDF and what it cost.
    Document(Vec<u8>, ArchiveReport),
    /// An OCF container this build will not read. **Refused by name**, which is
    /// the feature rather than the absence of one.
    Refused(ArchiveRefusal),
    /// Not an EPUB. The archive is handed back **unread** for the comic path.
    NotEpub(Archive<'a>),
}

/// Decides whether an open archive is an EPUB, and lays it out if it is.
///
/// The cheap half runs first and costs no read at all: a ZIP with no
/// `META-INF/container.xml` item is not an OCF container, which is every comic
/// archive there has ever been, and it comes straight back as
/// [`Routing::NotEpub`] having spent nothing.
#[must_use]
#[cfg(feature = "epub")]
pub fn route<'a>(archive: Archive<'a>, limits: &Limits, layout: &BookLayout) -> Routing<'a> {
    route_with(archive, limits, layout, None)
}

/// [`route`], with `host` answering for the book's remote resources
/// ([`ocf::Ocf::with_host`]) where there is one.
#[must_use]
#[cfg(feature = "epub")]
pub fn route_with<'a>(
    archive: Archive<'a>,
    limits: &Limits,
    layout: &BookLayout,
    host: Option<HostResources>,
) -> Routing<'a> {
    match routed(archive, limits, layout, Typography::default(), host) {
        Ok(Routed::Document(pdf, report)) => Routing::Document(pdf, report),
        Ok(Routed::Another(archive)) => Routing::NotEpub(archive),
        Err(why) => Routing::Refused(why.into()),
    }
}

/// [`route_with`], with the total that the pages pass where the document is refused for one.
#[cfg(feature = "epub")]
pub(crate) fn routed<'a>(
    archive: Archive<'a>,
    limits: &Limits,
    layout: &BookLayout,
    typography: Typography,
    host: Option<HostResources>,
) -> Result<Routed<'a>, Refused> {
    if !ocf::is_container(&archive) {
        return Ok(Routed::Another(archive));
    }
    let mut book = ocf::Ocf::open(archive, limits);
    if let Some(host) = host {
        book = book.with_host(host);
    }
    let package = package_of(&mut book, limits)?;
    let (pdf, report) = all_pages(&mut book, &package, limits, layout, typography)?;
    Ok(Routed::Document(pdf, report))
}

/// A book's package document, read out of its container.
///
/// The order is `container.xml`, then `encryption.xml`, then the package
/// document, and it is a decision rather than an accident. `container.xml` is
/// the file §4.2.6.3 **requires**, and a container whose required file will not
/// read has failed before the question of what is encrypted arises;
/// `encryption.xml` comes before the package document because what it names is
/// not read from there on, and is not what it would be taken for.
#[cfg(feature = "epub")]
pub(crate) fn package_of(
    book: &mut ocf::Ocf<'_>,
    limits: &Limits,
) -> Result<Package, ArchiveRefusal> {
    // The rootfile is resolved as well as parsed: a container naming a package
    // document the book does not hold is a different sentence from one whose
    // markup will not read, and the two have different names. Which of them a
    // build reports is also the only observable difference between resolving
    // `full-path` against the container root and resolving it against
    // `META-INF/` — see `ocf::Ocf::default_rendition`.
    let rendition = book.default_rendition()?;
    let (path, index) = (rendition.path.clone(), rendition.index);
    // What is under a font obfuscation is read as such, and what is under anything
    // else is really encrypted, and this engine holds no key: the container hands
    // none of it out from here on.
    book.encryption()?;

    match book.read(index) {
        Ok(bytes) => package::parse(bytes, &path, limits),
        // §4.2.6.3.2 forbids it, and nothing can be read of a book without one.
        Err(EntryError::Encrypted) => Err(ArchiveRefusal::EncryptedResources),
        Err(_) => Err(ArchiveRefusal::UnreadablePackageDocument),
    }
}

/// One spine item, read as far as it went.
struct Chapter {
    /// The page box this chapter's own pages are, in points, and the margin
    /// inside it.
    ///
    /// **Per chapter and not per book**, which is milestone 12's whole
    /// structural change. A reflowable chapter takes the caller's box and the
    /// reading system's margin; a pre-paginated one takes its own §8.2.2.6
    /// viewport with **no** margin, because EPUB RS 3.3 §8.1.2 makes the
    /// viewport the initial containing block and a margin inside it would be a
    /// page the author did not design.
    frame: Frame,
    /// Whether EPUB 3.3 §8.2 makes this itemref pre-paginated.
    ///
    /// It is a field rather than a question asked of the package at each
    /// reader, because the answer is §8.2.2's **resolution** of two
    /// declarations — the book's and the itemref's — and a second caller
    /// resolving it again is a second chance to resolve it differently.
    fixed: bool,
    /// Whether its flow is cut into pages at the frame's height: of one that is
    /// not, a pre-paginated one or a box on a page, there is one page, which
    /// cuts what goes past it.
    paginated: bool,
    /// The container path the content document was read from, or the `idref`
    /// or `href` that named nothing.
    name: String,
    /// The container path, when there is one, for resolving a reference
    /// written **in** this document.
    path: Option<String>,
    /// Why this chapter is a placeholder, or `None` when it is a chapter.
    defect: Option<SpineDefect>,
    /// The element tree and its computed styles.
    reading: Option<read::Reading>,
    /// An SVG content document's display list, for a spine item that is one.
    ///
    /// Beside `reading` rather than inside it, because the two are different
    /// readers of different languages: a chapter has one or the other and never
    /// both, and a build that made an SVG pretend to be a `Reading` would have
    /// to answer `dom`, `census` and `font_faces` for a document with no
    /// elements a cascade has ever heard of.
    svg: Option<tinker_pdf_svg::Scene>,
    /// The pages this chapter's text needed, or empty for a placeholder.
    pages: Vec<LayoutPage>,
    /// The base direction UAX #9's P2 and P3 found for each bidi paragraph
    /// of `pages` whose container leaves it to them, by its number
    /// (`paint::split_at_levels`): the direction its elements declare.
    bases: BTreeMap<usize, bool>,
    /// The index of the first page of this chapter that is written
    /// ([`Chapter::written`]) in the whole document.
    first_page: usize,
    /// The first of its pages that each element is on ([`first_pages`]).
    first_pages: OnceCell<Vec<Option<u32>>>,
    /// What it is of a document that is written in parts, or nothing of one that
    /// is there as a whole.
    part: Option<parts::Part>,
}

impl Chapter {
    /// How many pages this chapter contributes.
    ///
    /// **A placeholder still contributes one**, which is the rule milestone 4
    /// established and this milestone does not get to relax: dropping a spine
    /// item does not renumber a page, it removes a chapter.
    /// **EPUB RS 3.3 §8.1's spine rule is enforced in exactly one place and
    /// this is not it.** A pre-paginated content document is *"exactly one page
    /// per spine itemref"*, and the first draft said so twice: once here, as an
    /// early `return 1`, and once at the layout, which truncates a fixed
    /// chapter's pages to the first. The injection matrix deleted this half and
    /// nothing failed -- because the truncation had already made the vector one
    /// page long, and a chapter that laid out to nothing takes the `max(1)`
    /// below. A rule enforced twice hides the reachable half, so the sentence
    /// lives where the pages are decided and this function answers only what it
    /// is holding.
    fn page_count(&self) -> usize {
        self.pages.len().max(1)
    }

    /// How many of its pages are before those that are written: of a document that
    /// is written in parts what is on the pages that are.
    fn pages_before(&self) -> usize {
        self.part.as_ref().map_or(0, |part| part.whole.start)
    }

    /// Its pages that are written: all, but of a document that is written in parts
    /// those that a part is done with.
    fn written(&self) -> &[LayoutPage] {
        match &self.part {
            Some(part) => self.pages.get(part.whole.clone()).unwrap_or_default(),
            None => &self.pages,
        }
    }

    /// What its elements are numbered by.
    fn numbers(&self) -> parts::Numbers {
        self.part
            .as_ref()
            .map_or_else(Default::default, |part| part.numbers)
    }

    /// The first page carrying text from `element` or from anything under it.
    ///
    /// Falls back to the chapter's own first page, which is the honest answer
    /// for a destination naming an element with no text in it at all: the
    /// chapter is where the reference points and the exact line is not
    /// knowable. Writing the page of whichever element happened to be nearest
    /// would be the plausible-and-wrong answer.
    fn page_of(&self, element: usize) -> usize {
        let Some(reading) = &self.reading else {
            return self.first_page;
        };
        let pages = self
            .first_pages
            .get_or_init(|| first_pages(&reading.dom, self.written()));
        let offset = pages.get(element).copied().flatten();
        self.first_page + offset.map_or(0, |offset| offset as usize)
    }
}

/// The user-agent stylesheet, parsed once per book.
///
/// Once per book and not once per spine item: a thirteen-chapter book would
/// otherwise tokenize the same four kilobytes thirteen times, and the sheet
/// cannot differ between them.
///
/// **The caller's base font size is not in here**, and the first draft of this
/// milestone put it here as a generated `html { font-size: Npt }` rule. That is
/// wrong in a way one of the two measured producers demonstrates: pandoc writes
/// `html, body, div, … { font-size: 100% }` as a reset on every book, an author
/// declaration that beats any user-agent rule — so a reading system's base size
/// would be silently discarded by two thirds of this corpus. A percentage on
/// the root resolves against the **initial** value, and the initial value is
/// the user's; [`tinker_pdf_css::cascade::cascade_from`] is where it goes.
///
/// It is the engine's own and none of a book's, so where a caller lets the sheets of a book
/// have less than the engine's own caps do, it is read by those and charged to nobody.
fn ua_sheet(media: &MediaContext, limits: &CssLimits, budget: &mut CssBudget) -> Vec<Stylesheet> {
    let own = CssLimits::DEFAULT;
    let is_less = limits.max_bytes < own.max_bytes
        || limits.max_tokens < own.max_tokens
        || limits.max_rules < own.max_rules
        || limits.max_declarations < own.max_declarations
        || limits.max_selector_parts < own.max_selector_parts;
    let mut apart = CssBudget::new(&own);
    let (limits, budget) = match is_less {
        true => (&own, &mut apart),
        false => (limits, budget),
    };
    match css_parse(
        read::UA_STYLESHEET.as_bytes(),
        None,
        &NoImports,
        media,
        limits,
        budget,
    ) {
        Ok(sheet) => vec![sheet],
        // Unreachable for the committed file, which
        // `the_committed_sheet_is_what_a_book_is_set_with` parses on every run,
        // and a book with no user-agent sheet is a book with no block structure
        // rather than a refusal.
        Err(_) => Vec::new(),
    }
}

/// The root element's initial values, carrying the caller's base font size.
///
/// `ComputedStyle::initial()` at [`crate::OpenOptions::font_size`], converted
/// from points to the CSS pixels the cascade computes in. Everything else is
/// the specification's own initial value.
fn initial_style(font_size: f64) -> ComputedStyle {
    let mut initial = ComputedStyle::initial();
    initial.font_size = font_size / read::PX_TO_PT;
    initial
}

/// Turns a spine into pages that read.
///
/// Three passes, and there are three because each needs the whole of the one
/// before it:
///
/// 1. **Every spine item is read, cascaded and laid out.** Nothing is written
///    yet, because the page a chapter starts on is not known until every
///    chapter before it has been fragmented.
/// 2. **Every face and every character is collected**, because a PDF's font
///    resources belong to the document rather than to a page, and a character
///    outside `WinAnsiEncoding` needs a code chosen before anything is drawn.
/// 3. **The document is written**: pages, link annotations and the outline, all
///    of which name page indices only the first pass could produce.
///
/// # Errors
/// [`ArchiveRefusal::TooLarge`] when the synthesised document is past
/// [`Limits::max_synthesised`], and [`ArchiveRefusal::EncryptedResources`] when none
/// of its content documents can be read and one is encrypted.
#[cfg(feature = "epub")]
pub fn synthesise(
    book: &mut ocf::Ocf<'_>,
    package: &Package,
    limits: &Limits,
    layout: &BookLayout,
) -> Result<(Vec<u8>, ArchiveReport), ArchiveRefusal> {
    Ok(all_pages(
        book,
        package,
        limits,
        layout,
        Typography::default(),
    )?)
}

/// [`synthesise`], with the total that the pages pass where it is refused for one.
#[cfg(feature = "epub")]
fn all_pages(
    book: &mut ocf::Ocf<'_>,
    package: &Package,
    limits: &Limits,
    layout: &BookLayout,
    typography: Typography,
) -> Result<(Vec<u8>, ArchiveReport), Refused> {
    let planned = plan_spine(book, package, limits)?;
    let made = synthesise_spine(book, package, &planned, limits, layout, typography)?;
    // Only a part of a book waits for the rest of it.
    Ok(made.ok_or(ArchiveRefusal::UnpaginatedBook)?)
}

/// The pages of the first thing that a book's spine names, for one that is read by ranges
/// ([`crate::arriving`]): those that [`synthesise`] makes of it, and nothing else of the
/// book, not even its outline. `None` where the rest of the book has a say in them
/// ([`waits_for_faces`]).
///
/// # Errors
/// As [`synthesise`].
#[cfg(feature = "epub")]
pub(crate) fn synthesise_first(
    book: &mut ocf::Ocf<'_>,
    package: &Package,
    limits: &Limits,
    layout: &BookLayout,
    typography: Typography,
) -> Result<Option<(Vec<u8>, ArchiveReport)>, Refused> {
    let first = package.spine().first();
    let planned: Vec<Planned> = first
        .map(|itemref| plan_page(book, package, &itemref.idref))
        .into_iter()
        .collect();
    synthesise_spine(book, package, &planned, limits, layout, typography)
}

/// What each itemref of a book becomes, by its package and its container's directory alone.
///
/// # Errors
/// [`ArchiveRefusal::TooLarge`] for more of them than one document may have, and
/// [`ArchiveRefusal::EncryptedResources`] where none can be read and one is encrypted.
#[cfg(feature = "epub")]
pub(crate) fn plan_spine(
    book: &ocf::Ocf<'_>,
    package: &Package,
    limits: &Limits,
) -> Result<Vec<Planned>, ArchiveRefusal> {
    // Charged before anything is built, on what the pages have undertaken to
    // contribute — `tinker-pdf-zip`'s `Budget` posture, where a permit is what
    // has been promised rather than what happened to arrive.
    DOCUMENT_OVERHEAD
        .checked_add(package.spine().len().saturating_mul(PAGE_OVERHEAD))
        .filter(|total| *total <= limits.max_synthesised)
        .ok_or(ArchiveRefusal::TooLarge)?;

    let spine = package.spine().iter();
    let planned: Vec<Planned> = spine
        .map(|itemref| plan_page(book, package, &itemref.idref))
        .collect();
    // A book of nothing but pages that stand for what is encrypted would look whole.
    let is_missing = |planned: &Planned| planned.defect.is_some();
    if planned.iter().all(is_missing) && planned.iter().any(Planned::is_encrypted) {
        return Err(ArchiveRefusal::EncryptedResources);
    }
    Ok(planned)
}

/// Makes pages of what is `planned` of a book, which is all of its spine or the first of it.
#[cfg(feature = "epub")]
fn synthesise_spine(
    book: &mut ocf::Ocf<'_>,
    package: &Package,
    planned: &[Planned],
    limits: &Limits,
    layout: &BookLayout,
    typography: Typography,
) -> Result<Option<(Vec<u8>, ArchiveReport)>, Refused> {
    let is_whole = planned.len() == package.spine().len();
    let mut warnings: Vec<ArchiveWarning> = Vec::new();
    // §4.3.2's clauses, which milestone 3 could only report through
    // `epub::ocf::Ocf` because a refused book carries no report at all. This is
    // the commit that gives a book one.
    for warning in book.warnings() {
        warnings.push(ArchiveWarning::Ocf(*warning));
    }
    for defect in package.defects() {
        warnings.push(ArchiveWarning::Package(*defect));
    }
    // What of the container is encrypted, but for a content document whose page says so.
    let pages = planned.iter().filter(|planned| planned.is_encrypted());
    let on_pages: HashSet<&str> = pages.map(|planned| &*planned.name).collect();
    for (index, entry) in book.archive().entries().iter().enumerate() {
        let name = entry.name.as_str();
        if book.is_encrypted(index) && !entry.is_directory() && !on_pages.contains(name) {
            warnings.push(ArchiveWarning::EncryptedResource {
                item: name.to_owned(),
            });
        }
    }
    // Where the features the book declares and nothing here honours are named:
    // which those are is known once every reference has been read.
    let features_at = warnings.len();

    let reflowable_frame = Frame {
        page: layout.page,
        margin: PAGE_MARGIN,
    };
    let frame = reflowable_frame;
    let book_layout = package.rendition_layout();
    let (content_width, content_height) = frame.content_px();
    let media = MediaContext::screen(content_width, content_height);
    let options = options_of(&frame, typography);
    let mut css_budget = CssBudget::new(&limits.css);
    let mut layout_budget = LayoutBudget::new(&limits.layout);
    let ua = ua_sheet(&media, &limits.css, &mut css_budget);
    let initial = initial_style(layout.font_size);
    let context = read::Context {
        ua: &ua,
        // A book's sheets are all its own, named by its content documents.
        author: &[],
        limits,
        css_limits: &limits.css,
        media: &media,
        // Overwritten per spine item below: a pre-paginated document is
        // cascaded against its own viewport.
        pre_paginated: false,
        initial: &initial,
    };

    // ---- pass 1: read and cascade ------------------------------------------
    let mut shelf = Publication::new(book, package);
    let mut census = read::Census::default();
    let mut chapters: Vec<Chapter> = Vec::with_capacity(planned.len());
    let mut declared: Vec<FontFace> = Vec::new();
    // Each SVG chapter whose text needs a box, and its bytes, for
    // `measure_svg` once the faces are loaded.
    let mut unmeasured: Vec<(usize, Vec<u8>)> = Vec::new();
    for (itemref, planned) in package.spine().iter().zip(planned) {
        let Planned {
            name,
            path,
            mut defect,
            is_svg,
        } = planned.clone();
        let fixed = itemref.layout(book_layout) == RenditionLayout::PrePaginated;
        let mut reading = None;
        let mut scene = None;
        if defect.is_none() {
            let source = path.clone().unwrap_or_default();
            let index = shelf.book.index_of(&source);
            let bytes = index.and_then(|index| shelf.book.read(index).ok());
            match bytes.map(<[u8]>::to_vec) {
                // Unreachable through `plan_page`, which already resolved the
                // path to an entry; kept because an entry that will not
                // *inflate* is a different failure from one that is not there,
                // and reporting it as the second would be a lie about the book.
                None => defect = Some(SpineDefect::ResourceMissing),
                Some(bytes) if is_svg => {
                    match read_svg(
                        &mut shelf,
                        &source,
                        &bytes,
                        layout.page,
                        &name,
                        limits,
                        &mut declared,
                        &mut warnings,
                    ) {
                        Ok(read) => {
                            if svg::unmeasured(&read) {
                                unmeasured.push((chapters.len(), bytes));
                            }
                            scene = Some(read);
                        }
                        Err(why) => defect = Some(why),
                    }
                }
                Some(bytes) => {
                    let dom = read::markup(&bytes, &limits.xml);
                    let scaled = scaled_for_formulas(&initial, &dom);
                    let context = read::Context {
                        pre_paginated: fixed,
                        initial: scaled.as_ref().unwrap_or(&initial),
                        ..context
                    };
                    let mut pass = PassOne {
                        css_budget: &mut css_budget,
                        census: &mut census,
                        declared: &mut declared,
                        warnings: &mut warnings,
                    };
                    match read_markup(&mut shelf, &source, &name, dom, &context, &mut pass) {
                        Ok(document) => reading = Some(document),
                        Err(why) => defect = Some(why),
                    }
                }
            }
        }
        let frame = chapter_frame(
            reflowable_frame,
            fixed,
            scene.as_ref(),
            reading.as_ref(),
            defect.is_none().then_some(name.as_str()),
            &mut warnings,
        );
        chapters.push(Chapter {
            frame,
            fixed,
            paginated: !fixed,
            name,
            path,
            defect,
            reading,
            svg: scene,
            pages: Vec::new(),
            bases: BTreeMap::new(),
            first_page: 0,
            first_pages: OnceCell::new(),
            part: None,
        });
    }

    // ---- pass 2: the book's own faces, before anything is measured ---------
    //
    // Before the layout and not after it, and that ordering is the milestone's
    // whole point: an embedded face's advances come from its own `hmtx`, so a
    // book laid out first and given its fonts afterwards would be paginated
    // with the wrong widths — which is `ArchiveWarning::FontsAttachedAfterPagination`'s
    // complaint about a *caller* doing the same thing, and it would be no less
    // wrong done here.
    let encryption = shelf.book.encryption().cloned().unwrap_or_default();
    let faces = typeface::load(
        &mut shelf,
        &declared,
        package.unique_identifier(),
        &encryption,
        limits,
    );
    for (family, defect, rules) in ranked_face_defects(faces.defects()) {
        warnings.push(ArchiveWarning::FontFace {
            family,
            defect,
            rules,
        });
    }
    scale_formulas(&mut shelf, &mut chapters, &faces, &context, &mut css_budget);
    size_controls(&mut chapters, &faces);
    // An SVG's text, measured with the faces it is set in, where a
    // bounding-box effect on it needed its box.
    let metrics = BookMetrics::with(&faces);
    for (at, bytes) in unmeasured {
        let Some(chapter) = chapters.get_mut(at) else {
            continue;
        };
        if let (Some(scene), Some(path)) = (chapter.svg.as_mut(), chapter.path.as_deref()) {
            measure_svg(
                &mut shelf,
                path,
                &bytes,
                layout.page,
                &chapter.name,
                limits,
                &metrics,
                scene,
                &mut warnings,
            );
        }
    }

    // ---- passes 3 and 4, and the pages ------------------------------------
    let mut builder = builder_for(
        chapters
            .iter()
            .filter_map(|chapter| chapter.reading.as_ref())
            .map(|reading| &reading.dom),
    );
    let language = say_of_book(&mut builder, package);
    if language.is_none() && package.language().is_some() {
        warnings.push(ArchiveWarning::LanguageTagIgnored {
            item: package.path().to_owned(),
            tags: 1,
        });
    }
    let passed = lay_chapters(&mut chapters, &faces, &options, limits, &mut layout_budget);
    if !is_whole && waits_for_faces(package, &declared, &chapters, limits) {
        return Ok(None);
    }
    let (pages, total_pages) = write_chapters(
        &mut shelf,
        &mut builder,
        &mut chapters,
        &faces,
        &census,
        &passed,
        layout.page,
        limits,
        &mut warnings,
        language,
        false,
    );

    let book = shelf.book;
    let entries = match is_whole {
        true => outline(book, package, &chapters, limits, total_pages),
        false => Vec::new(),
    };
    if !entries.is_empty() && !builder.set_outline(entries) {
        warnings.push(ArchiveWarning::OutlineUnwritable);
    }

    // Taken after every read, because reading is what most of them come from.
    for warning in book.archive().warnings() {
        warnings.push(ArchiveWarning::Zip(*warning));
    }
    // What an item keeps outside the container is the host's to provide where
    // it was asked for any of it, and what came of that is the report's tally;
    // what is left is of a kind nothing here reads, or a book with no host.
    let provided = |item: &package::Item| {
        let path = item.path.as_deref();
        path.is_some_and(|path| book.asked_host_for(path))
    };
    let unimplemented = package.unimplemented_but(provided);
    let named = unimplemented
        .into_iter()
        .map(|(property, items)| ArchiveWarning::UnimplementedFeature { property, items });
    warnings.splice(features_at..features_at, named);

    let pdf = builder.finish();
    if pdf.len() > limits.max_synthesised {
        return Err(Refused::Past(ArchiveTotal::Bytes));
    }
    let synthesised_bytes = pdf.len();
    // Taken after the last charge and before anything is returned, so the
    // figures are what the whole book cost rather than what one pass did.
    let (shaping_plans, shaping_indexes) = shaping_built(&faces);
    let cost = BookCost {
        manifest_items: package.items().len(),
        spine_items: package.spine().len(),
        css_tokens: css_budget.tokens(),
        css_rules: css_budget.rules(),
        css_declarations: css_budget.declarations(),
        selector_matches: css_budget.matches(),
        boxes: layout_budget.boxes(),
        break_work: layout_budget.breaks(),
        layout_work: layout_budget.layout(),
        pages: total_pages,
        shaping_plans,
        shaping_indexes,
    };
    let mut report = ArchiveReport::book(warnings, pages, synthesised_bytes, *layout, cost);
    if let Some(host) = book.host() {
        report.answered_by(host);
    }
    Ok(Some((pdf, report)))
}

/// Puts what a package says of its book in the document, and gives the language it is in.
///
/// §5.5.3.1's metadata, reaching the document it describes. Without this the
/// three required elements would be parsed and thrown away, which is exactly
/// the failure gap 31 is organised around — one level up from a CSS property.
#[cfg(feature = "epub")]
fn say_of_book<'p>(builder: &mut DocumentBuilder, package: &'p Package) -> Option<&'p str> {
    if let Some(title) = package.title() {
        builder.set_info(b"Title", title);
    }
    if let Some(creator) = package.creator() {
        builder.set_info(b"Author", creator);
    }
    // §5.5.3.1's first `dc:language`, as the catalog's `/Lang` (14.9.2): the
    // language of everything no element states one for. A value that is not
    // shaped like a language tag is not written.
    let language = package.language();
    let language = language.filter(|language| tinker_pdf_cos::is_language_tag(language))?;
    builder.set_language(language);
    Some(language)
}

/// What a package says of its book, as a document without a page: what [`synthesise`] says
/// of the one it makes, but for its outline.
#[cfg(feature = "epub")]
pub(crate) fn cover_of_book(package: &Package) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    say_of_book(&mut builder, package);
    builder.finish()
}

/// Whether a font that the sheets of the first chapter do not `declare` may be one that its
/// text is set in.
///
/// The faces of a book are one set, whichever chapter's sheets declare them
/// ([`typeface::load`]): a family that this one names and does not declare may be declared
/// by another, and a character that none of its families has is drawn in any face that has
/// it ([`typeface::FaceSet::any_covering`]). So where the manifest has a font which its own
/// sheets do not name, and it has text, or a box, in a family which they do not declare, all
/// of the book says how it is set.
#[cfg(feature = "epub")]
fn waits_for_faces(
    package: &Package,
    declared: &[FontFace],
    chapters: &[Chapter],
    limits: &Limits,
) -> bool {
    let sources = declared.iter().flat_map(|face| {
        let base = face.base.as_deref().unwrap_or("");
        let urls = face.sources.iter().filter_map(|source| match source {
            FontSource::Url { url, .. } => Some(url),
            FontSource::Local(_) => None,
        });
        urls.filter_map(move |url| ocf::resolve_reference(base, url, limits).ok())
    });
    let own: BTreeSet<String> = crate::sort::set(sources);
    let is_other = |item: &package::Item| {
        let path = item.path.as_ref();
        item.may_be_a_font() && !path.is_some_and(|path| own.contains(path))
    };
    if !package.items().iter().any(is_other) {
        return false;
    }
    let is_declared = |name: &str| declared.iter().any(|face| face.matches_family(name));
    chapters.iter().any(|chapter| {
        let has_text = chapter.pages.iter().any(|page| !page.runs.is_empty());
        let styles = chapter
            .reading
            .iter()
            .flat_map(|reading| &reading.styles.styles);
        let mut families = styles.flat_map(|style| &style.font_family);
        let asks_another = families.any(|family| match family {
            FontFamily::Named(name) => !is_declared(name),
            _ => false,
        });
        has_text || asks_another || chapter.svg.is_some()
    })
}

/// The initial style of a document that holds a formula, where the mathematics
/// face the build carries scales scripts otherwise than `initial` says: the
/// face its formulas are set in, unless the book brings one.
fn scaled_for_formulas(initial: &ComputedStyle, dom: &xhtml::Dom) -> Option<ComputedStyle> {
    let scale = dom.has_formula().then(typeface::carried_math_scale)?;
    (scale != initial.math_scale).then(|| ComputedStyle {
        math_scale: scale,
        ..initial.clone()
    })
}

/// Cascades again each chapter that holds a formula and was read for another
/// face than the one its formulas are set in, where the two scale scripts
/// differently (MathML Core 4.5).
///
/// Which face that is depends on the faces the book brings, and those are known
/// by the sheets the first reading read. A chapter the second reading refuses
/// at a cap keeps the first (ruling 2), its scripts at the other face's sizes.
fn scale_formulas<R: read::Resources + ?Sized>(
    resources: &mut R,
    chapters: &mut [Chapter],
    faces: &FaceSet,
    context: &read::Context<'_>,
    css_budget: &mut CssBudget,
) {
    let mut initial: Option<ComputedStyle> = None;
    for chapter in chapters {
        let Some(reading) = chapter
            .reading
            .as_mut()
            .filter(|reading| reading.dom.has_formula())
        else {
            continue;
        };
        let initial = initial.get_or_insert_with(|| ComputedStyle {
            math_scale: faces.math_scale(),
            ..context.initial.clone()
        });
        let read_for = reading.styles.styles.first().map(|style| style.math_scale);
        if read_for == Some(initial.math_scale) {
            continue;
        }
        let context = read::Context {
            pre_paginated: chapter.fixed,
            initial,
            ..*context
        };
        let path = chapter.path.as_deref().unwrap_or_default();
        let dom = reading.dom.clone();
        if let Ok(again) = read::read_dom(resources, path, dom, &context, css_budget) {
            reading.tree = again.tree;
            reading.styles = again.styles;
        }
    }
}

/// Has the controls of each chapter be as large as the faces make them, which are known by
/// the sheets that the reading read ([`controls::size`]).
fn size_controls(chapters: &mut [Chapter], faces: &FaceSet) {
    let metrics = BookMetrics::with(faces);
    for reading in chapters.iter_mut().filter_map(|own| own.reading.as_mut()) {
        controls::size(&mut reading.tree, &reading.dom, &metrics);
    }
}

/// What pass 1 accumulates across a spine, borrowed by each chapter's reading.
///
/// A struct because the four travel together everywhere a content document is
/// read: one CSS budget and one census for the whole book, the `@font-face`
/// rules every chapter declared, and the warnings — and a loose document is a
/// book whose spine is one item long, so it fills the same four.
struct PassOne<'a> {
    css_budget: &'a mut CssBudget,
    census: &'a mut read::Census,
    declared: &'a mut Vec<FontFace>,
    warnings: &'a mut Vec<ArchiveWarning>,
}

/// §6.2's other content-document language, read into a scene, or the reason
/// its page is a placeholder.
///
/// The viewport handed in is the caller's page **in CSS pixels**, because that
/// is the unit an SVG's own lengths are in — a root that says `width="100%"`
/// is asking for the box it was placed in, and this is that box.
///
/// `path` is the document's place in `resources`: an `@import` in one of its
/// `<style>` elements is fetched against it, and each `@font-face` it declares
/// joins `declared` with it as the base, for `typeface::load` to load beside
/// the book's own — which is how a run naming that family is set in it.
#[allow(clippy::too_many_arguments)]
fn read_svg<R: read::Resources + ?Sized>(
    resources: &mut R,
    path: &str,
    bytes: &[u8],
    page: (f64, f64),
    name: &str,
    limits: &Limits,
    declared: &mut Vec<FontFace>,
    warnings: &mut Vec<ArchiveWarning>,
) -> Result<tinker_pdf_svg::Scene, SpineDefect> {
    let box_ = (page.0 / read::PX_TO_PT, page.1 / read::PX_TO_PT);
    let imports = SvgImports {
        imports: read::Imports::new(resources, *limits),
        path,
    };
    let read = tinker_pdf_svg::read_with(
        bytes,
        Some(box_),
        &limits.svg,
        &tinker_pdf_svg::Context::new(&imports),
    )
    .map_err(SpineDefect::SvgUnreadable)?;
    for warning in &read.warnings {
        warnings.push(ArchiveWarning::Svg {
            item: name.to_owned(),
            warning: warning.clone(),
        });
    }
    // `read_markup`'s two rules: a `<style>` element's face takes the
    // document's address as its base, and an equal rule is declared once.
    for face in &read.font_faces {
        let mut face = face.clone();
        if face.base.is_none() {
            face.base = Some(path.to_owned());
        }
        if !declared.contains(&face) {
            declared.push(face);
        }
    }
    Ok(read)
}

/// An SVG whose text needed a box, read a second time with the faces its
/// runs are set in measuring them.
///
/// Pass 1 reads an SVG before any face is loaded — its own `@font-face`
/// rules are among what pass 2 loads — so a `mask`, a `clip-path` or a paint
/// in `objectBoundingBox` units on its text has no measurement then, and the
/// leaf names it `TextBoxUnmeasured` ([`svg::unmeasured`]). Here, with the
/// metrics the page will place the runs by, the document is read again
/// through [`tinker_pdf_svg::Context::with_measure`] and that scene replaces
/// the first. Only a scene that named it is read twice, so every other is
/// exactly what pass 1 made; and a second read the leaf refuses — a measured
/// box can walk a tile the first read did not, past a cap — keeps the first,
/// which is a picture (ruling 2).
///
/// The report follows the scene: a warning the first read raised and the
/// second did not leaves the item's warnings, and one the second raised that
/// the first did not joins them, after the item's last.
#[allow(clippy::too_many_arguments)]
fn measure_svg<R: read::Resources + ?Sized>(
    resources: &mut R,
    path: &str,
    bytes: &[u8],
    page: (f64, f64),
    name: &str,
    limits: &Limits,
    metrics: &BookMetrics<'_>,
    scene: &mut tinker_pdf_svg::Scene,
    warnings: &mut Vec<ArchiveWarning>,
) {
    let box_ = (page.0 / read::PX_TO_PT, page.1 / read::PX_TO_PT);
    let imports = SvgImports {
        imports: read::Imports::new(resources, *limits),
        path,
    };
    let Ok(measured) = tinker_pdf_svg::read_with(
        bytes,
        Some(box_),
        &limits.svg,
        &tinker_pdf_svg::Context::new(&imports).with_measure(metrics),
    ) else {
        return;
    };
    fn of_item<'w>(warning: &'w ArchiveWarning, name: &str) -> Option<&'w tinker_pdf_svg::Warning> {
        match warning {
            ArchiveWarning::Svg { item, warning } if item == name => Some(warning),
            _ => None,
        }
    }
    for gone in scene
        .warnings
        .iter()
        .filter(|warning| !measured.warnings.contains(warning))
    {
        if let Some(at) = warnings.iter().position(|w| of_item(w, name) == Some(gone)) {
            warnings.remove(at);
        }
    }
    let after = warnings
        .iter()
        .rposition(|warning| of_item(warning, name).is_some())
        .map_or(warnings.len(), |at| at + 1);
    let new: Vec<ArchiveWarning> = measured
        .warnings
        .iter()
        .filter(|warning| !scene.warnings.contains(warning))
        .map(|warning| ArchiveWarning::Svg {
            item: name.to_owned(),
            warning: warning.clone(),
        })
        .collect();
    warnings.splice(after..after, new);
    *scene = measured;
}

/// An SVG's `@import`s, fetched from the container it came out of.
///
/// [`read::Imports`] drops an import with no base, because a sheet with no
/// address of its own is a `<style>` element and the XHTML reader hands the
/// document's path in for it. The SVG leaf has no path to hand in (ruling 8),
/// so this fills it in: a `<style>` element's base is the document's.
struct SvgImports<'b, R: ?Sized> {
    imports: read::Imports<'b, R>,
    path: &'b str,
}

impl<R: read::Resources + ?Sized> tinker_pdf_css::ImportResolver for SvgImports<'_, R> {
    fn resolve(&self, href: &str, base: Option<&str>) -> Option<(String, Vec<u8>)> {
        self.imports.resolve(href, Some(base.unwrap_or(self.path)))
    }
}

/// One XHTML content document's tree, cascaded and turned into boxes, or the
/// reason its page is a placeholder.
///
/// `path` is what the document's own references resolve against and `name` is
/// what a warning about it says; for a book they are the same container path.
fn read_markup<R: read::Resources + ?Sized>(
    resources: &mut R,
    path: &str,
    name: &str,
    dom: xhtml::Dom,
    context: &read::Context<'_>,
    pass: &mut PassOne<'_>,
) -> Result<read::Reading, SpineDefect> {
    let document = read::read_dom(resources, path, dom, context, pass.css_budget)
        .map_err(|_| SpineDefect::NotStyled)?;
    for markup in &document.dom.defects {
        pass.warnings.push(ArchiveWarning::Markup {
            item: name.to_owned(),
            defect: *markup,
        });
    }
    if document.unresolved_sheets > 0 {
        pass.warnings.push(ArchiveWarning::StylesheetUnresolved {
            item: name.to_owned(),
            sheets: document.unresolved_sheets,
        });
    }
    if document.refused_sheets > 0 {
        pass.warnings.push(ArchiveWarning::StylesheetRefused {
            item: name.to_owned(),
            sheets: document.refused_sheets,
        });
    }
    pass.census.absorb(&document.census);
    // Deduplicated across the spine, because a book's chapters share one
    // stylesheet: thirteen chapters that all `<link>` the same sheet declare the
    // same face thirteen times, and a build that loaded each one would report
    // every failure thirteen times.
    //
    // **This catches the linked sheet and not the `<style>` element.** A linked
    // sheet's faces carry that sheet's own address, so thirteen chapters produce
    // thirteen equal rules; a `<style>` element's carry the content document's,
    // which is a different string per chapter, so they are not equal here and
    // cannot be. `typeface::load` deduplicates those against the **resolved
    // container path**, which is the only place the two are the same thing.
    for face in document.font_faces.iter() {
        if !pass.declared.contains(face) {
            pass.declared.push(face.clone());
        }
    }
    Ok(document)
}

/// The page box one chapter is laid into.
///
/// §8.2.2.6's viewport decides a fixed-layout chapter's page box, and a
/// pre-paginated item that states none is named rather than silently laid into
/// the caller's — unless it is already a placeholder, which `unwarned` says by
/// being `None`, because a page with nothing on it has no size to get wrong.
fn chapter_frame(
    reflowable: Frame,
    fixed: bool,
    scene: Option<&tinker_pdf_svg::Scene>,
    reading: Option<&read::Reading>,
    unwarned: Option<&str>,
    warnings: &mut Vec<ArchiveWarning>,
) -> Frame {
    if !fixed {
        return reflowable;
    }
    // An SVG **is** its own viewport (§7.2), so a pre-paginated one never
    // reaches `FixedLayoutWithoutViewport`: there is no `<meta>` to look for
    // and nothing was left unsaid. Its page is the size its root states, in
    // points.
    if let Some(read) = scene {
        return Frame {
            page: (read.size.0 * read::PX_TO_PT, read.size.1 * read::PX_TO_PT),
            margin: 0.0,
        };
    }
    match reading.and_then(|read| read.viewport) {
        Some(view) => Frame {
            page: (view.width * read::PX_TO_PT, view.height * read::PX_TO_PT),
            margin: 0.0,
        },
        None => {
            if let Some(item) = unwarned {
                warnings.push(ArchiveWarning::FixedLayoutWithoutViewport {
                    item: item.to_owned(),
                });
            }
            reflowable
        }
    }
}

/// A builder for a document made of these content documents.
///
/// PDF 2.0 where one of them holds a formula, whose MathML is carried in the
/// structure tree in its own namespace (ISO 32000-2 14.8.6.3): a namespace has
/// no PDF 1.7 form. Every other document is the version the writer has always
/// declared, byte for byte.
pub(crate) fn builder_for<'d>(doms: impl IntoIterator<Item = &'d xhtml::Dom>) -> DocumentBuilder {
    if doms.into_iter().any(xhtml::Dom::has_formula) {
        DocumentBuilder::with_version(2, 0)
    } else {
        DocumentBuilder::new()
    }
}

// ---- One content document, as a book of one chapter -------------------------

/// What a loose content document is written in (tier 5's formats rows).
pub(crate) enum Loose<'a> {
    /// An element tree: XHTML read as XML, or a translation of another markup
    /// language into the same tree.
    Markup(xhtml::Dom),
    /// SVG bytes. Laid out as EPUB 3.3 §8.2's pre-paginated, because a
    /// standalone picture's page is the size its root states.
    Svg(&'a [u8]),
}

/// What a loose content document is laid out on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sheet<'a> {
    /// A stylesheet the caller supplies, applied ahead of every sheet the
    /// document links (see [`read::Context::author`]).
    pub author: &'a str,
    /// The page, and the size an unstyled paragraph is set at.
    pub layout: BookLayout,
    /// How finely its text is set.
    pub typography: Typography,
    /// The margin inside the page for a reflowable document, and ignored for an
    /// SVG, which is its own page.
    pub margin: f64,
    /// Whether a reflowable document goes on on another page where one is full,
    /// or is one box, which is not cut and says where all that is in it is
    /// ([`Composed::overflow`]).
    pub paginated: bool,
}

/// What text is laid out by on pages of a frame, set so finely.
fn options_of(frame: &Frame, typography: Typography) -> LayoutOptions {
    let (width, height) = frame.content_px();
    let margin = frame.margin / read::PX_TO_PT;
    LayoutOptions {
        line_breaking: typography.line_breaking,
        optical_margins: typography.optical_margins.then_some(margin),
        ..LayoutOptions::new(width, height)
    }
}

/// What a loose content document is laid out against, before anything of it but
/// its base is known.
struct Setting {
    /// The page of a reflowable one.
    frame: Frame,
    options: LayoutOptions,
    media: MediaContext,
    ua: Vec<Stylesheet>,
    /// The caller's sheet, or nothing where the parser refuses it.
    given: Option<Stylesheet>,
    initial: ComputedStyle,
    /// What the document has left of the style reader's budget.
    css_budget: CssBudget,
}

impl Setting {
    /// That of the document `name`, whose references resolve against `base`
    /// where it states one.
    fn of<R: read::Resources + ?Sized>(
        resources: &mut R,
        name: &str,
        base: Option<&str>,
        sheet: &Sheet<'_>,
        limits: &Limits,
    ) -> Setting {
        let frame = Frame {
            page: sheet.layout.page,
            margin: sheet.margin,
        };
        let (width, height) = frame.content_px();
        let media = MediaContext::screen(width, height);
        let mut css_budget = CssBudget::new(&limits.css);
        let ua = ua_sheet(&media, &limits.css, &mut css_budget);
        resources.rebase(base, limits);
        // The caller's sheet has no address of its own, so an `@import` in it is
        // resolved against the document it is applied to — what a `<style>`
        // element's would be.
        //
        // A sheet the parser refuses at one of `tinker-pdf-css`'s caps refuses the
        // document, as the cascade refusing it would: laying the markup out
        // without the sheet its caller handed over would be pages nobody asked for
        // with a report saying nothing (ruling 10). Only `from_html`'s caller can
        // reach this: a loose file opened by `Document::open` is laid out with an
        // empty sheet or the committed `fb2::STYLESHEET`.
        let given = css_parse(
            sheet.author.as_bytes(),
            Some(name),
            &read::Imports::new(resources, *limits),
            &media,
            &limits.css,
            &mut css_budget,
        );
        Setting {
            frame,
            options: LayoutOptions {
                framed: !sheet.paginated,
                ..options_of(&frame, sheet.typography)
            },
            media,
            ua,
            given: given.ok(),
            initial: initial_style(sheet.layout.font_size),
            css_budget,
        }
    }
}

/// What laying one loose content document out wrote and tolerated.
pub(crate) struct Laid {
    /// Everything tolerated, in the order it happened.
    pub warnings: Vec<ArchiveWarning>,
    /// Where each page came from.
    pub pages: Vec<PageOrigin>,
    /// What the document spent against the caps that bound it.
    pub cost: BookCost,
    /// Why the document is a placeholder page rather than itself, if it is.
    pub defect: Option<SpineDefect>,
}

/// Whether an element's text asks `hyphens: auto` of a language this build has
/// no hyphenation table for — none declared, one with no dictionary, or every
/// language in a build without the `hyphenation` feature — and so was set as
/// `manual` and is counted (`docs/design/hyphenation.md`).
fn hyphenated_without_a_table(style: &ComputedStyle) -> bool {
    style.hyphens == tinker_pdf_css::property::Hyphens::Auto
        && style
            .language
            .as_ref()
            .and_then(|language| tinker_pdf_layout::hyphenate::dictionary(language.as_str()))
            .is_none()
}

/// Whether an element's text asks `text-justify: inter-character` of a
/// justified line where it does not join (`paint::joins`): its method in
/// text that does not join, the slack spread between every pair of
/// typographic character units, is not built, so that text was justified
/// over its spaces and is counted (`docs/design/shaping.md`,
/// *Justification*), unless its face states how it is justified
/// ([`Fonts::is_elastic`]). Text that is nothing but white space has no pair
/// to spread between.
fn spread_without_joining(style: &ComputedStyle, text: &str) -> bool {
    style.text_justify == tinker_pdf_css::property::TextJustify::InterCharacter
        && style.text_align == tinker_pdf_css::property::TextAlign::Justify
        && text.chars().any(|c| !c.is_whitespace())
        && !paint::joins(text)
}

/// One content document, read and laid out as a book whose spine is one item
/// long, and written into `builder`: [`compose`], and [`Composed::write`].
pub(crate) fn lay_out_one<R: read::Resources + ?Sized>(
    resources: &mut R,
    builder: &mut DocumentBuilder,
    name: &str,
    content: Loose<'_>,
    sheet: &Sheet<'_>,
    limits: &Limits,
) -> Laid {
    compose(resources, name, content, sheet, limits).write(resources, builder, limits)
}

/// Content documents as the chapters of one book, each on pages of its own, by its
/// name: [`lay_out_one`] of them all, by one sheet and out of one budget.
pub(crate) fn lay_out_all<R: read::Resources + ?Sized>(
    resources: &mut R,
    builder: &mut DocumentBuilder,
    contents: Vec<(String, Loose<'_>)>,
    sheet: &Sheet<'_>,
    limits: &Limits,
) -> Laid {
    compose_all(resources, contents, sheet, limits).write(resources, builder, limits)
}

/// One content document read and laid out, and written nowhere yet.
pub(crate) struct Composed {
    /// Everything tolerated so far.
    warnings: Vec<ArchiveWarning>,
    /// The document, as the one chapter of a book, or the documents as its
    /// chapters.
    chapters: Vec<Chapter>,
    faces: FaceSet,
    census: read::Census,
    passed: Passed,
    /// The page a placeholder is drawn at.
    page: (f64, f64),
    /// What it has spent against the caps that bound it.
    cost: BookCost,
}

impl Composed {
    /// Why the document is a placeholder page rather than itself, if it is; the
    /// first of them that is one, of several.
    pub(crate) fn defect(&self) -> Option<SpineDefect> {
        self.chapters.iter().find_map(|chapter| chapter.defect)
    }

    /// How far what is in a box that is not cut into pages
    /// ([`Sheet::paginated`]) reaches past its left, its bottom, its right and
    /// its top, in points ([`paint::OnPage::overflow`]).
    pub(crate) fn overflow(&self) -> [f64; 4] {
        let past = self.page(|reading, page, on| on.overflow(page, reading.dom.root));
        past.unwrap_or_default()
    }

    /// What of its text no face at hand has a glyph for, by its bytes, each stretch with the
    /// run that it is of ([`paint::undrawn`]).
    pub(crate) fn undrawn(&self) -> Vec<(&tinker_pdf_layout::TextRun, core::ops::Range<usize>)> {
        let mut out = Vec::new();
        for page in self.chapters.iter().flat_map(|chapter| &chapter.pages) {
            for run in &page.runs {
                let stretches = paint::undrawn(&self.faces, run);
                out.extend(stretches.into_iter().map(|at| (run, at)));
            }
        }
        out
    }

    /// Where the first line in such a box that has letters is, and the last: how far above the
    /// foot of the box the first of the largest letters on it stand, and how large those are, in
    /// points.
    pub(crate) fn outer_lines(&self) -> Option<[(f64, f64); 2]> {
        let chapter = self.chapters.first()?;
        let page = chapter.pages.first()?;
        let lettered = || {
            let runs = page.runs.iter();
            runs.filter(|run| run.text.contains(|c: char| !c.is_whitespace()))
        };
        let highest = lettered().min_by(|a, b| a.y.total_cmp(&b.y))?;
        let lowest = lettered().max_by(|a, b| a.y.total_cmp(&b.y))?;
        Some([highest, lowest].map(|outermost| {
            // What is highest or lowest may be raised or lowered from the rest of its line.
            let is_on = |frame: &&FrameFragment, run: &TextRun| {
                (frame.y..=frame.y + frame.height).contains(&run.y)
            };
            let mut lines = page.frames.iter().flatten();
            let line = lines.find(|frame| frame.kind == FrameKind::Line && is_on(frame, outermost));
            let mut largest: Option<&TextRun> = None;
            for run in lettered().filter(|run| line.is_some_and(|line| is_on(&line, run))) {
                if largest.is_none_or(|largest| run.font_size > largest.font_size) {
                    largest = Some(run);
                }
            }
            let run = largest.unwrap_or(outermost);
            (chapter.frame.y(run.y), run.font_size * read::PX_TO_PT)
        }))
    }

    /// Where each element is in such a box.
    pub(crate) fn places(&self) -> places::Places {
        let places = self
            .page(|reading, page, on| places::Places::of(&reading.dom, &reading.styles, page, on));
        places.unwrap_or_default()
    }

    /// What `of` makes of the first page of it, and of what is laid on that.
    fn page<T>(
        &self,
        of: impl FnOnce(&read::Reading, &LayoutPage, &paint::OnPage<'_>) -> T,
    ) -> Option<T> {
        let chapter = self.chapters.first()?;
        let reading = chapter.reading.as_ref()?;
        let page = chapter.pages.first()?;
        let pages = &chapter.pages;
        let effects = paint::Effects::of(&reading.dom, &reading.styles, pages, pages);
        Some(of(reading, page, &effects.on(page, &chapter.frame, 0)))
    }

    /// Whether what is drawn of its first page is seen through, and by the
    /// colours alone that it is drawn in.
    pub(crate) fn is_tinted(&self) -> bool {
        self.page(|_, _, on| on.is_tinted()).unwrap_or(false)
    }

    /// Writes it into `builder`: pass 4 of [`synthesise`], and the pages.
    pub(crate) fn write<R: read::Resources + ?Sized>(
        &mut self,
        resources: &mut R,
        builder: &mut DocumentBuilder,
        limits: &Limits,
    ) -> Laid {
        let mut warnings = std::mem::take(&mut self.warnings);
        let written = self.written(resources, builder, limits, false, &mut warnings);
        let (pages, total_pages) = written;
        let (shaping_plans, shaping_indexes) = shaping_built(&self.faces);
        Laid {
            defect: self.defect(),
            warnings,
            pages,
            cost: BookCost {
                pages: total_pages,
                shaping_plans,
                shaping_indexes,
                ..self.cost
            },
        }
    }

    /// Writes it into `builder` as it is on pages that nothing may be seen
    /// through on: a colour that is, as white paper has it
    /// ([`paint::Effects::on_paper`]). What was tolerated in it is what
    /// [`Composed::write`] has.
    pub(crate) fn write_on_paper<R: read::Resources + ?Sized>(
        &mut self,
        resources: &mut R,
        builder: &mut DocumentBuilder,
        limits: &Limits,
    ) {
        self.written(resources, builder, limits, true, &mut Vec::new());
    }

    fn written<R: read::Resources + ?Sized>(
        &mut self,
        resources: &mut R,
        builder: &mut DocumentBuilder,
        limits: &Limits,
        on_paper: bool,
        warnings: &mut Vec<ArchiveWarning>,
    ) -> (Vec<PageOrigin>, usize) {
        write_chapters(
            resources,
            builder,
            &mut self.chapters,
            &self.faces,
            &self.census,
            &self.passed,
            self.page,
            limits,
            warnings,
            // A loose document has no package to state a document language: its
            // own `<html lang>` reaches the elements at its top instead.
            None,
            on_paper,
        )
    }
}

/// One content document, read and laid out as a book whose spine is one item
/// long.
///
/// **The same three passes as [`synthesise`] and the same functions**, and that
/// is the whole design: a loose XHTML file, markup handed to a creation call,
/// an FB2 and a Markdown file are all one chapter, and a second reader for them
/// would be a second cascade and a second painter that disagreed with the
/// book's about the first thing either changed. What differs is only what a
/// book decides from its package — which chapters there are, which are
/// pre-paginated, what the document information says — and here the caller
/// decides it.
///
/// `name` is both the path the document's own references resolve against and
/// the item every warning about it names; the first `<base href>` of the
/// markup moves what they resolve against first
/// ([`read::Resources::rebase`]).
pub(crate) fn compose<R: read::Resources + ?Sized>(
    resources: &mut R,
    name: &str,
    content: Loose<'_>,
    sheet: &Sheet<'_>,
    limits: &Limits,
) -> Composed {
    compose_all(resources, vec![(name.to_owned(), content)], sheet, limits)
}

/// [`compose`] of content documents that are the chapters of one book, each by its
/// name.
fn compose_all<R: read::Resources + ?Sized>(
    resources: &mut R,
    contents: Vec<(String, Loose<'_>)>,
    sheet: &Sheet<'_>,
    limits: &Limits,
) -> Composed {
    let Sheet {
        layout, paginated, ..
    } = *sheet;
    let mut warnings: Vec<ArchiveWarning> = Vec::new();
    let mut layout_budget = LayoutBudget::new(&limits.layout);
    let base_of = |content: &Loose<'_>| match content {
        Loose::Markup(dom) => dom.base().map(str::to_owned),
        Loose::Svg(_) => None,
    };
    let (name, base) = match contents.first() {
        Some((name, content)) => (name.clone(), base_of(content)),
        None => Default::default(),
    };
    let Setting {
        frame: reflowable,
        options,
        media,
        ua,
        given,
        initial,
        mut css_budget,
    } = Setting::of(resources, &name, base.as_deref(), sheet, limits);
    let sheet_refused = given.is_none();
    let given: Vec<Stylesheet> = given.into_iter().collect();
    let context = read::Context {
        ua: &ua,
        author: &given,
        limits,
        css_limits: &limits.css,
        media: &media,
        pre_paginated: false,
        initial: &initial,
    };

    let mut census = read::Census::default();
    let mut declared: Vec<FontFace> = Vec::new();
    let mut chapters = Vec::with_capacity(contents.len());
    // What each that is an SVG is read out of.
    let mut svgs = Vec::with_capacity(contents.len());
    for (name, content) in contents {
        // The first one's has been told, before the sheet was read.
        if !chapters.is_empty() {
            resources.rebase(base_of(&content).as_deref(), limits);
        }
        svgs.push(match &content {
            Loose::Svg(bytes) => Some(*bytes),
            Loose::Markup(_) => None,
        });
        let (fixed, reading, scene, defect) = match content {
            Loose::Svg(bytes) => match read_svg(
                resources,
                &name,
                bytes,
                layout.page,
                &name,
                limits,
                &mut declared,
                &mut warnings,
            ) {
                Ok(scene) => (true, None, Some(scene), None),
                Err(why) => (true, None, None, Some(why)),
            },
            Loose::Markup(_) if sheet_refused => (false, None, None, Some(SpineDefect::NotStyled)),
            Loose::Markup(dom) => {
                let mut pass = PassOne {
                    css_budget: &mut css_budget,
                    census: &mut census,
                    declared: &mut declared,
                    warnings: &mut warnings,
                };
                let scaled = scaled_for_formulas(&initial, &dom);
                let context = read::Context {
                    initial: scaled.as_ref().unwrap_or(&initial),
                    ..context
                };
                match read_markup(resources, &name, &name, dom, &context, &mut pass) {
                    Ok(reading) => (false, Some(reading), None, None),
                    Err(why) => (false, None, None, Some(why)),
                }
            }
        };
        let frame = chapter_frame(
            reflowable,
            fixed,
            scene.as_ref(),
            reading.as_ref(),
            defect.is_none().then_some(name.as_str()),
            &mut warnings,
        );
        chapters.push(Chapter {
            frame,
            fixed,
            paginated: paginated && !fixed,
            path: Some(name.clone()),
            name,
            defect,
            reading,
            svg: scene,
            pages: Vec::new(),
            bases: BTreeMap::new(),
            first_page: 0,
            first_pages: OnceCell::new(),
            part: None,
        });
    }

    // A loose document has no package, so no `unique-identifier` to derive an
    // obfuscation key from and no `encryption.xml` to name what is obfuscated.
    let faces = typeface::load(
        resources,
        &declared,
        None,
        &ocf::Encryption::default(),
        limits,
    );
    for (family, defect, rules) in ranked_face_defects(faces.defects()) {
        warnings.push(ArchiveWarning::FontFace {
            family,
            defect,
            rules,
        });
    }
    scale_formulas(resources, &mut chapters, &faces, &context, &mut css_budget);
    size_controls(&mut chapters, &faces);
    // `synthesise`'s second read of an SVG, for the same reason.
    for (chapter, bytes) in chapters.iter_mut().zip(svgs) {
        let unmeasured = chapter.svg.as_mut().filter(|scene| svg::unmeasured(scene));
        if let (Some(bytes), Some(scene)) = (bytes, unmeasured) {
            measure_svg(
                resources,
                &chapter.name,
                bytes,
                layout.page,
                &chapter.name,
                limits,
                &BookMetrics::with(&faces),
                scene,
                &mut warnings,
            );
        }
    }

    let passed = lay_chapters(&mut chapters, &faces, &options, limits, &mut layout_budget);
    let spine_items = chapters.len();
    Composed {
        warnings,
        chapters,
        faces,
        census,
        passed,
        page: layout.page,
        cost: BookCost {
            manifest_items: 0,
            spine_items,
            css_tokens: css_budget.tokens(),
            css_rules: css_budget.rules(),
            css_declarations: css_budget.declarations(),
            selector_matches: css_budget.matches(),
            boxes: layout_budget.boxes(),
            break_work: layout_budget.breaks(),
            layout_work: layout_budget.layout(),
            pages: 0,
            shaping_plans: 0,
            shaping_indexes: 0,
        },
    }
}

/// One content document read and styled as [`compose`] has it, and laid out nowhere.
///
/// # Errors
/// What the style sheet or the cascade is refused for.
pub(crate) fn styled<R: read::Resources + ?Sized>(
    resources: &mut R,
    name: &str,
    dom: xhtml::Dom,
    sheet: &Sheet<'_>,
    limits: &Limits,
) -> Result<read::Reading, tinker_pdf_css::Refusal> {
    let frame = Frame {
        page: sheet.layout.page,
        margin: sheet.margin,
    };
    let (width, height) = frame.content_px();
    let media = MediaContext::screen(width, height);
    let mut budget = CssBudget::new(&limits.css);
    let ua = ua_sheet(&media, &limits.css, &mut budget);
    let given = css_parse(
        sheet.author.as_bytes(),
        Some(name),
        &NoImports,
        &media,
        &limits.css,
        &mut budget,
    )?;
    let context = read::Context {
        ua: &ua,
        author: &[given],
        limits,
        css_limits: &limits.css,
        media: &media,
        pre_paginated: false,
        initial: &initial_style(sheet.layout.font_size),
    };
    read::read_dom(resources, name, dom, &context, &mut budget)
}

/// What laying chapters out met ([`lay_chapters`]).
#[derive(Debug, Default)]
struct Passed {
    /// What layout tolerated, each with how often.
    warnings: Vec<(LayoutWarning, usize)>,
    /// How many characters each pre-paginated chapter has below its viewport.
    clipped: Vec<(String, usize)>,
}

impl Passed {
    /// Adds what a layout tolerated to what others did.
    fn meet(&mut self, warnings: Vec<(LayoutWarning, usize)>) {
        for (warning, count) in warnings {
            match self.warnings.iter_mut().find(|(seen, _)| *seen == warning) {
                Some((_, all)) => *all += count,
                None => self.warnings.push((warning, count)),
            }
        }
    }
}

/// Pass 3 of [`synthesise`]: every chapter laid out.
fn lay_chapters(
    chapters: &mut [Chapter],
    faces: &FaceSet,
    options: &LayoutOptions,
    limits: &Limits,
    layout_budget: &mut LayoutBudget,
) -> Passed {
    let metrics = BookMetrics::with(faces);
    let mut met = Passed::default();
    for chapter in chapters.iter_mut() {
        let Some(reading) = &chapter.reading else {
            continue;
        };
        // The box a chapter is laid into is its **own**, which for a
        // reflowable one is the caller's and for a pre-paginated one is its
        // §8.2.2.6 viewport.
        let (chapter_width, chapter_height) = chapter.frame.content_px();
        let chapter_options = if chapter.paginated {
            *options
        } else {
            // EPUB RS 3.3 §8.1: *"exactly one page per spine itemref"*, and
            // §8.1.2: the viewport is the initial containing block and what
            // falls outside it is **clipped**. Both sentences are in this one
            // call — the box is the viewport, and the flow is not cut at it.
            //
            // It used to be cut at it and the pages after the first dropped,
            // which is a third rule neither sentence says: content that
            // overflows by a hair is not clipped, it is *moved* to a page that
            // is then thrown away. A picture in a viewport sized to the picture
            // overflows by exactly the strut's descender (CSS 2.2 §10.8.1), so
            // that reading lost the whole of every page of every comic — see
            // `epub_fixed_layout.rs`.
            LayoutOptions {
                width: chapter_width,
                height: chapter_height,
                paginate: false,
                ..match chapter.fixed {
                    // One that states its own layout is as its publisher set it.
                    true => LayoutOptions {
                        framed: options.framed,
                        ..LayoutOptions::new(chapter_width, chapter_height)
                    },
                    false => *options,
                }
            }
        };
        match layout_with(
            &reading.tree,
            &metrics,
            &chapter_options,
            &limits.layout,
            layout_budget,
        ) {
            Err(_) => chapter.defect = Some(SpineDefect::NotFragmented),
            Ok(mut laid) => {
                met.meet(laid.warnings);
                if chapter.fixed {
                    // §8.1.2's clip, counted. The flow was not cut, so every
                    // run is on the one page and the ones below the viewport's
                    // bottom edge are the ones the clip path will hide: they
                    // are **drawn and clipped** rather than dropped, which is
                    // what §8.1.2 asks for and is why they are still in
                    // `Page::text()`. A host is told how many characters a
                    // reader will not see.
                    //
                    // The baseline and not the top, because a run's `y` is its
                    // baseline: a line whose baseline is past the edge has at
                    // most its ascenders showing, and counting by the top would
                    // call a fully visible last line clipped.
                    let lost: usize = laid
                        .pages
                        .first()
                        .map(|page| {
                            page.runs
                                .iter()
                                .filter(|run| !run.generated && run.y > chapter_height)
                                .map(|run| run.text.chars().count())
                                .sum()
                        })
                        .unwrap_or(0);
                    if lost > 0 {
                        met.clipped.push((chapter.name.clone(), lost));
                    }
                }
                chapter.bases = set_lines(&reading.tree, &mut laid.pages, &metrics, faces);
                chapter.pages = laid.pages;
            }
        }
    }
    met
}

/// What each run of a chapter's `pages` draws, and where on its line: the box
/// tree that they are of is `tree`. Returns [`Chapter::bases`].
///
/// The text each run draws first — its soft hyphens gone, and a hyphen where its
/// line breaks at one (`paint::hyphenate`) — and then UAX #9 across each visual
/// line of styled spans, before anything reads a run's position: drawing, links
/// and tags all see one placement. A run that mixes directions is cut at the
/// line's level boundaries first, so every run L2 moves is at one level
/// (`paint::split_at_levels`, `paint::visual_lines`).
///
/// The levels are each bidi paragraph's, resolved over every line of it, so the
/// chapter's pages are cut together. An atomic inline is one unit of its line,
/// which moves whole: each page records the ones its lines set, and the tree
/// says what is set in each (`paint::Atomics`).
fn set_lines(
    tree: &BoxNode,
    pages: &mut [LayoutPage],
    metrics: &BookMetrics<'_>,
    faces: &FaceSet,
) -> BTreeMap<usize, bool> {
    for page in &mut *pages {
        paint::hyphenate(&mut page.runs);
        // And a formula's characters in the faces that have them
        // (`math_face`).
        math_face::dress(&mut page.runs, faces);
    }
    let atomics = paint::Atomics::of(tree, pages);
    let (_, bases) = paint::split_at_levels(pages, metrics, &atomics);
    for page in &mut *pages {
        paint::visual_lines(page, &atomics);
    }
    // What a page has again of a table is the same text drawn once more, each by
    // itself: its lines are not the chapter's paragraphs' a second time.
    for again in pages.iter_mut().flat_map(|page| &mut page.repeated) {
        paint::hyphenate(&mut again.runs);
        math_face::dress(&mut again.runs, faces);
        paint::split_at_levels(std::slice::from_mut(again), metrics, &atomics);
        paint::visual_lines(again, &atomics);
    }
    bases
}

/// Pass 4 of [`synthesise`], and the writing: every character given a code, the
/// caller told what the book cost, and the pages written into `builder`.
///
/// **One function for a book and for a single content document**, which is
/// tier 5's formats row's reason for it existing at all. A loose XHTML file and
/// a creation call handed markup are a book of one chapter; a second copy of
/// this pass for them would be a second painter, and the two would disagree
/// about the first thing either of them changed. What differs between the
/// callers is decided before this runs — which chapters there are, which
/// faces were declared, what the document information says — and after it —
/// an outline, the container's own warnings.
///
/// `builder` arrives with whatever document information the caller has already
/// set, and leaves holding every page; `page` is the box a placeholder page is
/// drawn at. Returns where each page came from and how many there are.
/// `language` is what the catalog's `/Lang` says, when the caller set one, and
/// `on_paper` whether the pages are for where nothing may be seen through
/// ([`paint::Effects::on_paper`]).
#[allow(clippy::too_many_arguments)]
fn write_chapters<R: read::Resources + ?Sized>(
    resources: &mut R,
    builder: &mut DocumentBuilder,
    chapters: &mut [Chapter],
    faces: &FaceSet,
    census: &read::Census,
    passed: &Passed,
    page: (f64, f64),
    limits: &Limits,
    warnings: &mut Vec<ArchiveWarning>,
    language: Option<&str>,
    on_paper: bool,
) -> (Vec<PageOrigin>, usize) {
    let mut total_pages = 0usize;
    for chapter in chapters.iter_mut() {
        chapter.first_page = total_pages;
        total_pages += chapter.page_count();
    }
    let mut written = Written {
        on_paper,
        ..Written::new(page, limits, language)
    };
    written.write(resources, builder, chapters, faces);
    written.tell(census, passed, warnings);
    let mut pages: Vec<PageOrigin> = Vec::with_capacity(total_pages);
    for chapter in chapters.iter() {
        let origin = || PageOrigin::laid_out(chapter.name.clone());
        pages.extend(std::iter::repeat_with(origin).take(chapter.page_count()));
    }
    (pages, total_pages)
}

/// What there is of a document that is being written: what the pages to come
/// need of those there are, and what the caller is told of them all.
///
/// **One writer for a document that is written at once and for one that is
/// written in parts** ([`parts`]): each part goes on from what the one before it
/// left here, and a book is written in one.
struct Written {
    /// The box a placeholder page is drawn at.
    page: (f64, f64),
    limits: Limits,
    /// What the catalog's `/Lang` says.
    language: Option<String>,
    /// Whether the pages are for where nothing may be seen through
    /// ([`paint::Effects::on_paper`]).
    on_paper: bool,
    /// The alphas that the writer refused ([`paint::Effects::register`]).
    opaque: BTreeSet<u16>,
    /// How many parts there are, that among them which is being written.
    parts: usize,
    codes: paint::Codes,
    /// Each picture that the document has, by its file and by where the first
    /// row and column of its samples go: nothing of one that the writer refused.
    pictures: HashMap<(Arc<str>, ImageOrientation), Option<Shown>>,
    backgrounds: Backgrounds,
    /// How many tiling patterns it has.
    patterns: usize,
    /// What drawing a variable face at an instance could not do, and how often.
    instances: Vec<(String, FaceDefect, usize)>,
    /// How many runs could not be written.
    unwritable_runs: usize,
    /// What there is to tell of each content document, in their order.
    told: Vec<Told>,
    /// What the parts to come need besides, where there are any.
    going: parts::Going,
}

/// An image that the document has, by the name that it is drawn by.
#[derive(Debug)]
struct Shown {
    name: Vec<u8>,
    image: Option<WrittenImage>,
    /// The last part whose pages have the name.
    part: usize,
}

impl Shown {
    fn new(builder: &DocumentBuilder, name: Vec<u8>, part: usize) -> Shown {
        Shown {
            image: builder.image_named(&name),
            name,
            part,
        }
    }

    /// Its name, which the pages of `part` have.
    fn named(&mut self, builder: &mut DocumentBuilder, part: usize) -> &[u8] {
        if self.part != part {
            self.part = part;
            if let Some(image) = self.image {
                builder.name_image(&self.name, image);
            }
        }
        &self.name
    }
}

/// What there is to tell of one content document.
#[derive(Default)]
struct Told {
    /// What a warning calls it.
    name: String,
    /// The elements whose text asks for what it does not get: `font-kerning:
    /// normal` and an on `font-feature-settings` of text set in a face this
    /// build does not shape, what the cascade could not count, since which face
    /// a character is set in is decided here (`Fonts::unshaped_settings`);
    /// `hyphens: auto` of text whose language this build has no table for
    /// (`css-text-3` §5.3), on the same terms: no language, one with no
    /// dictionary, or a build without the `hyphenation` feature. Layout set that
    /// text as `manual`; and `text-justify: inter-character` of justified text
    /// that does not join, in a face that states no way to justify it: its
    /// method there, the slack between every pair of typographic character
    /// units, is not built, and the text was justified over its spaces
    /// (`docs/design/shaping.md`, *Justification*).
    unset: [Tally; 4],
    /// The `<img>`s this build could not put on a page, by why.
    ///
    /// Ruling 10, and the reason they are counted per item and per defect rather
    /// than per element is `UnimplementedProperty`'s: a comic whose forty
    /// pictures are all AVIF is one sentence a host can act on and forty
    /// identical warnings is not.
    refused_pictures: Vec<(ImageDefect, Tally)>,
    /// Those with a box of the right size and nothing in it
    /// ([`Written::register_pictures`]).
    undecodable: Tally,
    /// The elements whose background did not reach the page, by why.
    backgrounds: Vec<(ImageDefect, Tally)>,
    /// Those with a language that no `/Lang` says.
    languages: Tally,
    /// The page that is a placeholder, and why.
    placeholder: Option<(u32, SpineDefect)>,
    /// How many references of an SVG name no picture.
    svg_images: usize,
    /// The element names that a full role map refused.
    unmapped: BTreeSet<String>,
    /// The elements that ask for what a page does not have, by property.
    effects: Vec<(&'static str, Tally)>,
}

/// The properties that [`Told::unset`] counts by.
const UNSET: [&str; 4] = [
    "font-kerning",
    "font-feature-settings",
    "hyphens",
    "text-justify",
];

impl Told {
    /// Every count there is.
    fn tallies(&mut self) -> impl Iterator<Item = &mut Tally> {
        let by_defect = [&mut self.refused_pictures, &mut self.backgrounds];
        let by_defect = by_defect.into_iter().flatten().map(|(_, tally)| tally);
        let effects = self.effects.iter_mut().map(|(_, tally)| tally);
        let one = [&mut self.undecodable, &mut self.languages];
        by_defect.chain(effects).chain(one).chain(&mut self.unset)
    }

    /// Lets go of the elements that are counted of a chapter that is all there:
    /// each of its counts is met at one time.
    fn settle(&mut self, chapter: &Chapter) {
        if chapter.part.is_none() {
            self.tallies()
                .for_each(|tally| tally.let_go(&(0..=u64::MAX)));
        }
    }
}

/// The count that goes by `key` in a list of them, which has a handful, in the
/// order they are first met.
fn tally_of<K: PartialEq>(counts: &mut Vec<(K, Tally)>, key: K) -> &mut Tally {
    let known = counts.iter().position(|(seen, _)| *seen == key);
    let at = known.unwrap_or(counts.len());
    if known.is_none() {
        counts.push((key, Tally::default()));
    }
    &mut counts[at].1
}

/// Each defect there is and how many elements have it, the most first, and those of as many
/// by name.
fn ranked_defects(counts: &[(ImageDefect, Tally)]) -> Vec<(ImageDefect, usize)> {
    let counts = counts
        .iter()
        .map(|(defect, tally)| (*defect, tally.count()));
    let mut ranked: Vec<(ImageDefect, usize)> = counts.filter(|(_, count)| *count > 0).collect();
    crate::sort::by_key(&mut ranked, |(defect, count)| {
        (std::cmp::Reverse(*count), format!("{defect:?}"))
    });
    ranked
}

impl Written {
    fn new(page: (f64, f64), limits: &Limits, language: Option<&str>) -> Written {
        Written {
            page,
            limits: *limits,
            language: language.map(str::to_owned),
            on_paper: false,
            opaque: BTreeSet::new(),
            parts: 0,
            codes: paint::Codes::default(),
            pictures: HashMap::new(),
            backgrounds: Backgrounds::default(),
            patterns: 0,
            instances: Vec::new(),
            unwritable_runs: 0,
            told: Vec::new(),
            going: parts::Going::default(),
        }
    }

    /// Writes the pages of `chapters`, those there are to write
    /// ([`Chapter::written`]), into `builder`.
    fn write<R: read::Resources + ?Sized>(
        &mut self,
        resources: &mut R,
        builder: &mut DocumentBuilder,
        chapters: &[Chapter],
        faces: &FaceSet,
    ) {
        self.parts += 1;
        self.told.resize_with(chapters.len(), Told::default);

        // ---- pass 4: every face, and every character that needs a code -----
        let mut fonts = Fonts::resumed(faces, std::mem::take(&mut self.codes));
        for (chapter, told) in chapters.iter().zip(&mut self.told) {
            told.name.clone_from(&chapter.name);
            note_characters(chapter, &mut fonts, told);
            note_refusals(chapter, told);
            told.settle(chapter);
        }

        // ---- write it ------------------------------------------------------
        fonts.register(builder);
        // Every run has been measured and noted by now, so every instance a page
        // draws in has been asked for, and what drawing a variable face at one
        // could not do is known.
        self.instances = ranked_face_defects(&faces.instance_defects());
        let mut pictures = Vec::with_capacity(chapters.len());
        for (at, chapter) in chapters.iter().enumerate() {
            pictures.push(self.register_pictures(builder, chapter, at));
        }
        for (at, chapter) in chapters.iter().enumerate() {
            self.register_backgrounds(resources, builder, chapter, at);
        }
        for (at, pictures) in pictures.iter().enumerate() {
            self.write_chapter(resources, builder, chapters, at, &fonts, pictures);
            self.told[at].settle(&chapters[at]);
        }
        self.codes = fonts.into_codes();
        self.backgrounds.forget_before(self.parts);
    }

    /// Writes the pages of one of `chapters`, which have the `pictures`: each an
    /// element and the name of what it shows.
    fn write_chapter<R: read::Resources + ?Sized>(
        &mut self,
        resources: &mut R,
        builder: &mut DocumentBuilder,
        chapters: &[Chapter],
        spine_at: usize,
        fonts: &Fonts<'_>,
        pictures: &[(u32, Vec<u8>)],
    ) {
        let (Some(chapter), Some(told)) = (chapters.get(spine_at), self.told.get_mut(spine_at))
        else {
            return;
        };
        if let Some(defect) = chapter.defect {
            let page = u32::try_from(chapter.first_page).unwrap_or(u32::MAX);
            told.placeholder = Some((page, defect));
            let (width, height) = self.page;
            builder.add_page(width, height, |page| {
                page.fill_rect(0.0, 0.0, width, height, PLACEHOLDER_GREY);
            });
            return;
        }
        // §6.2's other content-document language, drawn rather than paginated:
        // an SVG is one page by construction, because it has no line boxes to
        // break and no overflow to carry.
        if let Some(scene) = &chapter.svg {
            let (page_width, page_height) = chapter.frame.page;
            let placement = svg::Placement {
                page: (page_width, page_height),
                entry_limit: self.limits.images.png(self.limits.max_entry_bytes),
            };
            let source = chapter.path.clone().unwrap_or_default();
            let metrics = BookMetrics::with(fonts.faces());
            // **Registered before the page is begun, and that ordering is the
            // whole of it.** `begin_page` snapshots the document's resource
            // set, so a pattern, an `/ExtGState` or an image added afterwards is
            // invisible to the page that names it — the operator is written,
            // the reader cannot resolve the name, and the gradient, the
            // transparency or the photograph is silently gone while every solid
            // stroke still draws. `svg::Registry` is that ordering as a type,
            // and since §14.5's groups it holds the page's operators whole.
            let limits = &self.limits;
            let registry =
                svg::register(builder, scene, placement, fonts, &metrics, |href: &str| {
                    svg_image(resources, &source, href, limits)
                });
            let mut page = builder.begin_page(page_width, page_height);
            let drawn = svg::draw(&mut page, &registry);
            self.unwritable_runs += drawn.refused;
            told.svg_images += drawn.images_unresolved;
            builder.push_page(page);
            return;
        }
        // A content document whose text fitted nowhere — a cover whose only
        // content is an `<img>` — still gets its page, for the same reason a
        // placeholder does.
        if chapter.pages.is_empty() && chapter.part.is_none() {
            let (page_width, page_height) = chapter.frame.page;
            builder.add_page(page_width, page_height, |_| {});
            return;
        }
        // What the painter applies per element, and the resources it names,
        // registered before the chapter's first page begins — `begin_page`
        // snapshots the resource set, so an `/ExtGState` added after it is
        // invisible to the page that names it.
        let effects = chapter.reading.as_ref().map(|reading| {
            let (dom, styles) = (&reading.dom, &reading.styles);
            paint::Effects::of(dom, styles, &chapter.pages, chapter.written())
        });
        let mut effects = effects.unwrap_or_default();
        // A relative `url()` in a `style=""` attribute is relative to the
        // document, which is the base a reference with none falls back to.
        let document = chapter.path.as_deref().unwrap_or("");
        let backgrounds = &self.backgrounds;
        effects.plan_backgrounds(
            builder,
            chapter.written(),
            &chapter.frame,
            |image, orientation| {
                let base = image.base.as_deref().unwrap_or(document);
                backgrounds.find(base, &image.href, orientation)
            },
            &mut self.patterns,
        );
        effects.on_paper = self.on_paper;
        if let Some(reading) = &chapter.reading {
            effects.whose = reading.pictures.whose();
        }
        let numbers = chapter.numbers();
        for (property, elements) in effects.register(builder, &mut self.opaque) {
            let elements = elements.into_iter().map(|at| numbers.of_anchor(at));
            let tally = tally_of(&mut told.effects, property);
            match property {
                // Of the tree, whose elements that are not gone each part has
                // again; the others are of what is on the pages.
                "opacity" | "box-shadow" | "text-shadow" | "transform" => tally.set(elements),
                _ => elements.for_each(|number| tally.add(number)),
            }
        }
        // The elements a structure is written of: none of a box that is put on
        // the pages of another document, whose structure says nothing of it.
        let boxed = !chapter.paginated && !chapter.fixed;
        let tagged = chapter.reading.as_ref().filter(|_| !boxed);
        // Where each picture reads among the text, over the whole chapter
        // rather than per page: a picture's neighbours in reading order may be
        // on the page before.
        let gone = self.going.gone_before(chapter.part.as_ref());
        let figures = tagged
            .map(|reading| tagging::figure_orders(&reading.dom, &chapter.pages, gone))
            .unwrap_or_default();
        let links = links_of(chapters, chapter, builder, &mut self.going, &self.limits);
        // Every `<a>` of this chapter that will hold a link annotation, which
        // is what makes it a `/Link` rather than a `/Span`: 14.8.4.4.2 gives a
        // `/Link` an `/OBJR` to its annotation, and one with none would claim
        // an association the file does not contain. Decided over the whole
        // chapter so both halves of a link broken over a page are one type.
        let linked: BTreeSet<usize> = crate::sort::set(
            links
                .iter()
                .flatten()
                .filter(|(rect, _, _)| tagging::is_link_rect(*rect))
                .map(|(_, _, element)| *element),
        );
        let mut written = tagged
            .map(|reading| tagging::written(&reading.dom, &chapter.pages, pictures))
            .unwrap_or_default();
        if let Some(part) = &chapter.part {
            written.retain(|element| part.is_certain(*element));
        }
        // The direction each element declares, over the whole chapter, so
        // both halves of an element broken over a page declare alike.
        let mut directions = tagged
            .map(|reading| tagging::directions(&reading.dom, &chapter.pages, &chapter.bases))
            .unwrap_or_default();
        let modes = match (tagged, &chapter.part) {
            (Some(reading), Some(part)) => self.going.modes(&reading.dom, part, &mut directions),
            _ => parts::Modes {
                decided: tagging::writing_modes(&directions),
                ..parts::Modes::default()
            },
        };
        let mut own = BTreeMap::new();
        let cells = match chapter.part {
            Some(_) => &mut self.going.cells,
            None => &mut own,
        };
        if let Some(reading) = tagged {
            tagging::table_cells(&reading.dom, written.iter().copied(), &numbers, cells);
        }
        let path = chapter.path.as_deref().unwrap_or(chapter.name.as_str());
        let tagging::Roles {
            named: roles,
            mathml,
            unmapped,
        } = tagged
            .map(|reading| tagging::register_roles(builder, &reading.dom, &written))
            .unwrap_or_default();
        told.unmapped.extend(unmapped);
        let structure = tagged.map(|reading| tagging::Tagging {
            dom: &reading.dom,
            // **A base per content document.** Both an element index and a
            // reading-order stamp restart at every spine item, so two
            // chapters would otherwise name the same element and sort into
            // each other.
            chapter: (spine_at as u64) << 32,
            document_language: self.language.as_deref(),
            figures: &figures,
            links: &linked,
            path,
            numbers,
            cells,
            roles: &roles,
            mathml,
            styles: &reading.styles.styles,
            modes: &modes.decided,
            undecided: &modes.undecided,
        });
        let on_pages = links.iter().skip(chapter.pages_before());
        for (offset, (laid, on_page)) in chapter.written().iter().zip(on_pages).enumerate() {
            let chapter_frame = chapter.frame;
            let (page_width, page_height) = chapter_frame.page;
            let clip = chapter.fixed;
            // `begin_page` / `push_page` rather than `add_page`'s closure, and
            // the reason is [`paint::draw_shaped`]: a shaped run is written
            // through `DocumentBuilder::glyph_run`, which needs the document
            // *and* the page at once. `begin_page` takes `&self` and hands
            // back an owned page, so the two borrows do not meet. The pair is
            // documented as being exactly what `add_page` does, so nothing
            // about when a page's resources are snapshotted changes here.
            let mut page = builder.begin_page(page_width, page_height);
            // EPUB RS 3.3 §8.1.2's initial containing block, as a clip path.
            // Pagination has already dropped whatever fell below it; this is
            // what stops a box that is **wider** than the viewport from being
            // drawn beside the page it belongs to, which pagination cannot
            // see.
            if clip {
                page.raw(format!("q 0 0 {page_width} {page_height} re W n").as_bytes());
            }
            self.unwritable_runs += draw_page_tagged(
                builder,
                &mut page,
                laid,
                &chapter_frame,
                fonts,
                pictures,
                structure.as_ref(),
                &effects.on(laid, &chapter_frame, offset),
            );
            if clip {
                page.raw(b"Q");
            }
            // Each annotation is the content item of its `<a>`'s `/Link`,
            // found at `finish` by the element's key whichever page holds it.
            for (rect, target, element) in on_page {
                match &structure {
                    Some(structure) => page.link_for(
                        structure.key(*element),
                        rect.0,
                        rect.1,
                        rect.2,
                        rect.3,
                        target,
                    ),
                    None => page.link(rect.0, rect.1, rect.2, rect.3, target),
                };
            }
            builder.push_page(page);
        }
        if let Some(part) = &chapter.part {
            for gone in part.gone() {
                told.tallies().for_each(|tally| tally.let_go(&gone));
            }
            self.going
                .let_go(builder, part, &chapter.pages, &directions, &modes);
        }
    }

    /// Tells the caller what the document cost and what of it is not on its
    /// pages: what its stylesheets ask for (`census`) and what laying it out met
    /// (`passed`), and then what writing it did.
    fn tell(self, census: &read::Census, passed: &Passed, warnings: &mut Vec<ArchiveWarning>) {
        let mut census = census.clone();
        let unset = UNSET.iter().enumerate().map(|(at, property)| {
            let elements = self.told.iter().map(|told| told.unset[at].count());
            (*property, elements.sum::<usize>())
        });
        census.absorb(&read::Census {
            unsupported: unset.filter(|(_, elements)| *elements > 0).collect(),
            ..read::Census::default()
        });
        for (property, elements) in census.ranked() {
            warnings.push(ArchiveWarning::UnimplementedProperty { property, elements });
        }
        for (warning, count) in &passed.warnings {
            warnings.push(ArchiveWarning::Layout {
                warning: warning.clone(),
                count: *count,
            });
        }
        for (item, characters) in &passed.clipped {
            warnings.push(ArchiveWarning::FixedLayoutContentClipped {
                item: item.clone(),
                characters: *characters,
            });
        }
        for told in &self.told {
            for (defect, images) in ranked_defects(&told.refused_pictures) {
                warnings.push(ArchiveWarning::ImageNotDrawn {
                    item: told.name.clone(),
                    defect,
                    images,
                });
            }
        }
        if self.codes.unrepresented() > 0 {
            warnings.push(ArchiveWarning::UnrepresentedCharacters {
                characters: self.codes.unrepresented(),
            });
        }
        if self.codes.uncovered() > 0 {
            warnings.push(ArchiveWarning::UncoveredCharacters {
                characters: self.codes.uncovered(),
            });
        }
        // Ruling 10 for a `/Lang` this build did not write: an `xml:lang` or
        // `lang` not shaped like a language tag, counted per content document.
        for told in self.told.iter().filter(|told| told.languages.count() > 0) {
            warnings.push(ArchiveWarning::LanguageTagIgnored {
                item: told.name.clone(),
                tags: told.languages.count(),
            });
        }
        for (family, defect, rules) in self.instances {
            warnings.push(ArchiveWarning::FontFace {
                family,
                defect,
                rules,
            });
        }
        for told in self.told.iter().filter(|told| told.undecodable.count() > 0) {
            warnings.push(ArchiveWarning::ImageNotDrawn {
                item: told.name.clone(),
                defect: ImageDefect::Undecodable,
                images: told.undecodable.count(),
            });
        }
        for told in &self.told {
            for (defect, elements) in ranked_defects(&told.backgrounds) {
                warnings.push(ArchiveWarning::BackgroundImageNotDrawn {
                    item: told.name.clone(),
                    defect,
                    elements,
                });
            }
        }
        for told in &self.told {
            if let Some((page, defect)) = told.placeholder {
                warnings.push(ArchiveWarning::SpinePage { page, defect });
            }
            if told.svg_images > 0 {
                warnings.push(ArchiveWarning::SvgImageUnresolved {
                    item: told.name.clone(),
                    images: told.svg_images,
                });
            }
            if !told.unmapped.is_empty() {
                warnings.push(ArchiveWarning::ElementNamesUnmapped {
                    item: told.name.clone(),
                    names: told.unmapped.len(),
                });
            }
        }
        if self.unwritable_runs > 0 {
            warnings.push(ArchiveWarning::UnwritableTextRun {
                runs: self.unwritable_runs,
            });
        }
        // An alpha that cannot be written — a profile that forbids transparency
        // — is an `opacity`, or the colour of some property, this document does
        // not honour, counted by element as the cascade counts every other one;
        // a link under a transform keeps its untransformed active area; and a
        // gradient whose numbers are not finite, or whose shading the writer
        // refused, is not drawn.
        let mut refused: BTreeMap<(u8, &'static str), usize> = BTreeMap::new();
        for (property, tally) in self.told.iter().flat_map(|told| &told.effects) {
            // The colours by name, between the one and the others.
            let place = match *property {
                "opacity" => 0,
                "transform" => 2,
                "background-image" => 3,
                _ => 1,
            };
            *refused.entry((place, *property)).or_default() += tally.count();
        }
        for ((_, property), elements) in refused {
            if elements > 0 {
                warnings.push(ArchiveWarning::UnimplementedProperty { property, elements });
            }
        }
    }
}

/// Notes every character that the pages of a chapter draw, and the elements
/// whose text does not get what it asks for.
///
/// **Page by page**, with what each has again of a table: the codes that the
/// characters are given are in the order that the pages draw them, wherever a
/// part ends.
fn note_characters(chapter: &Chapter, fonts: &mut Fonts<'_>, told: &mut Told) {
    let numbers = chapter.numbers();
    let styles = chapter
        .reading
        .as_ref()
        .map(|reading| reading.styles.styles.as_slice());
    for page in chapter.written() {
        for run in page.runs.iter().filter(|run| run.painted) {
            fonts.note(run);
            let (kerning, features) = fonts.unshaped_settings(run);
            let Some(anchor) = run.anchor.filter(|_| !run.generated) else {
                continue;
            };
            let style = styles.and_then(|styles| styles.get(anchor as usize));
            let asked = [
                kerning,
                features,
                style.is_some_and(hyphenated_without_a_table),
                style.is_some_and(|style| spread_without_joining(style, &run.text))
                    && !fonts.is_elastic(run),
            ];
            for (tally, _) in told.unset.iter_mut().zip(asked).filter(|(_, asked)| *asked) {
                tally.add(numbers.of_anchor(anchor));
            }
        }
        let again = page.repeated.iter().flat_map(|again| &again.runs);
        for run in again.filter(|run| run.painted) {
            fonts.note_again(run);
        }
    }
    // An SVG's characters need codes on the same terms and in the same
    // pass: a PDF's font resources belong to the document rather than to a
    // page, and a character outside `WinAnsiEncoding` needs a code chosen
    // before anything is drawn. Doing it here rather than at the drawing is
    // what makes SVG text and book text share one encoding decision.
    if let Some(scene) = &chapter.svg {
        svg::note(scene, fonts);
    }
}

/// Notes the elements of a chapter that are not on its pages as they ask to be,
/// whichever those are: the pictures that are none, and the languages that are.
fn note_refusals(chapter: &Chapter, told: &mut Told) {
    let Some(reading) = &chapter.reading else {
        return;
    };
    let numbers = chapter.numbers();
    let mut refused: Vec<(ImageDefect, Vec<u64>)> = Vec::new();
    for (element, defect) in &reading.pictures.refused {
        let number = numbers.of(*element);
        match refused.iter_mut().find(|(seen, _)| seen == defect) {
            Some((_, elements)) => elements.push(number),
            None => refused.push((*defect, vec![number])),
        }
    }
    // What a part has of the tree it has again of the one before it.
    for (_, tally) in &mut told.refused_pictures {
        tally.set([]);
    }
    for (defect, elements) in refused {
        tally_of(&mut told.refused_pictures, defect).set(elements);
    }
    let tags = tagging::malformed_language_tags(&reading.dom);
    told.languages.set(tags.map(|element| numbers.of(element)));
}

/// Where the links of `chapter` lead, on each of its pages
/// ([`cross_references`]).
fn links_of(
    chapters: &[Chapter],
    chapter: &Chapter,
    builder: &mut DocumentBuilder,
    going: &mut parts::Going,
    limits: &Limits,
) -> Vec<PageLinks> {
    let referring = chapter.path.as_deref();
    let (Some(part), Some(reading)) = (&chapter.part, &chapter.reading) else {
        let total_pages = chapters
            .last()
            .map_or(0, |last| last.first_page + last.page_count());
        return cross_references(chapter, |href| {
            resolve_target(chapters, referring, href, limits, total_pages)
        });
    };
    let pages = (chapter.first_page, chapter.written());
    going.find_places(builder, &reading.dom, part, pages);
    // One document, whose pages are not all there yet.
    cross_references(chapter, |href| match named(referring, href, limits)? {
        Named::Address(target) => Some(target),
        Named::Place(path, fragment) => {
            (referring == Some(path.as_str())).then(|| going.place(builder, part, fragment))
        }
    })
}

/// The first of `pages` that has text of each element, or of one in it.
fn first_pages(dom: &xhtml::Dom, pages: &[LayoutPage]) -> Vec<Option<u32>> {
    let mut first = vec![None; dom.nodes.len()];
    for (offset, page) in (0u32..).zip(pages) {
        for run in &page.runs {
            let mut at = run.anchor.map(|anchor| anchor as usize);
            // What is above one that has a page has one too.
            while let Some(element) = at.filter(|at| matches!(first.get(*at), Some(None))) {
                first[element] = Some(offset);
                at = dom.nodes[element].parent;
            }
        }
    }
    first
}

/// What a reference names ([`resolve_target`]).
enum Named<'h> {
    /// Something that is not of the document.
    Address(Target),
    /// The content document at a path, or in it the element with an `id`.
    Place(String, Option<&'h str>),
}

/// What `href` names, written in the content document at `referring`.
fn named<'h>(referring: Option<&str>, href: &'h str, limits: &Limits) -> Option<Named<'h>> {
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return None;
    }
    // RFC 3986 §3.1: a scheme is a letter followed by letters, digits, `+`,
    // `-` and `.`, ending at the first `:` — and it is looked for only in the
    // reference's first segment, which is how `ocf::resolve_reference` decides
    // the same question. Asking it the same way in both places is what stops
    // `ch1.xhtml#a:b` from being read as a scheme.
    let scheme = trimmed
        .split('/')
        .next()
        .unwrap_or_default()
        .split_once(':')
        .map(|(scheme, _)| scheme)
        .filter(|scheme| {
            !scheme.is_empty()
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        });
    if scheme.is_some() {
        // 12.6.4.7's `/URI` is 7-bit ASCII; `uri_of` is the writer's own
        // mapping of an IRI to one, asked here so a refusal is a link this
        // build did not write rather than a `link()` that silently returned
        // false.
        return uri_of(trimmed).map(Target::Uri).map(Named::Address);
    }

    let (path, fragment) = match trimmed.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment)),
        None => (trimmed, None),
    };
    // An empty path is a same-document reference, which is what every
    // `href="#toc"` in this corpus is.
    let path = if path.is_empty() {
        referring?.to_owned()
    } else {
        resolve_reference(referring?, path, limits).ok()?
    };
    Some(Named::Place(
        path,
        fragment.filter(|fragment| !fragment.is_empty()),
    ))
}

/// Where one reference points, once the spine has been paginated.
///
/// The one function both an `<a href>` and a table-of-contents entry go
/// through, which is why it takes a reference and a referring path rather than
/// an element. A cross-reference and an outline entry naming the same chapter
/// and disagreeing about which page it is on would be two resolvers, and the
/// disagreement would be invisible in every rendered comparison there is.
fn resolve_target(
    chapters: &[Chapter],
    referring: Option<&str>,
    href: &str,
    limits: &Limits,
    total_pages: usize,
) -> Option<Target> {
    let (path, fragment) = match named(referring, href, limits)? {
        Named::Address(target) => return Some(target),
        Named::Place(path, fragment) => (path, fragment),
    };
    let chapter = chapters
        .iter()
        .find(|chapter| chapter.path.as_deref() == Some(path.as_str()))?;
    let page = match fragment {
        Some(fragment) => {
            let element = chapter
                .reading
                .as_ref()
                .and_then(|reading| reading.dom.by_id(fragment));
            match element {
                Some(element) => chapter.page_of(element),
                // A fragment naming nothing points at the chapter, which is
                // what a reading system does and is a different answer from
                // pointing nowhere: the reference is not broken, the anchor is.
                None => chapter.first_page,
            }
        }
        None => chapter.first_page,
    };
    (page < total_pages).then(|| page_target(u32::try_from(page).unwrap_or(u32::MAX)))
}

impl Written {
    /// Whether the document has the picture, or the writer refused it.
    fn has(&self, picture: &read::Picture) -> bool {
        let file = (Arc::clone(&picture.path), picture.orientation);
        self.pictures.contains_key(&file)
    }

    /// Every picture of a chapter that is on its pages, registered as an
    /// `/XObject` **before the first page begins**, by the anchor of its box.
    ///
    /// # The ordering is the whole of it
    ///
    /// `DocumentBuilder::begin_page` *snapshots* the document's resource set, so an
    /// `/XObject` added after that call is invisible to the page that names it: the
    /// `Do` is written, the reader cannot resolve the name, and the photograph is
    /// silently gone while every word on the page still sets. That is the bug
    /// [`svg::Registry`] exists to make impossible for an SVG `<image>`, and this
    /// is the same sentence for an XHTML `<img>` — a pass of its own, run before
    /// the page loop, handing back names rather than a builder anything could add
    /// to.
    ///
    /// # Only the pictures that reached a page
    ///
    /// The set is taken from the **laid-out pages** rather than from the box tree,
    /// which is not an optimisation: an `<img>` inside a `display: none` subtree,
    /// or below a pre-paginated document's viewport, produces no fragment, and
    /// embedding it anyway would put a picture no page draws into every synthesised
    /// document and charge the caller's `max_synthesised` for it.
    ///
    /// Of a chapter that is written in parts the pages have some again whose own
    /// place is on a page to come, those of a table's footer; and a row that a page
    /// cuts may have some on a page to come, which are among what the row is
    /// written with ([`tagging::written`]).
    ///
    /// # One image for each file
    ///
    /// Two elements of one path, whichever chapters they are in, are one `/XObject`, and
    /// one more where a document shows it both the way up its file says and as it is stored.
    fn register_pictures(
        &mut self,
        builder: &mut DocumentBuilder,
        chapter: &Chapter,
        spine_at: usize,
    ) -> Vec<(u32, Vec<u8>)> {
        let mut out = Vec::new();
        let (Some(reading), Some(told)) = (&chapter.reading, self.told.get_mut(spine_at)) else {
            return out;
        };
        fn anchors(page: &LayoutPage) -> impl Iterator<Item = u32> + '_ {
            page.replaced.iter().filter_map(|fragment| fragment.anchor)
        }
        let drawn: HashSet<u32> = chapter.written().iter().flat_map(anchors).collect();
        let mut besides: HashSet<u32> = HashSet::new();
        if let Some(part) = &chapter.part {
            let again = chapter.written().iter().flat_map(|page| &page.repeated);
            besides.extend(again.flat_map(anchors));
            let cut = chapter.pages.iter().flat_map(anchors);
            let of = |anchor: u32| reading.pictures.element_of(anchor) as usize;
            besides.extend(cut.filter(|anchor| part.is_certain(of(*anchor))));
        }
        let numbers = chapter.numbers();
        for picture in &reading.pictures.drawn {
            let anchor = picture.anchor;
            let is_drawn = drawn.contains(&anchor);
            if !is_drawn && !besides.contains(&anchor) {
                continue;
            }
            // One name per file across the whole document, unlike `cbz.rs`'s
            // single `/Im` per page: a book's pages may hold several pictures
            // each and two of them on one page would collide.
            let next = self.pictures.len();
            let part = self.parts;
            let file = (Arc::clone(&picture.path), picture.orientation);
            let shown = self.pictures.entry(file).or_insert_with(|| {
                let name = format!("Im{next}").into_bytes();
                let added = add_picture(builder, &name, &picture.data, picture.orientation);
                added.then(|| Shown::new(builder, name, part))
            });
            match shown {
                Some(shown) => out.push((anchor, shown.named(builder, part).to_vec())),
                // The one case where this build does leave **a box of the right
                // size with nothing in it**: the picture read, the box was laid
                // out to its dimensions, and the writer then refused the bytes.
                // By that point the box cannot be unmade — every line after it
                // is already placed — so the honest answer is the geometry the
                // page would have had with the picture, and a warning saying
                // the picture is not in it.
                None if is_drawn => told.undecodable.add(numbers.of(picture.element)),
                None => {}
            }
        }
        out
    }

    /// Reads, decodes and registers every background image that a chapter's
    /// pages draw, and notes by element which ones do not reach the page.
    fn register_backgrounds<R: read::Resources + ?Sized>(
        &mut self,
        resources: &mut R,
        builder: &mut DocumentBuilder,
        chapter: &Chapter,
        spine_at: usize,
    ) {
        let Some(told) = self.told.get_mut(spine_at) else {
            return;
        };
        let numbers = chapter.numbers();
        let document = chapter.path.as_deref().unwrap_or("");
        // What a page has again is of an element that is counted where it is
        // itself, which may be on a page to come.
        let own = chapter.written().iter().flat_map(|page| &page.boxes);
        let again = chapter.written().iter().flat_map(|page| &page.repeated);
        let again = again.flat_map(|page| &page.boxes);
        let own = own.map(|fragment| (fragment, true));
        for (fragment, is_own) in own.chain(again.map(|fragment| (fragment, false))) {
            // A gradient is drawn from its own geometry and needs no
            // resource read.
            let Some(layer) = &fragment.image else {
                continue;
            };
            let tinker_pdf_css::property::Image::Url(image) = &layer.image else {
                continue;
            };
            let named = (
                image.base.as_deref().unwrap_or(document),
                image.href.as_str(),
                layer.orientation,
            );
            let read = self
                .backgrounds
                .read(resources, builder, named, &self.limits, self.parts);
            // Counted by element and by defect: a book's forty boxes on one
            // missing texture are one sentence.
            if let Some(defect) = read.err().filter(|_| is_own) {
                let anchor = fragment.anchor.unwrap_or(u32::MAX);
                tally_of(&mut told.backgrounds, defect).add(numbers.of_anchor(anchor));
            }
        }
    }
}

/// The bytes that an SVG's `<image>` is drawn from: what its reference names in the
/// container that the document was read from (§5.7), or, where that is in no format
/// that is drawn there, the first in its place that is
/// ([`read::Resources::fallback`]).
fn svg_image<R: read::Resources + ?Sized>(
    resources: &mut R,
    source: &str,
    href: &str,
    limits: &Limits,
) -> Option<Vec<u8>> {
    let is_drawn = |bytes: &Vec<u8>| {
        let format = image_format(bytes);
        matches!(format, Some(ImageFormat::Jpeg | ImageFormat::Png))
    };
    let own = resources.fetch(source, href, limits);
    let own = own.ok().map(|(_, bytes)| bytes);
    if own.as_ref().is_some_and(is_drawn) {
        return own;
    }
    for nth in 0..limits.max_fallback_depth {
        let Some(path) = resources.fallback(source, href, nth, limits) else {
            break;
        };
        let read = resources.read_fallback(&path).ok().filter(is_drawn);
        if read.is_some() {
            return read;
        }
    }
    own
}

/// Registers a picture as `name`, its samples as its file stores them and drawn
/// as the file says that they are shown.
fn add_picture(
    builder: &mut DocumentBuilder,
    name: &[u8],
    data: &read::PictureData,
    orientation: ImageOrientation,
) -> bool {
    let added = match data {
        read::PictureData::Jpeg(bytes) => builder.add_image(name, &ImageData::Jpeg(bytes)),
        read::PictureData::Png(png) => builder.add_image(name, &png.image()),
        read::PictureData::Raster(raster) => builder.add_image(name, &raster.image()),
    };
    added && builder.orient_image(name, orientation)
}

/// Every `background-image` the document's pages draw, read and registered once
/// per reference.
///
/// After layout and not before it, which is the difference from
/// [`Written::register_pictures`]'s `<img>`: a background moves no box, so nothing needs
/// its size until the painter, and reading it only for the fragments that
/// reached a page means a book's unused texture — a rule for a class no element
/// carries, a box under `display: none` — costs nothing at all.
///
/// **Keyed, not searched.** Every fragment that carries a layer looks its
/// reference up here twice — once to register it and once to plan it — and a
/// chapter may give every one of its elements a reference of its own, so a
/// list scanned per fragment was quadratic in the references: twenty thousand
/// boxes each naming a missing image of its own took eight seconds in a debug
/// build where one shared name took one and a half.
#[derive(Debug, Default)]
struct Backgrounds {
    /// What each reference names, by the `base` the stylesheet wrote it against and
    /// then by its `href`: those shown the way up their files say, and those shown
    /// as they are stored ([`as_stored`]).
    images: [BTreeMap<String, BTreeMap<String, ReadFile>>; 2],
    /// Each file: the registered image and its size in CSS pixels, or why it is
    /// not on the page. So two spellings of one file — or one texture named by
    /// two sheets — are one image in the document.
    files: BTreeMap<FileKey, Result<Texture, ImageDefect>>,
}

/// The file that a reference names, or why it names none, and the last part of the
/// document whose pages have it.
type ReadFile = (Result<FileKey, ImageDefect>, usize);

/// A file by the digest of its path, which of a `data:` URL is all of it, and by
/// which way up it is shown ([`as_stored`]).
type FileKey = ([u8; 32], usize);

/// A registered image and its size in CSS pixels.
type Texture = (Shown, (f64, f64));

/// Which of two lists a picture shown by `orientation` is in.
fn as_stored(orientation: Orienting) -> usize {
    match orientation {
        Orienting::FromImage => 0,
        Orienting::None => 1,
    }
}

impl Backgrounds {
    /// The registered image a reference written against `base` names.
    fn find(&self, base: &str, href: &str, orientation: Orienting) -> Option<(&[u8], (f64, f64))> {
        let images = &self.images[as_stored(orientation)];
        let (file, _) = images.get(base).and_then(|named| named.get(href))?;
        let (shown, size) = self.files.get(file.as_ref().ok()?)?.as_ref().ok()?;
        Some((shown.name.as_slice(), *size))
    }

    /// Has the pages of `part` have the image that a reference written against
    /// `base` names, or says why they do not.
    fn read<R: read::Resources + ?Sized>(
        &mut self,
        resources: &mut R,
        builder: &mut DocumentBuilder,
        (base, href, orientation): (&str, &str, Orienting),
        limits: &Limits,
        part: usize,
    ) -> Result<(), ImageDefect> {
        let images = &mut self.images[as_stored(orientation)];
        let known = images.get_mut(base).and_then(|named| named.get_mut(href));
        let file = match known {
            Some((file, last)) => {
                *last = part;
                *file
            }
            None => {
                let named = (base, href, orientation);
                let file = self.read_file(resources, builder, named, limits, part);
                self.images[as_stored(orientation)]
                    .entry(base.to_owned())
                    .or_default()
                    .insert(href.to_owned(), (file, part));
                file
            }
        }?;
        match self.files.get_mut(&file) {
            Some(Ok((shown, _))) => {
                shown.named(builder, part);
                Ok(())
            }
            Some(Err(defect)) => Err(*defect),
            None => Err(ImageDefect::Unresolved),
        }
    }

    /// One background reference, fetched against the sheet that wrote it, or, where
    /// what it names is not drawn, the first picture in its place that is
    /// ([`read::Resources::fallback`]).
    fn read_file<R: read::Resources + ?Sized>(
        &mut self,
        resources: &mut R,
        builder: &mut DocumentBuilder,
        (base, href, orientation): (&str, &str, Orienting),
        limits: &Limits,
        part: usize,
    ) -> Result<FileKey, ImageDefect> {
        let own = match resources.fetch(base, href, limits) {
            Ok((path, bytes)) => {
                self.file(builder, &path, orientation, (part, limits), || Some(bytes))
            }
            Err(_) => Err(ImageDefect::Unresolved),
        };
        own.or_else(|defect| {
            for nth in 0..limits.max_fallback_depth {
                let Some(path) = resources.fallback(base, href, nth, limits) else {
                    break;
                };
                let bytes = || resources.read_fallback(&path).ok();
                let read = self.file(builder, &path, orientation, (part, limits), bytes);
                if read.is_ok() {
                    return read;
                }
            }
            Err(defect)
        })
    }

    /// The file at a path, read by the same reader an `<img>` takes and registered,
    /// once and once again where it is shown both ways up, or why it is not.
    fn file(
        &mut self,
        builder: &mut DocumentBuilder,
        path: &str,
        orientation: Orienting,
        (part, limits): (usize, &Limits),
        bytes: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Result<FileKey, ImageDefect> {
        let key = (sha256(path.as_bytes()), as_stored(orientation));
        let next = self.files.len();
        let file = self.files.entry(key).or_insert_with(|| {
            let bytes = bytes().ok_or(ImageDefect::Unresolved)?;
            let picture = read::picture_data(bytes, orientation, limits)?;
            let name = format!("Bg{next}").into_bytes();
            // The writer refusing the bytes after they read is
            // `register_pictures`' one case of the same, and named the same way.
            match add_picture(builder, &name, &picture.data, picture.orientation) {
                true => Ok((Shown::new(builder, name, part), picture.intrinsic)),
                false => Err(ImageDefect::Undecodable),
            }
        });
        match file {
            Ok(_) => Ok(key),
            Err(defect) => Err(*defect),
        }
    }

    /// Forgets the references that no page of `part` has: a table may have one in
    /// each of its rows. Its files are known by theirs.
    fn forget_before(&mut self, part: usize) {
        for images in &mut self.images {
            images.retain(|_, named| {
                named.retain(|_, (_, last)| *last == part);
                !named.is_empty()
            });
        }
    }
}

/// One page's link annotations: a rectangle in the page's own points, where
/// it goes, and the `<a>` element it is for — whose `/Link` structure element
/// holds the annotation (14.8.4.4.2).
type PageLinks = Vec<((f64, f64, f64, f64), Target, usize)>;

/// Every `<a href>` in a chapter that `resolve` finds a target of, as a
/// rectangle on a page and that.
///
/// Indexed by the chapter's page, so the writer can hand one page its own
/// annotations without searching the whole chapter for them, and each page's in
/// the order of their elements.
///
/// A link's rectangles are its **runs'** and its pictures', one each, and not one
/// box round the lot: an anchor broken across a line break occupies two rectangles
/// with the whole of the line between them, and a single bounding box would make
/// every word on that line part of the link.
fn cross_references(
    chapter: &Chapter,
    mut resolve: impl FnMut(&str) -> Option<Target>,
) -> Vec<PageLinks> {
    let mut out: Vec<PageLinks> = vec![Vec::new(); chapter.pages.len()];
    let Some(reading) = &chapter.reading else {
        return out;
    };
    // Where each element that is a link goes, and for each element the
    // innermost link that it is or is in.
    let nodes = &reading.dom.nodes;
    let mut targets: BTreeMap<usize, Target> = BTreeMap::new();
    let mut within: Vec<Option<usize>> = Vec::with_capacity(nodes.len());
    for (index, node) in nodes.iter().enumerate() {
        let href = node
            .attr("href")
            .filter(|_| node.is_html() && node.name == "a");
        within.push(match href.and_then(&mut resolve) {
            Some(target) => {
                targets.insert(index, target);
                Some(index)
            }
            None => node.parent.and_then(|parent| *within.get(parent)?),
        });
    }
    if targets.is_empty() {
        return out;
    }
    let frame = &chapter.frame;
    for (page, links) in chapter.pages.iter().zip(&mut out) {
        let runs = page
            .runs
            .iter()
            .map(|run| (run.anchor, run_rect(run, frame)));
        let pictures = page.replaced.iter().map(|picture| {
            let (right, bottom) = (picture.x + picture.width, picture.y + picture.height);
            let rect = (
                frame.x(picture.x),
                frame.y(bottom),
                frame.x(right),
                frame.y(picture.y),
            );
            let of = |anchor| reading.pictures.element_of(anchor);
            (picture.anchor.map(of), rect)
        });
        for (anchor, rect) in runs.chain(pictures) {
            let mut link = anchor.and_then(|anchor| *within.get(anchor as usize)?);
            while let Some(index) = link {
                if let Some(target) = targets.get(&index) {
                    links.push((rect, target.clone(), index));
                }
                let parent = nodes.get(index).and_then(|node| node.parent);
                link = parent.and_then(|parent| *within.get(parent)?);
            }
        }
        crate::sort::by_key(links, |(_, _, element)| *element);
    }
    out
}

/// The document outline, from the navigation document or the NCX.
///
/// 5.4's navigation document is asked first because it is what EPUB 3
/// requires; the NCX is the fallback and not the other way round, so a book
/// carrying both -- which four of the six committed ones do -- gets the
/// outline its own version says is authoritative.
#[cfg(feature = "epub")]
fn outline(
    book: &mut ocf::Ocf<'_>,
    package: &Package,
    chapters: &[Chapter],
    limits: &Limits,
    total_pages: usize,
) -> Vec<OutlineEntry> {
    let (entries, base) = navigation(book, package, limits);
    entries
        .iter()
        .map(|entry| convert(entry, base.as_deref(), chapters, limits, total_pages))
        .collect()
}

/// The table of contents as the book wrote it, and **the document it was
/// written in**.
///
/// The base comes back beside the entries rather than being folded into each
/// `href`, because it is one fact about the whole tree and folding it in would
/// mean rewriting every entry's reference into a spelling the book never used.
/// It matters: a navigation document is not always beside the content it names
/// -- pandoc puts `nav.xhtml` in `EPUB/` and the chapters in `EPUB/text/` -- so
/// a build that resolved a navigation `href` against the *chapter* would find
/// nothing, and one that resolved it against the container root would find
/// nothing for pandoc at all.
#[cfg(feature = "epub")]
fn navigation(
    book: &mut ocf::Ocf<'_>,
    package: &Package,
    limits: &Limits,
) -> (Vec<nav::NavEntry>, Option<String>) {
    if let Some(path) = package.nav().and_then(|item| item.path.clone()) {
        if let Some(index) = book.index_of(&path) {
            if let Ok(bytes) = book.read(index).map(<[u8]>::to_vec) {
                if let Ok(dom) = xhtml::read(&bytes, &limits.xml) {
                    let entries = nav::of_navigation_document(&dom, limits);
                    if !entries.is_empty() {
                        return (entries, Some(path));
                    }
                }
            }
        }
    }
    let ncx = package
        .toc()
        .and_then(|toc| package.item_by_id(toc))
        .and_then(|item| item.path.clone());
    let Some(path) = ncx else {
        return (Vec::new(), None);
    };
    let Some(index) = book.index_of(&path) else {
        return (Vec::new(), None);
    };
    let Ok(bytes) = book.read(index).map(<[u8]>::to_vec) else {
        return (Vec::new(), None);
    };
    (nav::of_ncx(&bytes, limits), Some(path))
}

/// One navigation entry, with its target resolved.
#[cfg(feature = "epub")]
fn convert(
    entry: &nav::NavEntry,
    base: Option<&str>,
    chapters: &[Chapter],
    limits: &Limits,
    total_pages: usize,
) -> OutlineEntry {
    let target = entry
        .href
        .as_ref()
        .and_then(|href| resolve_target(chapters, base, href, limits, total_pages));
    OutlineEntry {
        title: entry.title.clone(),
        target,
        // 12.3.3 spells "shown expanded" as the sign of `/Count`, and a table
        // of contents a reader has to expand to see is a table of contents a
        // reader will not see.
        open: true,
        children: entry
            .children
            .iter()
            .map(|child| convert(child, base, chapters, limits, total_pages))
            .collect(),
        ..OutlineEntry::default()
    }
}

/// What one itemref becomes.
#[derive(Clone)]
#[cfg(feature = "epub")]
pub(crate) struct Planned {
    /// The name its page reports: the container path of the content document, or the
    /// `idref` or the `href` that names none.
    name: String,
    /// The container path that it is read from.
    path: Option<String>,
    /// Why its page is a placeholder rather than a chapter.
    defect: Option<SpineDefect>,
    /// Whether the content document is an SVG's.
    is_svg: bool,
}

#[cfg(feature = "epub")]
impl Planned {
    fn is_encrypted(&self) -> bool {
        self.defect == Some(SpineDefect::Encrypted)
    }
}

/// What one itemref becomes.
///
/// **A spine item that does not resolve still produces a page and keeps its
/// position**, which is why the defect is a value rather than an absence.
/// Dropping it would not renumber a page, it would remove a chapter — and a
/// book that jumps from chapter 4 to chapter 6 reads as a bad conversion rather
/// than as a bug.
#[cfg(feature = "epub")]
fn plan_page(book: &ocf::Ocf<'_>, package: &Package, idref: &str) -> Planned {
    let placeholder = |name: &str, defect| Planned {
        name: name.to_owned(),
        path: None,
        defect: Some(defect),
        is_svg: false,
    };
    let Some(item) = package.item_by_id(idref) else {
        return placeholder(idref, SpineDefect::IdrefUnresolved);
    };
    // §3.5.1 before §4.2.5: which resource a spine item stands for is decided by
    // the fallback chain, and a content document of it is the file that would be
    // read. Charging the href of an item the reading system was never going to
    // open would report the wrong name.
    let (chain, ended) = package.chain(item);
    let mut missing = None;
    for target in package::content_documents(chain) {
        match located(book, target) {
            // An SVG content document (§6.2) takes the other reader. It is a fact
            // about the item rather than a defect: laying its markup out as though
            // it were XHTML would set the `<title>` and the `<desc>` as body text,
            // which is what made it a refusal until Tier 4's SVG lane.
            Ok(path) => {
                return Planned {
                    name: path.to_owned(),
                    path: Some(path.to_owned()),
                    defect: None,
                    is_svg: matches!(target.core, Some(package::CoreMediaType::Svg)),
                }
            }
            // The next of the chain stands for one that cannot be read out of the
            // container.
            Err(why) => _ = missing.get_or_insert(why),
        }
    }
    let (name, defect) = missing.unwrap_or((&item.href, SpineDefect::Fallback(ended)));
    placeholder(name, defect)
}

/// The path of the file that an item is, or what names it and why there is none.
#[cfg(feature = "epub")]
fn located<'p>(
    book: &ocf::Ocf<'_>,
    item: &'p package::Item,
) -> Result<&'p str, (&'p str, SpineDefect)> {
    let path = item.path.as_deref();
    let path = path.ok_or((item.href.as_str(), SpineDefect::HrefUnusable))?;
    match book.index_of(path) {
        Some(index) if book.is_encrypted(index) => Err((path, SpineDefect::Encrypted)),
        Some(_) => Ok(path),
        None => Err((path, SpineDefect::ResourceMissing)),
    }
}

/// A book as its content documents ask for what they name: what its container
/// holds, and what the manifest says of it.
#[cfg(feature = "epub")]
struct Publication<'b, 'a> {
    book: &'b mut ocf::Ocf<'a>,
    package: &'b Package,
    /// The first manifest item of each path, or of each address that is out of the
    /// container. Made where it is first asked for, which few books come to.
    items: OnceCell<HashMap<&'b str, &'b package::Item>>,
}

#[cfg(feature = "epub")]
impl<'b, 'a> Publication<'b, 'a> {
    fn new(book: &'b mut ocf::Ocf<'a>, package: &'b Package) -> Publication<'b, 'a> {
        Publication {
            book,
            package,
            items: OnceCell::new(),
        }
    }

    /// The manifest item that `reference`, written in the document at `referring`,
    /// names.
    fn item(&self, referring: &str, reference: &str, limits: &Limits) -> Option<&'b package::Item> {
        let items = self.items.get_or_init(|| {
            let mut items = HashMap::with_capacity(self.package.items().len());
            for item in self.package.items() {
                let name = item.path.as_ref().unwrap_or(&item.href);
                items.entry(name.as_str()).or_insert(item);
            }
            items
        });
        match resolve_reference(referring, reference, limits) {
            Ok(path) => items.get(path.as_str()).copied(),
            Err(_) => items.get(reference).copied(),
        }
    }
}

#[cfg(feature = "epub")]
impl read::Resources for Publication<'_, '_> {
    fn fetch(
        &mut self,
        referring: &str,
        reference: &str,
        limits: &Limits,
    ) -> Result<(String, Vec<u8>), read::Unavailable> {
        self.book.fetch(referring, reference, limits)
    }

    fn media_type(&self, referring: &str, reference: &str, limits: &Limits) -> Option<&str> {
        let item = self.item(referring, reference, limits)?;
        Some(&item.media_type)
    }

    fn fallback(
        &self,
        referring: &str,
        reference: &str,
        nth: usize,
        limits: &Limits,
    ) -> Option<String> {
        let item = self.item(referring, reference, limits)?;
        let (chain, _) = self.package.chain(item);
        let mut pictures = chain
            .into_iter()
            .skip(1)
            .filter(|item| read::is_picture(&item.media_type))
            .filter_map(|item| item.path.as_ref());
        pictures.nth(nth).cloned()
    }

    fn read_fallback(&mut self, path: &str) -> Result<Vec<u8>, read::Unavailable> {
        let index = self.book.index_of(path);
        let read = self.book.read(index.ok_or(read::Unavailable::Missing)?);
        read.map(<[u8]>::to_vec)
            .map_err(|_| read::Unavailable::Unreadable)
    }
}

#[cfg(test)]
mod tests;
