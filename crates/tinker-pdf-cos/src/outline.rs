//! The document outline (12.3.3), metadata (14.3.3) and page labels (12.4.2).

use crate::dest::{Destination, Resolver};
use crate::doc::CosDocument;
use crate::edit::PageLabelRange;
use crate::embedded;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{Looked, Resolve};
use crate::text_string::{decode_text_string, parse_date, Date};
use crate::trees;
use crate::warn::WarningKind;
use crate::work::Work;
use std::collections::HashSet;
use std::sync::Arc;

/// The bit of an entry's `/F` for a title in italics, and the one for a title in
/// bold (12.3.3, Table 154).
const ITALIC: i64 = 1;
const BOLD: i64 = 1 << 1;

/// How the title of an outline entry is shown (12.3.3, Table 153).
///
/// The default is an entry that says nothing of it: upright, and in black.
///
/// A bookmark that stands out from the others, in bold and in red:
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder};
/// use tinker_pdf_cos::{outline, OutlineEntry, OutlineStyle};
///
/// let style =
///     OutlineStyle { color: Some([0.8, 0.0, 0.0]), bold: true, ..OutlineStyle::default() };
/// let of_paint = OutlineStyle { color: Some([204.0, 0.0, 0.0]), ..style };
/// assert!(style.is_writable() && !of_paint.is_writable());
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// let entry = |style| OutlineEntry { title: "Overdue".into(), style, ..OutlineEntry::default() };
/// assert!(!builder.set_outline(vec![entry(of_paint)]));
/// assert!(builder.set_outline(vec![entry(style)]));
/// let doc = CosDocument::open(builder.finish())?;
/// assert_eq!(outline(&doc)[0].style, style);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OutlineStyle {
    /// `/C`: the colour, in DeviceRGB, each component from 0 to 1. `None` for an
    /// entry that states none, which is shown as one that states black.
    pub color: Option<[f64; 3]>,
    /// In italics, the first bit of `/F`.
    pub italic: bool,
    /// In bold, the second bit of `/F`.
    pub bold: bool,
}

impl OutlineStyle {
    /// Whether it can be written: every component of a colour from 0 to 1.
    #[must_use]
    pub fn is_writable(&self) -> bool {
        let mut color = self.color.iter().flatten();
        color.all(|component| (0.0..=1.0).contains(component))
    }

    /// What `entry`, the dictionary of an outline entry, says of its title.
    ///
    /// A component of the colour that is less than 0 or more than 1 is read as
    /// the nearer of the two, as a colour operator's is; a `/C` that is not
    /// three numbers is no colour.
    fn read(doc: &CosDocument, entry: &Dict) -> OutlineStyle {
        let stated = doc.resolve_key(entry, doc.intern(b"C"));
        let color = stated.as_array().and_then(|components| {
            let [red, green, blue] = components else {
                return None;
            };
            let component = |value: &Object| {
                let value = doc.resolve(value).as_number()?;
                Some(value.clamp(0.0, 1.0))
            };
            Some([component(red)?, component(green)?, component(blue)?])
        });
        let flags = doc.resolve_key(entry, doc.intern(b"F"));
        let flags = flags.as_int().unwrap_or(0);
        OutlineStyle {
            color,
            italic: flags & ITALIC != 0,
            bold: flags & BOLD != 0,
        }
    }

    /// Has `entry` say it, where there is anything to say.
    pub(crate) fn write(&self, names: &NameTable, entry: &mut Dict) {
        if let Some(color) = self.color {
            let color = color.map(Object::Real).to_vec();
            entry.insert(names.intern(b"C"), Object::Array(color));
        }
        let italic = if self.italic { ITALIC } else { 0 };
        let bold = if self.bold { BOLD } else { 0 };
        if italic | bold != 0 {
            entry.insert(names.intern(b"F"), Object::Int(italic | bold));
        }
    }
}

/// One entry in the outline tree.
///
/// A table of contents of a document's bookmarks, each as far in as it lies deep:
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, DestKind, DocumentBuilder, OutlineEntry, Target};
/// use tinker_pdf_cos::{outline, Destination, OutlineItem};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let entry = |title: &str, index, children| OutlineEntry {
/// #     title: title.into(),
/// #     target: Some(Target::Page { index, view: DestKind::Fit }),
/// #     children,
/// #     ..OutlineEntry::default()
/// # };
/// # let nested = vec![entry("Scope", 1, Vec::new())];
/// # builder.set_outline(vec![entry("Terms", 0, nested)]);
/// # let doc = CosDocument::open(builder.finish())?;
/// let items = outline(&doc);
/// let mut lines = Vec::new();
/// for (depth, item) in OutlineItem::flatten(&items) {
///     let page = match &item.destination {
///         Some(Destination::Explicit { page_index: Some(page), .. }) => (page + 1).to_string(),
///         _ => String::new(),
///     };
///     lines.push(format!("{}{} {page}", "  ".repeat(depth as usize), item.title));
/// }
/// assert_eq!(lines, ["Terms 1", "  Scope 2"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineItem {
    /// The entry's visible text, already decoded.
    pub title: String,
    /// Where it goes, if anywhere. An entry that is only a heading has none.
    pub destination: Option<Destination>,
    /// How its title is shown.
    pub style: OutlineStyle,
    /// Whether the entry was saved expanded (`/Count` positive).
    pub open: bool,
    /// Nested entries.
    pub children: Vec<OutlineItem>,
}

impl OutlineItem {
    /// Flattens the tree to `(depth, item)` pairs in reading order.
    #[must_use]
    pub fn flatten(items: &[OutlineItem]) -> Vec<(u32, &OutlineItem)> {
        let mut out = Vec::new();
        fn go<'a>(items: &'a [OutlineItem], depth: u32, out: &mut Vec<(u32, &'a OutlineItem)>) {
            for item in items {
                out.push((depth, item));
                go(&item.children, depth + 1, out);
            }
        }
        go(items, 0, &mut out);
        out
    }
}

/// Reads the outline tree. A document without one has an empty outline, which
/// is not an error.
#[must_use]
pub fn outline(doc: &CosDocument) -> Vec<OutlineItem> {
    outline_with_references(doc).0
}

/// The outline tree, and the dictionary of each of its entries (Table 153), in
/// the order [`OutlineItem::flatten`] has them: where an entry says what an
/// [`OutlineItem`] does not, such as the action it is that goes nowhere in the
/// document.
#[must_use]
pub fn outline_with_references(doc: &CosDocument) -> (Vec<OutlineItem>, Vec<ObjRef>) {
    let (items, references, _) = outline_and_cut(doc);
    (items, references)
}

/// [`outline_with_references`], and whether that is not all of the outline: it has more
/// entries, longer titles or deeper ones than are read of one
/// ([`WarningKind::OutlineTruncated`]), or goes to more names than there is room for.
///
/// Plumbing, for a report that has to say so of itself.
#[doc(hidden)]
#[must_use]
pub fn outline_and_cut(doc: &CosDocument) -> (Vec<OutlineItem>, Vec<ObjRef>, bool) {
    outline_within(doc, doc.limits().model.max_outline_bytes)
}

/// [`outline_and_cut`], whose titles come to no more than `room` bytes.
fn outline_within(doc: &CosDocument, room: usize) -> (Vec<OutlineItem>, Vec<ObjRef>, bool) {
    let Some(catalog) = doc.catalog() else {
        return (Vec::new(), Vec::new(), false);
    };
    // It is to be an object of its own (Table 28), and one written in the
    // catalog names its first item all the same.
    let root = doc.resolve_key(&catalog, doc.intern(b"Outlines"));
    let first = doc.intern(b"First");
    let Some(first) = root.as_dict().and_then(|root| root.get_ref(first)) else {
        return (Vec::new(), Vec::new(), false);
    };
    let mut reading = Reading {
        doc,
        resolver: Resolver::new(doc),
        visited: HashSet::new(),
        entries: Vec::new(),
        room: Some(room),
        is_cut: false,
    };
    let items = reading.siblings(first, 0);
    let is_cut = reading.is_cut || reading.resolver.is_cut();
    (items, reading.entries, is_cut)
}

/// A walk of an outline, and what it has read.
struct Reading<'d> {
    doc: &'d CosDocument,
    resolver: Resolver<'d>,
    /// The entries it came to.
    visited: HashSet<u32>,
    /// The dictionary of each entry, before those under it.
    entries: Vec<ObjRef>,
    /// For how many bytes of titles there is room still, or `None` once there was none
    /// for a title: the outline ends before it.
    room: Option<usize>,
    /// Whether it left something of the outline out.
    is_cut: bool,
}

impl Reading<'_> {
    /// Leaves the rest of a chain out, and says so.
    fn cut(&mut self) {
        self.is_cut = true;
        self.doc.warn(WarningKind::OutlineTruncated);
    }

    /// Walks one chain of `/Next` siblings, recursing into each one's `/First`.
    fn siblings(&mut self, start: ObjRef, depth: u32) -> Vec<OutlineItem> {
        let doc = self.doc;
        let mut out = Vec::new();
        if depth > doc.limits().objects.max_nest_depth {
            self.cut();
            return out;
        }

        let title_key = doc.intern(b"Title");
        let first = doc.intern(b"First");
        let next = doc.intern(b"Next");
        let count = Name::COUNT;

        let mut current = Some(start);
        while let Some(node) = current {
            if out.len() >= doc.limits().model.max_tree_entries {
                self.cut();
                break;
            }
            // A /Next chain that loops back is a real corruption, not a rarity.
            if !self.visited.insert(node.num) {
                doc.warn(WarningKind::OutlineCycle);
                break;
            }

            let Ok(object) = doc.get(node) else { break };
            let Some(dict) = object.as_dict() else { break };

            let title = Looked::key(doc, dict, title_key)
                .as_string()
                .map(|s| decode_text_string(&s.bytes))
                .unwrap_or_default();
            self.room = self.room.and_then(|room| room.checked_sub(title.len()));
            if self.room.is_none() {
                self.cut();
                break;
            }

            self.entries.push(node);
            let children = match dict.get_ref(first) {
                Some(child) => self.siblings(child, depth + 1),
                None => Vec::new(),
            };

            out.push(OutlineItem {
                title,
                destination: self.resolver.entry_target(dict),
                style: OutlineStyle::read(doc, dict),
                // 12.3.3: a positive /Count means the entry was open when saved.
                open: doc.resolve_key(dict, count).as_int().is_some_and(|c| c > 0),
                children,
            });

            current = dict.get_ref(next).filter(|_| self.room.is_some());
        }

        out
    }
}

/// The `/Info` dictionary (14.3.3), decoded.
///
/// Every field is absent rather than empty when the document does not define
/// it — a blank title and no title are different facts, and only one of them
/// should reach a user interface.
///
/// So `None` means the key is missing, or `/Info` is; `Some("")` means the
/// producer wrote an empty string and meant to. A viewer showing "(untitled)"
/// for the first and an empty field for the second needs both answers, and
/// nothing downstream can recover one from the other.
///
/// A title, an author that was left blank and a subject that nobody asked for, and the day
/// between the two dates:
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder};
/// use tinker_pdf_cos::{metadata, Metadata};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.set_info(b"Title", "Harbour rules");
/// # builder.set_info(b"Author", "");
/// # builder.set_info(b"CreationDate", "D:20260301090000Z");
/// # builder.set_info(b"ModDate", "D:20260302090000Z");
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let doc = CosDocument::open(builder.finish())?;
/// let info: Metadata = metadata(&doc);
/// assert_eq!(info.title.as_deref(), Some("Harbour rules"));
/// assert_eq!((info.author.as_deref(), info.subject.as_deref()), (Some(""), None));
///
/// let (created, modified) = info.created().zip(info.modified()).ok_or("no dates")?;
/// assert_eq!((created.day, modified.day), (1, 2));
/// assert_eq!(modified.unix_seconds() - created.unix_seconds(), 24 * 60 * 60);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    /// `/Title`.
    pub title: Option<String>,
    /// `/Author`.
    pub author: Option<String>,
    /// `/Subject`.
    pub subject: Option<String>,
    /// `/Keywords`.
    pub keywords: Option<String>,
    /// `/Creator`: the application that authored the original document.
    pub creator: Option<String>,
    /// `/Producer`: the application that wrote the PDF.
    pub producer: Option<String>,
    /// `/CreationDate`, as written.
    pub creation_date: Option<String>,
    /// `/ModDate`, as written.
    pub modification_date: Option<String>,
    /// `/Trapped`. `None` when the key is absent, which is not the same
    /// answer as [`Trapped::Unknown`] — see that type.
    pub trapped: Option<Trapped>,
}

/// Whether the document has been trapped (7.7.2, Table 349).
///
/// Trapping is the prepress compensation for press misregistration, and a
/// print workflow needs to know whether it has already been applied before it
/// decides to apply it again.
///
/// The three variants are the three names the table defines, and the type is
/// deliberately not an `Option<bool>`: `/Unknown` is a real answer — the
/// document saying it does not know — as well as the default the table gives
/// for a document that says nothing. `Option<Trapped>` therefore carries two
/// different facts. `None` is "the key is absent"; `Some(Unknown)` is "the
/// document was asked and answered `/Unknown`", which is also what an
/// unrecognised name reads as, because the file did say something and what it
/// said was not one of the three.
///
/// Whether a printer is still to lay the inks of a document over one another:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::{metadata, Trapped};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let is_ready = |doc: &CosDocument| metadata(doc).trapped == Some(Trapped::True);
/// assert_eq!(metadata(editor.document()).trapped, None);
/// let _ = editor.set_trapped(Trapped::True);
/// let doc = editor.view()?;
/// assert!(is_ready(&doc));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trapped {
    /// `/True`: the document has been trapped.
    True,
    /// `/False`: it has not.
    False,
    /// `/Unknown`: partly trapped, or the producer would not say. Table 349's
    /// default, and what a name outside the three reads as.
    Unknown,
}

impl Trapped {
    /// The name `/Trapped` has for it.
    pub(crate) fn name(self) -> &'static [u8] {
        match self {
            Trapped::True => b"True",
            Trapped::False => b"False",
            Trapped::Unknown => b"Unknown",
        }
    }
}

impl Metadata {
    /// `/CreationDate` parsed, when it parses.
    #[must_use]
    pub fn created(&self) -> Option<Date> {
        self.creation_date.as_deref().and_then(parse_date)
    }

    /// `/ModDate` parsed, when it parses.
    #[must_use]
    pub fn modified(&self) -> Option<Date> {
        self.modification_date.as_deref().and_then(parse_date)
    }
}

/// Reads `/Info`.
///
/// 7.5.5 puts the information dictionary in the trailer, and that is looked at
/// first. Some producers write it into the catalog instead, so a document
/// that has metadata but no trailer entry still reports it rather than
/// appearing blank.
#[must_use]
pub fn metadata(doc: &CosDocument) -> Metadata {
    let info = information_dictionary(doc);
    let info = info.as_ref().and_then(|info| info.as_dict());
    info.map_or_else(Metadata::default, |info| information(doc, info))
}

/// The dictionary that [`metadata`] reads, for whoever wants what a producer put into it
/// beside the entries of the standard: `None` where the document has none.
#[doc(hidden)]
#[must_use]
pub fn information_dictionary(doc: &CosDocument) -> Option<Arc<Object>> {
    let from_trailer = doc
        .trailer()
        .get_ref(Name::INFO)
        .and_then(|r| doc.get(r).ok());

    let catalog = doc.catalog();
    let from_catalog = catalog.as_ref().and_then(|c| {
        let value = doc.resolve_key(c, Name::INFO);
        value.as_dict().is_some().then_some(value)
    });

    let object = from_trailer.or(from_catalog)?;
    object.as_dict().is_some().then_some(object)
}

/// What the information dictionary `dict` says (14.3.3): the document's, or an
/// article's (12.4.3).
pub(crate) fn information(doc: &CosDocument, dict: &Dict) -> Metadata {
    let field = |key: &[u8]| -> Option<String> {
        let name = doc.intern(key);
        let value = doc.resolve_key(dict, name);
        // Absent is not empty. A key the document does not define is `None`; a
        // key holding `()` is `Some("")`, and whitespace is kept as written
        // because a producer that indented its title meant to. Deciding here
        // that a blank field is no field puts the difference beyond every
        // caller's reach, and only the caller knows what to show for either.
        value.as_string().map(|s| decode_text_string(&s.bytes))
    };

    // /Trapped is a name, not a text string, so it cannot go through the
    // closure above and needs its own reader. Table 349 defines /True, /False
    // and /Unknown; anything else is /Unknown, which is also the default.
    // A value that is not a name at all — a string, a number, a null — is
    // absent, the same answer the closure gives for a /Title that is not a
    // string: a key of the wrong type states nothing.
    let trapped_value = doc.resolve_key(dict, doc.intern(b"Trapped"));
    let trapped = match &*trapped_value {
        Object::Name(name) => Some(match doc.name_bytes(*name).as_deref() {
            Some(b"True") => Trapped::True,
            Some(b"False") => Trapped::False,
            _ => Trapped::Unknown,
        }),
        _ => None,
    };

    Metadata {
        title: field(b"Title"),
        author: field(b"Author"),
        subject: field(b"Subject"),
        keywords: field(b"Keywords"),
        creator: field(b"Creator"),
        producer: field(b"Producer"),
        creation_date: field(b"CreationDate"),
        modification_date: field(b"ModDate"),
        trapped,
    }
}

/// The version reported by a document that states none this crate can read.
///
/// 1.7 rather than anything lower, because guessing low is the guess that
/// misleads: a caller told "1.0" concludes the file cannot hold what it
/// plainly holds, while a caller told the baseline reads it as it finds it.
const BASELINE_VERSION: &str = "1.7";

/// The document's version, as "PDF 1.7".
///
/// 7.5.2 puts the version in the header. 7.7.2 lets the catalog's `/Version`
/// **raise** it, and only raise it: that entry exists so an incremental update
/// can declare a later version without rewriting header bytes an existing
/// signature covers. So the later of the two is the document's version, and a
/// stale or mistaken `/Version /1.4` cannot demote a file whose header says
/// 1.7 — reporting 1.4 for it would misdescribe the file.
///
/// The two are compared as the `M.N` number pair 7.5.2 spells, never as text:
/// `1.10` is later than `1.9` and sorts before it. A version that does not
/// parse is treated as **absent** rather than as zero on either side, so a
/// catalog holding `/Version /banana` cannot suppress a header that reads
/// perfectly.
///
/// When neither side states a readable version — a repaired file whose header
/// was lost with the bytes in front of it — this reports [`BASELINE_VERSION`]
/// and emits [`WarningKind::HeaderMissing`], because a guess that leaves no
/// trace is indistinguishable from knowledge (ruling 10).
///
/// Reporting a version is not enforcing one. Nothing in this engine refuses a
/// feature for being newer than the version a file claims; leniency requires
/// reading what is there.
#[must_use]
pub fn version_string(doc: &CosDocument) -> String {
    let header = doc.header_version();
    let catalog = catalog_version(doc);
    let header_number = header.as_deref().and_then(version_number);
    let catalog_number = catalog.as_deref().and_then(version_number);

    let stated = match (header_number, catalog_number) {
        // The only case where the catalog wins: it names a later version.
        (Some(h), Some(c)) if c > h => catalog,
        // A readable header stands otherwise, whether the catalog is older,
        // equal, malformed or absent.
        (Some(_), _) => header,
        (None, Some(_)) => catalog,
        (None, None) => None,
    };

    match stated {
        Some(version) => format!("PDF {version}"),
        None => {
            doc.warn(WarningKind::HeaderMissing);
            format!("PDF {BASELINE_VERSION}")
        }
    }
}

/// The version a text string written into the document `view` reads is encoded
/// for (7.9.2.2).
///
/// The same reading [`version_string`] makes — the header's version, or the
/// catalog's when that is later — as numbers, and 1.7 when neither side
/// states one. The fallback is the conservative direction: it withholds 2.0's
/// UTF-8 form, and the UTF-16 form it leaves is readable by every version.
/// No warning is emitted, because nothing was guessed that a caller will see.
///
/// Plumbing, hidden: the facade's merge holds the versions of two documents
/// against each other.
#[doc(hidden)]
#[must_use]
pub fn text_version<R: Resolve + ?Sized>(view: &R) -> (u8, u8) {
    stated_version(view).unwrap_or((1, 7))
}

/// The version of PDF that the document `view` reads says it is of: its header's (7.5.2), or
/// its catalog's `/Version` (7.7.2) where that is later. `None` where neither says one that can
/// be read.
pub(crate) fn stated_version<R: Resolve + ?Sized>(view: &R) -> Option<(u8, u8)> {
    let header = view.document().header_version();
    let header = header.as_deref().and_then(version_number);
    let catalog = catalog_version(view);
    let catalog = catalog.as_deref().and_then(version_number);
    // The later of the two, for one that is not there is earlier than any.
    let (major, minor) = header.max(catalog)?;
    let narrow = |part: u32| u8::try_from(part).unwrap_or(u8::MAX);
    Some((narrow(major), narrow(minor)))
}

/// The catalog's `/Version` (7.7.2), as the name was written.
fn catalog_version<R: Resolve + ?Sized>(doc: &R) -> Option<String> {
    let catalog = doc.catalog()?;
    let version = doc.resolve_key(&catalog, doc.intern(b"Version"));
    String::from_utf8(doc.name_bytes(version.as_name()?)?.to_vec()).ok()
}

/// A version as the `M.N` pair 7.5.2 defines it, for comparison.
///
/// `None` for anything that is not that pair — and `None` rather than `(0, 0)`
/// deliberately, so an unreadable version loses no comparison it should never
/// have entered.
pub(crate) fn version_number(text: &str) -> Option<(u32, u32)> {
    let (major, minor) = text.split_once('.')?;
    Some((decimal(major)?, decimal(minor)?))
}

/// A run of ASCII digits as a number.
///
/// Stricter than [`str::parse`] alone, which accepts a leading `+`. A run too
/// long for `u32` is unreadable rather than enormous: saturating it would
/// invent a version no file states, and win a comparison with it.
fn decimal(field: &str) -> Option<u32> {
    if field.is_empty() || !field.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    field.parse().ok()
}

/// How a run of pages is numbered (12.4.2, Table 159).
///
/// A preface numbered in small roman figures, and the rest from one on:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::{page_labels, LabelStyle, PageLabelRange};
///
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..4 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let range = |first_page, style| PageLabelRange { first_page, style, prefix: None, start: 1 };
/// let preface = range(0, LabelStyle::RomanLower);
/// editor.set_page_labels(&[preface, range(2, LabelStyle::Decimal)])?;
/// let doc = editor.view()?;
/// assert_eq!(page_labels(&doc, 4), ["i", "ii", "1", "2"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelStyle {
    /// `/D`: 1, 2, 3.
    Decimal,
    /// `/R`: I, II, III.
    RomanUpper,
    /// `/r`: i, ii, iii.
    RomanLower,
    /// `/A`: A, B, ... Z, AA, BB.
    LettersUpper,
    /// `/a`: a, b, ... z, aa, bb.
    LettersLower,
    /// No style: the prefix alone, repeated.
    None,
}

/// Pages labelled one way (12.4.2), from the first of them to the next run's
/// first.
///
/// **Plumbing, not the surface**: a merge puts the runs of one document among
/// another's, in another crate (`docs/design/merge.md`).
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct LabelRun {
    /// The first of them, by index.
    pub first: u32,
    /// Their page label dictionary, as the tree has it, and null where they have
    /// no label.
    pub label: Object,
    /// How many pages the dictionary numbered before the first of these, which
    /// they go on from.
    pub past: i64,
}

impl LabelRun {
    /// The number the first of them has, `label` being their dictionary.
    #[must_use]
    pub fn start<R: Resolve + ?Sized>(&self, view: &R, label: &Dict) -> i64 {
        let start = view.resolve_key(label, view.intern(b"St")).as_int();
        start.unwrap_or(1).max(1).saturating_add(self.past)
    }
}

/// How the `pages` pages of a document are labelled: every page is in one run,
/// and the runs are in the order of the pages. Empty where the document defines
/// no labels.
#[doc(hidden)]
#[must_use]
pub fn label_runs<R: Resolve + ?Sized>(view: &R, pages: u32) -> Vec<LabelRun> {
    label_runs_and_cut(view, pages).0
}

/// [`label_runs`], and whether the tree has more labels than are read of one.
fn label_runs_and_cut<R: Resolve + ?Sized>(view: &R, pages: u32) -> (Vec<LabelRun>, bool) {
    let catalog = view.catalog().unwrap_or_default();
    let Some(tree) = catalog.get(view.intern(b"PageLabels")) else {
        return (Vec::new(), false);
    };
    let mut runs: Vec<LabelRun> = Vec::new();
    let (labels, is_cut) = trees::number_tree_and_cut(view, tree);
    for (key, label) in labels {
        if runs.is_empty() {
            // The pages before the first range have no label at all.
            runs.push(LabelRun {
                first: 0,
                label: Object::Null,
                past: 0,
            });
        }
        // The keys ascend, so nothing after one past the last page labels any.
        let first = u32::try_from(key.max(0)).unwrap_or(u32::MAX);
        if first >= pages {
            break;
        }
        let past = i64::from(first).saturating_sub(key);
        let run = LabelRun { first, label, past };
        match runs.last_mut().filter(|last| last.first == first) {
            Some(last) => *last = run,
            None => runs.push(run),
        }
    }
    (runs, is_cut)
}

/// The ranges a document of `pages` pages labels them by, in the order of the
/// pages, as [`crate::DocumentEditor::set_page_labels`] takes them.
///
/// Empty where the document defines no labels, and otherwise every page is in one:
/// pages before the first range the document has, which have no label, are in one of
/// no style and no prefix.
#[must_use]
pub fn page_label_ranges<R: Resolve + ?Sized>(view: &R, pages: u32) -> Vec<PageLabelRange> {
    let runs = label_runs(view, pages).into_iter();
    runs.map(|run| {
        let label = view.resolve(&run.label);
        let empty = Dict::new();
        let label = label.as_dict().unwrap_or(&empty);
        let start = run.start(view, label);
        PageLabelRange {
            first_page: run.first,
            style: label_style(view, label),
            prefix: label_prefix(view, label),
            start: u32::try_from(start).unwrap_or(u32::MAX),
        }
    })
    .collect()
}

/// `/S` of a page label dictionary (Table 159).
fn label_style<R: Resolve + ?Sized>(view: &R, label: &Dict) -> LabelStyle {
    let style = view.resolve_key(label, view.intern(b"S")).as_name();
    match style.and_then(|name| view.name_bytes(name)).as_deref() {
        Some(b"D") => LabelStyle::Decimal,
        Some(b"R") => LabelStyle::RomanUpper,
        Some(b"r") => LabelStyle::RomanLower,
        Some(b"A") => LabelStyle::LettersUpper,
        Some(b"a") => LabelStyle::LettersLower,
        _ => LabelStyle::None,
    }
}

/// `/P` of a page label dictionary (Table 159).
fn label_prefix<R: Resolve + ?Sized>(view: &R, label: &Dict) -> Option<String> {
    let prefix = view.resolve_key(label, view.intern(b"P"));
    prefix
        .as_string()
        .map(|text| decode_text_string(&text.bytes))
}

/// Page labels for every page, in order.
///
/// Empty when the document defines none, which is the common case. A page past
/// the [`crate::limits::MAX_LABEL_BYTES`] of the labels before it has an empty one.
#[must_use]
pub fn page_labels(doc: &CosDocument, page_count: u32) -> Vec<String> {
    page_labels_and_cut(doc, page_count).0
}

/// [`page_labels`], and whether some of them are empty, or another's, for want of room.
///
/// Plumbing, for a report that has to say so of itself.
#[doc(hidden)]
#[must_use]
pub fn page_labels_and_cut(doc: &CosDocument, page_count: u32) -> (Vec<String>, bool) {
    let (runs, is_cut) = label_runs_and_cut(doc, page_count);
    if runs.is_empty() {
        return (Vec::new(), is_cut);
    }

    let mut out = Vec::with_capacity(page_count as usize);
    let mut room = doc.limits().model.max_label_bytes;
    let ends = runs.iter().skip(1).map(|run| run.first).chain([page_count]);
    for (run, end) in runs.iter().zip(ends) {
        let resolved = doc.resolve(&run.label);
        let Some(dict) = resolved.as_dict() else {
            out.extend((run.first..end).map(|_| String::new()));
            continue;
        };

        let style = label_style(doc, dict);
        let prefix = label_prefix(doc, dict).unwrap_or_default();
        let start = run.start(doc, dict);
        for index in run.first..end {
            // A range has one prefix and any number of pages, which each
            // have a copy of it.
            let number = start.saturating_add(i64::from(index - run.first));
            let number = format_number(style, number);
            let left = room.checked_sub(prefix.len() + number.len());
            let Some(left) = left else {
                doc.warn(WarningKind::PageLabelsTruncated);
                out.resize(page_count as usize, String::new());
                return (out, true);
            };
            room = left;
            out.push(format!("{prefix}{number}"));
        }
    }

    (out, is_cut)
}

/// `n` as 12.4.2 writes it in `style`.
#[must_use]
pub fn format_number(style: LabelStyle, n: i64) -> String {
    match style {
        LabelStyle::None => String::new(),
        LabelStyle::Decimal => n.to_string(),
        LabelStyle::RomanUpper => roman(n),
        LabelStyle::RomanLower => roman(n).to_lowercase(),
        LabelStyle::LettersUpper => letters(n).to_uppercase(),
        LabelStyle::LettersLower => letters(n),
    }
}

/// Roman numerals, additive-subtractive, for the range labels actually use.
fn roman(n: i64) -> String {
    if n <= 0 {
        return String::new();
    }
    const TABLE: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    // Beyond a few thousand the notation stops being useful; cap rather than
    // emit a page of M's for a hostile /St.
    let mut remaining = n.min(100_000);
    let mut out = String::new();
    for (value, glyph) in TABLE {
        while remaining >= value {
            out.push_str(glyph);
            remaining -= value;
        }
    }
    out
}

/// 12.4.2 Table 159: A to Z, then AA to ZZ, then AAA — the letter repeats
/// rather than carrying like a base-26 digit.
fn letters(n: i64) -> String {
    if n <= 0 {
        return String::new();
    }
    let zero_based = (n - 1) as u64;
    let letter = char::from(b'a' + (zero_based % 26) as u8);
    let repeats = (zero_based / 26 + 1).min(64) as usize;
    core::iter::repeat_n(letter, repeats).collect()
}

/// One file attached to the document (7.11.4).
///
/// What a document carries, without any of it being read:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile};
/// use tinker_pdf_cos::{attachments, Attachment};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.attach_file(&EmbeddedFile {
/// #     name: "sums".into(),
/// #     filename: "sums.csv".into(),
/// #     description: Some("The figures of table 2".into()),
/// #     mime_type: Some("text/csv".into()),
/// #     created: None,
/// #     modified: None,
/// #     data: b"a,b\n1,2\n".to_vec(),
/// # })?;
/// # let doc = editor.view()?;
/// let files: Vec<Attachment> = attachments(&doc);
/// let list: Vec<String> = files
///     .iter()
///     .map(|file| format!("{}, {} bytes", file.filename, file.size.unwrap_or_default()))
///     .collect();
/// assert_eq!(list, ["sums.csv, 8 bytes"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    /// The name it was filed under in `/Names /EmbeddedFiles`.
    pub name: String,
    /// `/UF`, or `/F` where there is none (7.11.3): the filename to offer
    /// when saving it out.
    pub filename: String,
    /// `/Desc`, when the producer wrote one.
    pub description: Option<String>,
    /// The embedded file stream, which [`embedded::embedded_file_data`] reads
    /// the bytes of and [`embedded::embedded_file_info`] the type and the dates.
    ///
    /// The bytes are deliberately not read here: an attachment may be
    /// enormous, and listing what a document carries should not cost what it
    /// costs to extract it.
    pub stream: Option<ObjRef>,
    /// `/Params /Size`, when declared. Advisory — the stream is the truth.
    pub size: Option<i64>,
}

/// Every file attached to the document, in name order (7.11.4).
///
/// Attachments are how a PDF carries a spreadsheet next to the report made
/// from it, and how some invoicing standards carry their machine-readable
/// half. A reader that cannot list them silently hides content the document
/// plainly contains.
#[must_use]
pub fn attachments(doc: &CosDocument) -> Vec<Attachment> {
    let files = attachments_specified(doc).into_iter();
    files.map(|(file, _)| file).collect()
}

/// Every file attached to the document, each with its file specification (7.11.3), which is
/// a dictionary.
pub(crate) fn attachments_specified<R>(doc: &R) -> Vec<(Attachment, Arc<Object>)>
where
    R: Resolve + ?Sized,
{
    attachments_within(doc, doc.document().limits().model.max_attachment_text)
}

/// [`attachments_specified`], whose texts come to no more than `room` bytes: the list ends
/// before the file whose texts would.
fn attachments_within<R>(doc: &R, mut room: usize) -> Vec<(Attachment, Arc<Object>)>
where
    R: Resolve + ?Sized,
{
    let Some(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let names = doc.resolve_key(&catalog, doc.intern(b"Names"));
    let Some(names) = names.as_dict() else {
        return Vec::new();
    };
    let Some(tree) = names.get(doc.intern(b"EmbeddedFiles")) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (name, value) in trees::name_tree_of(doc, tree) {
        let resolved = match value {
            Object::Ref(_) => doc.resolve(&value),
            own => Arc::new(own),
        };
        let Some(spec) = resolved.as_dict() else {
            continue;
        };

        // The Unicode name wins where there are several, because the others
        // are in whatever encoding the producer's filesystem used.
        let filename = embedded::file_name(doc, spec).unwrap_or_default();

        let description = Looked::key(doc, spec, doc.intern(b"Desc"))
            .as_string()
            .map(|s| decode_text_string(&s.bytes));
        let name = decode_text_string(&name);
        let said = [name.len(), filename.len()].into_iter();
        let said = said.chain(description.as_ref().map(String::len)).sum();
        let Some(left) = room.checked_sub(said) else {
            doc.warn(WarningKind::TreeTruncated);
            break;
        };
        room = left;

        let stream = embedded::embedded_stream(doc, spec);
        let size = stream.and_then(|r| {
            let object = doc.get(r).ok()?;
            let params = doc.resolve_key(object.as_dict()?, doc.intern(b"Params"));
            doc.resolve_key(params.as_dict()?, doc.intern(b"Size"))
                .as_int()
        });

        let file = Attachment {
            name,
            filename,
            description,
            stream,
            size,
        };
        out.push((file, resolved));
    }
    out
}

/// The document's XMP metadata stream, as bytes (14.3.2).
///
/// Returned unparsed. What matters here is that the bytes are *reachable* —
/// they carry the document identity and rights information that `/Info` does
/// not, and several archival profiles require them.
///
/// **They are read as XMP in the facade** (`crates/tinker-pdf/src/xmp.rs`), and
/// not here: `tinker-pdf-cos` does not depend on `tinker-pdf-xml`, and an edge
/// to parse a metadata stream would be exactly the convenience dependency that
/// seams die of. Nothing in this crate asks what a packet says.
#[must_use]
pub fn xmp_metadata(doc: &CosDocument) -> Option<Vec<u8>> {
    xmp_metadata_counted(doc, None)
}

/// [`xmp_metadata`], counting the packet's decode into `work` when the
/// operation is counting.
#[must_use]
pub fn xmp_metadata_counted(doc: &CosDocument, work: Option<&Work>) -> Option<Vec<u8>> {
    let catalog = doc.catalog()?;
    let reference = catalog.get_ref(doc.intern(b"Metadata"))?;
    doc.stream_decoded_counted(reference, work).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page document whose trailer carries `info` verbatim as `/Info`.
    ///
    /// Written out by hand so the `/Info` dictionary is exactly what the test
    /// says it is: the fixtures in `testdata/` are mutool-written, and no producer
    /// emits the degenerate entries this rule is about.
    fn with_info(info: &str) -> CosDocument {
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
4 0 obj\n<< {info} >>\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R /Info 4 0 R >>\n%%EOF\n"
        );
        CosDocument::open(bytes.into_bytes()).expect("it opens")
    }

    /// Each entry's dictionary is where `flatten` has the entry, whatever is
    /// under the ones before it and wherever a chain breaks off.
    #[test]
    fn the_entries_dictionaries_are_in_the_order_they_are_read() {
        let doc = CosDocument::open(
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Outlines 3 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /First 9 0 R /Last 6 0 R >>\nendobj\n\
9 0 obj\n<< /Title (One) /First 8 0 R /Next 6 0 R >>\nendobj\n\
8 0 obj\n<< /Title (One a) /First 5 0 R /Next 7 0 R >>\nendobj\n\
5 0 obj\n<< /Title (One a i) /Next 9 0 R >>\nendobj\n\
7 0 obj\n<< /Title (One b) >>\nendobj\n\
6 0 obj\n<< /Title (Two) /First 20 0 R >>\nendobj\n\
trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n"
                .to_vec(),
        )
        .expect("it opens");
        let (items, references) = outline_with_references(&doc);
        let read: Vec<(u32, &str)> = OutlineItem::flatten(&items)
            .into_iter()
            .map(|(depth, item)| (depth, item.title.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                (0, "One"),
                (1, "One a"),
                (2, "One a i"),
                (1, "One b"),
                (0, "Two")
            ]
        );
        let numbers: Vec<u32> = references.iter().map(|entry| entry.num).collect();
        assert_eq!(numbers, [9, 8, 5, 7, 6]);
    }

    /// How often the document has said that it is `kind`.
    fn told(doc: &CosDocument, kind: &WarningKind) -> usize {
        let warnings = doc.warnings();
        warnings
            .iter()
            .filter(|warning| warning.kind == *kind)
            .count()
    }

    /// Any number of entries may have one string for a title. An outline ends before the
    /// first title there is no room for, whatever that entry is under, and says so once.
    #[test]
    fn an_outline_ends_before_a_title_there_is_no_room_for() {
        // Four entries, 6 and 7 under 5, and "Same" is the title of each.
        for (room, depths, numbers) in [
            (16, &[0, 1, 1, 0][..], &[5, 6, 7, 8][..]),
            (15, &[0, 1, 1], &[5, 6, 7]),
            (11, &[0, 1], &[5, 6]),
            (4, &[0], &[5]),
            (3, &[], &[]),
        ] {
            let doc = CosDocument::open(
                b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Outlines 3 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /First 5 0 R /Last 8 0 R >>\nendobj\n\
4 0 obj\n(Same)\nendobj\n\
5 0 obj\n<< /Title 4 0 R /First 6 0 R /Next 8 0 R >>\nendobj\n\
6 0 obj\n<< /Title 4 0 R /Next 7 0 R >>\nendobj\n\
7 0 obj\n<< /Title 4 0 R >>\nendobj\n\
8 0 obj\n<< /Title 4 0 R >>\nendobj\n\
trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n"
                    .to_vec(),
            )
            .expect("it opens");
            let (items, references, was_cut) = outline_within(&doc, room);
            let read = OutlineItem::flatten(&items);
            assert!(read.iter().all(|(_, item)| item.title == "Same"));
            let read: Vec<u32> = read.into_iter().map(|(depth, _)| depth).collect();
            assert_eq!(read, depths, "{room} bytes");
            let read: Vec<u32> = references.iter().map(|entry| entry.num).collect();
            assert_eq!(read, numbers, "{room} bytes");
            let is_cut = numbers.len() < 4;
            assert_eq!(was_cut, is_cut, "{room} bytes");
            assert_eq!(
                told(&doc, &WarningKind::OutlineTruncated),
                usize::from(is_cut)
            );
        }
    }

    /// As are the attachments that share what is said of them.
    #[test]
    fn a_list_of_attachments_ends_before_texts_there_is_no_room_for() {
        let says = "/Type /Filespec /UF 3 0 R /Desc 4 0 R";
        let file = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names \
[(a) 5 0 R (b) 6 0 R (c) << {says} >>] >> >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n(same.txt)\nendobj\n\
4 0 obj\n(What it is)\nendobj\n\
5 0 obj\n<< {says} >>\nendobj\n\
6 0 obj\n<< {says} >>\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n"
        );
        let one = "a".len() + "same.txt".len() + "What it is".len();
        for (room, names) in [
            (3 * one, &["a", "b", "c"][..]),
            (3 * one - 1, &["a", "b"]),
            (one, &["a"]),
            (one - 1, &[]),
        ] {
            let doc = CosDocument::open(file.clone().into_bytes()).expect("it opens");
            let files = attachments_within(&doc, room);
            let read: Vec<&str> = files.iter().map(|(file, _)| file.name.as_str()).collect();
            assert_eq!(read, names, "{room} bytes");
            for (file, specification) in &files {
                assert_eq!(file.filename, "same.txt");
                assert_eq!(file.description.as_deref(), Some("What it is"));
                assert!(specification.as_dict().is_some());
            }
            let is_cut = usize::from(names.len() < 3);
            assert_eq!(told(&doc, &WarningKind::TreeTruncated), is_cut);
        }
    }

    /// What a file says of a title's colour and style is read however it is
    /// written, and what it cannot mean is nothing.
    #[test]
    fn a_titles_style_is_read_as_far_as_it_is_one() {
        let upright = OutlineStyle::default();
        let italic = OutlineStyle {
            italic: true,
            ..upright
        };
        let bold = OutlineStyle {
            bold: true,
            ..upright
        };
        let both = OutlineStyle {
            italic: true,
            bold: true,
            ..upright
        };
        let shown = |red, green, blue| OutlineStyle {
            color: Some([red, green, blue]),
            ..upright
        };
        for (says, expected) in [
            ("", upright),
            ("/C [1 0 0.5]", shown(1.0, 0.0, 0.5)),
            ("/C 4 0 R", shown(0.25, 0.5, 0.75)),
            ("/C [5 0 R 0 5 0 R]", shown(0.125, 0.0, 0.125)),
            ("/C [255 -1 0.5]", shown(1.0, 0.0, 0.5)),
            ("/C [1 0]", upright),
            ("/C [1 0 0 1]", upright),
            ("/C [1 /Red 0]", upright),
            ("/C (red)", upright),
            ("/C 9 0 R", upright),
            ("/F 0", upright),
            ("/F 1", italic),
            ("/F 2", bold),
            ("/F 3", both),
            ("/F 6 0 R", bold),
            // The bits beside the two are nobody's.
            ("/F 4", upright),
            ("/F -4", upright),
            ("/F -1", both),
            ("/F /Bold", upright),
        ] {
            let bytes = format!(
                "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Outlines << /First 3 0 R >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /Title (One) {says} >>\nendobj\n\
4 0 obj\n[0.25 0.5 0.75]\nendobj\n\
5 0 obj\n0.125\nendobj\n\
6 0 obj\n2\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n"
            );
            let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
            let items = outline(&doc);
            assert_eq!(items.len(), 1, "{says}");
            assert_eq!(items[0].style, expected, "{says}");
            assert!(items[0].style.is_writable(), "{says}");
        }
    }

    /// 7.9.7 does not say a number tree's root is an object of its own, and
    /// many a writer of a short one puts it in the catalog.
    #[test]
    fn page_labels_are_read_wherever_their_tree_is_written() {
        let ranges = "/Nums [0 << /S /r >> 2 << /S /D /P (A-) /St 7 >>]";
        let kids = "/Kids [5 0 R]";
        for (labels, five) in [
            ("5 0 R".to_owned(), ranges),
            (format!("<< {ranges} >>"), ""),
            (format!("<< {kids} >>"), ranges),
        ] {
            let bytes = format!(
                "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /PageLabels {labels} >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
5 0 obj\n<< {five} >>\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n"
            );
            let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
            assert_eq!(page_labels(&doc, 4), ["i", "ii", "A-7", "A-8"], "{labels}");
        }
    }

    /// A range may start at any integer the file writes and number from any,
    /// and the label of a page far into it is still a number.
    #[test]
    fn page_labels_count_no_further_than_a_number_goes() {
        let last = i64::MAX;
        for (first, start, expected) in [
            (0, last, [last, last]),
            (i64::MIN, 1, [last, last]),
            (-3, 5, [8, 9]),
        ] {
            let bytes = format!(
                "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R\n\
/PageLabels << /Nums [{first} << /S /D /St {start} >>] >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n"
            );
            let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
            let expected = expected.map(|number| number.to_string());
            assert_eq!(page_labels(&doc, 2), expected, "{first}, {start}");
        }
    }

    /// The ranges a document labels its pages by are read as the setter takes them, and the
    /// labels they come to are the ones that each page has.
    #[test]
    fn the_ranges_are_the_ones_the_labels_are_of() {
        let range = |first_page, style, prefix: Option<&str>, start| PageLabelRange {
            first_page,
            style,
            prefix: prefix.map(str::to_owned),
            start,
        };
        let unlabelled = range(0, LabelStyle::None, None, 1);
        for (labels, expected) in [
            ("", Vec::new()),
            ("/PageLabels << /Nums [] >>", Vec::new()),
            (
                "/PageLabels << /Nums [0 << /S /R >> 3 << /S /a /St 4 >> 8 << /S /D >>] >>",
                vec![
                    range(0, LabelStyle::RomanUpper, None, 1),
                    range(3, LabelStyle::LettersLower, None, 4),
                ],
            ),
            (
                "/PageLabels << /Nums [2 << /S /r >> 4 << /S /D /P (A-) /St 7 >> \
                 5 << /S /Q /P () >> 7 << /S /A /P <FEFF00E4> /St 0 >>] >>",
                vec![
                    unlabelled,
                    range(2, LabelStyle::RomanLower, None, 1),
                    range(4, LabelStyle::Decimal, Some("A-"), 7),
                    range(5, LabelStyle::None, Some(""), 1),
                    range(7, LabelStyle::LettersUpper, Some("\u{e4}"), 1),
                ],
            ),
        ] {
            let bytes = format!(
                "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R {labels} >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n"
            );
            let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
            let ranges = page_label_ranges(&doc, 8);
            assert_eq!(ranges, expected, "{labels}");
            let label = |page: u32| {
                let range = ranges.iter().rfind(|range| range.first_page <= page)?;
                let number = i64::from(range.start) + i64::from(page - range.first_page);
                let prefix = range.prefix.as_deref().unwrap_or_default();
                Some(prefix.to_owned() + &format_number(range.style, number))
            };
            let labelled: Vec<String> = (0..8).filter_map(label).collect();
            assert_eq!(page_labels(&doc, 8), labelled, "{labels}");
        }
    }

    /// The distinction plan 04 calls a contract: a key that is present and
    /// empty is not a key that is missing. A user interface shows "(untitled)"
    /// for one and a blank field for the other, and collapsing them on read
    /// makes that unrecoverable.
    #[test]
    fn a_blank_title_is_not_the_same_as_no_title() {
        assert_eq!(
            metadata(&with_info("/Title ()")).title.as_deref(),
            Some(""),
            "a producer that wrote an empty title wrote one"
        );
        assert_eq!(
            metadata(&with_info("/Author (Ada)")).title,
            None,
            "a key the /Info dictionary does not hold is absent"
        );
    }

    /// Whitespace is the producer's choice, not ours: a title indented to line
    /// up in a table is still that title. Trimming is a caller's decision.
    #[test]
    fn whitespace_survives_untrimmed() {
        assert_eq!(
            metadata(&with_info("/Title (   )")).title.as_deref(),
            Some("   ")
        );
        assert_eq!(
            metadata(&with_info("/Title (  spaced  )")).title.as_deref(),
            Some("  spaced  ")
        );
    }

    /// The rule holds for every field the closure serves, not just `/Title` —
    /// one of them being special would be the same bug with a smaller blast
    /// radius. `/Trapped` is a name rather than a string, so the closure does
    /// not serve it; its own reader is exercised below.
    #[test]
    fn every_info_string_field_tells_empty_from_absent() {
        let all = "/Title () /Author () /Subject () /Keywords () \
                   /Creator () /Producer () /CreationDate () /ModDate ()";
        let present = metadata(&with_info(all));
        for (label, value) in [
            ("title", &present.title),
            ("author", &present.author),
            ("subject", &present.subject),
            ("keywords", &present.keywords),
            ("creator", &present.creator),
            ("producer", &present.producer),
            ("creation date", &present.creation_date),
            ("modification date", &present.modification_date),
        ] {
            assert_eq!(value.as_deref(), Some(""), "{label} was present");
        }

        assert_eq!(metadata(&with_info("/Type /Info")), Metadata::default());
    }

    /// Empty is a string; a name, a number or a null is not, and a caller
    /// asking for text should not be handed the empty one for those.
    #[test]
    fn a_value_that_is_not_a_string_is_absent() {
        assert_eq!(metadata(&with_info("/Title /NotAString")).title, None);
        assert_eq!(metadata(&with_info("/Title 42")).title, None);
        assert_eq!(metadata(&with_info("/Title null")).title, None);
        assert_eq!(metadata(&with_info("/Title [(a) (b)]")).title, None);
    }

    /// No `/Info` at all is the ordinary case, and every field is `None` —
    /// which is the answer the empty string would otherwise have hidden.
    #[test]
    fn a_document_without_an_info_dictionary_reports_nothing() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes).expect("it opens");
        assert_eq!(metadata(&doc), Metadata::default());
        assert_eq!(metadata(&doc).title, None);
    }

    /// 7.9.2.2: the value is decoded before it is handed over, and a UTF-16BE
    /// string that is nothing but a BOM decodes to the empty string — present,
    /// empty, and not the same as absent.
    #[test]
    fn a_bom_only_string_decodes_to_present_and_empty() {
        assert_eq!(
            metadata(&with_info("/Title <FEFF>")).title.as_deref(),
            Some(""),
        );
    }

    /// A one-page document with `header` as its first line and `catalog`
    /// spliced into the catalog dictionary, so a test can state a header
    /// version and a `/Version` entry independently of each other.
    ///
    /// An empty `header` produces a file with no `%PDF-` marker at all, which
    /// is the repaired-file case: the scanner finds the objects and nothing
    /// states a version.
    fn with_version(header: &str, catalog: &str) -> CosDocument {
        let bytes = format!(
            "{header}\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R {catalog} >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n"
        );
        CosDocument::open(bytes.into_bytes()).expect("it opens")
    }

    /// How many times the document has reported a missing header, which is the
    /// only provenance the version path emits.
    fn header_missing_count(doc: &CosDocument) -> usize {
        doc.warnings()
            .iter()
            .filter(|w| w.kind == WarningKind::HeaderMissing)
            .count()
    }

    /// 7.7.2: the catalog's `/Version` raises the version, it does not set it.
    /// A 1.7 file carrying a stale `/Version /1.4` is a 1.7 file, and saying
    /// 1.4 misdescribes every feature it is allowed to contain.
    #[test]
    fn the_later_of_the_header_and_the_catalog_wins() {
        assert_eq!(
            version_string(&with_version("%PDF-1.7", "/Version /1.4")),
            "PDF 1.7",
            "a stale catalog entry cannot demote the header"
        );
        assert_eq!(
            version_string(&with_version("%PDF-1.4", "/Version /1.7")),
            "PDF 1.7",
            "an incremental update raising the version is what /Version is for"
        );
        assert_eq!(
            version_string(&with_version("%PDF-1.4", "/Version /1.4")),
            "PDF 1.4",
            "agreement is not a special case"
        );
        assert_eq!(
            version_string(&with_version("%PDF-1.4", "")),
            "PDF 1.4",
            "no catalog entry leaves the header alone"
        );
    }

    /// The comparison is on the number pair, not the text. No such version
    /// exists, and that is exactly why a string comparison survives: it is
    /// wrong only in the release where it first matters.
    #[test]
    fn versions_compare_as_numbers_not_as_strings() {
        assert_eq!(
            version_string(&with_version("%PDF-1.9", "/Version /1.10")),
            "PDF 1.10",
            "1.10 is later than 1.9, though it sorts before it"
        );
        assert_eq!(
            version_string(&with_version("%PDF-1.10", "/Version /1.9")),
            "PDF 1.10",
            "and the same holds with the two sides swapped"
        );
        assert_eq!(
            version_string(&with_version("%PDF-1.7", "/Version /2.0")),
            "PDF 2.0",
            "a major-version bump is later than any 1.x"
        );
    }

    /// An unreadable version states nothing, and stating nothing is not the
    /// same as stating zero: a `/Version /banana` read as 0.0 would lose every
    /// comparison, which is right, but a *header* read as 0.0 would let that
    /// nonsense win. Neither side may be read as a number it does not hold.
    #[test]
    fn an_unparseable_version_is_absent_rather_than_zero() {
        assert_eq!(
            version_string(&with_version("%PDF-1.4", "/Version /banana")),
            "PDF 1.4",
            "a malformed catalog entry does not suppress a good header"
        );
        assert_eq!(
            version_string(&with_version("%PDF-1.4", "/Version 42")),
            "PDF 1.4",
            "nor does one that is not a name at all"
        );
        assert_eq!(
            version_string(&with_version("%PDF-banana", "/Version /1.4")),
            "PDF 1.4",
            "and a good catalog entry survives a header that says nothing"
        );
        assert_eq!(
            version_string(&with_version("%PDF-1.4.2", "/Version /1.4")),
            "PDF 1.4",
            "7.5.2 spells one major and one minor; a third field is not a version"
        );
    }

    /// Plan 04: a repaired file whose header is unreadable reports the
    /// baseline rather than nothing, and the warning is what keeps "we
    /// guessed" on the record (ruling 10).
    #[test]
    fn a_file_stating_no_version_reports_the_baseline_and_says_so() {
        // A header that is present but unreadable: the opener finds `%PDF-`
        // and warns about nothing, so the count below is the version path's.
        let doc = with_version("%PDF-banana", "");
        assert_eq!(header_missing_count(&doc), 0, "the opener found a header");
        assert_eq!(version_string(&doc), "PDF 1.7");
        assert_eq!(
            header_missing_count(&doc),
            1,
            "the baseline is a guess and the guess is reported"
        );

        // And with no header at all, where the opener has already warned:
        // what matters is that the version path adds its own.
        let doc = with_version("", "");
        let before = header_missing_count(&doc);
        assert_eq!(version_string(&doc), "PDF 1.7");
        assert_eq!(header_missing_count(&doc), before + 1);
    }

    /// The baseline is a last resort, not an override: a file that states a
    /// version in the one place it survives is describing itself, and a guess
    /// must not outrank it.
    #[test]
    fn a_readable_version_is_never_a_guess() {
        let doc = with_version("%PDF-1.4", "");
        assert_eq!(version_string(&doc), "PDF 1.4");
        assert_eq!(header_missing_count(&doc), 0, "nothing was guessed");
    }

    /// 7.7.2 Table 349's three names, and the absence that is not one of them.
    #[test]
    fn trapped_reads_the_three_names_it_defines() {
        for (written, expected) in [
            ("/Trapped /True", Trapped::True),
            ("/Trapped /False", Trapped::False),
            ("/Trapped /Unknown", Trapped::Unknown),
        ] {
            assert_eq!(
                metadata(&with_info(written)).trapped,
                Some(expected),
                "{written}"
            );
        }
        assert_eq!(
            metadata(&with_info("/Title (t)")).trapped,
            None,
            "a key the document does not hold is absent"
        );
    }

    /// The distinction gap 21 drew for strings, drawn again for this name:
    /// `Unknown` is the document answering, `None` is the document silent. A
    /// name outside the three is an answer — an unrecognised one — and Table
    /// 349 already has the variant for it.
    #[test]
    fn an_unrecognised_trapped_name_is_unknown_not_absent() {
        assert_eq!(
            metadata(&with_info("/Trapped /Nonsense")).trapped,
            Some(Trapped::Unknown),
            "the file said something; what it said was not one of the three"
        );
        // A value of the wrong type states nothing at all, which is what the
        // string fields do with a name and this does with a string.
        assert_eq!(metadata(&with_info("/Trapped (True)")).trapped, None);
        assert_eq!(metadata(&with_info("/Trapped 1")).trapped, None);
        assert_eq!(metadata(&with_info("/Trapped null")).trapped, None);
    }

    #[test]
    fn roman_numerals_match_the_usual_forms() {
        assert_eq!(roman(1), "I");
        assert_eq!(roman(4), "IV");
        assert_eq!(roman(9), "IX");
        assert_eq!(roman(14), "XIV");
        assert_eq!(roman(40), "XL");
        assert_eq!(roman(1990), "MCMXC");
        assert_eq!(roman(0), "", "there is no zero");
        assert_eq!(roman(-5), "");
    }

    #[test]
    fn letters_repeat_rather_than_carry() {
        assert_eq!(letters(1), "a");
        assert_eq!(letters(26), "z");
        assert_eq!(letters(27), "aa", "not 'ba'");
        assert_eq!(letters(52), "zz");
        assert_eq!(letters(53), "aaa");
        assert_eq!(letters(0), "");
    }

    #[test]
    fn styles_format_as_the_table_says() {
        assert_eq!(format_number(LabelStyle::Decimal, 7), "7");
        assert_eq!(format_number(LabelStyle::RomanUpper, 7), "VII");
        assert_eq!(format_number(LabelStyle::RomanLower, 7), "vii");
        assert_eq!(format_number(LabelStyle::LettersUpper, 27), "AA");
        assert_eq!(format_number(LabelStyle::LettersLower, 27), "aa");
        assert_eq!(
            format_number(LabelStyle::None, 7),
            "",
            "with no style the prefix stands alone"
        );
    }

    #[test]
    fn a_hostile_start_value_does_not_hang() {
        let _ = format_number(LabelStyle::RomanUpper, i64::MAX);
        let _ = format_number(LabelStyle::LettersLower, i64::MAX);
    }
}
