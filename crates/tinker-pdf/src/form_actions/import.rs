//! What an import-data action does with the file that it names (12.7.5.4), once the program that
//! performs it has read that file.
//!
//! Feature documentation: `docs/features/forms.md`.

use tinker_pdf_cos::{DocumentEditor, FillRejection, ObjRef, SkippedWidget, TreeWriteError};

use crate::form_data::{
    as_stated, put, AddedPage, FdfFile, FormDataError, FormDataWarning, ImportedAnnotation,
    UnfitEntry, UnplacedPage,
};
use crate::host_resources::HostResources;

/// What an import has done to a form ([`import_data`], [`import_file`]).
///
/// What somebody is told of a file that did not all fit into a form:
///
/// ```
/// # use tinker_pdf::form_actions::{import_data, ImportedData};
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// let file = b"%FDF-1.2
/// 1 0 obj
/// << /FDF << /Fields [<< /T (name) /V (Ada) >> << /T (fax) /V (none) >>] /Status (Thank you) >> >>
/// endobj
/// trailer
/// << /Root 1 0 R >>
/// %%EOF";
/// let done: ImportedData = import_data(&mut editor, file)?;
/// let told = format!("{} filled in, no field for {}", done.filled.len(), done.missing.join(", "));
/// assert_eq!(told, "1 filled in, no field for fax");
/// assert_eq!(done.file.status.as_deref(), Some("Thank you"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ImportedData {
    /// The fields that have the value that the file has for them.
    pub filled: Vec<ObjRef>,
    /// The fields, and those that others are beneath, that the file has changed otherwise: their
    /// flags, what there is to choose from, their looks and what is done with them.
    pub changed: Vec<ObjRef>,
    /// The names in the file that no field of the form has.
    pub missing: Vec<String>,
    /// The fields that the value which the file has for them is none for, and why. Each has the
    /// value that it had.
    pub refused: Vec<FillRejection>,
    /// What the file says of a field that has no place for it.
    pub unfit: Vec<UnfitEntry>,
    /// The pages that the document has got after its own, in their order.
    pub pages: Vec<AddedPage>,
    /// The named pages that are not where the file has them, on a page or in a button.
    pub unplaced: Vec<UnplacedPage>,
    /// Why the document has not got the scripts that the file has for it, where it has not.
    pub scripts_refused: Option<TreeWriteError>,
    /// What became of each annotation that the file has, as
    /// [`import_annotations`](crate::form_data::import_annotations) says it: one that its page
    /// has already is left as it is there.
    pub annotations: Vec<ImportedAnnotation>,
    /// Why the document has got none of them, where it has none for another reason than theirs.
    pub annotations_refused: Option<FormDataError>,
    /// The widgets whose look could not be drawn.
    pub skipped: Vec<SkippedWidget>,
    /// What of the file is not read.
    pub warnings: Vec<FormDataWarning>,
    /// The file, with all that is for whoever imports it and not for the document: what there is
    /// to show ([`FdfFile::status`]), the scripts that are for just before and just after
    /// ([`FdfFile::scripts`]), the files that are within it. Its warnings are in `warnings`.
    pub file: FdfFile,
}

/// Imports `file`, an FDF file, into the form that `editor` has, as an import-data action does
/// with the one it names (12.7.5.4): a field is given the value that the file has under its
/// name, and all else that the file says of it, and the document gets the pages and the
/// annotations that the file has for it.
///
/// This is [`FdfFile::read`] and [`import_file`]. A program that does not know who wrote the
/// file takes the actions out of it between the two ([`FdfFile::remove_actions`]): they are the
/// document's own once they are imported.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let blank = Document::open(builder.finish())?;
/// # let mut editor = blank.editor();
/// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("name", kind))?;
/// use tinker_pdf::form_actions::import_data;
///
/// let file = b"%FDF-1.2
/// 1 0 obj
/// << /FDF << /Fields [<< /T (name) /V (Ada) >> << /T (born) /V (1815) >>] >> >>
/// endobj
/// trailer
/// << /Root 1 0 R >>
/// %%EOF";
/// let done = import_data(&mut editor, file)?;
/// assert_eq!(done.filled, [editor.fields()[0].reference]);
/// assert_eq!(done.missing, ["born"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// What [`FdfFile::read`] says of a file that is none; the form is as it was.
pub fn import_data(
    editor: &mut DocumentEditor,
    file: &[u8],
) -> Result<ImportedData, FormDataError> {
    let _entry = editor.enter("form_actions::import_data");
    Ok(import_file(editor, FdfFile::read(file)?))
}

/// Imports `file` into the form that `editor` has, as [`import_data`] does with the bytes of
/// one: as much of it as the form takes, where [`FdfFile::apply`] takes all of the values or
/// none.
///
/// A field that its flag has read only is given its value too: that bars the user from it, and
/// is there for a value that comes from elsewhere (Table 221). What the form has no field for,
/// and what a field does not take, hinders nothing else. A field that the file names without a
/// value keeps its own, and one that is there twice has the last. A page of the file has those
/// of its templates that there are, and is not made where that is none; what the file has for
/// the fields of another is given to none. Nothing is calculated
/// ([`DocumentEditor::recalculate`]).
///
/// A file from somebody unknown, without anything that it would have the form do:
///
/// ```
/// # use tinker_pdf::form_actions::import_file;
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # use tinker_pdf::form_data::FdfFile;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # let file = b"%FDF-1.2
/// # 1 0 obj
/// # << /FDF << /Fields [
/// # << /T (name) /V (Ada) /A << /S /URI /URI (https://example.com/) >> >> << /T (fax) /V (none) >>
/// # ] >> >>
/// # endobj
/// # trailer
/// # << /Root 1 0 R >>
/// # %%EOF";
/// let mut file = FdfFile::read(file)?;
/// file.remove_actions();
/// let done = import_file(&mut editor, file);
/// // The field that there is has its value, and the one that there is none of hinders nothing.
/// assert_eq!((done.filled.len(), done.missing.as_slice()), (1, &["fax".to_string()][..]));
/// assert!(editor.object_at("/Root/AcroForm/Fields/0/A").is_err());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn import_file(editor: &mut DocumentEditor, file: FdfFile) -> ImportedData {
    let _entry = editor.enter("form_actions::import_file");
    imported(editor, file, None)
}

/// [`import_file`], with `files` to ask for the other files that the named pages of `file` are
/// in, as [`FdfFile::apply_with`] asks.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::form_actions::import_file_with;
/// # use tinker_pdf::{
/// #     Dict, Document, DocumentBuilder, HostResources, NewField, NewFieldKind, Object, Rect,
/// #     ResourceName,
/// # };
/// # use tinker_pdf::form_data::{FdfFile, FdfNamedFile, FdfNamedPage, FdfPage, FdfTemplate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let blank = Document::open(builder.finish())?;
/// # let mut editor = blank.editor();
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
/// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
/// # editor.set_entry("/Root/Names", Object::Dict(names))?;
/// # let bytes = editor.save(&Default::default());
/// # let mut guest = FdfNamedPage::new("GUEST");
/// # guest.file = Some(FdfNamedFile::new("guests.pdf"));
/// # let mut file = FdfFile::default();
/// # file.pages.push(FdfPage::new(vec![FdfTemplate::new(guest)]));
/// # let mut editor = blank.editor();
/// // `file` has a page for the form that is in `guests.pdf`, which the program has.
/// let ours = move |name: &ResourceName| {
///     name.as_str().ends_with("guests.pdf").then(|| bytes.clone())
/// };
/// let mut files = HostResources::new(Arc::new(ours));
/// let done = import_file_with(&mut editor, file, &mut files);
/// assert_eq!((done.pages.len(), done.unplaced.len()), (1, 0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn import_file_with(
    editor: &mut DocumentEditor,
    file: FdfFile,
    files: &mut HostResources,
) -> ImportedData {
    let _entry = editor.enter("form_actions::import_file_with");
    imported(editor, file, Some(files))
}

fn imported(
    editor: &mut DocumentEditor,
    mut file: FdfFile,
    files: Option<&mut HostResources>,
) -> ImportedData {
    // Nothing is refused of a file that is not taken strictly.
    let put = put(editor, (&file, files), as_stated, false).unwrap_or_default();
    ImportedData {
        filled: put.applied.filled,
        changed: put.applied.changed,
        missing: put.applied.missing,
        refused: put.refused,
        unfit: put.applied.unfit,
        pages: put.applied.pages,
        unplaced: put.applied.unplaced,
        scripts_refused: put.scripts,
        annotations: put.applied.annotations,
        annotations_refused: put.annotations,
        skipped: put.applied.skipped,
        warnings: std::mem::take(&mut file.data.warnings),
        file,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subset::tests_support::written_support::authored;
    use crate::{DocumentBuilder, FieldValue, NewField, NewFieldKind, Rect};

    /// What a file has beside values is told and not read, and hinders nothing; and so does an
    /// entry that has no name, which is not given to a field that has none.
    #[test]
    fn what_is_not_read_is_told() {
        let mut builder = DocumentBuilder::new();
        builder.add_page(200.0, 100.0, |_| {});
        let mut editor = authored("a blank page", builder.finish()).editor();
        for name in ["name", "other"] {
            let rect = Rect {
                x0: 20.0,
                y0: 40.0,
                x1: 180.0,
                y1: 60.0,
            };
            let kind = NewFieldKind::Text {
                page: 0,
                rect,
                value: None,
                max_len: Some(3),
            };
            let made = editor.add_field(&NewField::new(name, kind));
            made.expect("a field is made");
        }
        let file = b"%FDF-1.2\n1 0 obj\n<< /FDF << /Status (done) /Thanks (you) /Fields [\
            << /V (nameless) >> << /T (name) /Ff 1 /X 1 /V (Ada) >> \
            << /T (other) /V (too long) >> ] >> >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF";
        let done = import_data(&mut editor, file).expect("the file is read");
        let not_read = |what: &str, field: &str| FormDataWarning::NotRead {
            what: what.to_owned(),
            field: field.to_owned(),
        };
        let told = [
            not_read("Thanks", ""),
            FormDataWarning::Unnamed,
            not_read("X", "name"),
        ];
        for warning in &told {
            assert!(done.warnings.contains(warning), "{warning:?}");
        }
        assert_eq!(done.warnings.len(), told.len());
        let refused = done.refused.iter().map(|it| it.field.as_str());
        assert_eq!(refused.collect::<Vec<_>>(), ["other"]);
        assert!(done.missing.is_empty() && done.skipped.is_empty());
        assert_eq!(done.file.status.as_deref(), Some("done"));
        let fields = editor.fields();
        let values = fields
            .iter()
            .map(|field| (field.value.clone(), field.flags));
        let ada = FieldValue::Text("Ada".to_owned());
        assert_eq!(
            values.collect::<Vec<_>>(),
            [(ada, 1), (FieldValue::None, 0)]
        );
    }
}
