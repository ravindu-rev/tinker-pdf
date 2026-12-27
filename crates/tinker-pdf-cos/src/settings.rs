//! What a document's catalog says of the whole of it: the language it is in, the
//! panel and the arrangement of pages it opens with (7.7.2), and whether it is
//! tagged (14.7.1).
//!
//! Feature documentation: `docs/features/document-model.md`.
//!
//! Each is read as [`crate::viewer`] reads a preference: a value of the wrong type
//! and a name the standard does not define are nothing the document says, which a
//! viewer answers with the default. [`crate::DocumentEditor`] writes each as it is
//! read.

use std::sync::Arc;

use crate::name::Name;
use crate::object::{Dict, Object};
use crate::resolve::Resolve;
use crate::text_string::decode_text_string;

/// The panel a document opens with, the catalog's `/PageMode` (7.7.2).
///
/// A choice of what a document opens with, and what was chosen put into it:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::{settings, PageMode};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let choices: Vec<&str> = PageMode::ALL.iter().map(|mode| mode.name()).collect();
/// assert!(choices.contains(&"UseThumbs"));
///
/// let chosen = PageMode::from_name("UseThumbs").ok_or("no such panel")?;
/// editor.set_page_mode(Some(chosen));
/// assert_eq!(settings::page_mode(&editor), Some(PageMode::UseThumbs));
/// assert_eq!(PageMode::from_name("Sidebar"), None);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageMode {
    /// `/UseNone`: neither the outline nor the thumbnails. The default.
    UseNone,
    /// `/UseOutlines`: the outline.
    UseOutlines,
    /// `/UseThumbs`: the thumbnails.
    UseThumbs,
    /// `/FullScreen`: no menu bar, no controls and no other window. What is shown
    /// on leaving it is [`crate::ViewerPreferences::non_full_screen_page_mode`].
    FullScreen,
    /// `/UseOC`: the groups of optional content (PDF 1.5).
    UseOC,
    /// `/UseAttachments`: the attached files (PDF 1.6).
    UseAttachments,
}

impl PageMode {
    /// Every mode there is.
    pub const ALL: [PageMode; 6] = [
        PageMode::UseNone,
        PageMode::UseOutlines,
        PageMode::UseThumbs,
        PageMode::FullScreen,
        PageMode::UseOC,
        PageMode::UseAttachments,
    ];

    /// Its name in a file.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            PageMode::UseNone => "UseNone",
            PageMode::UseOutlines => "UseOutlines",
            PageMode::UseThumbs => "UseThumbs",
            PageMode::FullScreen => "FullScreen",
            PageMode::UseOC => "UseOC",
            PageMode::UseAttachments => "UseAttachments",
        }
    }

    /// The mode of this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<PageMode> {
        PageMode::ALL.into_iter().find(|mode| mode.name() == name)
    }
}

/// How the pages of a document are arranged when it opens, the catalog's
/// `/PageLayout` (7.7.2).
///
/// A book that opens as one does, its first page by itself on the right:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::{settings, PageArrangement};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let of_two: Vec<PageArrangement> = PageArrangement::ALL
///     .into_iter()
///     .filter(|arrangement| arrangement.name().starts_with("TwoPage"))
///     .collect();
/// assert_eq!(of_two, [PageArrangement::TwoPageLeft, PageArrangement::TwoPageRight]);
///
/// editor.set_page_layout(PageArrangement::from_name("TwoPageRight"));
/// assert_eq!(settings::page_layout(&editor), Some(PageArrangement::TwoPageRight));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageArrangement {
    /// `/SinglePage`: one page at a time. The default.
    SinglePage,
    /// `/OneColumn`: one under the other.
    OneColumn,
    /// `/TwoColumnLeft`: in two columns, the odd-numbered pages on the left.
    TwoColumnLeft,
    /// `/TwoColumnRight`: in two columns, the odd-numbered pages on the right.
    TwoColumnRight,
    /// `/TwoPageLeft`: two at a time, the odd-numbered page on the left (PDF 1.5).
    TwoPageLeft,
    /// `/TwoPageRight`: two at a time, the odd-numbered page on the right (PDF
    /// 1.5).
    TwoPageRight,
}

impl PageArrangement {
    /// Every arrangement there is.
    pub const ALL: [PageArrangement; 6] = [
        PageArrangement::SinglePage,
        PageArrangement::OneColumn,
        PageArrangement::TwoColumnLeft,
        PageArrangement::TwoColumnRight,
        PageArrangement::TwoPageLeft,
        PageArrangement::TwoPageRight,
    ];

    /// Its name in a file.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            PageArrangement::SinglePage => "SinglePage",
            PageArrangement::OneColumn => "OneColumn",
            PageArrangement::TwoColumnLeft => "TwoColumnLeft",
            PageArrangement::TwoColumnRight => "TwoColumnRight",
            PageArrangement::TwoPageLeft => "TwoPageLeft",
            PageArrangement::TwoPageRight => "TwoPageRight",
        }
    }

    /// The arrangement of this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<PageArrangement> {
        let mut all = PageArrangement::ALL.into_iter();
        all.find(|arrangement| arrangement.name() == name)
    }
}

/// What a document says of its tags, the catalog's `/MarkInfo` (14.7.1). Each is
/// `None` where the document says nothing, which means that it is not so.
///
/// Whether a document says that it is tagged, and that the tags are to be trusted:
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder};
/// use tinker_pdf_cos::{settings, MarkInfo};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.tagged(b"P", |page| page.raw(b"0 0 9 9 re f")));
/// # let doc = CosDocument::open(builder.finish())?;
/// let info: MarkInfo = settings::mark_info(&doc);
/// assert_eq!((info.marked, info.suspects), (Some(true), None));
/// assert!(info.marked == Some(true) && info.suspects != Some(true));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkInfo {
    /// `/Marked`: it is a tagged PDF (14.8), one whose structure tree says what
    /// everything on its pages is.
    pub marked: Option<bool>,
    /// `/UserProperties`: its structure tree has properties of the user's own
    /// (14.7.6.4).
    pub user_properties: Option<bool>,
    /// `/Suspects`: some of its tags may be wrong (14.7.1).
    pub suspects: Option<bool>,
}

/// The keys of a [`MarkInfo`], in the order of its fields.
pub(crate) const MARK_INFO_KEYS: [&[u8]; 3] = [b"Marked", b"UserProperties", b"Suspects"];

impl MarkInfo {
    /// The dictionary entries it states.
    pub(crate) fn entries<R: Resolve + ?Sized>(&self, doc: &R) -> Vec<(Name, Object)> {
        let values = [self.marked, self.user_properties, self.suspects];
        let entries = MARK_INFO_KEYS.iter().zip(values);
        entries
            .filter_map(|(key, value)| Some((doc.intern(key), Object::Bool(value?))))
            .collect()
    }
}

/// The language `doc` states for its content, the catalog's `/Lang` (14.9.2): a
/// language tag, or an empty text where it states that it is not known. `None`
/// where it states none.
#[must_use]
pub fn language<R: Resolve + ?Sized>(doc: &R) -> Option<String> {
    let language = value(doc, b"Lang");
    language
        .as_string()
        .map(|text| decode_text_string(&text.bytes))
}

/// The panel `doc` opens with, the catalog's `/PageMode`.
#[must_use]
pub fn page_mode<R: Resolve + ?Sized>(doc: &R) -> Option<PageMode> {
    PageMode::from_name(&named(doc, b"PageMode")?)
}

/// How the pages of `doc` are arranged when it opens, the catalog's `/PageLayout`.
#[must_use]
pub fn page_layout<R: Resolve + ?Sized>(doc: &R) -> Option<PageArrangement> {
    PageArrangement::from_name(&named(doc, b"PageLayout")?)
}

/// What `doc` says of its tags, the catalog's `/MarkInfo`.
#[must_use]
pub fn mark_info<R: Resolve + ?Sized>(doc: &R) -> MarkInfo {
    let info = value(doc, b"MarkInfo");
    let empty = Dict::new();
    let info = info.as_dict().unwrap_or(&empty);
    let [marked, user_properties, suspects] =
        MARK_INFO_KEYS.map(|key| doc.resolve_key(info, doc.intern(key)).as_bool());
    MarkInfo {
        marked,
        user_properties,
        suspects,
    }
}

/// What the catalog of `doc` has for `key`.
fn value<R: Resolve + ?Sized>(doc: &R, key: &[u8]) -> Arc<Object> {
    let catalog = doc.catalog().unwrap_or_default();
    doc.resolve_key(&catalog, doc.intern(key))
}

fn named<R: Resolve + ?Sized>(doc: &R, key: &[u8]) -> Option<String> {
    let name = doc.name_bytes(value(doc, key).as_name()?)?;
    std::str::from_utf8(&name).ok().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;

    fn stating(entries: &str) -> CosDocument {
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R {entries} >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /Marked 4 0 R /Suspects false /X-Mine 1 >>\nendobj\n\
4 0 obj\ntrue\nendobj\n\
5 0 obj\n(de-CH)\nendobj\n\
6 0 obj\n/FullScreen\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n"
        );
        CosDocument::open(bytes.into_bytes()).expect("it opens")
    }

    #[test]
    fn a_setting_is_read_wherever_it_is_and_nothing_is_made_of_what_is_none() {
        let doc = stating("/Lang 5 0 R /PageMode 6 0 R /PageLayout /OneColumn /MarkInfo 3 0 R");
        assert_eq!(language(&doc).as_deref(), Some("de-CH"));
        assert_eq!(page_mode(&doc), Some(PageMode::FullScreen));
        assert_eq!(page_layout(&doc), Some(PageArrangement::OneColumn));
        let info = MarkInfo {
            marked: Some(true),
            user_properties: None,
            suspects: Some(false),
        };
        assert_eq!(mark_info(&doc), info);

        let unknown = stating("/Lang ()");
        assert_eq!(language(&unknown).as_deref(), Some(""));

        for entries in [
            "",
            "/Lang /en /PageMode (UseNone) /PageLayout [/OneColumn] /MarkInfo true",
            "/Lang 9 0 R /PageMode /useNone /PageLayout /TwoPage /MarkInfo << /Marked 1 >>",
            "/Lang null /PageMode null /PageLayout null /MarkInfo null",
        ] {
            let doc = stating(entries);
            assert_eq!(language(&doc), None, "{entries}");
            assert_eq!(page_mode(&doc), None, "{entries}");
            assert_eq!(page_layout(&doc), None, "{entries}");
            assert_eq!(mark_info(&doc), MarkInfo::default(), "{entries}");
        }
    }

    #[test]
    fn a_name_is_of_one_value() {
        for mode in PageMode::ALL {
            assert_eq!(PageMode::from_name(mode.name()), Some(mode));
        }
        for arrangement in PageArrangement::ALL {
            let named = PageArrangement::from_name(arrangement.name());
            assert_eq!(named, Some(arrangement));
        }
    }
}
