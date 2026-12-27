//! The typed annotation model (12.5), behind [`Page::annotations`].
//!
//! [`Page::annotations`]: crate::Page::annotations
//!
//! `annots.rs` beside this one is the *drawing* half — it runs an
//! annotation's `/AP` through the content pipeline. This is the *reading*
//! half: what the annotation says, in types a caller can name.
//!
//! The projection boundary is argued in [`crate::fontlist`]. Here it lands
//! on the owned side for a third reason, different from the other two: there
//! is no internal type to project. `cos::dest::links` returns `Link`, which
//! is navigation and not annotation — a `/Rect` and a resolved target, with
//! every other subtype's entries absent by design — and `cos::form::Field` is
//! the *form* view of a widget, keyed by field name rather than by page. Both
//! stay exactly as they are; [`Page::annotations`] is the third view and it
//! is the one that answers "what is on this page".
//!
//! # What "refused" means on a read surface
//!
//! Nothing here is refused, and that is a deliberate answer to ruling 10
//! rather than an absence of one. A leniency must name what it touched; the
//! cheapest way to satisfy that for a list is to make the list **total**:
//!
//! > `page.annotations()` has exactly as many entries as the page's
//! > `/Annots` array, up to the [`MAX_ANNOTS`] entries ruling 1 bounds it to.
//!
//! Every entry comes back. What the model could not type, it says so by
//! [`AnnotationKind`]:
//!
//! * [`AnnotationKind::Other`] — a `/Subtype` no edition of ISO 32000
//!   defines, carrying the name the file used. This is the "refused ones
//!   counted **by subtype**" the roadmap row asks for: the name is what makes
//!   the count actionable, and dropping the entry would make the count
//!   impossible.
//! * [`AnnotationKind::Unnamed`] — a dictionary with no `/Subtype` at all.
//! * [`AnnotationKind::Unreadable`] — an `/Annots` entry that is not a
//!   dictionary: a number, a null, a reference to a free object.
//!
//! A caller that wants only the annotations it understands filters; a caller
//! auditing a file counts. Neither has to guess what went missing, because
//! nothing does.
//!
//! # The subtype table
//!
//! [`AnnotationKind`]'s covered variants are ISO 32000-1 Table 169's
//! twenty-six subtypes plus the two ISO 32000-2 adds. The table is
//! transcribed in [`AnnotationKind::from_name`] with the clause that defines
//! each, and it agrees name-for-name with the independent transcription in
//! `pdfa::annotations`, which was made for a different purpose (ISO 19005's
//! exclusions) from the same table.
//!
//! # The one trap
//!
//! 12.5.6.14 Table 183, on a pop-up's `/Parent`: *"the parent annotation's
//! `Contents`, `M`, `C` and `T` entries shall override those of the pop-up
//! annotation itself."* It runs **from the parent into the pop-up**, and only
//! that way. The mirror-image mistake — a markup annotation reading its
//! `/Contents` through its `/Popup` — is not in the specification at all and
//! would report a note's text as whatever its pop-up window happened to
//! carry, usually nothing. Both directions have a test.

use std::sync::Arc;

use tinker_pdf_cos::appearance::{self, AppearanceKind};
use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::{parse_date, Date, Dict, Name, ObjRef, Object, Resolve};

mod change;
mod create;
mod entries;
mod payload;

pub(crate) use change::sides;
pub use change::Turned;
pub(crate) use entries::{entries, remove, restated};
pub use payload::{AnnotationPayload, BorderEffect, FileSpec, Linked, MAX_ANNOTATION_BYTES};

pub(crate) use payload::{Point, Read};

/// How many `/Annots` entries one page reports.
///
/// Ruling 1: a hostile `/Annots` must not be able to make this allocate
/// without limit. Four thousand is past any real page — the largest in the
/// corpus census is 122, three orders of magnitude below — so nothing a
/// producer writes is truncated by it.
///
/// **Past the cap the list is shortened, and the returned value says by how
/// much**: [`AnnotationList::dropped`], from [`crate::Page::annotation_list`],
/// and [`crate::Page::annotations_from`] reads on from there. Not a warning: a
/// warning would have to go on [`crate::Document::warnings`], and appending to it
/// here would make a read change what the document reports about itself, which is
/// the module comment's second argument against building this on
/// `cos::font::read`; the count in the returned value changes nothing.
/// `a_hostile_annots_array_is_capped` pins the bound and the count.
pub(crate) const MAX_ANNOTS: usize = 4096;

/// How far a pop-up's `/Parent` chain is followed before it is abandoned.
///
/// One step is the whole of 12.5.6.14: a pop-up's parent is a markup
/// annotation, and a markup annotation is not a pop-up. The bound exists for
/// the file that disagrees.
const MAX_PARENT_HOPS: u32 = 4;

/// Which of 12.5.6's subtypes an annotation is.
///
/// The covered variants are ISO 32000-1 Table 169 and ISO 32000-2's two
/// additions. The last three are how the model says what it could not type;
/// see the module comment.
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, AnnotationKind, Document, DocumentBuilder, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let area = (72.0, 700.0, 92.0, 720.0);
/// # annotate::add(&mut editor, 0, &Annotation::text(area, "Check this."))?;
/// # annotate::add(&mut editor, 0, &Annotation::square(area))?;
/// # annotate::add(&mut editor, 0, &Annotation::square(area))?;
/// # let sparkle = Object::Name(editor.intern(b"Sparkle"));
/// # editor.set_entry("/Root/Pages/Kids/0/Annots/2/Subtype", sparkle)?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// let annotations = document.page(0).ok_or("no page")?.annotations();
/// // The comments on a page, or those of one kind that somebody asks for by its name.
/// let comments = annotations.iter().filter(|annotation| annotation.kind.is_markup());
/// assert_eq!(comments.count(), 2);
/// let asked = AnnotationKind::from_name(b"Square");
/// assert_eq!(annotations.iter().filter(|annotation| annotation.kind == asked).count(), 1);
///
/// // What no edition of the standard has is under the name that the file gives it.
/// let odd = annotations.iter().find(|annotation| !annotation.kind.is_covered());
/// assert_eq!(odd.map(|annotation| annotation.kind.as_name()), Some("Sparkle"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnnotationKind {
    /// `/Text`, a sticky note (12.5.6.4).
    Text,
    /// `/Link`, a hypertext link (12.5.6.5). Also read by
    /// [`crate::Page::links`], which resolves its target.
    Link,
    /// `/FreeText`, text drawn on the page itself (12.5.6.6).
    FreeText,
    /// `/Line` (12.5.6.7).
    Line,
    /// `/Square` (12.5.6.8).
    Square,
    /// `/Circle` (12.5.6.8).
    Circle,
    /// `/Polygon` (12.5.6.9).
    Polygon,
    /// `/PolyLine` (12.5.6.9).
    PolyLine,
    /// `/Highlight`, a text markup annotation (12.5.6.10).
    Highlight,
    /// `/Underline`, a text markup annotation (12.5.6.10).
    Underline,
    /// `/Squiggly`, a text markup annotation (12.5.6.10).
    Squiggly,
    /// `/StrikeOut`, a text markup annotation (12.5.6.10).
    StrikeOut,
    /// `/Caret`, an insertion point (12.5.6.11).
    Caret,
    /// `/Stamp`, a rubber stamp (12.5.6.12).
    Stamp,
    /// `/Ink`, a freehand scrawl (12.5.6.13).
    Ink,
    /// `/Popup`, the window a markup annotation opens (12.5.6.14).
    Popup,
    /// `/FileAttachment` (12.5.6.15).
    FileAttachment,
    /// `/Sound` (12.5.6.16).
    Sound,
    /// `/Movie` (12.5.6.17).
    Movie,
    /// `/Screen`, a media clip's playing surface (12.5.6.18).
    Screen,
    /// `/Widget`, a form field's appearance on a page (12.5.6.19).
    Widget,
    /// `/PrinterMark`, a mark added at print time (12.5.6.20).
    PrinterMark,
    /// `/TrapNet`, a trap network (12.5.6.21).
    TrapNet,
    /// `/Watermark` (12.5.6.22).
    Watermark,
    /// `/Redact`, a redaction to be applied (12.5.6.23).
    Redact,
    /// `/3D`, a three-dimensional artwork (13.6.2, listed in Table 169).
    ///
    /// Spelled `ThreeD` because `3D` is not a Rust identifier;
    /// [`AnnotationKind::as_name`] gives back the `/Subtype` spelling.
    ThreeD,
    /// `/Projection`, added by ISO 32000-2 (12.5.6.24).
    Projection,
    /// `/RichMedia`, added by ISO 32000-2 (13.7).
    RichMedia,
    /// A `/Subtype` no edition of ISO 32000 defines, named as the file wrote
    /// it.
    ///
    /// Named rather than dropped: this is what makes "the refused ones
    /// counted by subtype" answerable.
    Other(String),
    /// A dictionary with no `/Subtype` (12.5.2 Table 164 requires one).
    Unnamed,
    /// An `/Annots` entry that is not a dictionary at all.
    Unreadable,
}

impl AnnotationKind {
    /// The `/Subtype` name, as a file would spell it.
    ///
    /// `""` for [`Self::Unnamed`] and [`Self::Unreadable`], which had no name
    /// to give back.
    #[must_use]
    pub fn as_name(&self) -> &str {
        match self {
            AnnotationKind::Text => "Text",
            AnnotationKind::Link => "Link",
            AnnotationKind::FreeText => "FreeText",
            AnnotationKind::Line => "Line",
            AnnotationKind::Square => "Square",
            AnnotationKind::Circle => "Circle",
            AnnotationKind::Polygon => "Polygon",
            AnnotationKind::PolyLine => "PolyLine",
            AnnotationKind::Highlight => "Highlight",
            AnnotationKind::Underline => "Underline",
            AnnotationKind::Squiggly => "Squiggly",
            AnnotationKind::StrikeOut => "StrikeOut",
            AnnotationKind::Caret => "Caret",
            AnnotationKind::Stamp => "Stamp",
            AnnotationKind::Ink => "Ink",
            AnnotationKind::Popup => "Popup",
            AnnotationKind::FileAttachment => "FileAttachment",
            AnnotationKind::Sound => "Sound",
            AnnotationKind::Movie => "Movie",
            AnnotationKind::Screen => "Screen",
            AnnotationKind::Widget => "Widget",
            AnnotationKind::PrinterMark => "PrinterMark",
            AnnotationKind::TrapNet => "TrapNet",
            AnnotationKind::Watermark => "Watermark",
            AnnotationKind::Redact => "Redact",
            AnnotationKind::ThreeD => "3D",
            AnnotationKind::Projection => "Projection",
            AnnotationKind::RichMedia => "RichMedia",
            AnnotationKind::Other(name) => name,
            AnnotationKind::Unnamed | AnnotationKind::Unreadable => "",
        }
    }

    /// Whether the model covers this subtype, rather than merely naming it.
    ///
    /// The word the roadmap row uses for the complement is *refused*, and the
    /// three variants this returns `false` for are exactly the three the
    /// census counts under that heading.
    #[must_use]
    pub fn is_covered(&self) -> bool {
        !matches!(
            self,
            AnnotationKind::Other(_) | AnnotationKind::Unnamed | AnnotationKind::Unreadable
        )
    }

    /// Whether 12.5.6.2 makes this a *markup* annotation.
    ///
    /// Markup annotations are the ones that carry `/T`, `/Popup`, `/CA`,
    /// `/RC`, `/CreationDate` and `/Subj` (Table 170). The list is the
    /// standard's own — Table 169's, and ISO 32000-2's projection, which
    /// 12.5.6.24 says is "a markup annotation subtype" — and is not derived
    /// from anything: a widget has a `/T` too, and it is the *field's* partial
    /// name, which is why a widget is not on it.
    #[must_use]
    pub fn is_markup(&self) -> bool {
        matches!(
            self,
            AnnotationKind::Text
                | AnnotationKind::FreeText
                | AnnotationKind::Line
                | AnnotationKind::Square
                | AnnotationKind::Circle
                | AnnotationKind::Polygon
                | AnnotationKind::PolyLine
                | AnnotationKind::Highlight
                | AnnotationKind::Underline
                | AnnotationKind::Squiggly
                | AnnotationKind::StrikeOut
                | AnnotationKind::Caret
                | AnnotationKind::Stamp
                | AnnotationKind::Ink
                | AnnotationKind::FileAttachment
                | AnnotationKind::Sound
                | AnnotationKind::Redact
                | AnnotationKind::Projection
        )
    }

    /// The subtype a file spells `name`, which [`Self::as_name`] gives back:
    /// ISO 32000-1 Table 169's, ISO 32000-2's two, or [`Self::Other`].
    ///
    /// Transcribed from the table with the clause that defines each. The
    /// spellings are case-sensitive: 7.3.5 makes a name's bytes its identity,
    /// so `/widget` is not `/Widget` and is [`AnnotationKind::Other`].
    #[must_use]
    pub fn from_name(name: &[u8]) -> AnnotationKind {
        match name {
            b"Text" => AnnotationKind::Text,                     // 12.5.6.4
            b"Link" => AnnotationKind::Link,                     // 12.5.6.5
            b"FreeText" => AnnotationKind::FreeText,             // 12.5.6.6
            b"Line" => AnnotationKind::Line,                     // 12.5.6.7
            b"Square" => AnnotationKind::Square,                 // 12.5.6.8
            b"Circle" => AnnotationKind::Circle,                 // 12.5.6.8
            b"Polygon" => AnnotationKind::Polygon,               // 12.5.6.9
            b"PolyLine" => AnnotationKind::PolyLine,             // 12.5.6.9
            b"Highlight" => AnnotationKind::Highlight,           // 12.5.6.10
            b"Underline" => AnnotationKind::Underline,           // 12.5.6.10
            b"Squiggly" => AnnotationKind::Squiggly,             // 12.5.6.10
            b"StrikeOut" => AnnotationKind::StrikeOut,           // 12.5.6.10
            b"Caret" => AnnotationKind::Caret,                   // 12.5.6.11
            b"Stamp" => AnnotationKind::Stamp,                   // 12.5.6.12
            b"Ink" => AnnotationKind::Ink,                       // 12.5.6.13
            b"Popup" => AnnotationKind::Popup,                   // 12.5.6.14
            b"FileAttachment" => AnnotationKind::FileAttachment, // 12.5.6.15
            b"Sound" => AnnotationKind::Sound,                   // 12.5.6.16
            b"Movie" => AnnotationKind::Movie,                   // 12.5.6.17
            b"Screen" => AnnotationKind::Screen,                 // 12.5.6.18
            b"Widget" => AnnotationKind::Widget,                 // 12.5.6.19
            b"PrinterMark" => AnnotationKind::PrinterMark,       // 12.5.6.20
            b"TrapNet" => AnnotationKind::TrapNet,               // 12.5.6.21
            b"Watermark" => AnnotationKind::Watermark,           // 12.5.6.22
            b"Redact" => AnnotationKind::Redact,                 // 12.5.6.23
            b"3D" => AnnotationKind::ThreeD,                     // 13.6.2
            // ISO 32000-2.
            b"Projection" => AnnotationKind::Projection, // 12.5.6.24
            b"RichMedia" => AnnotationKind::RichMedia,   // 13.7
            other => AnnotationKind::Other(String::from_utf8_lossy(other).into_owned()),
        }
    }
}

/// `/F`, the annotation flags (12.5.3, Table 165).
///
/// The raw integer with bit accessors, which is the shape
/// [`crate::Permissions`] already uses in this tree and for the same reason:
/// a file may set bits this build does not know, and a struct of booleans
/// loses them on the way through.
///
/// A stamp that is printed, and that nobody is to move or to change:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let mut stamp = Annotation::stamp((72.0, 700.0, 192.0, 740.0), "Approved");
/// stamp.flags = stamp.flags.with_print(true).with_locked(true).with_locked_contents(true);
/// let stamp = annotate::add(&mut editor, 0, &stamp)?;
///
/// let flags = annotate::read(&editor, stamp).ok_or("no stamp")?.flags;
/// assert!(flags.print() && flags.locked() && flags.locked_contents());
/// assert_eq!(flags.raw(), 4 + 128 + 512);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnnotationFlags {
    raw: i64,
}

impl AnnotationFlags {
    /// Wraps an `/F` value.
    ///
    /// ```
    /// # use tinker_pdf::AnnotationFlags;
    /// // Whether an annotation is seen on paper and on a screen, by its flags as a file has them.
    /// let is_seen = |raw: i64| {
    ///     let flags = AnnotationFlags::from_raw(raw);
    ///     let shown = !flags.hidden();
    ///     (shown && flags.print(), shown && !flags.no_view())
    /// };
    /// assert_eq!(is_seen(4), (true, true));
    /// assert_eq!(is_seen(4 + 32), (true, false));
    /// assert_eq!(is_seen(4 + 2), (false, false));
    /// ```
    #[must_use]
    pub const fn from_raw(raw: i64) -> AnnotationFlags {
        AnnotationFlags { raw }
    }

    /// `/F` exactly as stored.
    #[must_use]
    pub const fn raw(self) -> i64 {
        self.raw
    }

    /// Bit `n`, counting from 1 as Table 165 does.
    const fn bit(self, n: u32) -> bool {
        self.raw & (1 << (n - 1)) != 0
    }

    /// The same flags with bit `n` set or cleared.
    const fn with(self, n: u32, on: bool) -> AnnotationFlags {
        let bit = 1 << (n - 1);
        AnnotationFlags {
            raw: if on { self.raw | bit } else { self.raw & !bit },
        }
    }

    /// Bit 1: do not render an annotation whose subtype this reader does not
    /// know.
    #[must_use]
    pub const fn invisible(self) -> bool {
        self.bit(1)
    }

    /// Bit 2: do not render or print this annotation at all.
    #[must_use]
    pub const fn hidden(self) -> bool {
        self.bit(2)
    }

    /// Bit 3: print this annotation.
    #[must_use]
    pub const fn print(self) -> bool {
        self.bit(3)
    }

    /// Bit 4: do not scale the annotation with the page. A text annotation is not,
    /// whether or not it has this set (12.5.6.4).
    #[must_use]
    pub const fn no_zoom(self) -> bool {
        self.bit(4)
    }

    /// Bit 5: do not rotate the annotation with the page. A text annotation is not,
    /// whether or not it has this set (12.5.6.4).
    #[must_use]
    pub const fn no_rotate(self) -> bool {
        self.bit(5)
    }

    /// Bit 6: do not display on screen, but print if bit 3 says so.
    #[must_use]
    pub const fn no_view(self) -> bool {
        self.bit(6)
    }

    /// Bit 7: no user interaction, which is not the same as `/Ff` read-only.
    ///
    /// ```
    /// # use tinker_pdf::AnnotationFlags;
    /// // What a program lets its user do with an annotation: move it, and change what it says.
    /// let may = |flags: AnnotationFlags| {
    ///     let is_free = !flags.read_only();
    ///     (is_free && !flags.locked(), is_free && !flags.locked_contents())
    /// };
    /// let flags = AnnotationFlags::default();
    /// assert_eq!(may(flags.with_locked(true)), (false, true));
    /// assert_eq!(may(flags.with_locked_contents(true)), (true, false));
    /// assert_eq!(may(flags.with_read_only(true)), (false, false));
    /// ```
    #[must_use]
    pub const fn read_only(self) -> bool {
        self.bit(7)
    }

    /// Bit 8: the annotation's properties may not be edited.
    #[must_use]
    pub const fn locked(self) -> bool {
        self.bit(8)
    }

    /// Bit 9: toggle bit 6 when the annotation is selected.
    #[must_use]
    pub const fn toggle_no_view(self) -> bool {
        self.bit(9)
    }

    /// Bit 10: the annotation's contents may not be edited.
    #[must_use]
    pub const fn locked_contents(self) -> bool {
        self.bit(10)
    }

    /// The same flags with [`AnnotationFlags::invisible`] as `on` says.
    ///
    /// ```
    /// # use tinker_pdf::AnnotationFlags;
    /// // For an annotation of a program's own, in place of which no other reader is to draw a box.
    /// let flags = AnnotationFlags::default().with_invisible(true);
    /// assert!(flags.invisible());
    /// assert!(!flags.hidden(), "whoever knows it shows it");
    /// ```
    #[must_use]
    pub const fn with_invisible(self, on: bool) -> AnnotationFlags {
        self.with(1, on)
    }

    /// The same flags with [`AnnotationFlags::hidden`] as `on` says.
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(140.0, 60.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let stamp = Annotation::stamp((10.0, 10.0, 130.0, 50.0), "Draft");
    /// # let reference = annotate::add(&mut editor, 0, &stamp)?;
    /// // A stamp is taken out of sight, and is there to be shown again.
    /// let mut stamp = annotate::read(&editor, reference).ok_or("no stamp")?;
    /// stamp.flags = stamp.flags.with_hidden(true);
    /// annotate::update(&mut editor, reference, &stamp)?;
    /// let document = Document::open(editor.save(&Default::default()))?;
    /// let page = document.page(0).ok_or("no page")?;
    /// assert_eq!(page.annotations().len(), 1);
    /// let picture = page.render(&Default::default());
    /// assert!(picture.data.iter().all(|sample| *sample == 255), "all white");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub const fn with_hidden(self, on: bool) -> AnnotationFlags {
        self.with(2, on)
    }

    /// The same flags with [`AnnotationFlags::print`] as `on` says.
    #[must_use]
    pub const fn with_print(self, on: bool) -> AnnotationFlags {
        self.with(3, on)
    }

    /// The same flags with [`AnnotationFlags::no_zoom`] as `on` says.
    ///
    /// ```
    /// # use tinker_pdf::AnnotationFlags;
    /// // A label that is as large and as upright whatever its page is enlarged and turned by.
    /// let label = AnnotationFlags::default().with_no_zoom(true).with_no_rotate(true);
    /// let scale = |flags: AnnotationFlags, zoom: f64| if flags.no_zoom() { 1.0 } else { zoom };
    /// assert_eq!(scale(label, 4.0), 1.0);
    /// assert!(label.no_rotate());
    /// assert!(!label.with_no_rotate(false).no_rotate(), "turned with its page again");
    /// ```
    #[must_use]
    pub const fn with_no_zoom(self, on: bool) -> AnnotationFlags {
        self.with(4, on)
    }

    /// The same flags with [`AnnotationFlags::no_rotate`] as `on` says.
    #[must_use]
    pub const fn with_no_rotate(self, on: bool) -> AnnotationFlags {
        self.with(5, on)
    }

    /// The same flags with [`AnnotationFlags::no_view`] as `on` says.
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, RenderOptions, Usage};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(140.0, 60.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// // A mark for the printed copies alone.
    /// let mut mark = Annotation::stamp((10.0, 10.0, 130.0, 50.0), "Confidential");
    /// mark.flags = mark.flags.with_print(true).with_no_view(true);
    /// annotate::add(&mut editor, 0, &mark)?;
    /// let document = Document::open(editor.save(&Default::default()))?;
    /// let page = document.page(0).ok_or("no page")?;
    /// let is_seen = |usage: Usage| {
    ///     let options = RenderOptions { usage: Some(usage), ..RenderOptions::default() };
    ///     page.render(&options).data.iter().any(|sample| *sample != 255)
    /// };
    /// assert!(is_seen(Usage::Print) && !is_seen(Usage::View));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub const fn with_no_view(self, on: bool) -> AnnotationFlags {
        self.with(6, on)
    }

    /// The same flags with [`AnnotationFlags::read_only`] as `on` says.
    #[must_use]
    pub const fn with_read_only(self, on: bool) -> AnnotationFlags {
        self.with(7, on)
    }

    /// The same flags with [`AnnotationFlags::locked`] as `on` says.
    #[must_use]
    pub const fn with_locked(self, on: bool) -> AnnotationFlags {
        self.with(8, on)
    }

    /// The same flags with [`AnnotationFlags::toggle_no_view`] as `on` says.
    ///
    /// ```
    /// # use tinker_pdf::AnnotationFlags;
    /// // An answer that is seen for as long as it is pointed at.
    /// let flags = AnnotationFlags::default().with_no_view(true).with_toggle_no_view(true);
    /// let is_shown = |is_pointed_at: bool| {
    ///     let is_toggled = is_pointed_at && flags.toggle_no_view();
    ///     flags.no_view() == is_toggled
    /// };
    /// assert!(is_shown(true));
    /// assert!(!is_shown(false));
    /// ```
    #[must_use]
    pub const fn with_toggle_no_view(self, on: bool) -> AnnotationFlags {
        self.with(9, on)
    }

    /// The same flags with [`AnnotationFlags::locked_contents`] as `on` says.
    #[must_use]
    pub const fn with_locked_contents(self, on: bool) -> AnnotationFlags {
        self.with(10, on)
    }
}

/// The border an annotation is drawn with (12.5.4): `/BS` (Table 166) where
/// the annotation has one, and the older `/Border` array (Table 164) where it
/// does not — 12.5.2 has `/BS` supersede it.
///
/// A box round something that is dashed, and then one with round corners:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Border, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let mut square = Annotation::square((72.0, 600.0, 272.0, 700.0));
/// square.border = Some(Border::dashed(2.0, &[6.0, 3.0]));
/// let reference = annotate::add(&mut editor, 0, &square)?;
///
/// square = annotate::read(&editor, reference).ok_or("no square")?;
/// let border = square.border.as_ref().ok_or("no border")?;
/// assert_eq!((border.width, border.style.as_str()), (2.0, "D"));
/// square.border = Some(Border::solid(1.0).with_corner_radii(8.0, 8.0));
/// annotate::update(&mut editor, reference, &square)?;
/// # let read = annotate::read(&editor, reference).and_then(|square| square.border);
/// # assert_eq!(read, square.border);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Border {
    /// The width in units of default user space: `/BS /W`, or `/Border`'s
    /// third number. 1 by default, and 0 for no border.
    pub width: f64,
    /// `/BS /S`: `S` solid (the default), `D` dashed, `B` beveled, `I` inset,
    /// `U` underline. `/Border` has no style and reads as `S`, or `D` with a
    /// dash array.
    pub style: String,
    /// The dash array: `/BS /D`, `[3]` where a `/BS` has none (Table 166),
    /// which only the `D` style draws; or `/Border`'s optional fourth
    /// element, empty where it has none, for which Table 164 states no
    /// default.
    pub dash: Vec<f64>,
    /// `/Border`'s horizontal and vertical corner radii. `/BS` has none.
    pub corner_radii: Option<(f64, f64)>,
}

/// One of the forms an annotation is shown by (12.5.5): an entry of its appearance
/// dictionary (Table 168), or what that has for one of its states.
///
/// Whether an annotation is still shown by the form that it was given:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, AnnotationAppearance, AppearanceKind};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let stamp = Annotation::stamp((72.0, 700.0, 192.0, 740.0), "Approved");
/// # let stamp = annotate::add(&mut editor, 0, &stamp)?;
/// let mut read = annotate::read(&editor, stamp).ok_or("no stamp")?;
/// let AnnotationAppearance { kind, form, .. } = read.appearances[0];
/// assert_eq!(kind, AppearanceKind::Normal);
///
/// // Moved as it is, it is; and as another stamp it is not.
/// let has_it = |read: &Annotation| read.appearances == [AnnotationAppearance::new(kind, form)];
/// read.move_by(0.0, -100.0);
/// annotate::update(&mut editor, stamp, &read)?;
/// assert!(annotate::read(&editor, stamp).is_some_and(|read| has_it(&read)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AnnotationAppearance {
    /// When it is shown.
    pub kind: AppearanceKind,
    /// The state it is of, one of those [`Annotation::appearance_state`] chooses among.
    /// `None` for one that is shown whatever the state.
    pub state: Option<String>,
    /// The form XObject it is.
    pub form: ObjRef,
}

impl AnnotationAppearance {
    /// The form that is shown when `kind` says, whatever the annotation's state.
    #[must_use]
    pub fn new(kind: AppearanceKind, form: ObjRef) -> AnnotationAppearance {
        AnnotationAppearance {
            kind,
            state: None,
            form,
        }
    }
}

/// `/RC`, a markup annotation's rich text (Table 170): an XHTML body, as the
/// file carries it.
///
/// A note that has a word in bold, and what is read of it:
///
/// ```
/// # use tinker_pdf::rich_text::RichTextTree;
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, RichText};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let mut note = Annotation::text((72.0, 700.0, 92.0, 720.0), "Pay by Friday");
/// let rich = "<body xmlns='http://www.w3.org/1999/xhtml'><p>Pay by <b>Friday</b></p></body>";
/// note.rich_text = Some(RichText::Text(rich.to_string()));
/// let note = annotate::add(&mut editor, 0, &note)?;
///
/// let read = annotate::read(&editor, note).and_then(|note| note.rich_text);
/// let Some(RichText::Text(rich)) = read else { return Err("no rich text".into()) };
/// let tree = RichTextTree::read(&rich, None)?;
/// let paragraph = tree.children(tree.root()).next().ok_or("no paragraph")?;
/// let day = tree.children(paragraph).last().and_then(|day| tree.style(day));
/// assert_eq!(day.map(|style| style.weight), Some(700));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum RichText {
    /// A text string, decoded (7.9.2.2).
    Text(String),
    /// A text stream, by reference and **not decoded**: decoding it would add
    /// its warnings to [`crate::Document::warnings`], and a read must not
    /// change what the document reports. `Document::cos` reads it.
    Stream(ObjRef),
}

/// A page's annotations, and what the listing could not read (ruling 10).
///
/// [`crate::Page::annotation_list`]'s answer. The counts are how a cap names
/// what it dropped **in the value it returns** — the read changes nothing,
/// and the same page read twice says the same thing twice.
///
/// Every annotation of a page that has more of them than one listing reads:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, AnnotationList, Document, DocumentBuilder, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let note = Annotation::text((72.0, 700.0, 92.0, 720.0), "Check this.");
/// # let note = annotate::add(&mut editor, 0, &note)?;
/// # editor.set_entry("/Root/Pages/Kids/0/Annots", Object::Array(vec![Object::Ref(note); 5000]))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// let page = document.page(0).ok_or("no page")?;
/// let mut list: AnnotationList = page.annotation_list();
/// assert!(!list.is_complete());
/// assert_eq!((list.annotations.len(), list.dropped), (4096, 904));
///
/// let mut read = list.annotations.len();
/// while list.dropped > 0 {
///     list = page.annotations_from(read);
///     read += list.annotations.len();
/// }
/// assert_eq!(read, 5000);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct AnnotationList {
    /// One entry per `/Annots` entry read, in the array's order.
    pub annotations: Vec<Annotation>,
    /// How many `/Annots` entries past the listing's 4 096 were not read at all, which
    /// [`crate::Page::annotations_from`] reads.
    /// Zero for every page the corpus held when it was last measured, whose
    /// busiest carried 122.
    pub dropped: usize,
    /// How many of [`AnnotationList::annotations`] are
    /// [`Annotation::incomplete`]: listed, with an entry left unread because
    /// the page spent [`MAX_ANNOTATION_BYTES`].
    pub incomplete: usize,
}

impl AnnotationList {
    /// Whether every entry of `/Annots` was read whole.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.dropped == 0 && self.incomplete == 0
    }
}

/// One entry of a page's `/Annots` array, read (12.5.2).
///
/// The entries every annotation dictionary may carry (Table 164), the markup
/// entries (Table 170), and the family's own in [`Annotation::payload`]
/// (12.5.6's tables, one variant per family).
///
/// One is read ([`crate::Page::annotations`], [`crate::annotate::read`]) or made by
/// the constructor of its subtype — [`Annotation::line`], [`Annotation::stamp`] —
/// and its fields say the rest; [`crate::annotate::add`] writes it.
///
/// `#[non_exhaustive]`: it grows a field when a table does, without breaking a
/// caller.
///
/// What somebody says of a part of a drawing, with who said it and when:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Date, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let now = Date { year: 2026, month: 3, day: 2, hour: 9, ..Date::default() };
/// let mut circle = Annotation::circle((200.0, 400.0, 320.0, 480.0));
/// circle.title = Some("A. Clerk".to_string());
/// circle.contents = Some("This does not fit.".to_string());
/// circle.colour = Some(vec![1.0, 0.0, 0.0]);
/// assert!(circle.set_created(now) && circle.set_modified(now));
/// let reference = annotate::add(&mut editor, 0, &circle)?;
///
/// let read = annotate::read(&editor, reference).ok_or("no circle")?;
/// assert_eq!(read.contents.as_deref(), Some("This does not fit."));
/// assert_eq!(read.modified_date, Some(now));
/// assert!(read.has_appearance, "it was drawn as it was written");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Annotation {
    /// The annotation dictionary's own reference, or `None` when `/Annots`
    /// wrote it inline.
    pub reference: Option<ObjRef>,
    /// Which of 12.5.6's subtypes this is, or how it could not be typed.
    pub kind: AnnotationKind,
    /// `/Rect` as `(x0, y0, x1, y1)`, ordered so `x0 <= x1` and `y0 <= y1`.
    ///
    /// All zeros when `/Rect` is absent or unreadable, which 12.5.2 makes a
    /// malformed annotation — reported as a degenerate rectangle rather than
    /// by dropping the entry, so the list stays total. An annotation that its own
    /// points place and that is given none is written with the one it needs
    /// ([`crate::annotate::add`]). Of one that stands [`Annotation::turned`] it is the
    /// rectangle round it.
    pub rect: (f64, f64, f64, f64),
    /// How an annotation that its `/Rect` places stands turned in it, which the matrix
    /// of its normal appearance says (12.5.5). `None` for one that is upright, that is
    /// mirrored or drawn out of square, or that has no appearance, and for one that its
    /// own points place; [`Annotation::turn`] turns any.
    pub turned: Option<Turned>,
    /// `/Contents`: the text of a markup annotation, or the alternate
    /// description of one that has no text of its own (Table 164).
    ///
    /// Its paragraphs are separated by a carriage return (12.5.6.2), which is what
    /// a line feed is written as.
    ///
    /// For a pop-up whose `/Parent` is present this is the **parent's**
    /// `/Contents`, per 12.5.6.14.
    pub contents: Option<String>,
    /// `/T`: the markup annotation's author (Table 170).
    ///
    /// For a widget this is the field's partial name, which is why the field
    /// tree and not this is where a form is read from. Overridden by the
    /// parent for a pop-up, as `/Contents` is.
    pub title: Option<String>,
    /// `/M` exactly as the file wrote it, decoded as a text string.
    ///
    /// Text and not a date because Table 164 says so: `/M` *should* be a date
    /// string, and a reader "should be prepared to accept and display a
    /// string in any format". Carrying the text is the only lossless answer.
    /// Overridden by the parent for a pop-up.
    pub modified: Option<String>,
    /// `/M` parsed as a 7.9.4 date, when it is one.
    ///
    /// The convenience beside the fidelity. `None` where [`Self::modified`]
    /// is `Some` means the producer wrote something that is not a date, which
    /// is a fact about the file worth being able to see. It is read from the text
    /// and never written: [`Annotation::set_modified`] sets both.
    pub modified_date: Option<Date>,
    /// `/F` (12.5.3, Table 165).
    pub flags: AnnotationFlags,
    /// `/Popup`: the pop-up window this markup annotation opens (Table 170).
    ///
    /// The *reference*, not the pop-up's contents. Reading `/Contents`
    /// through this entry is the mistake 12.5.6.14 does not licence; see the
    /// module comment.
    pub popup: Option<ObjRef>,
    /// `/Parent`: for a pop-up, the markup annotation it belongs to
    /// (12.5.6.14); for a widget, the field dictionary it inherits from.
    pub parent: Option<ObjRef>,
    /// Whether `/AP` carries a normal appearance (12.5.5).
    ///
    /// Whether one exists, not what it draws — drawing is `annots.rs`'s job.
    pub has_appearance: bool,
    /// The appearances `/AP` has (Table 168): normal, rollover and down, and of each the
    /// states it has. Read and not written: [`crate::annotate::set_appearance`] and
    /// [`crate::annotate::remove_appearance`] change them.
    pub appearances: Vec<AnnotationAppearance>,
    /// `/AS`: which of the appearance's states is shown (12.5.5).
    pub appearance_state: Option<String>,
    /// `/NM`: a name unique among the page's annotations (Table 164).
    pub unique_name: Option<String>,
    /// `/C` (Table 164): the colour of the background when closed, the title
    /// bar of a pop-up, a link's border. Zero components (transparent), one
    /// (grey), three (RGB) or four (CMYK), as the file wrote them.
    pub colour: Option<Vec<f64>>,
    /// `/BS` or `/Border` (12.5.4).
    pub border: Option<Border>,
    /// `/CA`: the opacity the annotation is drawn at — a markup annotation's in
    /// Table 170, and any annotation's in ISO 32000-2, where it is that of what is
    /// stroked. `None` when the file says nothing, which is 1.0.
    pub opacity: Option<f64>,
    /// `/ca` (ISO 32000-2): the opacity of what is filled. `None` when the file
    /// says nothing, which is [`Annotation::opacity`].
    pub fill_opacity: Option<f64>,
    /// `/BM` (ISO 32000-2): the blend mode the annotation is painted onto the page
    /// with, one of 11.3.5's names. `None` when the file says nothing, which is
    /// `Normal`.
    pub blend_mode: Option<String>,
    /// `/OC`: the optional content group or membership dictionary that says when
    /// the annotation is shown (8.11).
    pub optional_content: Option<Linked>,
    /// `/Lang` (ISO 32000-2): the language of the annotation's text, over the
    /// document's.
    pub language: Option<String>,
    /// `/AF` (ISO 32000-2): the file specifications of the files associated with
    /// the annotation, which [`crate::Document::associated_files_of`] reads.
    pub associated_files: Vec<Linked>,
    /// `/StructParent`: the annotation's key in the structure tree's parent tree
    /// (14.7.4.4).
    pub struct_parent: Option<i64>,
    /// `/RC` (Table 170): rich text. Markup annotations only.
    pub rich_text: Option<RichText>,
    /// `/Subj` (Table 170): the subject. Markup annotations only.
    pub subject: Option<String>,
    /// `/CreationDate` (Table 170), as the file wrote it. Markup annotations
    /// only.
    pub created: Option<String>,
    /// [`Annotation::created`] parsed as a 7.9.4 date, when it is one. Read from
    /// the text and never written: [`Annotation::set_created`] sets both.
    pub created_date: Option<Date>,
    /// `/IRT` (Table 170): the annotation of the same page that this one replies to, or
    /// is grouped with. `None` for one whose `/IRT` refers to nothing, which is a comment
    /// of its own.
    pub in_reply_to: Option<ObjRef>,
    /// `/RT` (Table 170): `R` for a reply (the default when `/IRT` is
    /// present) or `Group`.
    pub reply_type: Option<String>,
    /// `/IT` (Table 170): the intent — `FreeTextCallout`, `LineArrow`,
    /// `PolygonCloud`, … Markup annotations only.
    pub intent: Option<String>,
    /// `/ExData` (Table 170): the external data dictionary the annotation's
    /// comment is about, a 3D artwork's or a map's. Markup annotations only.
    pub external_data: Option<Linked>,
    /// The family's own entries (12.5.6).
    pub payload: AnnotationPayload,
    /// Whether an entry was left unread because this page's listing spent
    /// [`MAX_ANNOTATION_BYTES`]. Every entry of an incomplete annotation that
    /// reads as absent may have been present; the rest were read whole.
    pub incomplete: bool,
}

/// Reads one page's `/Annots` from the entry at `first` on, in the array's own
/// order.
///
/// The returned list is the same length as what is left of the array there,
/// capped at `most` — [`MAX_ANNOTS`] for a listing; the list says how many
/// entries the cap left unread, and how many it read with an entry left out.
pub(crate) fn of_page(
    doc: &dyn Resolve,
    page: ObjRef,
    first: usize,
    most: usize,
) -> AnnotationList {
    let mut list = AnnotationList {
        annotations: Vec::new(),
        dropped: 0,
        incomplete: 0,
    };
    let annots = Annots::of(doc, page);
    let Some(entries) = annots.entries().get(first..) else {
        return list;
    };

    let mut read = Read::new(doc, MAX_ANNOTATION_BYTES);
    list.annotations = entries
        .iter()
        .take(most)
        .map(|entry| read_one(&mut read, entry))
        .collect();
    list.dropped = entries.len().saturating_sub(most);
    list.incomplete = list.annotations.iter().filter(|a| a.incomplete).count();
    list
}

/// The `/Annots` of a page, where it lies: any number of pages may have one, and it is not
/// copied for each.
pub(crate) struct Annots {
    /// The array where it is an object of its own, or else the page.
    holder: Arc<Object>,
    own: Option<ObjRef>,
    key: Name,
}

impl Annots {
    /// Those of the page that `page` names.
    pub(crate) fn of(doc: &dyn Resolve, page: ObjRef) -> Annots {
        Annots::within(doc, doc.resolve(&Object::Ref(page)))
    }

    /// Those that `holder` lists: a page, or what a file of form data says (Table 243).
    pub(crate) fn within(doc: &dyn Resolve, holder: Arc<Object>) -> Annots {
        let key = doc.intern(b"Annots");
        let list = holder.as_dict().and_then(|holder| holder.get(key));
        let own = list.and_then(|list| doc.object_named(list));
        let apart = own.map(|own| doc.resolve(&Object::Ref(own)));
        Annots {
            holder: apart.unwrap_or(holder),
            own,
            key,
        }
    }

    /// The object that the array is, where it is one of its own.
    pub(crate) fn object(&self) -> Option<ObjRef> {
        self.own
    }

    pub(crate) fn entries(&self) -> &[Object] {
        let own = self.holder.as_dict().and_then(|page| page.get(self.key));
        let list = own.unwrap_or(&self.holder);
        list.as_array().unwrap_or_default()
    }
}

/// The annotation `reference` names, read with a budget of its own, or `None` where
/// it names no dictionary.
pub(crate) fn of_reference(doc: &dyn Resolve, reference: ObjRef) -> Option<Annotation> {
    let annotation = of_entry(doc, &Object::Ref(reference));
    (annotation.kind != AnnotationKind::Unreadable).then_some(annotation)
}

/// The annotation that `entry` of a page's `/Annots` is, read with a budget of its own.
pub(crate) fn of_entry(doc: &dyn Resolve, entry: &Object) -> Annotation {
    read_one(&mut Read::new(doc, MAX_ANNOTATION_BYTES), entry)
}

/// The annotation that `entry` of a page's `/Annots` is, out of the budget of `read`.
pub(crate) fn read_one(read: &mut Read<'_>, entry: &Object) -> Annotation {
    let doc = read.doc;
    read.cut = false;
    let reference = doc.object_named(entry);
    // Read where it lies: any number of pages may list one annotation.
    let resolved = Looked::at(doc, entry);
    let Some(dict) = resolved.as_dict() else {
        return Annotation {
            reference,
            ..Annotation::new(
                AnnotationKind::Unreadable,
                (0.0, 0.0, 0.0, 0.0),
                AnnotationPayload::None,
            )
        };
    };

    let subtype = subtype_of(doc, dict);
    let kind = kind_named(subtype.as_deref());

    // 12.5.6.14 Table 183: a pop-up takes /Contents, /M and /T from its
    // parent. **Only a pop-up, and only through /Parent.** The `/Popup` entry
    // below points the other way and is never followed for text.
    let parent = match kind {
        AnnotationKind::Popup => parent_of(doc, dict),
        _ => None,
    };
    let parent = parent.as_deref().and_then(Object::as_dict);
    let text_source = parent.unwrap_or(dict);

    let modified = read.text(text_source, b"M");
    let markup = kind.is_markup();
    let created = if markup {
        read.text(dict, b"CreationDate")
    } else {
        None
    };
    let payload = match (&subtype, kind.is_covered()) {
        (Some(name), true) => read.payload(name, dict),
        _ => AnnotationPayload::None,
    };
    let appearances = read.appearances(dict);
    let mut annotation = Annotation {
        reference,
        rect: rect_of(doc, dict),
        turned: appearance::turned(doc, dict).as_ref().map(Turned::read),
        contents: read.text(text_source, b"Contents"),
        title: read.text(text_source, b"T"),
        modified_date: modified.as_deref().and_then(parse_date),
        modified,
        flags: AnnotationFlags::from_raw(
            Looked::key(doc, dict, doc.intern(b"F"))
                .as_int()
                .unwrap_or(0),
        ),
        popup: referred(doc, dict, b"Popup"),
        parent: referred(doc, dict, b"Parent"),
        has_appearance: appearances
            .iter()
            .any(|appearance| appearance.kind == AppearanceKind::Normal),
        appearances,
        appearance_state: read.name(dict, b"AS"),
        unique_name: read.text(dict, b"NM"),
        // 12.5.6.14 names `/C` among the entries a parent overrides.
        colour: read.colour(text_source, b"C"),
        border: border_of(read, dict),
        opacity: finite(doc, dict, b"CA"),
        fill_opacity: finite(doc, dict, b"ca"),
        blend_mode: read.name(dict, b"BM"),
        optional_content: read.linked(dict, b"OC"),
        language: read.text(dict, b"Lang"),
        associated_files: read.links(dict, b"AF"),
        struct_parent: Looked::key(doc, dict, doc.intern(b"StructParent")).as_int(),
        rich_text: if markup {
            rich_text_of(read, dict)
        } else {
            None
        },
        subject: if markup {
            read.text(dict, b"Subj")
        } else {
            None
        },
        created_date: created.as_deref().and_then(parse_date),
        created,
        in_reply_to: if markup {
            referred(doc, dict, b"IRT")
        } else {
            None
        },
        reply_type: if markup { read.name(dict, b"RT") } else { None },
        intent: if markup { read.name(dict, b"IT") } else { None },
        external_data: if markup {
            read.linked(dict, b"ExData")
        } else {
            None
        },
        payload,
        kind,
        incomplete: false,
    };
    annotation.incomplete = read.cut;
    annotation
}

/// The name of the subtype of an annotation, where it has one.
fn subtype_of(doc: &dyn Resolve, dict: &Dict) -> Option<Arc<[u8]>> {
    let name = Looked::key(doc, dict, doc.intern(b"Subtype")).as_name()?;
    doc.name_bytes(name)
}

fn kind_named(subtype: Option<&[u8]>) -> AnnotationKind {
    subtype.map_or(AnnotationKind::Unnamed, AnnotationKind::from_name)
}

/// What the annotation is that `dict` is.
pub(crate) fn kind_of(doc: &dyn Resolve, dict: &Dict) -> AnnotationKind {
    kind_named(subtype_of(doc, dict).as_deref())
}

/// The object an entry refers to. A reference to nothing is no entry (7.3.10): what
/// answers an annotation that is gone is a comment of its own.
fn referred(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Option<ObjRef> {
    let r = dict.get_ref(doc.intern(key))?;
    (!doc.resolve(&Object::Ref(r)).is_null()).then_some(r)
}

/// A number entry, where it is a finite one.
fn finite(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Option<f64> {
    Looked::key(doc, dict, doc.intern(key))
        .as_number()
        .filter(|n| n.is_finite())
}

/// `/BS`, or `/Border` where there is no `/BS` (12.5.4).
fn border_of(read: &mut Read<'_>, dict: &Dict) -> Option<Border> {
    let doc = read.doc;
    let style = Looked::key(doc, dict, doc.intern(b"BS"));
    if let Some(bs) = style.as_dict() {
        return Some(Border {
            width: Looked::key(doc, bs, doc.intern(b"W"))
                .as_number()
                .filter(|w| w.is_finite())
                .unwrap_or(1.0),
            style: read.name(bs, b"S").unwrap_or_else(|| "S".to_string()),
            dash: read
                .numbers(bs, b"D")
                .unwrap_or_else(|| vec![create::DASHES]),
            corner_radii: None,
        });
    }
    let border = Looked::key(doc, dict, doc.intern(b"Border"));
    let items = border.as_array()?;
    let number = |i: usize| {
        items
            .get(i)
            .and_then(|v| Looked::at(doc, v).as_number())
            .filter(|n| n.is_finite())
    };
    let (h, v, w) = (number(0)?, number(1)?, number(2)?);
    let dash = match items.get(3) {
        Some(dash) => read.numbers_of(dash).unwrap_or_default(),
        None => Vec::new(),
    };
    Some(Border {
        width: w,
        style: if dash.is_empty() { "S" } else { "D" }.to_string(),
        dash,
        corner_radii: Some((h, v)),
    })
}

/// `/RC`: a text string, decoded, or a stream, named (Table 170).
fn rich_text_of(read: &mut Read<'_>, dict: &Dict) -> Option<RichText> {
    match rich_stream(read.doc, dict) {
        Some(stream) => Some(RichText::Stream(stream)),
        None => read.text(dict, b"RC").map(RichText::Text),
    }
}

/// What `/RC` refers to where that is a stream.
pub(crate) fn rich_stream(doc: &dyn Resolve, dict: &Dict) -> Option<ObjRef> {
    let entry = dict.get(doc.intern(b"RC"))?;
    doc.stream_named(entry).and_then(|_| entry.as_objref())
}

/// The annotation a pop-up's `/Parent` names, a dictionary, if it names one.
///
/// Bounded and cycle-guarded: a file whose pop-up is its own parent, or whose
/// parent chain runs in a circle, costs a few hops and then falls back to the
/// pop-up's own entries.
fn parent_of(doc: &dyn Resolve, popup: &Dict) -> Option<Arc<Object>> {
    let mut seen: Vec<ObjRef> = Vec::new();
    let mut at = popup.get_ref(doc.intern(b"Parent"))?;
    for _ in 0..MAX_PARENT_HOPS {
        if seen.contains(&at) {
            return None;
        }
        seen.push(at);
        let object = doc.resolve(&Object::Ref(at));
        let dict = object.as_dict()?;
        // The parent of a pop-up is a markup annotation, which is not itself
        // a pop-up. A chain of pop-ups is a malformation; following it to the
        // end is the lenient reading and it terminates either way.
        let above = dict.get_ref(doc.intern(b"Parent"));
        if kind_of(doc, dict) != AnnotationKind::Popup {
            return Some(object);
        }
        at = above?;
    }
    None
}

/// `/Rect`, ordered (12.5.2 Table 164).
///
/// The clause says the rectangle "shall" be written with the lower-left
/// corner first and immediately adds that a reader should normalise it, which
/// is the same instruction 7.9.5 gives for every rectangle. Producers do get
/// it backwards.
pub(crate) fn rect_of(doc: &dyn Resolve, dict: &Dict) -> (f64, f64, f64, f64) {
    let value = Looked::key(doc, dict, doc.intern(b"Rect"));
    // Four or it is not a rectangle, and checked before anything is copied:
    // a `/Rect` of a million numbers shared by every annotation on the page
    // would otherwise be copied once per annotation.
    let Some(items) = value.as_array().filter(|items| items.len() == 4) else {
        return (0.0, 0.0, 0.0, 0.0);
    };
    let numbers: Vec<f64> = items
        .iter()
        .map(|item| Looked::at(doc, item).as_number().unwrap_or(f64::NAN))
        .collect();
    match numbers.as_slice() {
        [a, b, c, d] if numbers.iter().all(|n| n.is_finite()) => {
            (a.min(*c), b.min(*d), a.max(*c), b.max(*d))
        }
        _ => (0.0, 0.0, 0.0, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_content::PathSegment;
    use tinker_pdf_cos::Name;

    /// **ISO 32000-1 Table 169, transcribed a second time**, from the clause
    /// rather than from the code above, and compared against it.
    ///
    /// Twenty-six subtypes, plus the two ISO 32000-2 adds. The same
    /// twenty-six appear in `pdfa::annotations::STANDARD_TYPES`, transcribed
    /// independently for ISO 19005's exclusion lists; the two agreeing is the
    /// check the campaign's "transcribe every table twice" rule asks for.
    ///
    /// Adjudicated by the **standard's own table**, not by a round trip.
    #[test]
    fn every_subtype_the_standard_defines_is_covered() {
        let iso_32000_1 = [
            "Text",
            "Link",
            "FreeText",
            "Line",
            "Square",
            "Circle",
            "Polygon",
            "PolyLine",
            "Highlight",
            "Underline",
            "Squiggly",
            "StrikeOut",
            "Caret",
            "Stamp",
            "Ink",
            "Popup",
            "FileAttachment",
            "Sound",
            "Movie",
            "Screen",
            "Widget",
            "PrinterMark",
            "TrapNet",
            "Watermark",
            "3D",
            "Redact",
        ];
        assert_eq!(iso_32000_1.len(), 26, "Table 169 has twenty-six rows");

        let iso_32000_2 = ["Projection", "RichMedia"];

        for name in iso_32000_1.iter().chain(iso_32000_2.iter()) {
            let kind = AnnotationKind::from_name(name.as_bytes());
            assert!(kind.is_covered(), "/{name} is a subtype the model covers");
            assert_eq!(
                kind.as_name(),
                *name,
                "/{name} round-trips through the enum's own spelling"
            );
        }
    }

    /// A subtype no edition defines is **named**, not dropped, and reports
    /// itself as not covered.
    #[test]
    fn an_unknown_subtype_is_named_and_counted() {
        let kind = AnnotationKind::from_name(b"XfaWidget");
        assert_eq!(kind, AnnotationKind::Other("XfaWidget".to_string()));
        assert!(!kind.is_covered());
        assert_eq!(kind.as_name(), "XfaWidget");

        // 7.3.5: a name's identity is its bytes, so case matters.
        assert!(!AnnotationKind::from_name(b"widget").is_covered());
    }

    /// The list is total: as many entries out as `/Annots` had in, whatever
    /// was in them.
    ///
    /// Three entries, three answers, none of them dropped: a subtype the
    /// model does not cover, a dictionary with no subtype, and a reference to
    /// an object that is not there.
    #[test]
    fn nothing_in_annots_is_dropped() {
        let doc = page_with(
            "/Annots [20 0 R 21 0 R 99 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Fancy /Rect [0 0 1 1] >>\nendobj\n\
             21 0 obj\n<< /Type /Annot /Rect [0 0 1 1] >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots.len(), 3, "one entry out per entry in");
        assert_eq!(annots[0].kind, AnnotationKind::Other("Fancy".to_string()));
        assert_eq!(annots[1].kind, AnnotationKind::Unnamed);
        assert_eq!(annots[2].kind, AnnotationKind::Unreadable);
        assert!(annots.iter().all(|a| !a.kind.is_covered()));
    }

    /// The roadmap row's own exit criterion: `/Contents`, `/T` and `/M` come
    /// back.
    #[test]
    fn contents_title_and_modified_are_read() {
        let doc = page_with(
            "/Annots [20 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Text /Rect [10 20 30 40] \
             /Contents (a note) /T (Ada) /M (D:20260915120000Z) /F 4 >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots.len(), 1);
        let note = &annots[0];

        assert_eq!(note.kind, AnnotationKind::Text);
        assert!(note.kind.is_markup());
        assert_eq!(note.contents.as_deref(), Some("a note"));
        assert_eq!(note.title.as_deref(), Some("Ada"));
        assert_eq!(note.modified.as_deref(), Some("D:20260915120000Z"));
        assert_eq!(note.modified_date.expect("a date").year, 2026);
        assert_eq!(note.modified_date.expect("a date").month, 9);
        assert_eq!(note.rect, (10.0, 20.0, 30.0, 40.0));
        assert!(note.flags.print(), "/F 4 is bit 3, print");
        assert!(!note.flags.hidden());
    }

    /// ISO 32000-2 12.5.6.24: a projection is a markup annotation, and all it
    /// says is said by the entries those have.
    #[test]
    fn a_projection_has_the_markup_entries() {
        let doc = page_with(
            "/Annots [20 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Projection /Rect [0 0 10 10] /T (Ada) \
             /Subj (A section) /CA 0.5 /CreationDate (D:20260101) /RC (<p>rich</p>) \
             /IRT 20 0 R /RT /Group /IT /Section >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        let projection = &annots[0];
        assert_eq!(projection.kind, AnnotationKind::Projection);
        assert!(projection.kind.is_markup());
        assert_eq!(projection.title.as_deref(), Some("Ada"));
        assert_eq!(projection.subject.as_deref(), Some("A section"));
        assert_eq!(projection.opacity, Some(0.5));
        assert_eq!(projection.created.as_deref(), Some("D:20260101"));
        assert_eq!(
            projection.rich_text,
            Some(RichText::Text("<p>rich</p>".to_string()))
        );
        assert_eq!(projection.in_reply_to, Some(ObjRef::new(20, 0)));
        assert_eq!(projection.reply_type.as_deref(), Some("Group"));
        assert_eq!(projection.intent.as_deref(), Some("Section"));
    }

    /// 12.5.6.14 names `/C` beside `/Contents`, `/M` and `/T`: a pop-up's
    /// colour is its parent's too.
    #[test]
    fn a_popup_takes_its_colour_from_its_parent() {
        let doc = page_with(
            "/Annots [21 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Text /Rect [0 0 10 10] /C [0 0 1] >>\nendobj\n\
             21 0 obj\n<< /Type /Annot /Subtype /Popup /Rect [10 0 20 10] /C [1 0 0] \
             /Parent 20 0 R >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots[0].colour, Some(vec![0.0, 0.0, 1.0]));
    }

    /// **12.5.6.14, both directions.**
    ///
    /// The parent's `/Contents`, `/T` and `/M` override the pop-up's own; and
    /// the markup annotation's own `/Contents` is its own, never read through
    /// its `/Popup`.
    ///
    /// The second half is the injection: a reader that followed `/Popup` to
    /// find text would report the note's contents as `(the popup's own)` —
    /// which is why the fixture deliberately puts different text in both.
    #[test]
    fn a_popup_takes_its_text_from_its_parent_and_never_the_other_way() {
        let doc = page_with(
            "/Annots [20 0 R 21 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Text /Rect [0 0 10 10] \
             /Contents (the parent's text) /T (Ada) /M (D:20260101) /Popup 21 0 R >>\nendobj\n\
             21 0 obj\n<< /Type /Annot /Subtype /Popup /Rect [10 0 20 10] \
             /Contents (the popup's own) /T (Nobody) /M (D:19990101) /Parent 20 0 R >>\n\
             endobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots.len(), 2);

        let (note, popup) = (&annots[0], &annots[1]);
        assert_eq!(note.kind, AnnotationKind::Text);
        assert_eq!(popup.kind, AnnotationKind::Popup);

        // The markup annotation keeps its own text. Following /Popup would
        // give "the popup's own" here.
        assert_eq!(note.contents.as_deref(), Some("the parent's text"));
        assert_eq!(note.title.as_deref(), Some("Ada"));
        assert_eq!(note.modified.as_deref(), Some("D:20260101"));
        assert_eq!(note.popup.map(|r| r.num), Some(21));

        // The pop-up takes the parent's three entries, overriding its own.
        assert_eq!(popup.contents.as_deref(), Some("the parent's text"));
        assert_eq!(popup.title.as_deref(), Some("Ada"));
        assert_eq!(popup.modified.as_deref(), Some("D:20260101"));
        assert_eq!(popup.parent.map(|r| r.num), Some(20));
    }

    /// The parent is found through as many references as lead to it, as every
    /// other value is.
    #[test]
    fn a_popup_finds_its_parent_through_an_object_that_is_a_reference() {
        let doc = page_with(
            "/Annots [21 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Text /Rect [0 0 10 10] /Contents (Ada's) \
             >>\nendobj\n\
             21 0 obj\n<< /Type /Annot /Subtype /Popup /Rect [10 0 20 10] /Contents (mine) \
             /Parent 22 0 R >>\nendobj\n\
             22 0 obj\n20 0 R\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots[0].contents.as_deref(), Some("Ada's"));
    }

    /// A pop-up with no `/Parent` keeps its own entries: the override is
    /// conditional on the entry being there.
    #[test]
    fn a_parentless_popup_keeps_its_own_text() {
        let doc = page_with(
            "/Annots [21 0 R]",
            "21 0 obj\n<< /Type /Annot /Subtype /Popup /Rect [0 0 10 10] \
             /Contents (orphaned) >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots[0].contents.as_deref(), Some("orphaned"));
    }

    /// A pop-up whose parent chain runs in a circle terminates (ruling 1).
    #[test]
    fn a_popup_parent_cycle_terminates() {
        let doc = page_with(
            "/Annots [20 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Popup /Rect [0 0 10 10] \
             /Contents (mine) /Parent 21 0 R >>\nendobj\n\
             21 0 obj\n<< /Type /Annot /Subtype /Popup /Parent 20 0 R >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots.len(), 1);
        assert_eq!(annots[0].contents.as_deref(), Some("mine"));
    }

    /// A widget is one annotation among the rest, not the only one that comes
    /// back.
    ///
    /// Before this model the page-level view was `links()` and the form
    /// field tree, so a `/Square` on a page with a form was invisible from
    /// the facade. That is the injection `annotations_are_not_only_widgets`
    /// in `tests/facade_read.rs` re-creates.
    #[test]
    fn widgets_are_listed_beside_every_other_subtype() {
        let doc = page_with(
            "/Annots [20 0 R 21 0 R 22 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Widget /Rect [0 0 1 1] /T (field) >>\nendobj\n\
             21 0 obj\n<< /Type /Annot /Subtype /Square /Rect [0 0 1 1] >>\nendobj\n\
             22 0 obj\n<< /Type /Annot /Subtype /Link /Rect [0 0 1 1] >>\nendobj\n",
        );
        let kinds: Vec<AnnotationKind> = doc
            .page(0)
            .expect("a page")
            .annotations()
            .into_iter()
            .map(|a| a.kind)
            .collect();
        assert_eq!(
            kinds,
            vec![
                AnnotationKind::Widget,
                AnnotationKind::Square,
                AnnotationKind::Link
            ]
        );
    }

    /// 12.5.2 / 7.9.5: a rectangle written the wrong way round is normalised
    /// rather than reported as negative.
    #[test]
    fn a_reversed_rectangle_is_ordered() {
        let doc = page_with(
            "/Annots [20 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Square /Rect [30 40 10 20] >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots[0].rect, (10.0, 20.0, 30.0, 40.0));
    }

    /// `/M` that is not a date is carried as text, and says so by parsing to
    /// `None`.
    #[test]
    fn a_modified_entry_that_is_not_a_date_is_still_text() {
        let doc = page_with(
            "/Annots [20 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Text /Rect [0 0 1 1] \
             /M (last Tuesday) >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots[0].modified.as_deref(), Some("last Tuesday"));
        assert_eq!(annots[0].modified_date, None);
    }

    /// 12.5.3 Table 165, bit by bit.
    #[test]
    fn the_flag_bits_are_table_165s() {
        let hidden = AnnotationFlags::from_raw(2);
        assert!(hidden.hidden() && !hidden.print() && !hidden.invisible());

        let print_no_view = AnnotationFlags::from_raw(4 | 32);
        assert!(print_no_view.print() && print_no_view.no_view());
        assert!(!print_no_view.hidden());

        let locked = AnnotationFlags::from_raw(1 << 9);
        assert!(locked.locked_contents(), "bit 10");
        assert_eq!(locked.raw(), 512, "the raw value survives");
    }

    /// Ruling 1: a hostile `/Annots` cannot make the list grow without bound.
    ///
    /// **This fixture exists because its absence was a hole.** Raising
    /// [`MAX_ANNOTS`] to `usize::MAX` — the whole of ruling 1's bound on this
    /// path, gone — failed nothing in the crate: every other fixture here
    /// carries five annotations or fewer, and none of them is large enough to
    /// reach the cap. The census cannot reach it either, the corpus's largest
    /// page being 122.
    ///
    /// It pins the truncation as well as the bound, and since September 2026
    /// the count: the entries past the cap are dropped, and
    /// [`AnnotationList::dropped`] says how many — see [`MAX_ANNOTS`] for why
    /// that is in the returned value rather than on `Document::warnings`,
    /// which this test also holds unchanged.
    ///
    /// **The sizes are literals on purpose.** A fixture sized from the
    /// constant it is meant to pin grows along with it: written as
    /// `repeat(MAX_ANNOTS + 1)` and `assert_eq!(len, MAX_ANNOTS)` this test
    /// passed with the cap raised to a hundred thousand, because the array
    /// grew to a hundred thousand and one. The bound's *value* is the
    /// contract, so it is spelled out and the constant is checked against it.
    #[test]
    fn a_hostile_annots_array_is_capped() {
        let entries = "<< /Subtype /Square >> ".repeat(4099);
        let doc = page_with(&format!("/Annots [{entries}]"), "");
        let warnings = doc.warnings().len();
        let list = doc.page(0).expect("a page").annotation_list();
        let annotations = &list.annotations;

        assert_eq!(
            annotations.len(),
            4096,
            "4 099 entries went in and ruling 1's bound is 4 096"
        );
        assert_eq!(MAX_ANNOTS, 4096, "and that bound is this constant");
        assert_eq!(list.dropped, 3, "and the list says how many it left out");
        assert!(!list.is_complete());
        assert!(
            annotations.iter().all(|a| a.kind == AnnotationKind::Square),
            "the entries kept are the array's own, read normally"
        );
        assert_eq!(
            doc.page(0).expect("a page").annotations().len(),
            4096,
            "`annotations()` is the same list"
        );
        assert_eq!(
            doc.warnings().len(),
            warnings,
            "and reading it, twice, told the document nothing"
        );
    }

    /// A page of more than a listing holds is read a listing at a time, each from where the
    /// one before it ended.
    #[test]
    fn a_long_list_is_read_on() {
        let entries = "<< /Subtype /Square >> ".repeat(4096) + "<< /Subtype /Circle >> 7";
        let doc = page_with(&format!("/Annots [{entries}]"), "");
        let page = doc.page(0).expect("a page");
        assert_eq!(page.annotations_from(0), page.annotation_list());
        for (first, listed, dropped) in [
            (0, 4096, 2),
            (1, 4096, 1),
            (2, 4096, 0),
            (4096, 2, 0),
            (4098, 0, 0),
            (usize::MAX, 0, 0),
        ] {
            let list = page.annotations_from(first);
            let found = (list.annotations.len(), list.dropped);
            assert_eq!(found, (listed, dropped), "from {first}");
        }
        let last = page.annotations_from(4096).annotations;
        let kinds: Vec<&AnnotationKind> = last.iter().map(|one| &one.kind).collect();
        assert_eq!(
            kinds,
            [&AnnotationKind::Circle, &AnnotationKind::Unreadable]
        );
    }

    /// Ruling 1 for the copies: four thousand annotations naming one shared
    /// `/InkList` of 4 096 numbers ask for 128 MiB of copies, past
    /// [`MAX_ANNOTATION_BYTES`]. The listing stops copying when the budget is
    /// spent, and says so on each annotation it cut and in the count.
    ///
    /// The sizes are literals for `a_hostile_annots_array_is_capped`'s
    /// reason, and the constant is checked against the one this is built to
    /// exceed.
    #[test]
    fn a_listing_past_its_copy_budget_says_what_it_cut() {
        let path = "1 2 ".repeat(2048);
        let entries = "<< /Subtype /Ink /Rect [0 0 1 1] /InkList [20 0 R] >> ".repeat(4096);
        let doc = page_with(
            &format!("/Annots [{entries}]"),
            &format!("20 0 obj\n[{path}]\nendobj\n"),
        );
        assert_eq!(
            MAX_ANNOTATION_BYTES,
            64 << 20,
            "the cap this is sized against"
        );
        let warnings = doc.warnings().len();
        let list = doc.page(0).expect("a page").annotation_list();

        assert_eq!(list.annotations.len(), 4096, "every entry is still listed");
        assert_eq!(list.dropped, 0);
        // 2 048 annotations' strokes fit in 64 MiB at 32 KiB each (4 096
        // numbers of eight bytes, and eight for the one path), less the one
        // the outer arrays' charges push over.
        assert!(
            list.incomplete > 2000 && list.incomplete < 2100,
            "about half were cut: {}",
            list.incomplete
        );
        let first = &list.annotations[0];
        assert!(!first.incomplete);
        assert!(matches!(
            &first.payload,
            AnnotationPayload::Ink { strokes, .. }
                if strokes.len() == 1 && strokes[0].len() == 2048
        ));
        let last = &list.annotations[4095];
        assert!(last.incomplete, "the last one lost its strokes and says so");
        assert!(matches!(
            &last.payload,
            AnnotationPayload::Ink { strokes, .. } if strokes.is_empty()
        ));
        assert_eq!(doc.warnings().len(), warnings);
    }

    /// 12.5.5, Table 168: every form of `/AP` is listed, under what it is shown for and
    /// the state it is of; what is no stream is none.
    #[test]
    fn every_appearance_is_listed() {
        let doc = page_with(
            "/Annots [20 0 R 21 0 R 22 0 R 23 0 R]",
            "20 0 obj\n<< /Subtype /Widget /Rect [0 0 1 1] /AP << /D 31 0 R /N 30 0 R >> >>\n\
             endobj\n\
             21 0 obj\n<< /Subtype /Widget /Rect [0 0 1 1] /AS /Off /AP 24 0 R >>\nendobj\n\
             22 0 obj\n<< /Subtype /Widget /Rect [0 0 1 1] \
             /AP << /N 99 0 R /R << /On 32 0 R /Off 1 0 R >> >> >>\nendobj\n\
             23 0 obj\n<< /Subtype /Widget /Rect [0 0 1 1] /AP [30 0 R] >>\nendobj\n\
             24 0 obj\n<< /R 32 0 R /N 25 0 R /D << /On#20it 31 0 R >> >>\nendobj\n\
             25 0 obj\n<< /Off 30 0 R /On#20it 31 0 R /Null null >>\nendobj\n\
             30 0 obj\n<< /Length 1 >>\nstream\nn\nendstream\nendobj\n\
             31 0 obj\n<< /Length 1 >>\nstream\nn\nendstream\nendobj\n\
             32 0 obj\n<< /Length 1 >>\nstream\nn\nendstream\nendobj\n",
        );
        use AppearanceKind::{Down, Normal, Rollover};
        let wanted: [&[_]; 4] = [
            &[(Normal, None, 30), (Down, None, 31)],
            &[
                (Normal, Some("Off"), 30),
                (Normal, Some("On it"), 31),
                (Rollover, None, 32),
                (Down, Some("On it"), 31),
            ],
            &[(Rollover, Some("On"), 32)],
            &[],
        ];
        let annotations = doc.page(0).expect("a page").annotations();
        assert_eq!(annotations.len(), wanted.len());
        for (annotation, wanted) in annotations.iter().zip(wanted) {
            let listed: Vec<_> = annotation
                .appearances
                .iter()
                .map(|one| (one.kind, one.state.as_deref(), one.form.num))
                .collect();
            assert_eq!(listed, wanted);
            let normal = wanted.iter().any(|(kind, ..)| *kind == Normal);
            assert_eq!(annotation.has_appearance, normal);
            assert!(!annotation.incomplete);
        }
    }

    /// Ruling 1 for them too: four thousand annotations that share one dictionary of four
    /// thousand states are read as far as [`MAX_ANNOTATION_BYTES`] goes, whatever the
    /// states refer to.
    #[test]
    fn a_shared_dictionary_of_states_is_read_within_the_budget() {
        for state in ["30 0 R", "null"] {
            let states: String = (0..4096).map(|name| format!("/{name} {state} ")).collect();
            let entries = "<< /Subtype /Widget /AP << /N 20 0 R >> >> ".repeat(4096);
            let doc = page_with(
                &format!("/Annots [{entries}]"),
                &format!(
                    "20 0 obj\n<< {states} >>\nendobj\n\
                     30 0 obj\n<< /Length 1 >>\nstream\nn\nendstream\nendobj\n"
                ),
            );
            let list = doc.page(0).expect("a page").annotation_list();
            assert_eq!(list.annotations.len(), 4096);
            let read = list.annotations.iter().map(|one| one.appearances.len());
            let read = read.sum::<usize>() * size_of::<AnnotationAppearance>();
            assert!(read <= MAX_ANNOTATION_BYTES);
            assert!(!list.annotations[0].incomplete && list.annotations[4095].incomplete);
            assert!(list.incomplete > 2048, "{} were cut", list.incomplete);
        }
    }

    /// The common entries this model reads beside the payload (Table 164,
    /// Table 170, 12.5.4).
    #[test]
    fn the_common_and_markup_entries_are_read() {
        let doc = page_with(
            "/Annots [20 0 R 21 0 R 22 0 R]",
            "20 0 obj\n<< /Type /Annot /Subtype /Square /Rect [0 0 10 10] /NM (sq-1) \
             /C [1 0 0] /BS << /W 2 /S /D /D [3 1] >> /CA 0.5 /Subj (Review) \
             /RC (<body>rich</body>) /CreationDate (D:20260102030405Z) \
             /IRT 21 0 R /RT /Group /IT /SquareCloud /AS /N >>\nendobj\n\
             21 0 obj\n<< /Type /Annot /Subtype /Link /Rect [0 0 1 1] \
             /Border [2 3 1.5 [4 2]] /C [] /CA 0.25 >>\nendobj\n\
             22 0 obj\n<< /Type /Annot /Subtype /FreeText /Rect [0 0 1 1] /DA (/Helv 9 Tf) \
             /RC 23 0 R >>\nendobj\n\
             23 0 obj\n<< /Length 4 >>\nstream\n<p/>\nendstream\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        let square = &annots[0];
        assert_eq!(square.unique_name.as_deref(), Some("sq-1"));
        assert_eq!(square.appearance_state.as_deref(), Some("N"));
        assert_eq!(square.colour, Some(vec![1.0, 0.0, 0.0]));
        assert_eq!(
            square.border,
            Some(Border {
                width: 2.0,
                style: "D".into(),
                dash: vec![3.0, 1.0],
                corner_radii: None,
            })
        );
        assert_eq!(square.opacity, Some(0.5));
        assert_eq!(square.subject.as_deref(), Some("Review"));
        assert_eq!(
            square.rich_text,
            Some(RichText::Text("<body>rich</body>".into()))
        );
        assert_eq!(square.created.as_deref(), Some("D:20260102030405Z"));
        assert_eq!(square.created_date.map(|d| d.year), Some(2026));
        assert_eq!(square.in_reply_to.map(|r| r.num), Some(21));
        assert_eq!(square.reply_type.as_deref(), Some("Group"));
        assert_eq!(square.intent.as_deref(), Some("SquareCloud"));
        assert!(!square.incomplete);

        let link = &annots[1];
        assert_eq!(link.colour, Some(Vec::new()), "an empty /C is transparent");
        assert_eq!(
            link.border,
            Some(Border {
                width: 1.5,
                style: "D".into(),
                dash: vec![4.0, 2.0],
                corner_radii: Some((2.0, 3.0)),
            }),
            "the legacy /Border, with its dash array"
        );
        assert_eq!(
            link.opacity,
            Some(0.25),
            "ISO 32000-2's Table 166 has every annotation have a /CA"
        );

        // A stream `/RC` is named, not decoded.
        assert_eq!(
            annots[2].rich_text,
            Some(RichText::Stream(ObjRef::new(23, 0)))
        );
    }

    /// **Every family's payload**, one annotation each, against its table.
    ///
    /// The values are chosen so that a default and a read cannot be confused
    /// — every entry the table defaults is given something else here — and
    /// a second page of each family with nothing but `/Subtype` and `/Rect`
    /// checks the defaults themselves.
    #[test]
    fn every_family_payload_is_read() {
        let objects = "\
20 0 obj\n<< /Subtype /Text /Rect [0 0 1 1] /Open true /Name /Key /State (Accepted) /StateModel (Review) >>\nendobj\n\
21 0 obj\n<< /Subtype /Link /Rect [0 0 1 1] /H /P /QuadPoints [0 10 20 10 0 0 20 0] >>\nendobj\n\
22 0 obj\n<< /Subtype /FreeText /Rect [0 0 1 1] /DA (/Helv 12 Tf 0 g) /Q 2 /DS (font: 12pt) /CL [1 2 3 4 5 6] /BE << /S /C /I 1 >> /RD [1 2 3 4] /LE /OpenArrow >>\nendobj\n\
23 0 obj\n<< /Subtype /Line /Rect [0 0 1 1] /L [1 2 30 40] /LE [/Circle /ClosedArrow] /IC [0 1 0] /LL 5 /LLE 2 /LLO 1 /Cap true /CP /Top /CO [3 4] >>\nendobj\n\
24 0 obj\n<< /Subtype /Circle /Rect [0 0 1 1] /IC [0.5] /BE << /S /C >> /RD [1 1 1 1] >>\nendobj\n\
25 0 obj\n<< /Subtype /PolyLine /Rect [0 0 1 1] /Vertices [0 0 10 10 20 0] /LE [/Butt /Slash] /IC [0 0 0 1] >>\nendobj\n\
26 0 obj\n<< /Subtype /Squiggly /Rect [0 0 1 1] /QuadPoints [0 10 20 10 0 0 20 0 30 10 40 10 30 0 40 0] >>\nendobj\n\
27 0 obj\n<< /Subtype /Caret /Rect [0 0 1 1] /RD [0 1 0 1] /Sy /P >>\nendobj\n\
28 0 obj\n<< /Subtype /Stamp /Rect [0 0 1 1] /Name /Approved >>\nendobj\n\
29 0 obj\n<< /Subtype /Ink /Rect [0 0 1 1] /InkList [[0 0 1 1 2 2] [5 5 6 6]] >>\nendobj\n\
30 0 obj\n<< /Subtype /Popup /Rect [0 0 1 1] /Open true >>\nendobj\n\
31 0 obj\n<< /Subtype /FileAttachment /Rect [0 0 1 1] /Name /Paperclip /FS << /Type /Filespec /F (data.csv) /UF (data \\(1\\).csv) /Desc (the data) /EF << /F 50 0 R >> >> >>\nendobj\n\
32 0 obj\n<< /Subtype /Sound /Rect [0 0 1 1] /Sound 51 0 R /Name /Mic >>\nendobj\n\
33 0 obj\n<< /Subtype /Movie /Rect [0 0 1 1] /T (Trailer) /Movie << /F (clip.mov) >> >>\nendobj\n\
34 0 obj\n<< /Subtype /Screen /Rect [0 0 1 1] /T (Player) /A << /S /Rendition >> >>\nendobj\n\
35 0 obj\n<< /Subtype /Widget /Rect [0 0 1 1] /H /O /MK << /BC [0] >> >>\nendobj\n\
36 0 obj\n<< /Subtype /PrinterMark /Rect [0 0 1 1] /MN /ColorBar >>\nendobj\n\
37 0 obj\n<< /Subtype /TrapNet /Rect [0 0 1 1] /LastModified (D:20260101) >>\nendobj\n\
38 0 obj\n<< /Subtype /Watermark /Rect [0 0 1 1] /FixedPrint << /Type /FixedPrint >> >>\nendobj\n\
39 0 obj\n<< /Subtype /Redact /Rect [0 0 1 1] /QuadPoints [0 10 20 10 0 0 20 0] /IC [0 0 0] /RO 52 0 R /OverlayText (REDACTED) /Repeat true /DA (/Helv 8 Tf) /Q 1 >>\nendobj\n\
40 0 obj\n<< /Subtype /3D /Rect [0 0 1 1] /3DD 53 0 R >>\nendobj\n\
41 0 obj\n<< /Subtype /Projection /Rect [0 0 1 1] >>\nendobj\n\
42 0 obj\n<< /Subtype /RichMedia /Rect [0 0 1 1] /RichMediaContent << /Assets << >> >> /RichMediaSettings 54 0 R >>\nendobj\n\
43 0 obj\n<< /Subtype /Polygon /Rect [0 0 1 1] /Vertices [0 0 10 0 5 5] /LE [/Slash /Slash] >>\nendobj\n\
50 0 obj\n<< /Type /EmbeddedFile /Length 3 >>\nstream\na,b\nendstream\nendobj\n\
51 0 obj\n<< /Type /Sound /R 8000 /Length 1 >>\nstream\n\x00\nendstream\nendobj\n\
52 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] /Length 0 >>\nstream\n\nendstream\nendobj\n\
53 0 obj\n<< /Type /3D /Subtype /U3D /Length 0 >>\nstream\n\nendstream\nendobj\n\
54 0 obj\n<< /Type /RichMediaSettings >>\nendobj\n";
        let refs: String = (20..=43).map(|n| format!("{n} 0 R ")).collect();
        let doc = page_with(&format!("/Annots [{refs}]"), objects);
        let annots = doc.page(0).expect("a page").annotations();
        assert_eq!(annots.len(), 24);
        assert!(annots.iter().all(|a| !a.incomplete));
        let payload = |i: usize| annots[i].payload.clone();

        assert_eq!(
            payload(0),
            AnnotationPayload::Text {
                open: true,
                icon: "Key".into(),
                state: Some("Accepted".into()),
                state_model: Some("Review".into()),
            }
        );
        assert_eq!(
            payload(1),
            AnnotationPayload::Link {
                highlight: "P".into(),
                quads: vec![[0.0, 10.0, 20.0, 10.0, 0.0, 0.0, 20.0, 0.0]],
            }
        );
        assert_eq!(
            payload(2),
            AnnotationPayload::FreeText {
                default_appearance: Some("/Helv 12 Tf 0 g".into()),
                quadding: 2,
                default_style: Some("font: 12pt".into()),
                callout: vec![(1.0, 2.0), (3.0, 4.0), (5.0, 6.0)],
                border_effect: Some(BorderEffect {
                    style: "C".into(),
                    intensity: 1.0,
                }),
                rect_differences: Some([1.0, 2.0, 3.0, 4.0]),
                line_ending: "OpenArrow".into(),
            }
        );
        assert_eq!(
            payload(3),
            AnnotationPayload::Line {
                line: Some(((1.0, 2.0), (30.0, 40.0))),
                endings: ("Circle".into(), "ClosedArrow".into()),
                interior_colour: Some(vec![0.0, 1.0, 0.0]),
                leader_length: 5.0,
                leader_extension: 2.0,
                leader_offset: 1.0,
                caption: true,
                caption_position: "Top".into(),
                caption_offset: Some((3.0, 4.0)),
            }
        );
        assert_eq!(
            payload(4),
            AnnotationPayload::Shape {
                interior_colour: Some(vec![0.5]),
                border_effect: Some(BorderEffect {
                    style: "C".into(),
                    intensity: 0.0,
                }),
                rect_differences: Some([1.0; 4]),
            }
        );
        assert_eq!(
            payload(5),
            AnnotationPayload::Polygon {
                vertices: vec![(0.0, 0.0), (10.0, 10.0), (20.0, 0.0)],
                path: Vec::new(),
                endings: ("Butt".into(), "Slash".into()),
                interior_colour: Some(vec![0.0, 0.0, 0.0, 1.0]),
                border_effect: None,
            }
        );
        assert_eq!(
            payload(6),
            AnnotationPayload::TextMarkup {
                quads: vec![
                    [0.0, 10.0, 20.0, 10.0, 0.0, 0.0, 20.0, 0.0],
                    [30.0, 10.0, 40.0, 10.0, 30.0, 0.0, 40.0, 0.0],
                ],
            }
        );
        assert_eq!(
            payload(7),
            AnnotationPayload::Caret {
                rect_differences: Some([0.0, 1.0, 0.0, 1.0]),
                symbol: "P".into(),
            }
        );
        assert_eq!(
            payload(8),
            AnnotationPayload::Stamp {
                icon: "Approved".into()
            }
        );
        assert_eq!(
            payload(9),
            AnnotationPayload::Ink {
                strokes: vec![
                    vec![(0.0, 0.0), (1.0, 1.0), (2.0, 2.0)],
                    vec![(5.0, 5.0), (6.0, 6.0)],
                ],
                path: Vec::new(),
            }
        );
        assert_eq!(payload(10), AnnotationPayload::Popup { open: true });
        assert_eq!(
            payload(11),
            AnnotationPayload::FileAttachment {
                file: Some(FileSpec {
                    name: Some("data (1).csv".into()),
                    description: Some("the data".into()),
                    embedded: Some(ObjRef::new(50, 0)),
                }),
                icon: "Paperclip".into(),
            },
            "/UF before /F (7.11.3)"
        );
        assert_eq!(
            payload(12),
            AnnotationPayload::Sound {
                sound: Some(Linked::Object(ObjRef::new(51, 0))),
                icon: "Mic".into(),
            }
        );
        assert_eq!(
            payload(13),
            AnnotationPayload::Movie {
                title: Some("Trailer".into()),
                movie: Some(Linked::Direct),
                file: Some(FileSpec {
                    name: Some("clip.mov".into()),
                    description: None,
                    embedded: None,
                }),
            }
        );
        assert_eq!(
            payload(14),
            AnnotationPayload::Screen {
                title: Some("Player".into()),
                has_action: true,
            }
        );
        assert_eq!(
            payload(15),
            AnnotationPayload::Widget {
                highlight: "O".into(),
                has_characteristics: true,
                has_action: false,
            }
        );
        assert_eq!(
            payload(16),
            AnnotationPayload::PrinterMark {
                name: Some("ColorBar".into())
            }
        );
        assert_eq!(
            payload(17),
            AnnotationPayload::TrapNet {
                last_modified: Some("D:20260101".into()),
                has_version: false,
            }
        );
        assert_eq!(
            payload(18),
            AnnotationPayload::Watermark { fixed_print: true }
        );
        assert_eq!(
            payload(19),
            AnnotationPayload::Redact {
                quads: vec![[0.0, 10.0, 20.0, 10.0, 0.0, 0.0, 20.0, 0.0]],
                interior_colour: Some(vec![0.0, 0.0, 0.0]),
                overlay: Some(Linked::Object(ObjRef::new(52, 0))),
                overlay_text: Some("REDACTED".into()),
                repeat: true,
                default_appearance: Some("/Helv 8 Tf".into()),
                quadding: 1,
            }
        );
        assert_eq!(
            payload(20),
            AnnotationPayload::ThreeD {
                artwork: Some(Linked::Object(ObjRef::new(53, 0)))
            }
        );
        assert_eq!(payload(21), AnnotationPayload::Projection);
        assert_eq!(
            payload(22),
            AnnotationPayload::RichMedia {
                content: Some(Linked::Direct),
                settings: Some(Linked::Object(ObjRef::new(54, 0))),
            }
        );
        assert_eq!(
            payload(23),
            AnnotationPayload::Polygon {
                vertices: vec![(0.0, 0.0), (10.0, 0.0), (5.0, 5.0)],
                path: Vec::new(),
                endings: ("None".into(), "None".into()),
                interior_colour: None,
                border_effect: None,
            },
            "a polygon has no ends, whatever /LE says"
        );

        // Every family whose table requires something carries it here.
        for a in &annots {
            assert_ne!(
                a.payload.carries_required(),
                Some(false),
                "{}",
                a.payload.family()
            );
        }
        let families: std::collections::BTreeSet<&str> =
            annots.iter().map(|a| a.payload.family()).collect();
        assert_eq!(families.len(), 23, "one variant per 12.5.6 family");
    }

    /// Each table's defaults, read off annotations that carry nothing but
    /// `/Subtype` and `/Rect` — and the required entries' absence, which
    /// [`AnnotationPayload::carries_required`] reports.
    #[test]
    fn each_family_reads_its_tables_defaults() {
        let subtypes = [
            "Text",
            "Link",
            "FreeText",
            "Line",
            "Square",
            "Polygon",
            "PolyLine",
            "Highlight",
            "Caret",
            "Stamp",
            "Ink",
            "Popup",
            "FileAttachment",
            "Sound",
            "Movie",
            "Screen",
            "Widget",
            "PrinterMark",
            "TrapNet",
            "Watermark",
            "Redact",
            "3D",
            "Projection",
            "RichMedia",
        ];
        let entries: String = subtypes
            .iter()
            .map(|s| format!("<< /Subtype /{s} /Rect [0 0 1 1] >> "))
            .collect();
        let doc = page_with(&format!("/Annots [{entries}]"), "");
        let annots = doc.page(0).expect("a page").annotations();
        let by = |subtype: &str| {
            annots
                .iter()
                .find(|a| a.kind.as_name() == subtype)
                .map(|a| a.payload.clone())
                .expect("listed")
        };
        assert!(matches!(
            by("Text"),
            AnnotationPayload::Text { open: false, ref icon, state: None, .. } if icon == "Note"
        ));
        assert!(
            matches!(by("Link"), AnnotationPayload::Link { ref highlight, .. } if highlight == "I")
        );
        assert!(matches!(
            by("FreeText"),
            AnnotationPayload::FreeText { quadding: 0, ref line_ending, .. } if line_ending == "None"
        ));
        assert!(matches!(
            by("Line"),
            AnnotationPayload::Line { ref endings, ref caption_position, caption: false, .. }
                if endings.0 == "None" && endings.1 == "None" && caption_position == "Inline"
        ));
        assert!(
            matches!(
                by("Line"),
                AnnotationPayload::Line {
                    caption_offset: Some((0.0, 0.0)),
                    ..
                }
            ),
            "Table 175: no /CO is [0 0]"
        );
        assert!(
            matches!(by("Caret"), AnnotationPayload::Caret { ref symbol, .. } if symbol == "None")
        );
        assert!(matches!(by("Stamp"), AnnotationPayload::Stamp { ref icon } if icon == "Draft"));
        assert!(matches!(
            by("FileAttachment"),
            AnnotationPayload::FileAttachment { file: None, ref icon } if icon == "PushPin"
        ));
        assert!(matches!(
            by("Sound"),
            AnnotationPayload::Sound { sound: None, ref icon } if icon == "Speaker"
        ));
        assert!(
            matches!(by("Widget"), AnnotationPayload::Widget { ref highlight, .. } if highlight == "I")
        );
        assert!(matches!(
            by("Redact"),
            AnnotationPayload::Redact {
                repeat: false,
                quadding: 0,
                ..
            }
        ));

        let missing: Vec<&str> = annots
            .iter()
            .filter(|a| a.payload.carries_required() == Some(false))
            .map(|a| a.kind.as_name())
            .collect();
        assert_eq!(
            missing,
            vec![
                "FreeText",
                "Line",
                "Polygon",
                "PolyLine",
                "Highlight",
                "Ink",
                "FileAttachment",
                "Sound",
                "Movie",
                "TrapNet",
                "3D",
                "RichMedia",
            ],
            "the families whose tables require an entry, and only those"
        );

        // The defaults that hang on another entry: Table 172's `/State` by
        // its `/StateModel`, Table 166's `/D` wherever a `/BS` leaves it out,
        // and a `/CO` that is there but not two numbers, which is not read
        // as the default either.
        let doc = page_with(
            "/Annots [\
             << /Subtype /Text /Rect [0 0 1 1] /StateModel (Marked) >> \
             << /Subtype /Text /Rect [0 0 1 1] /StateModel (Review) >> \
             << /Subtype /Square /Rect [0 0 1 1] /BS << /W 2 /S /D >> >> \
             << /Subtype /Line /Rect [0 0 1 1] /L [0 0 1 1] /CO [1] >> ]",
            "",
        );
        let annots = doc.page(0).expect("a page").annotations();
        let state = |a: &Annotation| match &a.payload {
            AnnotationPayload::Text { state, .. } => state.clone(),
            other => panic!("{}", other.family()),
        };
        assert_eq!(state(&annots[0]).as_deref(), Some("Unmarked"));
        assert_eq!(state(&annots[1]).as_deref(), Some("None"));
        assert_eq!(
            annots[2].border,
            Some(Border {
                width: 2.0,
                style: "D".into(),
                dash: vec![3.0],
                corner_radii: None,
            })
        );
        assert!(matches!(
            annots[3].payload,
            AnnotationPayload::Line {
                caption_offset: None,
                ..
            }
        ));
    }

    /// Geometry that is not what its table says is not half read: a partial
    /// quad, an odd vertex, a non-number in an ink path and a `/L` of three
    /// numbers each come back as nothing rather than as a guess.
    #[test]
    fn malformed_geometry_is_not_guessed_at() {
        let doc = page_with(
            "/Annots [20 0 R 21 0 R 22 0 R 23 0 R]",
            "20 0 obj\n<< /Subtype /Highlight /Rect [0 0 1 1] /QuadPoints [0 1 2 3 4 5 6 7 8 9] >>\nendobj\n\
             21 0 obj\n<< /Subtype /Polygon /Rect [0 0 1 1] /Vertices [0 0 1 1 2] >>\nendobj\n\
             22 0 obj\n<< /Subtype /Ink /Rect [0 0 1 1] /InkList [[0 0 /x 1] [1 1 2 2]] >>\nendobj\n\
             23 0 obj\n<< /Subtype /Line /Rect [0 0 1 1] /L [0 0 1] >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        assert!(
            matches!(
                &annots[0].payload,
                AnnotationPayload::TextMarkup { quads } if quads.len() == 1
            ),
            "the whole quad, and not the two numbers after it"
        );
        assert!(matches!(
            &annots[1].payload,
            AnnotationPayload::Polygon { vertices, .. } if vertices.len() == 2
        ));
        assert!(
            matches!(
                &annots[2].payload,
                AnnotationPayload::Ink { strokes, .. }
                    if strokes == &vec![vec![(1.0, 1.0), (2.0, 2.0)]]
            ),
            "the path with a name in it is not a path"
        );
        assert!(matches!(
            &annots[3].payload,
            AnnotationPayload::Line { line: None, .. }
        ));
        assert_eq!(annots[3].payload.carries_required(), Some(false));
    }

    /// `/Path` (ISO 32000-2 Tables 181 and 185) is a point to start from, and then
    /// two numbers for a line and six for a curve; one that is anything else is not
    /// half read. It stands in for the vertices a polygon is otherwise required to
    /// have, and not for an ink annotation's list.
    #[test]
    fn a_path_is_read_as_its_operators() {
        let read = |entries: &str| {
            let doc = page_with(
                "/Annots [20 0 R]",
                &format!("20 0 obj\n<< /Rect [0 0 9 9] {entries} >>\nendobj\n"),
            );
            let mut annotations = doc.page(0).expect("a page").annotations();
            let annotation = annotations.pop().expect("one");
            let required = annotation.payload.carries_required();
            match annotation.payload {
                AnnotationPayload::Polygon { path, .. } | AnnotationPayload::Ink { path, .. } => {
                    (path, required)
                }
                other => panic!("{other:?}"),
            }
        };
        let path = vec![
            PathSegment::MoveTo { x: 1.0, y: 2.0 },
            PathSegment::LineTo { x: 3.0, y: 4.0 },
            PathSegment::CurveTo {
                x1: 5.0,
                y1: 6.0,
                x2: 7.0,
                y2: 8.0,
                x3: 9.0,
                y3: 10.0,
            },
        ];
        let stated = "/Path [[1 2] [3 4] [5 6 7 8 9 10]]";
        for (subtype, required) in [("Polygon", true), ("PolyLine", true), ("Ink", false)] {
            let read = read(&format!("/Subtype /{subtype} {stated}"));
            assert_eq!(read, (path.clone(), Some(required)), "{subtype}");
        }
        for wrong in [
            "/Path [[1 2 3 4 5 6] [3 4]]",
            "/Path [[1 2] [3 4 5]]",
            "/Path [[1 2] [/x 4]]",
            "/Path [[1 2] 3 4]",
            "/Path /None",
        ] {
            let read = read(&format!("/Subtype /Polygon {wrong}"));
            assert_eq!(read, (Vec::new(), Some(false)), "{wrong}");
        }
    }

    /// The entries every annotation may have, those ISO 32000-2 adds among them, are
    /// read of each, and one that is not of its table's type is not there.
    #[test]
    fn the_entries_of_every_annotation_are_read() {
        let doc = page_with(
            "/Annots [20 0 R 21 0 R 22 0 R]",
            "20 0 obj\n<< /Subtype /Link /Rect [0 0 1 1] /CA 0.5 /ca 0.25 /BM /Multiply \
                          /OC 30 0 R /Lang (en-GB) /AF [31 0 R << /F (a) >>] /StructParent 4 \
                          /ExData 30 0 R >>\nendobj\n\
             21 0 obj\n<< /Subtype /Square /Rect [0 0 1 1] /CA (x) /ca /y /BM [/Multiply] \
                          /OC 40 0 R /Lang /en /AF 31 0 R /StructParent 1.5 >>\nendobj\n\
             22 0 obj\n<< /Subtype /Projection /Rect [0 0 1 1] /ExData << >> >>\nendobj\n\
             30 0 obj\n<< /Type /OCG /Name (A) >>\nendobj\n\
             31 0 obj\n<< /Type /Filespec /F (b) >>\nendobj\n",
        );
        let annots = doc.page(0).expect("a page").annotations();
        let object = |num| Linked::Object(ObjRef { num, gen: 0 });
        let link = &annots[0];
        assert_eq!((link.opacity, link.fill_opacity), (Some(0.5), Some(0.25)));
        assert_eq!(link.blend_mode.as_deref(), Some("Multiply"));
        assert_eq!(link.optional_content, Some(object(30)));
        assert_eq!(link.language.as_deref(), Some("en-GB"));
        assert_eq!(link.associated_files, [object(31), Linked::Direct]);
        assert_eq!(link.struct_parent, Some(4));
        assert_eq!(link.external_data, None, "a markup annotation's");

        let wrong = &annots[1];
        assert_eq!((wrong.opacity, wrong.fill_opacity), (None, None));
        assert_eq!((&wrong.blend_mode, &wrong.language), (&None, &None));
        assert_eq!(wrong.optional_content, None, "it names nothing");
        assert_eq!(wrong.associated_files, []);
        assert_eq!(wrong.struct_parent, None);
        assert_eq!(annots[2].external_data, Some(Linked::Direct));
    }

    /// Over an editor, what it wrote is read: a stream of its own is one where rich
    /// text and an appearance are looked for, alone and as a state's.
    #[test]
    fn an_editors_own_streams_are_streams() {
        let doc = page_with(
            "/Annots [20 0 R]",
            "20 0 obj\n<< /Subtype /Square /Rect [0 0 9 9] >>\nendobj\n",
        );
        let mut editor = doc.editor();
        let stream = editor.allocate();
        let dict = Dict::new();
        let data = Vec::new();
        editor.put_stream(stream, tinker_pdf_cos::write::StreamData { dict, data });
        let square = ObjRef { num: 20, gen: 0 };
        let page = ObjRef { num: 3, gen: 0 };
        let mut read = |normal: Object| {
            let mut appearance = Dict::new();
            appearance.insert(editor.intern(b"N"), normal);
            let mut dict = editor
                .get(square)
                .and_then(|object| object.as_dict().cloned())
                .expect("the square");
            dict.insert(editor.intern(b"RC"), Object::Ref(stream));
            dict.insert(editor.intern(b"AP"), Object::Dict(appearance));
            editor.put(square, Object::Dict(dict));
            let read = of_page(&editor, page, 0, 1).annotations.remove(0);
            assert_eq!(Some(&read), of_reference(&editor, square).as_ref());
            assert_eq!(read.rich_text, Some(RichText::Stream(stream)));
            read.has_appearance
        };
        assert!(read(Object::Ref(stream)));
        let mut states = Dict::new();
        states.insert(Name::TYPE, Object::Ref(stream));
        assert!(read(Object::Dict(states)));
        assert!(
            !read(Object::Ref(page)),
            "a dictionary with no stream in it"
        );
    }

    /// Each flag is set, and taken back, under its own name and leaves the others.
    #[test]
    fn a_flag_is_set_by_its_name() {
        type Get = fn(AnnotationFlags) -> bool;
        type Set = fn(AnnotationFlags, bool) -> AnnotationFlags;
        let flags: [(Get, Set); 10] = [
            (AnnotationFlags::invisible, AnnotationFlags::with_invisible),
            (AnnotationFlags::hidden, AnnotationFlags::with_hidden),
            (AnnotationFlags::print, AnnotationFlags::with_print),
            (AnnotationFlags::no_zoom, AnnotationFlags::with_no_zoom),
            (AnnotationFlags::no_rotate, AnnotationFlags::with_no_rotate),
            (AnnotationFlags::no_view, AnnotationFlags::with_no_view),
            (AnnotationFlags::read_only, AnnotationFlags::with_read_only),
            (AnnotationFlags::locked, AnnotationFlags::with_locked),
            (
                AnnotationFlags::toggle_no_view,
                AnnotationFlags::with_toggle_no_view,
            ),
            (
                AnnotationFlags::locked_contents,
                AnnotationFlags::with_locked_contents,
            ),
        ];
        let none = AnnotationFlags::default();
        let mut all = none;
        for (index, (is_set, set)) in flags.iter().enumerate() {
            let one = set(none, true);
            assert_eq!(one.raw(), 1 << index);
            for (other, (is_other_set, _)) in flags.iter().enumerate() {
                assert_eq!(is_other_set(one), other == index);
            }
            assert_eq!(set(one, false), none);
            all = set(all, true);
            assert!(is_set(all));
        }
        assert_eq!(all.raw(), 0x3FF);
        assert!(!flags[4].1(all, false).no_rotate());
        assert_eq!(flags[4].1(all, false).raw(), 0x3EF);
    }

    /// A page with no `/Annots` has no annotations, which is an ordinary
    /// answer and not an error.
    #[test]
    fn a_page_without_annots_has_none() {
        let doc = page_with("", "");
        assert!(doc.page(0).expect("a page").annotations().is_empty());
    }

    pub(super) fn page_with(page_extra: &str, objects: &str) -> crate::Document {
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] {page_extra} >>\nendobj\n\
{objects}\
trailer\n<< /Size 60 /Root 1 0 R >>\n%%EOF\n"
        );
        crate::Document::open(bytes.into_bytes()).expect("it opens")
    }
}
