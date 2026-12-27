//! Portfolios (12.3.5): a document that is shown as a collection of the files that are
//! attached to it.
//!
//! The catalog's `/Collection` says what is listed of each file and by what the files are
//! sorted, which one is opened first, and the folders they are in. In which folder a file
//! is its name says: what the document has filed as `<3>report.csv` is `report.csv` in the
//! folder whose number is 3. What is listed of a file beyond what it says of itself is an
//! item of the collection (7.11.6), and its file specification has that as `/CI`.
//!
//! What is written here is read by [`portfolio`] and [`portfolio_files`]; the calls that
//! write it are [`crate::DocumentEditor`]'s.
//!
//! Feature documentation: `docs/features/document-model.md` and, for writing one,
//! `docs/features/editing.md`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::mem::size_of;

use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::outline::{attachments_specified, Attachment};
use crate::resolve::{Looked, Resolve};
use crate::source::ReadSince;
use crate::text_string::{decode_text_string, parse_date, Date};
use crate::warn::WarningKind;

/// What is read of a portfolio may come to so many bytes: a name of any length may be that
/// of every folder, and what is listed of one file be listed of all of them, each of which
/// is given a copy.
const MOST_READ: usize = 64 << 20;

/// How a document is shown as a portfolio: its catalog's `/Collection` (12.3.5, Table 153).
///
/// [`crate::DocumentEditor::set_portfolio`] writes one, and one that is written reads as it
/// was handed over. What the document says beyond it, the colours and the navigator of a
/// processor's own and how the window is split, is neither read nor lost.
///
/// The papers of a project, listed by what they are called and when they are due, the first
/// that is due first:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::collection::{
///     portfolio, Portfolio, PortfolioField, PortfolioFieldKind, PortfolioSort,
/// };
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let papers = Portfolio {
///     fields: vec![
///         PortfolioField::new("name", "Paper", PortfolioFieldKind::FileName),
///         PortfolioField::new("due", "Due on", PortfolioFieldKind::Date),
///     ],
///     sort: vec![PortfolioSort { field: "due".to_string(), ascending: true }],
///     ..Portfolio::default()
/// };
/// editor.set_portfolio(Some(&papers))?;
/// assert_eq!(portfolio(&editor), Some(papers));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Portfolio {
    /// `/Schema`: what is listed of each file, in the order it is listed in. Where it is
    /// empty, that is the reader's to choose.
    pub fields: Vec<PortfolioField>,
    /// `/View`: how the files are shown at first.
    pub view: PortfolioView,
    /// `/D`: the file that is opened first, by the name it is filed under
    /// ([`Attachment::name`]); `None` for the document itself.
    pub initial: Option<String>,
    /// `/Sort`: the fields that the files are sorted by, each after the first among the
    /// files that those before it do not tell apart.
    pub sort: Vec<PortfolioSort>,
    /// `/Folders`: the folder that everything is in, with those in it. `None` where there
    /// are no folders.
    pub folders: Option<PortfolioFolder>,
}

/// How the files of a portfolio are shown at first (Table 153, `/View`).
///
/// A portfolio of photographs, which opens on their pictures:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object};
/// use tinker_pdf_cos::collection::{Portfolio, PortfolioView};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let view = PortfolioView::Tiles;
/// editor.set_portfolio(Some(&Portfolio { view, ..Portfolio::default() }))?;
/// let written = Object::Name(editor.intern(view.name()));
/// assert_eq!(editor.object_at("/Root/Collection/View")?, written);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PortfolioView {
    /// `/D`: as a list, with every field that is visible. The default.
    #[default]
    Details,
    /// `/T`: as tiles, each with a picture and some of the fields.
    Tiles,
    /// `/H`: not before they are asked for.
    Hidden,
    /// `/C`: as the document's own `/Navigator` shows them.
    Navigator,
}

impl PortfolioView {
    const ALL: [(PortfolioView, &'static [u8]); 4] = [
        (PortfolioView::Details, b"D"),
        (PortfolioView::Tiles, b"T"),
        (PortfolioView::Hidden, b"H"),
        (PortfolioView::Navigator, b"C"),
    ];

    /// The name that Table 153 gives it.
    #[must_use]
    pub fn name(self) -> &'static [u8] {
        let mut all = PortfolioView::ALL.iter();
        all.find(|(view, _)| *view == self)
            .map_or(b"D", |(_, name)| name)
    }
}

/// What is listed of each file of a portfolio (Table 155): a column of the list.
///
/// Which columns of a list a person may type into, which are none of those that a processor
/// fills in itself:
///
/// ```
/// use tinker_pdf_cos::collection::{PortfolioField, PortfolioFieldKind};
///
/// let size = PortfolioField::new("size", "Size", PortfolioFieldKind::Size);
/// let mut remarks = PortfolioField::new("remarks", "Remarks", PortfolioFieldKind::Text);
/// assert!(size.visible && !size.editable);
/// remarks.editable = true;
///
/// let columns = [size, remarks];
/// let typed = columns.iter().filter(|field| field.editable && field.kind.is_a_detail());
/// assert_eq!(typed.map(|field| field.name.as_str()).collect::<Vec<_>>(), ["Remarks"]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortfolioField {
    /// What it is called in the document: the key of the schema that has it, and the one
    /// that a file has its detail under ([`PortfolioDetail::field`]).
    pub key: String,
    /// `/N`: what it is called to a person.
    pub name: String,
    /// `/Subtype`: what it lists, and from where.
    pub kind: PortfolioFieldKind,
    /// `/V`: whether it is shown at first.
    pub visible: bool,
    /// `/E`: whether a processor is asked to let it be changed.
    pub editable: bool,
}

impl PortfolioField {
    /// A field that is shown and that no processor is asked to let anyone change, which is
    /// what one is that says neither.
    #[must_use]
    pub fn new(
        key: impl Into<String>,
        name: impl Into<String>,
        kind: PortfolioFieldKind,
    ) -> PortfolioField {
        PortfolioField {
            key: key.into(),
            name: name.into(),
            kind,
            visible: true,
            editable: false,
        }
    }
}

/// What a field of a portfolio lists (Table 155, `/Subtype`): a detail that each file has
/// for it, or what is known of the file itself.
///
/// What has to be said of each file for a list to be full, and what is known of it:
///
/// ```
/// use tinker_pdf_cos::collection::PortfolioFieldKind;
///
/// let listed =
///     [PortfolioFieldKind::FileName, PortfolioFieldKind::Modified, PortfolioFieldKind::Text];
/// let (said, known): (Vec<_>, Vec<_>) = listed.into_iter().partition(|kind| kind.is_a_detail());
/// let names = |kinds: Vec<PortfolioFieldKind>| -> Vec<&[u8]> {
///     kinds.into_iter().map(PortfolioFieldKind::name).collect()
/// };
/// assert_eq!(names(said), [&b"S"[..]]);
/// assert_eq!(names(known), [&b"F"[..], b"ModDate"]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PortfolioFieldKind {
    /// `/S`: a text, which is a detail of the file.
    Text,
    /// `/D`: a date, which is a detail of the file.
    Date,
    /// `/N`: a number, which is a detail of the file.
    Number,
    /// `/F`: the name of the file.
    FileName,
    /// `/Desc`: the description of the file.
    Description,
    /// `/ModDate`: when the file was last changed.
    Modified,
    /// `/CreationDate`: when the file was made.
    Created,
    /// `/Size`: how many bytes the file has.
    Size,
    /// `/CompressedSize`: how many the document spends on it.
    CompressedSize,
}

impl PortfolioFieldKind {
    const ALL: [(PortfolioFieldKind, &'static [u8]); 9] = [
        (PortfolioFieldKind::Text, b"S"),
        (PortfolioFieldKind::Date, b"D"),
        (PortfolioFieldKind::Number, b"N"),
        (PortfolioFieldKind::FileName, b"F"),
        (PortfolioFieldKind::Description, b"Desc"),
        (PortfolioFieldKind::Modified, b"ModDate"),
        (PortfolioFieldKind::Created, b"CreationDate"),
        (PortfolioFieldKind::Size, b"Size"),
        (PortfolioFieldKind::CompressedSize, b"CompressedSize"),
    ];

    /// The name that Table 155 gives it.
    #[must_use]
    pub fn name(self) -> &'static [u8] {
        let mut all = PortfolioFieldKind::ALL.iter();
        all.find(|(kind, _)| *kind == self)
            .map_or(b"S", |(_, name)| name)
    }

    /// Whether what it lists is a detail that is given to each file
    /// ([`PortfolioFile::details`]) rather than known of it.
    #[must_use]
    pub fn is_a_detail(self) -> bool {
        matches!(
            self,
            PortfolioFieldKind::Text | PortfolioFieldKind::Date | PortfolioFieldKind::Number
        )
    }
}

/// One of the fields that the files of a portfolio are sorted by (Table 156).
///
/// Files in the order that a portfolio has them in, by the first of its fields that tells two
/// apart:
///
/// ```
/// use tinker_pdf_cos::collection::PortfolioSort;
///
/// let by = |field: &str, ascending| PortfolioSort { field: field.to_string(), ascending };
/// let sort = [by("year", false), by("title", true)];
/// let mut rows = vec![("1998", "Tides"), ("2004", "Wrecks"), ("2004", "Lights")];
/// rows.sort_by(|a, b| {
///     let compared = sort.iter().map(|by| {
///         let order = if by.field == "year" { a.0.cmp(b.0) } else { a.1.cmp(b.1) };
///         if by.ascending {
///             order
///         } else {
///             order.reverse()
///         }
///     });
///     compared.fold(std::cmp::Ordering::Equal, |found, next| found.then(next))
/// });
/// assert_eq!(rows, [("2004", "Lights"), ("2004", "Wrecks"), ("1998", "Tides")]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortfolioSort {
    /// The field, by its [`PortfolioField::key`].
    pub field: String,
    /// Whether the least is first.
    pub ascending: bool,
}

/// A folder of a portfolio (12.3.5.4).
///
/// Folders for the drawings of a house, and a file that goes into one of them as it is
/// attached:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile};
/// use tinker_pdf_cos::collection::{portfolio_files, Portfolio, PortfolioFolder};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let numbered = |id, name| PortfolioFolder { id: Some(id), ..PortfolioFolder::new(name) };
/// let house = PortfolioFolder {
///     folders: vec![numbered(1, "Plans"), numbered(2, "Sections")],
///     ..PortfolioFolder::new("House")
/// };
/// let names: Vec<&str> = house.flatten().iter().map(|folder| folder.name.as_str()).collect();
/// assert_eq!(names, ["House", "Plans", "Sections"]);
/// editor.set_portfolio(Some(&Portfolio { folders: Some(house), ..Portfolio::default() }))?;
///
/// # let cellar = EmbeddedFile {
/// #     name: String::new(),
/// #     filename: "cellar.svg".into(),
/// #     description: None,
/// #     mime_type: None,
/// #     created: None,
/// #     modified: None,
/// #     data: b"<svg/>".to_vec(),
/// # };
/// let name = PortfolioFolder::file_name(2, "cellar.svg");
/// editor.attach_file(&EmbeddedFile { name, ..cellar })?;
/// assert_eq!(portfolio_files(&editor)[0].path, ["Sections"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PortfolioFolder {
    /// `/ID`: the number that the name of a file in it begins with
    /// ([`PortfolioFolder::file_name`]). `None` where the document says none, or one that a
    /// folder before it has: no file is in it. One that is written without gets the least
    /// that is free.
    pub id: Option<u32>,
    /// `/Name`.
    pub name: String,
    /// `/Desc`.
    pub description: Option<String>,
    /// `/CreationDate`.
    pub created: Option<Date>,
    /// `/ModDate`: when what is in it was last changed.
    pub modified: Option<Date>,
    /// `/CI`: what the fields of the portfolio list of the folder itself.
    pub details: Vec<PortfolioDetail>,
    /// The folders in it.
    pub folders: Vec<PortfolioFolder>,
}

impl PortfolioFolder {
    /// A folder of this name, with nothing in it and nothing else said of it, whose number
    /// is given to it when it is written.
    #[must_use]
    pub fn new(name: impl Into<String>) -> PortfolioFolder {
        PortfolioFolder {
            name: name.into(),
            ..PortfolioFolder::default()
        }
    }

    /// What a file called `name` is filed under to be in the folder of the number `id`: the
    /// [`crate::EmbeddedFile::name`] that [`crate::DocumentEditor::attach_file`] puts it
    /// there by.
    #[must_use]
    pub fn file_name(id: u32, name: &str) -> String {
        format!("<{id}>{name}")
    }

    /// This folder and every one under it, each before those that are in it.
    #[must_use]
    pub fn flatten(&self) -> Vec<&PortfolioFolder> {
        let all = self.placed().into_iter();
        all.map(|(_, folder)| folder).collect()
    }

    /// The folders of [`PortfolioFolder::flatten`], each with the place there of the one
    /// that it is in.
    pub(crate) fn placed(&self) -> Vec<(Option<usize>, &PortfolioFolder)> {
        let mut out = Vec::new();
        let mut left = vec![(None, self)];
        while let Some((above, folder)) = left.pop() {
            let at = out.len();
            out.push((above, folder));
            let under = folder.folders.iter().rev();
            left.extend(under.map(|under| (Some(at), under)));
        }
        out
    }
}

/// What a portfolio lists of one file, or of one folder, under one field (7.11.6, Tables 47
/// and 48).
///
/// What a list says of a file that the file itself does not:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile};
/// use tinker_pdf_cos::collection::{
///     portfolio_files, Portfolio, PortfolioDetail, PortfolioField, PortfolioFieldKind,
///     PortfolioValue,
/// };
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.attach_file(&EmbeddedFile {
/// #     name: "offer.txt".into(),
/// #     filename: "offer.txt".into(),
/// #     description: None,
/// #     mime_type: None,
/// #     created: None,
/// #     modified: None,
/// #     data: b"Three boats".to_vec(),
/// # })?;
/// let price = PortfolioField::new("price", "Price", PortfolioFieldKind::Number);
/// editor.set_portfolio(Some(&Portfolio { fields: vec![price], ..Portfolio::default() }))?;
///
/// let mut detail = PortfolioDetail::new("price", PortfolioValue::Number(1800.0));
/// detail.prefix = Some("£".to_string());
/// editor.set_portfolio_details("offer.txt", &[detail.clone()])?;
/// assert_eq!(portfolio_files(&editor)[0].details, [detail]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PortfolioDetail {
    /// The field, by its [`PortfolioField::key`].
    pub field: String,
    /// What is listed. `None` where the document says nothing, or something that no field
    /// lists.
    pub value: Option<PortfolioValue>,
    /// `/P`: what is shown before it and is not sorted by.
    pub prefix: Option<String>,
}

impl PortfolioDetail {
    /// `value` under `field`, with nothing before it.
    #[must_use]
    pub fn new(field: impl Into<String>, value: PortfolioValue) -> PortfolioDetail {
        PortfolioDetail {
            field: field.into(),
            value: Some(value),
            prefix: None,
        }
    }
}

/// What is listed under a field of a portfolio that lists details.
///
/// As the cell of a list has it:
///
/// ```
/// use tinker_pdf_cos::collection::PortfolioValue;
/// use tinker_pdf_cos::parse_date;
///
/// let cell = |value: &PortfolioValue| match value {
///     PortfolioValue::Text(text) => text.clone(),
///     PortfolioValue::Date(date) => format!("{}-{:02}-{:02}", date.year, date.month, date.day),
///     PortfolioValue::Number(number) => number.to_string(),
///     _ => String::new(),
/// };
/// let due = parse_date("D:20260301").ok_or("no date")?;
/// assert_eq!(cell(&PortfolioValue::Date(due)), "2026-03-01");
/// assert_eq!(cell(&PortfolioValue::Number(12.5)), "12.5");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PortfolioValue {
    /// For a field of [`PortfolioFieldKind::Text`].
    Text(String),
    /// For a field of [`PortfolioFieldKind::Date`].
    Date(Date),
    /// For a field of [`PortfolioFieldKind::Number`].
    Number(f64),
}

/// One of the files of a portfolio: a file that is attached to the document, and what the
/// portfolio says of it.
///
/// The files of any document, each with the way to it:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::collection::{Portfolio, PortfolioFolder};
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile};
/// use tinker_pdf_cos::collection::{portfolio_files, PortfolioFile};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let plans = PortfolioFolder { id: Some(1), ..PortfolioFolder::new("Plans") };
/// # let house = PortfolioFolder { folders: vec![plans], ..PortfolioFolder::new("House") };
/// # editor.set_portfolio(Some(&Portfolio { folders: Some(house), ..Portfolio::default() }))?;
/// # for name in [PortfolioFolder::file_name(1, "roof.svg"), "read me.txt".to_string()] {
/// #     editor.attach_file(&EmbeddedFile {
/// #         name,
/// #         filename: "any".into(),
/// #         description: None,
/// #         mime_type: None,
/// #         created: None,
/// #         modified: None,
/// #         data: Vec::new(),
/// #     })?;
/// # }
/// let way = |file: &PortfolioFile| {
///     let folders = file.path.iter().map(String::as_str);
///     folders.chain([file.name.as_str()]).collect::<Vec<&str>>().join(" › ")
/// };
/// let ways: Vec<String> = portfolio_files(&editor).iter().map(way).collect();
/// assert_eq!(ways, ["Plans › roof.svg", "read me.txt"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct PortfolioFile {
    /// The file, as [`crate::outline::attachments`] has it.
    pub file: Attachment,
    /// The number of the folder it is in. `None` where the name it is filed under says
    /// none, or one that no folder has: it is in the folder that everything is in.
    pub folder: Option<u32>,
    /// The names of the folders that lead to it, from the one that everything is in down,
    /// without that one.
    pub path: Vec<String>,
    /// What it is called in that folder: what it is filed under, without the number.
    pub name: String,
    /// What is listed of it under the fields that list details.
    pub details: Vec<PortfolioDetail>,
}

/// How the document is shown as a portfolio, or `None` where it is none: its catalog has no
/// `/Collection` that is a dictionary.
///
/// An entry that is not what the standard has there is one the document has not, and the
/// default is what it says. A field of a kind that the standard does not name, folders that
/// come round on themselves, and what there is past what is read of one, are left out with
/// a warning ([`WarningKind::PortfolioBroken`]).
#[must_use]
pub fn portfolio<R: Resolve + ?Sized>(doc: &R) -> Option<Portfolio> {
    let reading = Reading::of(doc);
    let collection = collection_of(doc)?;
    let value = |key: &[u8]| doc.resolve_key(&collection, doc.intern(key));
    let fields = reading.fields(&collection);
    let view = value(b"View");
    let view = view.as_name().and_then(|name| doc.name_bytes(name));
    let view = view.and_then(|name| {
        let mut all = PortfolioView::ALL.iter();
        Some(all.find(|(_, known)| *known == &*name)?.0)
    });
    Some(Portfolio {
        view: view.unwrap_or_default(),
        initial: reading.text(&value(b"D")),
        sort: reading.sort(value(b"Sort").as_dict()),
        folders: reading
            .folders(&collection, &fields)
            .map(|folders| folders.root),
        fields,
    })
}

/// The files of the document as its portfolio has them, in the order of the names they are
/// filed under: every attached file, with the folder that its name says it is in and what is
/// listed of it.
///
/// Where the document is no portfolio, these are its attached files, in no folder.
#[must_use]
pub fn portfolio_files<R: Resolve + ?Sized>(doc: &R) -> Vec<PortfolioFile> {
    let reading = Reading::of(doc);
    let collection = collection_of(doc);
    let fields = collection
        .as_ref()
        .map_or_else(Vec::new, |collection| reading.fields(collection));
    let folders = collection.and_then(|collection| reading.folders(&collection, &fields));
    let folders = folders.map(|folders| folders.root);
    let folders = folders
        .as_ref()
        .map_or_else(Vec::new, PortfolioFolder::placed);
    let by_number = folders.iter().enumerate();
    let by_number: HashMap<u32, usize> = by_number
        .filter_map(|(at, (_, folder))| Some((folder.id?, at)))
        .collect();
    // The names that lead to the folder that is so placed, without that of the first.
    let path = |at: usize| {
        let mut path = Vec::new();
        let mut at = at;
        while let Some((Some(above), folder)) = folders.get(at) {
            reading.fits(size_of::<String>() + folder.name.len())?;
            path.push(folder.name.clone());
            at = *above;
        }
        path.reverse();
        Some(path)
    };
    let files = attachments_specified(doc).into_iter();
    files
        .map(|(file, specification)| {
            let filed = in_folder(&file.name).and_then(|(id, name)| {
                let path = path(*by_number.get(&id)?)?;
                Some((Some(id), path, name.to_owned()))
            });
            let (folder, path, name) =
                filed.unwrap_or_else(|| (None, Vec::new(), file.name.clone()));
            let specification = specification.as_dict();
            let item = specification.map(|it| Looked::key(doc, it, doc.intern(b"CI")));
            let item = item.as_deref().and_then(Object::as_dict);
            PortfolioFile {
                details: reading.details(item, &fields),
                folder,
                path,
                name,
                file,
            }
        })
        .collect()
}

/// The document's `/Collection`, where it has one.
fn collection_of<R: Resolve + ?Sized>(doc: &R) -> Option<Dict> {
    let catalog = doc.catalog()?;
    let collection = doc.resolve_key(&catalog, doc.intern(b"Collection"));
    collection.as_dict().cloned()
}

/// The number that a name begins with that says which folder a file is in, and the rest of
/// it, which is what the file is called there.
pub(crate) fn in_folder(name: &str) -> Option<(u32, &str)> {
    let (id, rest) = name.strip_prefix('<')?.split_once('>')?;
    if id.is_empty() || !id.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    Some((id.parse().ok()?, rest))
}

/// The folders of a document, and the object that each of them is.
pub(crate) struct Folders {
    pub(crate) root: PortfolioFolder,
    /// In the order of [`PortfolioFolder::flatten`].
    pub(crate) objects: Vec<ObjRef>,
}

/// One folder whose others are being read: what [`Reading::folders`] keeps instead of the
/// stack.
struct Open {
    folder: PortfolioFolder,
    /// The next one beside it.
    next: Option<ObjRef>,
}

/// A portfolio being read, no more of it than [`MOST_READ`].
pub(crate) struct Reading<'a, R: ?Sized> {
    doc: &'a R,
    /// How much of that is left.
    left: Cell<usize>,
    /// Whether all of what was read was here.
    read: ReadSince,
}

impl<'a, R: Resolve + ?Sized> Reading<'a, R> {
    pub(crate) fn of(doc: &'a R) -> Reading<'a, R> {
        Reading {
            doc,
            left: Cell::new(MOST_READ),
            read: doc.document().misses().from_now(),
        }
    }

    /// Takes so many bytes from what is left, or says that some of the portfolio was not
    /// read.
    fn fits(&self, bytes: usize) -> Option<()> {
        let left = self.left.get().checked_sub(bytes);
        self.left.set(left.unwrap_or_default());
        if left.is_none() {
            self.broken();
        }
        left.map(|_| ())
    }

    /// Says that some of the document's portfolio could not be read, once, where
    /// it is not that its bytes have not arrived.
    fn broken(&self) {
        if self.read.is_whole() {
            let doc = self.doc.document();
            doc.warn_once(None, WarningKind::PortfolioBroken);
        }
    }

    fn value(&self, dict: &Dict, key: &[u8]) -> std::sync::Arc<Object> {
        self.doc.resolve_key(dict, self.doc.intern(key))
    }

    /// `object` where it is a text.
    fn text(&self, object: &Object) -> Option<String> {
        let text = object.as_string()?;
        self.fits(text.bytes.len())?;
        Some(decode_text_string(&text.bytes))
    }

    /// The bytes of a name as text.
    fn name(&self, name: Name) -> Option<String> {
        let bytes = self.doc.name_bytes(name)?;
        self.fits(bytes.len())?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn date(&self, object: &Object) -> Option<Date> {
        parse_date(&decode_text_string(&object.as_string()?.bytes))
    }

    /// The fields of `/Schema`, by their `/O` and then as they are written.
    fn fields(&self, collection: &Dict) -> Vec<PortfolioField> {
        let schema = self.value(collection, b"Schema");
        let mut fields = Vec::new();
        for (key, field) in schema.as_dict().into_iter().flat_map(Dict::iter) {
            let field = self.doc.resolve(field);
            // `/Type`, which is a name, is among them.
            let Some(field) = field.as_dict() else {
                continue;
            };
            let kind = self.value(field, b"Subtype");
            let kind = kind.as_name().and_then(|name| self.doc.name_bytes(name));
            let kind = kind.and_then(|name| {
                let mut all = PortfolioFieldKind::ALL.iter();
                Some(all.find(|(_, known)| *known == &*name)?.0)
            });
            let (Some(kind), Some(key)) = (kind, self.name(*key)) else {
                self.broken();
                continue;
            };
            let order = self.value(field, b"O").as_int();
            let field = PortfolioField {
                key,
                name: self.text(&self.value(field, b"N")).unwrap_or_default(),
                kind,
                visible: self.value(field, b"V").as_bool().unwrap_or(true),
                editable: self.value(field, b"E").as_bool().unwrap_or(false),
            };
            // One that says no place in the order comes after those that do.
            fields.push((order.unwrap_or(i64::MAX), field));
        }
        crate::sort::by_key(&mut fields, |(order, _)| *order);
        fields.into_iter().map(|(_, field)| field).collect()
    }

    /// What `/Sort` sorts by.
    fn sort(&self, sort: Option<&Dict>) -> Vec<PortfolioSort> {
        let Some(sort) = sort else {
            return Vec::new();
        };
        let by = self.value(sort, b"S");
        let by = match by.as_ref() {
            Object::Array(names) => names,
            one => std::slice::from_ref(one),
        };
        let ways = self.value(sort, b"A");
        let way = |at: usize| match ways.as_ref() {
            // One that the array does not say is ascending.
            Object::Array(ways) => ways.get(at).and_then(|way| self.doc.resolve(way).as_bool()),
            // The one there is is of them all.
            one => one.as_bool(),
        };
        let mut out = Vec::new();
        for (at, name) in by.iter().enumerate() {
            let Some(name) = self.doc.resolve(name).as_name() else {
                continue;
            };
            let Some(field) = self.name(name) else {
                break;
            };
            out.push(PortfolioSort {
                field,
                ascending: way(at).unwrap_or(true),
            });
        }
        out
    }

    /// What an item (7.11.6) says under each of its keys, as `fields` has them.
    pub(crate) fn details(
        &self,
        item: Option<&Dict>,
        fields: &[PortfolioField],
    ) -> Vec<PortfolioDetail> {
        let mut out = Vec::new();
        for (key, value) in item.into_iter().flat_map(Dict::iter) {
            if *key == Name::TYPE {
                continue;
            }
            if self.fits(size_of::<PortfolioDetail>()).is_none() {
                break;
            }
            let Some(field) = self.name(*key) else {
                break;
            };
            let kind = fields.iter().find(|known| known.key == field);
            let kind = kind.map(|known| known.kind);
            let value = self.doc.resolve(value);
            let (value, prefix) = match value.as_dict() {
                // A subitem (Table 48).
                Some(sub) => (self.value(sub, b"D"), self.text(&self.value(sub, b"P"))),
                None => (value, None),
            };
            out.push(PortfolioDetail {
                value: self.listed(&value, kind),
                field,
                prefix,
            });
        }
        out
    }

    /// `value` as a field of `kind` lists it.
    fn listed(&self, value: &Object, kind: Option<PortfolioFieldKind>) -> Option<PortfolioValue> {
        if let Some(number) = value.as_number() {
            return Some(PortfolioValue::Number(number));
        }
        // One that is no date is still something that is said.
        let date = (kind == Some(PortfolioFieldKind::Date)).then_some(value);
        match date.and_then(|value| self.date(value)) {
            Some(date) => Some(PortfolioValue::Date(date)),
            None => self.text(value).map(PortfolioValue::Text),
        }
    }

    /// The folders of `collection`, each once: its `/Folders`, what the `/Child` of each
    /// names and what comes after that by `/Next`.
    pub(crate) fn folders(&self, collection: &Dict, fields: &[PortfolioField]) -> Option<Folders> {
        let doc = self.doc;
        let named = |dict: &Dict, key: &[u8]| doc.object_named(dict.get(doc.intern(key))?);
        let root = named(collection, b"Folders")?;
        let (mut objects, mut seen) = (Vec::new(), HashSet::new());
        let mut ids = HashSet::new();
        // The folders on the way down to the one that is read, the root's first.
        let mut open: Vec<Open> = Vec::new();
        let mut at = Some(root);
        loop {
            let read = at.take().and_then(|r| {
                let object = doc.get(r).ok();
                let is_new = seen.insert(r.num);
                let limits = doc.document().limits();
                let fits = objects.len() < limits.model.max_tree_entries
                    && open.len() <= limits.objects.max_nest_depth as usize;
                let dict = object.as_deref().and_then(Object::as_dict);
                let dict = dict.filter(|_| is_new && fits);
                if dict.is_none() {
                    self.broken();
                }
                Some((r, dict?.clone()))
            });
            if let Some((r, dict)) = read {
                objects.push(r);
                open.push(Open {
                    folder: self.folder(&dict, fields, &mut ids),
                    // What stands beside the root is in no folder.
                    next: named(&dict, b"Next").filter(|_| !open.is_empty()),
                });
                at = named(&dict, b"Child");
                if at.is_some() {
                    continue;
                }
            }
            // Nothing more is in the last one that is open.
            loop {
                let done = open.pop()?;
                let Some(above) = open.last_mut() else {
                    return Some(Folders {
                        root: done.folder,
                        objects,
                    });
                };
                above.folder.folders.push(done.folder);
                if done.next.is_some() {
                    at = done.next;
                    break;
                }
            }
        }
    }

    /// What a folder's dictionary says of it. Its number is one that is not among `ids`,
    /// which it is added to.
    fn folder(
        &self,
        dict: &Dict,
        fields: &[PortfolioField],
        ids: &mut HashSet<u32>,
    ) -> PortfolioFolder {
        let id = self.value(dict, b"ID").as_int();
        let id = id.and_then(|id| u32::try_from(id).ok());
        let id = id.filter(|id| ids.insert(*id));
        if id.is_none() {
            self.broken();
        }
        PortfolioFolder {
            id,
            name: self.text(&self.value(dict, b"Name")).unwrap_or_default(),
            description: self.text(&self.value(dict, b"Desc")),
            created: self.date(&self.value(dict, b"CreationDate")),
            modified: self.date(&self.value(dict, b"ModDate")),
            details: self.details(self.value(dict, b"CI").as_dict(), fields),
            folders: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;

    /// A name that every folder has, and what is listed of every file, are copied for each
    /// no further than [`MOST_READ`] goes, and the document says that some was not read.
    #[test]
    fn what_many_have_is_read_no_further_than_a_bound() {
        const FOLDERS: usize = 300;
        // Each has the next in it, and all have one name of half a megabyte.
        let mut bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [\
(<200>a) 4 0 R (<200>b) 4 0 R (<200>c) 4 0 R] >> >>\n\
/Collection << /Folders 10 0 R /Schema << /T << /Subtype /S /N 3 0 R >> >> >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
4 0 obj\n<< /Type /Filespec /F (f) /CI << /T 3 0 R >> >>\nendobj\n3 0 obj\n("
            .to_vec();
        bytes.extend(std::iter::repeat_n(b'n', 1 << 19));
        bytes.extend(b")\nendobj\n");
        for at in 0..FOLDERS {
            let (num, child) = (at + 10, at + 11);
            let child = match at + 1 < 200 {
                true => format!("/Child {child} 0 R"),
                // Those after it are beside each other.
                false if at + 1 < FOLDERS => format!("/Next {child} 0 R"),
                false => String::new(),
            };
            let folder = format!(
                "{num} 0 obj\n<< /ID {} /Name 3 0 R {child} >>\nendobj\n",
                at + 1
            );
            bytes.extend(folder.into_bytes());
        }
        bytes.extend(b"trailer\n<< /Size 400 /Root 1 0 R >>\n%%EOF\n");
        let doc = CosDocument::open(bytes).expect("it opens");
        let is_told = |doc: &CosDocument| {
            let warnings = doc.warnings().into_iter();
            warnings
                .filter(|one| one.kind == WarningKind::PortfolioBroken)
                .count()
        };
        assert_eq!(is_told(&doc), 0);

        let portfolio = portfolio(&doc).expect("it is one");
        let root = portfolio.folders.expect("it has folders");
        let folders = root.flatten();
        assert_eq!(folders.len(), FOLDERS);
        let names = folders
            .iter()
            .map(|folder| folder.name.len())
            .sum::<usize>();
        let read = names + portfolio.fields[0].name.len();
        assert!(
            (MOST_READ - (1 << 20)..=MOST_READ).contains(&read),
            "{read}"
        );
        assert_eq!(is_told(&doc), 1);

        // The names that lead to the last folder in the others fit into nothing that is left.
        let files = portfolio_files(&doc);
        assert_eq!(files.len(), 3);
        for file in &files {
            assert_eq!((file.folder, file.path.len()), (None, 0));
            assert_eq!(file.name, file.file.name);
        }
    }
}
