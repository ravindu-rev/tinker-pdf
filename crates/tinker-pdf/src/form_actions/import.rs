//! What an import-data action does with the file that it names (12.7.5.4), once the program that
//! performs it has read that file.
//!
//! Feature documentation: `docs/features/forms.md`.

use std::borrow::Cow;
use std::collections::HashMap;

use tinker_pdf_cos::{DocumentEditor, Field, FieldValue, FillRejection, ObjRef, SkippedWidget};

use crate::field_flags;
use crate::form_data::{given, read_fdf, FormDataError, FormDataWarning};

/// What an import has done to a form ([`import_data`]).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ImportedData {
    /// The fields that have the value that the file has for them.
    pub filled: Vec<ObjRef>,
    /// The names in the file that no field of the form has.
    pub missing: Vec<String>,
    /// The fields that the value which the file has for them is none for, and why. Each has the
    /// value that it had.
    pub refused: Vec<FillRejection>,
    /// The widgets of the fields that were filled whose look could not be drawn.
    pub skipped: Vec<SkippedWidget>,
    /// What the file has beside values, which is not read.
    pub warnings: Vec<FormDataWarning>,
}

/// Imports `file`, an FDF file, into the form that `editor` has, as an import-data action does
/// with the one it names (12.7.5.4): a field is given the value that the file has under its
/// name.
///
/// A field that its flag has read only is given it too: that bars the user from it, and is
/// there for a value that comes from elsewhere (Table 221). What the form has no field for, and
/// what a field does not take, hinders nothing else, where [`apply`](crate::form_data::apply)
/// takes all of the data or none. A field that the file names without a value keeps its own,
/// and one that is there twice has the last. Nothing is calculated
/// ([`DocumentEditor::recalculate`]).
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
/// What [`read_fdf`](crate::form_data::read_fdf) says of a file that is none; the form is as it
/// was.
pub fn import_data(
    editor: &mut DocumentEditor,
    file: &[u8],
) -> Result<ImportedData, FormDataError> {
    let _entry = editor.enter("form_actions::import_data");
    let data = read_fdf(file)?;
    let mut done = ImportedData {
        warnings: data.warnings,
        ..ImportedData::default()
    };
    let has_value = |value: &FieldValue| !matches!(value, FieldValue::None);
    let stated = data.fields.iter().enumerate();
    let stated = stated.filter(|(_, field)| has_value(&field.value));
    let last: HashMap<&str, usize> = stated
        .map(|(at, field)| (field.name.as_str(), at))
        .collect();

    let fields = editor.fields();
    let mut named: HashMap<&str, &Field> = HashMap::new();
    for field in &fields {
        // The first of a name is the one it addresses.
        named.entry(&field.name).or_insert(field);
    }
    for (at, stated) in data.fields.iter().enumerate() {
        if last.get(stated.name.as_str()) != Some(&at) {
            continue;
        }
        let Some(field) = named.get(stated.name.as_str()) else {
            done.missing.push(stated.name.clone());
            continue;
        };
        let mut field = Field::clone(field);
        field.flags &= !field_flags::READ_ONLY;
        let value = given(&field, Cow::Borrowed(&stated.value));
        match value.and_then(|value| editor.give(&field, &value)) {
            Ok(skipped) => {
                done.filled.push(field.reference);
                done.skipped.extend(skipped);
            }
            Err(reason) => done.refused.push(FillRejection {
                field: stated.name.clone(),
                reason,
            }),
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subset::tests_support::written_support::authored;
    use crate::{DocumentBuilder, NewField, NewFieldKind, Rect};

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
        let file = b"%FDF-1.2\n1 0 obj\n<< /FDF << /Status (done) /Fields [\
            << /V (nameless) >> << /T (name) /Ff 1 /V (Ada) >> << /T (other) /V (too long) >> \
            ] >> >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF";
        let done = import_data(&mut editor, file).expect("the file is read");
        let not_read = |what: &str, field: &str| FormDataWarning::NotRead {
            what: what.to_owned(),
            field: field.to_owned(),
        };
        let told = [
            not_read("Status", ""),
            FormDataWarning::Unnamed,
            not_read("Ff", "name"),
        ];
        for warning in &told {
            assert!(done.warnings.contains(warning), "{warning:?}");
        }
        assert_eq!(done.warnings.len(), told.len());
        let refused = done.refused.iter().map(|it| it.field.as_str());
        assert_eq!(refused.collect::<Vec<_>>(), ["other"]);
        assert!(done.missing.is_empty() && done.skipped.is_empty());
        let fields = editor.fields();
        let values = fields
            .iter()
            .map(|field| (field.value.clone(), field.flags));
        let ada = FieldValue::Text("Ada".to_owned());
        assert_eq!(
            values.collect::<Vec<_>>(),
            [(ada, 0), (FieldValue::None, 0)]
        );
    }
}
