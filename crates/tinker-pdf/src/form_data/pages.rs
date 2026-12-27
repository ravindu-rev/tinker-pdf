//! The pages that an FDF file has for a document, and the pages that it has a button look like
//! (12.7.7.3.3, Tables 248 to 250): what they are, and how they are read.
//!
//! One template may be on any number of pages, each time with the same list of fields. What is
//! gone through for a page is paid for as if no other had it: the fields out of the budget that
//! all names and values are of, and the rest out of the room for what a file says beside them.

use std::mem::size_of;
use std::sync::Arc;

use tinker_pdf_cos::{CosDocument, Dict, Object};

use super::file::{FdfField, FdfNamedFile, FdfObject};
use super::whole::{is_null, Read, Whole};
use super::{held, read_fields, Answer, FieldData, FormDataError};

/// A page that an FDF file has for a document (12.7.7.3.3 Table 248).
///
/// A page for each guest, made of the page of a form that is called `GUEST`:
///
/// ```
/// # use tinker_pdf::form_data::{FdfFile, FdfNamedPage, FdfPage, FdfTemplate, FieldData};
/// # use tinker_pdf::{
/// #     Dict, Document, DocumentBuilder, FieldValue, NewField, NewFieldKind, Object, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.fill_rect(20.0, 20.0, 160.0, 4.0, 0.5));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("guest", kind))?;
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
/// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
/// # editor.set_entry("/Root/Names", Object::Dict(names))?;
/// # let form = Document::open(editor.save(&Default::default()))?;
/// let mut file = FdfFile::default();
/// for guest in ["Ada", "Ben"] {
///     let mut template = FdfTemplate::new(FdfNamedPage::new("GUEST"));
///     let (name, value) = ("guest".to_string(), FieldValue::Text(guest.to_string()));
///     template.values.push(FieldData { name, value });
///     file.pages.push(FdfPage::new(vec![template]));
/// }
/// let mut editor = form.editor();
/// assert_eq!(file.apply(&mut editor)?.pages.len(), 2);
/// assert_eq!(editor.page_count(), 3);
/// let guests = editor.fields().into_iter().map(|field| field.value.as_text().to_string());
/// assert_eq!(guests.collect::<Vec<_>>(), ["", "Ada", "Ben"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FdfPage {
    /// The named pages that it is made of: the first is what the page is, and each of the others
    /// is laid over those before it. With none there is no page.
    pub templates: Vec<FdfTemplate>,
    /// What else the file has for the page (`/Info`), which the standard says nothing of.
    pub info: Option<FdfObject>,
}

impl FdfPage {
    /// A page of these templates.
    #[must_use]
    pub fn new(templates: Vec<FdfTemplate>) -> FdfPage {
        FdfPage {
            templates,
            info: None,
        }
    }
}

/// A named page as a page of an FDF file has it (12.7.7.3.3 Table 249).
///
/// ```
/// # use tinker_pdf::form_data::{FdfFile, FdfNamedPage, FdfPage, FdfTemplate};
/// # use tinker_pdf::{Dict, Document, DocumentBuilder, NewField, NewFieldKind, Object, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.fill_rect(20.0, 20.0, 160.0, 4.0, 0.5));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("guest", kind))?;
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
/// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
/// # editor.set_entry("/Root/Names", Object::Dict(names))?;
/// # let form = Document::open(editor.save(&Default::default()))?;
/// // Another copy of a page, whose field is the one that there is, on both of them.
/// let mut copy = FdfTemplate::new(FdfNamedPage::new("GUEST"));
/// assert!(copy.is_renamed, "unless it is said otherwise");
/// copy.is_renamed = false;
/// let mut file = FdfFile::default();
/// file.pages.push(FdfPage::new(vec![copy]));
/// let mut editor = form.editor();
/// file.apply(&mut editor)?;
/// let fields = editor.fields();
/// assert_eq!((fields.len(), fields[0].widgets.len()), (1, 2));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct FdfTemplate {
    /// Which page it is (`/TRef`).
    pub page: FdfNamedPage,
    /// Whether its fields have a name of their own on the page (`/Rename`), as those of
    /// [`DocumentEditor::spawn_page`](crate::DocumentEditor::spawn_page) have: `P5.REPEAT_0.`
    /// before what they are called on the template. Those of another keep their names, and the
    /// page has further widgets of the fields that there are.
    pub is_renamed: bool,
    /// The values that its fields have on the page (`/Fields`), each by what the field is called
    /// on the template.
    pub values: Vec<FieldData>,
    /// What the file says of its fields beside that, by the same names.
    pub fields: Vec<FdfField>,
}

impl FdfTemplate {
    /// `page`, whose fields have a name of their own and are as they are on it.
    #[must_use]
    pub fn new(page: FdfNamedPage) -> FdfTemplate {
        FdfTemplate {
            page,
            is_renamed: true,
            values: Vec::new(),
            fields: Vec::new(),
        }
    }
}

/// A page that has a name (12.7.6), as an FDF file refers to it (12.7.7.3.3 Table 250).
///
/// A page out of another file, which the form data has with it:
///
/// ```
/// # use tinker_pdf::form_data::{FdfFile, FdfNamedFile, FdfNamedPage, FdfPage, FdfTemplate};
/// # use tinker_pdf::{Dict, Document, DocumentBuilder, NewField, NewFieldKind, Object, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.fill_rect(20.0, 20.0, 160.0, 4.0, 0.5));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("guest", kind))?;
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
/// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
/// # editor.set_entry("/Root/Names", Object::Dict(names))?;
/// # let form = Document::open(editor.save(&Default::default()))?;
/// # let bytes = editor.save(&Default::default());
/// let mut guest = FdfNamedPage::new("GUEST");
/// guest.file = Some(FdfNamedFile::new("guests.pdf").with_data(bytes));
/// let mut file = FdfFile::default();
/// file.pages.push(FdfPage::new(vec![FdfTemplate::new(guest)]));
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let blank = Document::open(builder.finish())?;
/// let mut editor = blank.editor();
/// let done = file.apply(&mut editor)?;
/// assert_eq!((done.pages.len(), done.unplaced.len()), (1, 0));
/// assert_eq!((editor.page_count(), editor.fields().len()), (2, 1));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FdfNamedPage {
    /// The name, as [`PageTemplate::name`](crate::PageTemplate::name) has it.
    pub name: Vec<u8>,
    /// The file that the page is in (`/F`), where that is not the document that the FDF file is
    /// for.
    pub file: Option<FdfNamedFile>,
}

impl FdfNamedPage {
    /// The page that is called `name` in the document that the file is for.
    #[must_use]
    pub fn new(name: impl Into<Vec<u8>>) -> FdfNamedPage {
        FdfNamedPage {
            name: name.into(),
            file: None,
        }
    }
}

/// Reads `value`, the entry `/Pages` of the FDF dictionary, into the file that `answer` is of,
/// and answers how much of it that is.
pub(super) fn read(
    doc: &CosDocument,
    value: &Object,
    answer: &mut Answer,
) -> Result<Read, FormDataError> {
    let pages = held(doc, value);
    let Some(pages) = pages.as_array() else {
        return Ok(Read::Nothing);
    };
    let mut is_all = true;
    for page in pages {
        let read = read_page(doc, &held(doc, page), answer)?;
        let whole = answer.whole.as_mut();
        // What there was no room for is not there, so that the page is not what the file has.
        let Some(whole) = whole.filter(|whole| !whole.room.is_spent()) else {
            is_all = false;
            break;
        };
        is_all &= matches!(read, Some((_, true)));
        whole.file.pages.extend(read.map(|(page, _)| page));
    }
    let whole = answer.whole.as_ref();
    let is_any = whole.is_some_and(|whole| !whole.file.pages.is_empty());
    Ok(match (is_all, is_any) {
        (true, _) => Read::All,
        (false, true) => Read::Part,
        (false, false) => Read::Nothing,
    })
}

/// The page that `value` is of, and whether that is all of it. `None` where it is none, or has
/// no template that can be read.
fn read_page(
    doc: &CosDocument,
    value: &Object,
    answer: &mut Answer,
) -> Result<Option<(FdfPage, bool)>, FormDataError> {
    let Object::Dict(dict) = value else {
        return Ok(None);
    };
    let listed = dict.get(doc.intern(b"Templates"));
    let listed = listed.map(|listed| held(doc, listed));
    let listed = listed.as_deref().and_then(Object::as_array);
    let listed = listed.unwrap_or_default();
    let Some(whole) = answer.whole.as_mut() else {
        return Ok(None);
    };
    if !whole.goes_through::<FdfPage>(dict.len().saturating_add(listed.len())) {
        return Ok(None);
    }
    let mut page = FdfPage::default();
    let mut is_all = is_only(doc, dict, &[b"Templates", b"Info"]);
    let info = dict.get(doc.intern(b"Info"));
    if let Some(info) = info.filter(|info| !is_null(doc, info)) {
        page.info = whole.dictionary(info);
        is_all &= page.info.is_some();
    }
    for template in listed {
        let read = read_template(doc, &held(doc, template), answer)?;
        is_all &= matches!(read, Some((_, true)));
        page.templates.extend(read.map(|(template, _)| template));
    }
    let is_one = !page.templates.is_empty();
    Ok(is_one.then_some((page, is_all)))
}

/// The template that `value` is of, and whether that is all of it. `None` where it does not say
/// which page it is.
fn read_template(
    doc: &CosDocument,
    value: &Object,
    answer: &mut Answer,
) -> Result<Option<(FdfTemplate, bool)>, FormDataError> {
    let (Object::Dict(dict), Some(whole)) = (value, answer.whole.as_mut()) else {
        return Ok(None);
    };
    if !whole.goes_through::<FdfTemplate>(dict.len()) {
        return Ok(None);
    }
    let stated = |key: &[u8]| {
        let value = dict.get(doc.intern(key));
        value.filter(|value| !is_null(doc, value))
    };
    let named = stated(b"TRef").and_then(|named| whole.named_page(named));
    let Some((page, is_named)) = named else {
        return Ok(None);
    };
    let mut is_all = is_named && is_only(doc, dict, &[b"TRef", b"Fields", b"Rename"]);
    let mut template = FdfTemplate::new(page);
    if let Some(rename) = stated(b"Rename") {
        match *held(doc, rename) {
            Object::Bool(is_renamed) => template.is_renamed = is_renamed,
            _ => is_all = false,
        }
    }
    if let Some(fields) = stated(b"Fields") {
        // They are read as those of the file are, to be those of the template.
        let of_the_file = std::mem::take(&mut whole.file.fields);
        let values = std::mem::take(&mut answer.data.fields);
        answer.is_of_a_page = true;
        is_all &= read_fields(doc, fields, answer)? == Read::All;
        answer.is_of_a_page = false;
        template.values = std::mem::replace(&mut answer.data.fields, values);
        if let Some(whole) = answer.whole.as_mut() {
            template.fields = std::mem::replace(&mut whole.file.fields, of_the_file);
        }
    }
    Ok(Some((template, is_all)))
}

/// Whether `dict` has no entry but those under `keys`.
fn is_only(doc: &CosDocument, dict: &Dict, keys: &[&[u8]]) -> bool {
    dict.iter().all(|(key, value)| {
        let key = doc.name_bytes(*key).unwrap_or_default();
        keys.contains(&&*key) || is_null(doc, value)
    })
}

impl Whole {
    /// Pays for one more `T`, and for going through as many `entries`, which may be so more than
    /// once. Whether there was the room for that.
    pub(super) fn goes_through<T>(&mut self, entries: usize) -> bool {
        let entries = entries.saturating_mul(size_of::<Object>());
        self.room.spend(entries.saturating_add(size_of::<T>()))
    }

    /// The page that `value` refers to (Table 250), and whether that is all it says.
    pub(super) fn named_page(&mut self, value: &Object) -> Option<(FdfNamedPage, bool)> {
        if self.room.is_spent() {
            return None;
        }
        let doc = Arc::clone(&self.document);
        let value = held(&doc, value);
        let dict = value.as_dict()?;
        let name = held(&doc, dict.get(doc.intern(b"Name"))?);
        let name = &name.as_string()?.bytes;
        let is_paid = self.goes_through::<FdfNamedPage>(dict.len());
        if !is_paid || !self.room.spend(name.len()) {
            return None;
        }
        let mut page = FdfNamedPage::new(name.clone());
        let file = dict.get(doc.intern(b"F"));
        if let Some(file) = file.filter(|file| !is_null(&doc, file)) {
            // Without it the page would be one of another document.
            page.file = Some(self.named_file(file)?);
        }
        Some((page, is_only(&doc, dict, &[b"Name", b"F"])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form_data::{read_fdf, FdfFile, FormDataWarning, MAX_FORM_DATA_BYTES};
    use crate::FieldValue;

    fn file(pages: &str, objects: &str) -> Vec<u8> {
        format!(
            "%FDF-1.2\n1 0 obj\n<< /FDF << /Pages [{pages}] /Fields [<< /T (a) /V (b) >>] >> >>\n\
             endobj\n{objects}trailer\n<< /Root 1 0 R >>\n%%EOF\n"
        )
        .into_bytes()
    }

    /// Any number of pages may have one list of fields, which each has its own copy of: what is
    /// gone through for them all is what a file may ask for, whether or not a name or a value
    /// comes of it.
    #[test]
    fn a_list_of_fields_is_paid_for_by_each_page_that_has_it() {
        let templates = |count: usize| "2 0 R ".repeat(count);
        let of = |fields: &str, count: usize| {
            let objects = format!(
                "2 0 obj\n<< /TRef << /Name (p) >> /Fields 3 0 R >>\nendobj\n\
                 3 0 obj\n[{fields}]\nendobj\n4 0 obj\n<< /T (x) /V 5 0 R >>\nendobj\n"
            );
            let page = format!("<< /Templates [{}] >>", templates(count));
            let bytes = file(&page, &objects);
            assert!(bytes.len() < 32 << 10, "{}", bytes.len());
            FdfFile::read(&bytes)
        };
        let fields = "<< /T (x) /V (y) >> ".repeat(1000);
        let read = of(&fields, 3).expect("there is room");
        let read = read.pages[0].templates.iter().map(|it| it.values.len());
        assert_eq!(read.collect::<Vec<_>>(), [1000; 3]);
        assert_eq!(of(&fields, 1000), Err(FormDataError::TooLarge));
        // Entries that are no fields, and fields that are none in a dictionary of many entries.
        let many: String = (0..1000).map(|at| format!("/K{at} 0 ")).collect();
        for nothing in ["0 ".repeat(5000), format!("<< /Kids [<< {many} >>] >>")] {
            assert!(of(&nothing, 1).is_ok());
            assert_eq!(of(&nothing, 2000), Err(FormDataError::TooLarge));
        }
    }

    /// The rest of a page has the room of what a file says beside its values: what finds none is
    /// told, with all that comes after it, and the values are as they are.
    #[test]
    fn a_page_that_there_is_no_room_for_is_told() {
        let part = FormDataWarning::PartUnreadable {
            what: "Pages".to_owned(),
            field: String::new(),
        };
        let name = "n".repeat(64 << 10);
        let named = format!("2 0 obj\n({name})\nendobj\n");
        let page = "<< /Templates [<< /TRef << /Name 2 0 R >> >>] >> ";
        let templates = "3 0 obj\n<< /TRef << /Name (p) >> >>\nendobj\n";
        let templates = format!("{templates}4 0 obj\n[{}]\nendobj\n", "3 0 R ".repeat(3000));
        for (pages, objects, least, most) in [
            // Each has its copy of one name.
            (page.repeat(2000), named, 900, 1024),
            // Each has as many templates as all have pages.
            (
                "<< /Templates 4 0 R >> ".repeat(3000),
                templates,
                50,
                MAX_FORM_DATA_BYTES / size_of::<FdfTemplate>() / 3000,
            ),
        ] {
            let bytes = file(&pages, &objects);
            let whole = FdfFile::read(&bytes).expect("the values are read");
            let there = whole.pages.len();
            assert!((least..=most).contains(&there), "{there}");
            assert_eq!(whole.data.warnings, std::slice::from_ref(&part));
            let value = FieldValue::Text("b".to_owned());
            assert_eq!(whole.data.fields[0].value, value);
            // Every page that there is has all of its templates.
            let templates = whole.pages.iter().map(|page| page.templates.len());
            let first = whole.pages[0].templates.len();
            assert!(templates.into_iter().all(|count| count == first));
            assert_eq!(
                read_fdf(&bytes).expect("it is read").fields,
                whole.data.fields
            );
        }
    }
}
