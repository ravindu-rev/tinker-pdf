//! Fields made of the places that a page leaves to be filled in
//! (`docs/design/form-detection.md`, "Fields").

use std::collections::BTreeMap;

use super::names::Names;
use super::{without_label, DetectedField, DetectedKind};
use crate::{
    field_flags, AddFieldRejection, DocumentEditor, FieldBorder, FieldLook, NewField, NewFieldKind,
    ObjRef, Rect,
};

/// The state of a check box that is ticked.
const TICKED: &str = "Yes";

/// A field that [`create_fields`] made.
///
/// ```
/// # use tinker_pdf::form_detect::{create_fields, CreatedField};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F", 10.0, 20.0, 156.0, "First name:");
/// #     page.raw(b"100 150 180 18 re S\n");
/// #     page.raw(b"20 100 10 10 re S\n");
/// #     page.text(b"F", 10.0, 36.0, 101.0, "Married");
/// # });
/// # let document = Document::open(builder.finish())?;
/// let places = document.page(0).ok_or("no page")?.detected_fields().fields;
/// let mut editor = document.editor();
/// let made: Vec<CreatedField> = create_fields(&mut editor, 0, &places)?;
/// // A program that has fields of its own to put them beside.
/// let names: Vec<&str> = made.iter().map(|field| field.name.as_str()).collect();
/// assert_eq!(names, ["first_name", "married"]);
/// assert_eq!(editor.fields()[1].reference, made[1].reference);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CreatedField {
    /// The name it was given.
    pub name: String,
    /// The field, which is its own widget.
    pub reference: ObjRef,
}

/// Makes a form field of each of `fields`, places that
/// [`Page::detected_fields`](crate::Page::detected_fields) found on page `page` of the document
/// that `editor` edits, or none of them, and says what each was made as, in their order.
///
/// A place for a text is a text field, of several lines where the place has room for them; a
/// comb is a text field of as many characters as it has cells ([`field_flags::COMB`]); and a
/// square is a check box that draws its mark alone, since the page has the square. What is
/// filled in runs the way the place is written in.
///
/// Each has the name [`DetectedField::name`] says, whatever its caller has made of that, or
/// where something has it by then, as a field of another page that asks for the same thing may,
/// that name with the first number from 2 on with which nothing has it.
///
/// # Errors
///
/// [`AddFieldRejection`] for the first place that no field can be made of, and then nothing was
/// written: there is no such page, or a rectangle, a name, a turn or a number of cells that a
/// caller has changed is none.
///
/// ```
/// use tinker_pdf::form_detect::create_fields;
/// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 40 160 20 re S"));
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// for index in 0..document.page_count() {
///     let Some(page) = document.page(index) else { continue };
///     create_fields(&mut editor, index, &page.detected_fields().fields)?;
/// }
/// assert_eq!(editor.fields().len(), 1);
/// # let _ = editor.save(&WriteOptions::default());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn create_fields(
    editor: &mut DocumentEditor,
    page: u32,
    fields: &[DetectedField],
) -> Result<Vec<CreatedField>, AddFieldRejection> {
    let _entry = editor.enter("form_detect::create_fields");
    // The names in use beneath each group that one of the names is in.
    let mut in_use: BTreeMap<&str, Names> = BTreeMap::new();
    let mut made = Vec::with_capacity(fields.len());
    for field in fields {
        let group = field.name.rfind('.').map_or(0, |at| at + 1);
        let (group, own) = field.name.split_at(group);
        let names = in_use
            .entry(group)
            .or_insert_with(|| Names::beside(editor.names_in_use(group)));
        let own = names.again(own, field.label.as_deref(), without_label(field.kind));
        made.push(field_of(field, page, format!("{group}{own}")));
    }
    let references = editor.add_fields(&made)?;
    let made = made.into_iter().zip(references);
    let made = made.map(|(field, reference)| CreatedField {
        name: field.name,
        reference,
    });
    Ok(made.collect())
}

/// The field that is made of `place`, on page `page`.
fn field_of(place: &DetectedField, page: u32, name: String) -> NewField {
    let (x0, y0, x1, y1) = place.rect;
    let rect = Rect { x0, y0, x1, y1 };
    let text = |max_len| NewFieldKind::Text {
        page,
        rect,
        value: None,
        max_len,
    };
    let (kind, flags) = match place.kind {
        DetectedKind::Text { multiline: false } => (text(None), 0),
        DetectedKind::Text { multiline: true } => (text(None), field_flags::MULTILINE),
        DetectedKind::Comb { cells } => (text(Some(cells)), field_flags::COMB),
        DetectedKind::CheckBox => {
            let kind = NewFieldKind::Checkbox {
                page,
                rect,
                export: TICKED.to_owned(),
                checked: false,
            };
            (kind, 0)
        }
    };
    let no_line = FieldBorder {
        width: 0.0,
        ..FieldBorder::new(vec![0.0])
    };
    let mut field = NewField::new(name, kind);
    field.flags = flags;
    field.look = FieldLook {
        border: (place.kind == DetectedKind::CheckBox).then_some(no_line),
        rotation: place.rotation,
        ..FieldLook::default()
    };
    field
}
