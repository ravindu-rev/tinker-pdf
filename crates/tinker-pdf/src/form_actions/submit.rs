//! What a submit-form action sends (12.7.5.2), for the program that sends it: the engine
//! opens no connection, and reads no file that a field names.
//!
//! Feature documentation: `docs/features/forms.md`, which has it flag by flag.

use std::fmt;

use tinker_pdf_cos::dest::{
    uri_of, ActionTarget, FieldSelection, SentAnnotations, SentFile, SubmitForm, SubmitFormat,
    SubmitMethod,
};
use tinker_pdf_cos::script::canonical_date;
use tinker_pdf_cos::write::{WriteMode, WriteOptions};
use tinker_pdf_cos::{
    decode_text_string, Dict, DocumentEditor, Field, FieldKind, FieldValue, ObjRef, Object,
    PdfString, Rect, Resolve, SaveRefusal, Script,
};

use super::html::{self, Content, Entry};
use crate::field_flags;
use crate::form_data::{
    has_markup, value_cost, write_markup, write_names, write_string, Beside, FieldData, FormData,
    FormDataError, MAX_FORM_DATA_BYTES,
};
use crate::glyph_match::locked;

/// What gives the contents of the file at a path, and nothing where there is none to be read.
pub type ReadFile<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

/// What of a submission the program that sends it knows, and the document does not say.
/// [`submission_by`] takes the same with the function by itself.
///
/// What a server is told besides what the fields have: where the form is, and what is in a file
/// that one of them names:
///
/// ```
/// # use tinker_pdf::form_actions::{submission, Sender, SubmitForm, SubmitFormat, SubmitMethod};
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect, field_flags};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # let mut cv = NewField::new("cv", kind);
/// # cv.flags = field_flags::FILE_SELECT;
/// # editor.add_field(&cv)?;
/// # editor.fill_field("cv", "cv.txt")?;
/// # let html = SubmitFormat::Html { method: SubmitMethod::Post, coordinates: false };
/// # let url = Some("https://example.org/form".to_owned());
/// # let action = SubmitForm { url, format: html, ..SubmitForm::default() };
/// let read = |path: &str| (path == "cv.txt").then(|| b"a life".to_vec());
/// let sender = Sender { file: Some("job.pdf"), read: Some(&read), ..Sender::default() };
/// let sent = submission(&editor, &action, &sender)?;
/// assert!(sent.body.windows(6).any(|bytes| bytes == b"a life"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Default)]
pub struct Sender<'a> {
    /// Where the document's file is, its path or its URL: the file that the data say they are
    /// of, which they do not where this is `None`.
    pub file: Option<&'a str>,
    /// Reads the file at a path that a field holds ([`field_flags::FILE_SELECT`]), whose
    /// contents are what is sent for it.
    pub read: Option<ReadFile<'a>>,
    /// The widget whose click set the action off, and where in it the click was: across and up
    /// its page, as its rectangle is. Of an action that none did there is nothing to say.
    pub pressed: Option<(ObjRef, f64, f64)>,
    /// What the server calls the user who sends the data. The markup annotations whose `/T` is
    /// this name (Table 170) are the user's, and an action may ask for those alone (Table 237,
    /// flag 11). An empty name is none.
    pub user: Option<&'a str>,
}

impl fmt::Debug for Sender<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sender")
            .field("file", &self.file)
            .field("read", &self.read.is_some())
            .field("pressed", &self.pressed)
            .field("user", &self.user)
            .finish()
    }
}

/// What a submit-form action sends, where to and how.
///
/// A form that is sent in the address itself:
///
/// ```
/// # use tinker_pdf::form_actions::{
/// #     submission, Sender, Submission, SubmitForm, SubmitFormat, SubmitMethod,
/// # };
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # editor.fill_field("name", "Ada")?;
/// # let html = SubmitFormat::Html { method: SubmitMethod::Get, coordinates: false };
/// # let url = Some("https://example.org/find".to_owned());
/// # let action = SubmitForm { url, format: html, ..SubmitForm::default() };
/// let sent: Submission = submission(&editor, &action, &Sender::default())?;
/// assert_eq!(sent.method, SubmitMethod::Get);
/// assert_eq!(sent.url, "https://example.org/find?name=Ada");
/// assert!(sent.body.is_empty() && sent.content_type.is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submission {
    /// The URL that the action names, with the data in its query where they are sent by GET.
    pub url: String,
    /// The method of the HTTP request.
    pub method: SubmitMethod,
    /// The MIME type of the body, as a `Content-Type` has it; `None` where there is no body.
    pub content_type: Option<String>,
    /// The body of the request.
    pub body: Vec<u8>,
    /// What the action lists that no field of the form is, in its order.
    pub missing: Vec<ActionTarget>,
}

/// Why nothing is there to be sent.
///
/// ```
/// # use tinker_pdf::form_actions::{submission, Sender, SubmitError, SubmitForm};
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// // An action that does not say where the form is to go.
/// let refused = submission(&editor, &SubmitForm::default(), &Sender::default());
/// assert_eq!(refused, Err(SubmitError::NoUrl));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SubmitError {
    /// The action does not say where to.
    ///
    /// Remedy: give the action an address.
    NoUrl,
    /// A field is for a file, and the contents of the one it names are not to be had of
    /// [`Sender::read`].
    ///
    /// Remedy: have the host read the file, or clear the field.
    FileUnread {
        /// The field's name.
        field: String,
        /// The path that it holds.
        path: String,
    },
    /// The data cannot be written in the format that is asked for, there are more of them than
    /// [`MAX_FORM_DATA_BYTES`], or no password has opened the document that has them.
    Data(FormDataError),
    /// The document goes along, and its bytes are not all to be had.
    ///
    /// Remedy: fetch the ranges that the source was asked for, and ask again.
    DocumentUnread,
    /// The document goes along, and may not be written.
    Save(SaveRefusal),
    /// What the flag at this position asks for (Table 237, counted from 1) is not to be told of
    /// the document: 11, the markup annotations that the user made, where it has any and
    /// [`Sender::user`] does not say who that is.
    ///
    /// Remedy: say who the user is in `form_actions::Sender::user`, or take the
    /// flag off.
    Flag(u32),
}

impl fmt::Display for SubmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubmitError::NoUrl => f.write_str("the action does not say where to submit to"),
            SubmitError::FileUnread { field, path } => {
                write!(f, "{field}: the file {path:?} cannot be read")
            }
            SubmitError::Data(error) => write!(f, "{error}"),
            SubmitError::DocumentUnread => f.write_str("the document cannot be read whole"),
            SubmitError::Save(refusal) => write!(f, "{refusal}"),
            SubmitError::Flag(11) => f.write_str(
                "flag 11 of the action asks for the annotations of the user, who is not known",
            ),
            SubmitError::Flag(position) => {
                write!(
                    f,
                    "what flag {position} of the action asks for cannot be sent"
                )
            }
        }
    }
}

impl std::error::Error for SubmitError {}

/// What `action` sends of the form that `editor` has, as the form now is (12.7.5.2): of the
/// fields that it lists, those that may be exported, in the format it asks for.
///
/// A field with no value is sent where the action says so, by its name alone. The value of a
/// push button is its appearance, which FDF alone can carry, and it is sent where the action
/// lists fields; what signs a document is no value here, and goes with the document. The markup
/// annotations that it may ask for go along in FDF as
/// [`export_annotations`](crate::form_data::export_annotations) takes them out of the document.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let blank = Document::open(builder.finish())?;
/// # let mut editor = blank.editor();
/// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("full name", kind))?;
/// use tinker_pdf::form_actions::{submission, Sender, SubmitForm, SubmitFormat, SubmitMethod};
///
/// editor.fill_field("full name", "Ada Lovelace")?;
/// let action = SubmitForm {
///     url: Some("https://example.org/form".to_owned()),
///     format: SubmitFormat::Html { method: SubmitMethod::Post, coordinates: false },
///     ..SubmitForm::default()
/// };
/// let sent = submission(&editor, &action, &Sender::default())?;
/// assert_eq!(sent.url, "https://example.org/form");
/// assert_eq!(sent.body, b"full+name=Ada+Lovelace");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`SubmitError`]: what an action asks for is made whole or not at all.
pub fn submission(
    editor: &DocumentEditor,
    action: &SubmitForm,
    sender: &Sender<'_>,
) -> Result<Submission, SubmitError> {
    let url = action.url.as_deref().filter(|url| !url.is_empty());
    let url = url.ok_or(SubmitError::NoUrl)?;
    // All of the document, whatever the action says of its fields.
    if let SubmitFormat::Pdf { method } = action.format {
        let sent = posted(url, "application/pdf", document_of(editor)?);
        return Ok(Submission { method, ..sent });
    }
    if locked(editor.document()) {
        // Its names and values are encrypted, which who gets them cannot tell from the text.
        return Err(SubmitError::Data(FormDataError::Locked));
    }

    let fields = editor.fields();
    let selected = action.fields.among(editor, &fields);
    let listed = fields.iter().zip(&selected.fields);
    let sent = listed.filter(|(field, is_in)| **is_in && is_sent(field, action));
    let sent = sent.map(|(field, _)| Sent::of(field, action.canonical_dates));
    let sent: Vec<Sent<'_>> = sent.collect();
    let size = sent.iter().fold(0usize, |size, Sent { field, value }| {
        size.saturating_add(field.name.len() + value_cost(value))
    });
    if size > MAX_FORM_DATA_BYTES {
        return Err(SubmitError::Data(FormDataError::TooLarge));
    }
    let submission = match action.format {
        SubmitFormat::Html { method, .. } => as_html(editor, &sent, action, sender, url, method)?,
        SubmitFormat::Xfdf => {
            let data = as_xfdf(&sent, action, sender)?;
            posted(url, "application/vnd.adobe.xfdf", data)
        }
        // FDF, which is what an action asks for that has no flag of another.
        _ => posted(
            url,
            "application/vnd.fdf",
            as_fdf(editor, &sent, action, sender)?,
        ),
    };
    Ok(Submission {
        missing: selected.missing,
        ..submission
    })
}

/// [`submission`] with what a [`Sender`] is each by itself: `file`, `pressed` and `user` as it
/// has them, and `read`, which answers with nothing for a file there is none of to be read.
///
/// ```
/// # use tinker_pdf::form_actions::{submission_by, SubmitForm};
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # use tinker_pdf::form_data;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # editor.fill_field("name", "Ada")?;
/// # let url = Some("https://example.org/form".to_owned());
/// # let action = SubmitForm { url, ..SubmitForm::default() };
/// // As FDF, which says what document the values are of.
/// let sent = submission_by(&editor, &action, Some("job.pdf"), None, None, |_| None)?;
/// let data = form_data::read_fdf(&sent.body)?;
/// assert_eq!(data.source.as_deref(), Some("job.pdf"));
/// assert_eq!(data.fields[0].value.as_text(), "Ada");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// Those of [`submission`].
pub fn submission_by(
    editor: &DocumentEditor,
    action: &SubmitForm,
    file: Option<&str>,
    pressed: Option<(ObjRef, f64, f64)>,
    user: Option<&str>,
    read: impl Fn(&str) -> Option<Vec<u8>>,
) -> Result<Submission, SubmitError> {
    let sender = Sender {
        file,
        read: Some(&read),
        pressed,
        user,
    };
    submission(editor, action, &sender)
}

/// A submission by POST.
fn posted(url: &str, content_type: &str, body: Vec<u8>) -> Submission {
    Submission {
        url: url.to_owned(),
        method: SubmitMethod::Post,
        content_type: Some(content_type.to_owned()),
        body,
        missing: Vec::new(),
    }
}

// ---- the fields ----------------------------------------------------------

/// Whether `field`, which the action does not leave out, is one to send.
fn is_sent(field: &Field, action: &SubmitForm) -> bool {
    let is_listed = field.kind != FieldKind::PushButton || action.fields != FieldSelection::All;
    let is_exported = field.flags & field_flags::NO_EXPORT == 0;
    // One without a name has nothing that it could be sent by.
    is_listed && is_exported && !field.name.is_empty()
}

/// A field that is sent, and its value.
struct Sent<'f> {
    field: &'f Field,
    value: FieldValue,
}

impl<'f> Sent<'f> {
    /// `field` as it is sent, where `are_dates` a date as 7.9.4 writes one.
    fn of(field: &'f Field, are_dates: bool) -> Sent<'f> {
        let value = match field.kind {
            FieldKind::PushButton | FieldKind::Signature => FieldValue::None,
            _ => field.exported_value(),
        };
        let value = match value {
            FieldValue::Text(text) if are_dates => {
                FieldValue::Text(date_in(field, &text).unwrap_or(text))
            }
            value => value,
        };
        let is_empty = match &value {
            // Nothing is selected, and no file.
            FieldValue::Many(texts) => texts.is_empty(),
            FieldValue::Text(path) => path.is_empty() && is_for_file(field),
            _ => false,
        };
        let value = if is_empty { FieldValue::None } else { value };
        Sent { field, value }
    }
}

/// The date that `text` is, which `field` has for its value: one that a script of the field
/// takes for a date, that by which it is shown before that by which it is typed.
fn date_in(field: &Field, text: &str) -> Option<String> {
    let scripts = [&field.scripts.format, &field.scripts.keystroke];
    let mut scripts = scripts.into_iter().flatten().filter_map(Script::source);
    scripts.find_map(|script| canonical_date(script, text))
}

/// Whether what `field` holds is the path of a file (Table 228's FileSelect).
fn is_for_file(field: &Field) -> bool {
    field.kind == FieldKind::Text && field.flags & field_flags::FILE_SELECT != 0
}

/// What the state that `field`, a check box or a radio group, is in is exported as: what the
/// field calls the button that shows it, where it has a text for each (12.7.4.2.3), and the
/// state's own name.
fn exported_state<'f>(editor: &DocumentEditor, field: &'f Field, state: &'f str) -> &'f str {
    if field.options.is_empty() {
        return state;
    }
    let (look, normal) = (editor.intern(b"AP"), editor.intern(b"N"));
    let name = editor.intern(state.as_bytes());
    let shows = |widget: &ObjRef| {
        let widget = Resolve::get(editor, *widget).ok();
        let widget = widget.as_ref().and_then(|widget| widget.as_dict());
        let looks = widget.map(|widget| Resolve::resolve_key(editor, widget, look));
        let looks = looks.as_ref().and_then(|looks| looks.as_dict());
        let states = looks.map(|looks| Resolve::resolve_key(editor, looks, normal));
        let states = states.as_ref().and_then(|states| states.as_dict());
        states.is_some_and(|states| states.contains_key(name))
    };
    let at = field.widgets.iter().position(shows);
    at.and_then(|at| field.options.get(at))
        .map_or(state, String::as_str)
}

// ---- as an HTML form's ---------------------------------------------------

fn as_html(
    editor: &DocumentEditor,
    sent: &[Sent<'_>],
    action: &SubmitForm,
    sender: &Sender<'_>,
    url: &str,
    method: SubmitMethod,
) -> Result<Submission, SubmitError> {
    let mut entries = Vec::new();
    for Sent { field, value } in sent {
        let name = field.name.as_str();
        match value {
            FieldValue::Text(path) if is_for_file(field) => {
                let data = sender.read.and_then(|read| read(path));
                let data = data.ok_or_else(|| SubmitError::FileUnread {
                    field: name.to_owned(),
                    path: path.clone(),
                })?;
                let file = last_name(path);
                entries.push(Entry::new(name, Content::File { name: file, data }));
            }
            FieldValue::Text(text) => {
                entries.push(Entry::new(name, Content::Text(text.into())));
            }
            FieldValue::State(state) => {
                let text = exported_state(editor, field, state);
                entries.push(Entry::new(name, Content::Text(text.into())));
            }
            FieldValue::Many(texts) => {
                let texts = texts.iter();
                entries.extend(texts.map(|text| Entry::new(name, Content::Text(text.into()))));
            }
            FieldValue::None if action.empty_fields => {
                entries.push(Entry::new(name, Content::Nothing));
            }
            FieldValue::None => {}
        }
    }
    if let SubmitFormat::Html {
        coordinates: true, ..
    } = action.format
    {
        for (name, at) in coordinates(editor, sender).into_iter().flatten() {
            entries.push(Entry::new(name, Content::Text(at.into())));
        }
    }
    let encoding = html::encoding_of(action.char_set.as_deref());
    // A file is sent in a body of parts (12.7.4.3), which a GET has no place for.
    if entries.iter().any(Entry::is_file) {
        let (content_type, body) = html::multipart(&entries, encoding);
        return Ok(posted(url, &content_type, body));
    }
    let data = html::url_encoded(&entries, encoding);
    Ok(match method {
        SubmitMethod::Post => posted(url, html::URL_ENCODED, data.into_bytes()),
        SubmitMethod::Get => Submission {
            url: html::with_query(url, &data),
            method,
            content_type: None,
            body: Vec::new(),
            missing: Vec::new(),
        },
    })
}

/// Where the widget was clicked (Table 237, flag 5): how far from the left of its rectangle and
/// how far down from its top, in whole units, each under the mapping name of its field, or the
/// name where it has none; and under no name where that is one space.
fn coordinates(editor: &DocumentEditor, sender: &Sender<'_>) -> Option<[(String, String); 2]> {
    let (widget, x, y) = sender.pressed?;
    let mut fields = editor.fields().into_iter();
    let field = fields.find(|field| field.widgets.contains(&widget))?;
    let widget = Resolve::get(editor, widget).ok()?;
    let rect = Rect::read(editor, widget.as_dict()?, editor.intern(b"Rect"))?;
    let dict = Resolve::get(editor, field.reference).ok()?;
    let mapped = Resolve::resolve_key(editor, dict.as_dict()?, editor.intern(b"TM"));
    let mapped = mapped
        .as_string()
        .map(|name| decode_text_string(&name.bytes));
    let before = match mapped.as_deref() {
        Some(" ") => String::new(),
        Some(name) if !name.is_empty() => format!("{name}."),
        _ => format!("{}.", field.name),
    };
    let whole = |distance: f64| (distance.floor() as i64).to_string();
    Some([
        (format!("{before}x"), whole(x - rect.x0)),
        (format!("{before}y"), whole(rect.y1 - y)),
    ])
}

// ---- as form data --------------------------------------------------------

/// The data as XFDF, which has no value of a field for a file (12.7.4.3).
fn as_xfdf(
    sent: &[Sent<'_>],
    action: &SubmitForm,
    sender: &Sender<'_>,
) -> Result<Vec<u8>, SubmitError> {
    let mut data = FormData {
        source: sender.file.map(file_specification),
        ..FormData::default()
    };
    for Sent { field, value } in sent {
        let value = match value {
            FieldValue::Text(_) if is_for_file(field) => FieldValue::None,
            value => value.clone(),
        };
        if value != FieldValue::None || action.empty_fields {
            let name = field.name.clone();
            data.fields.push(FieldData { name, value });
        }
    }
    let xfdf = data.to_xfdf().map_err(SubmitError::Data)?;
    Ok(xfdf.into_bytes())
}

/// The data as FDF.
fn as_fdf(
    editor: &DocumentEditor,
    sent: &[Sent<'_>],
    action: &SubmitForm,
    sender: &Sender<'_>,
) -> Result<Vec<u8>, SubmitError> {
    let (updates, annotations, file) = match action.format {
        SubmitFormat::Fdf {
            updates,
            annotations,
            file,
        } => (updates, annotations, file),
        _ => <_>::default(),
    };
    let mut data = FormData::default();
    let mut beside = Beside::default();
    // First, since they say in words of the file what the look of a button may reach as well.
    add_markup(editor, annotations, sender, &mut beside)?;
    for Sent { field, value } in sent {
        let mut value = value.clone();
        let entry = match &mut value {
            FieldValue::Text(path) if is_for_file(field) => {
                let contents = sender.read.and_then(|read| read(path));
                *path = file_specification(path);
                Some(chosen_file(&mut beside, path, contents.as_deref()))
            }
            _ if field.kind == FieldKind::PushButton => look_of(editor, field, &mut beside),
            _ => None,
        };
        if entry.is_none() && value == FieldValue::None && !action.empty_fields {
            continue;
        }
        if let Some(entry) = entry {
            beside.fields.insert(data.fields.len(), entry);
        }
        let name = field.name.clone();
        data.fields.push(FieldData { name, value });
    }

    match file {
        SentFile::Unsaid => {}
        // As it was opened: what has changed since is an update to it.
        SentFile::Embedded => {
            let document = editor.document();
            let held = document.hold_whole();
            held.map_err(|_| SubmitError::DocumentUnread)?;
            let name = sender.file.map(last_name).filter(|name| !name.is_empty());
            let name = name.unwrap_or("document.pdf");
            let file = beside.file(name, "application/pdf", document.bytes());
            beside
                .entries
                .extend(format!(" /F {file} 0 R").into_bytes());
        }
        SentFile::Named => match sender.file {
            Some(url) if is_url(url) => {
                // 7.11.5: the URL is in ASCII.
                if let Some(url) = uri_of(url) {
                    beside.entries.extend_from_slice(b" /F << /FS /URL /F ");
                    let url = PdfString::literal(url.into_bytes());
                    write_string(&mut beside.entries, &url);
                    beside.entries.extend_from_slice(b" >>");
                }
            }
            path => data.source = path.map(file_specification),
        },
    }
    // Table 243's `/Differences`: all that has changed since the document was opened, which is
    // one update here.
    if updates && editor.is_dirty() {
        let options = as_an_update();
        editor.check_save(&options).map_err(SubmitError::Save)?;
        let update = beside.stream("", &editor.save_update(&options));
        let entry = format!(" /Differences {update} 0 R");
        beside.entries.extend(entry.into_bytes());
        beside.is_of((1, 4));
    }
    let id = Resolve::resolve_key(editor, editor.document().trailer(), editor.intern(b"ID"));
    if let Some([first, second]) = id.as_array() {
        let id = [first, second].map(|part| Resolve::resolve(editor, part));
        if let [Some(first), Some(second)] = id.each_ref().map(|part| part.as_string()) {
            beside.entries.extend_from_slice(b" /ID [");
            write_string(&mut beside.entries, first);
            beside.entries.push(b' ');
            write_string(&mut beside.entries, second);
            beside.entries.push(b']');
        }
    }
    Ok(data.to_fdf_with(beside))
}

/// Puts into `beside` those markup annotations of the document that are `asked` for.
fn add_markup(
    editor: &DocumentEditor,
    asked: SentAnnotations,
    sender: &Sender<'_>,
    beside: &mut Beside,
) -> Result<(), SubmitError> {
    let by = match asked {
        SentAnnotations::None => return Ok(()),
        SentAnnotations::All => None,
        SentAnnotations::Own => {
            let user = sender.user.filter(|user| !user.is_empty());
            if user.is_none() {
                // Whose any of them is, nobody says.
                let is_any = has_markup(editor).map_err(SubmitError::Data)?;
                return (!is_any).then_some(()).ok_or(SubmitError::Flag(11));
            }
            user
        }
    };
    write_markup(editor, by, beside).map_err(SubmitError::Data)
}

/// The value of a field for a file (12.7.4.3): a specification of the file at `path`, with
/// its contents where they are to be had.
fn chosen_file(beside: &mut Beside, path: &str, contents: Option<&[u8]>) -> Vec<u8> {
    if let Some(contents) = contents {
        let file = beside.file(path, "application/octet-stream", contents);
        return format!("/V {file} 0 R").into_bytes();
    }
    let mut entry = b"/V << ".to_vec();
    write_names(&mut entry, path);
    entry.extend_from_slice(b" >>");
    // `/UF`.
    beside.is_of((1, 7));
    entry
}

/// What a push button has for a value (12.7.5.2): the appearance of its widget, each look of
/// which is a stream here (Table 246). Of a look that has several states it is the one that
/// is shown.
fn look_of(editor: &DocumentEditor, field: &Field, beside: &mut Beside) -> Option<Vec<u8>> {
    let entry_of = |widget: &Dict, beside: &mut Beside| {
        let looks = Resolve::resolve_key(editor, widget, editor.intern(b"AP"));
        let shown = Resolve::resolve_key(editor, widget, editor.intern(b"AS"));
        let mut entry = b"/AP <<".to_vec();
        for key in ["N", "R", "D"] {
            let look = looks.as_dict()?.get(editor.intern(key.as_bytes()));
            let stream = look.and_then(|look| {
                let stream = Resolve::stream_named(editor, look);
                stream.or_else(|| {
                    let states = Resolve::resolve(editor, look);
                    let state = states.as_dict()?.get(shown.as_name()?)?;
                    Resolve::stream_named(editor, state)
                })
            });
            if let Some(stream) = stream {
                entry.extend(format!(" /{key} ").into_bytes());
                entry.append(&mut beside.copied(editor, &Object::Ref(stream)));
            }
        }
        entry.extend_from_slice(b" >>");
        (entry.len() > b"/AP << >>".len()).then_some(entry)
    };
    field.widgets.iter().find_map(|widget| {
        let widget = Resolve::get(editor, *widget).ok()?;
        entry_of(widget.as_dict()?, beside)
    })
}

// ---- files ---------------------------------------------------------------

/// The document as it stands: its own bytes, and after them the update that has what was
/// changed in it, which leaves what was signed as it was.
fn document_of(editor: &DocumentEditor) -> Result<Vec<u8>, SubmitError> {
    let document = editor.document();
    let held = document.hold_whole();
    held.map_err(|_| SubmitError::DocumentUnread)?;
    if !editor.is_dirty() {
        return Ok(document.bytes().to_vec());
    }
    let options = as_an_update();
    editor.check_save(&options).map_err(SubmitError::Save)?;
    Ok(editor.save(&options))
}

fn as_an_update() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

/// Whether `file` is a URL and no path: a scheme (RFC 3986, 3.1) of more than the letter that
/// a drive has, and what it is of.
fn is_url(file: &str) -> bool {
    file.split_once("://").is_some_and(|(scheme, _)| {
        let is_of_one = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
        let begins = scheme.starts_with(|c: char| c.is_ascii_alphabetic());
        scheme.len() > 1 && begins && scheme.chars().all(is_of_one)
    })
}

/// The drive that `path` begins with, on a system that has them, and what is after it.
fn drive_of(path: &str) -> Option<(&str, &str)> {
    let (drive, rest) = path.split_once(':')?;
    let is_letter = drive.len() == 1 && drive.starts_with(|c: char| c.is_ascii_alphabetic());
    is_letter.then_some((drive, rest))
}

/// What a file is called, without where it is: the last component of its path or of its URL's.
fn last_name(file: &str) -> &str {
    if is_url(file) {
        let path = file.split(['?', '#']).next().unwrap_or_default();
        return path.rsplit('/').next().unwrap_or_default();
    }
    let path = drive_of(file).map_or(file, |(_, rest)| rest);
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// `path`, as a system has it, as a file specification string (7.11.2.3, Table 43): on a
/// system of drives, `C:\forms\a.pdf` is `/C/forms/a.pdf`, `\\server\forms\a.pdf` is
/// `/server/forms/a.pdf` and `\forms\a.pdf`, of no drive, `//forms/a.pdf`. Any other is
/// written as it is.
fn file_specification(path: &str) -> String {
    let components = |path: &str| path.replace('\\', "/");
    if is_url(path) {
        path.to_owned()
    } else if let Some((drive, rest)) = drive_of(path) {
        format!("/{drive}/{}", components(rest).trim_start_matches('/'))
    } else if let Some(shared) = path.strip_prefix(r"\\") {
        format!("/{}", components(shared))
    } else if path.starts_with('\\') {
        format!("/{}", components(path))
    } else if path.contains('/') {
        // Of a system that has no other separator: one that is here is in a name.
        path.to_owned()
    } else {
        components(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    /// Table 43, and what the examples of 7.11.2.3 say of each system.
    #[test]
    fn a_path_is_written_as_a_file_specification() {
        for (path, expected) in [
            (r"C:\forms\order.pdf", "/C/forms/order.pdf"),
            ("c:/forms/order.pdf", "/c/forms/order.pdf"),
            (r"C:order.pdf", "/C/order.pdf"),
            (r"\\server\share\order.pdf", "/server/share/order.pdf"),
            (r"\forms\order.pdf", "//forms/order.pdf"),
            (r"..\forms\order.pdf", "../forms/order.pdf"),
            ("/home/me/order.pdf", "/home/me/order.pdf"),
            (r"/home/me/a\b.pdf", r"/home/me/a\b.pdf"),
            ("order: 1.pdf", "order: 1.pdf"),
            ("order.pdf", "order.pdf"),
            ("https://example.org/a.pdf", "https://example.org/a.pdf"),
        ] {
            assert_eq!(file_specification(path), expected, "{path}");
        }
        for (file, name) in [
            (r"C:\forms\order.pdf", "order.pdf"),
            ("/home/me/order.pdf", "order.pdf"),
            ("order: 1.pdf", "order: 1.pdf"),
            ("C:order.pdf", "order.pdf"),
            ("https://example.org/a/order.pdf?of=/1#2", "order.pdf"),
            ("https://example.org/", ""),
        ] {
            assert_eq!(last_name(file), name, "{file}");
        }
    }

    /// Whose annotations flag 11 asks for the program has to say, as the server calls that user;
    /// where it does not, the flag is named, unless the format has no such thing or the document
    /// none of it. The name is a text, however it is written down.
    #[test]
    fn whose_annotations_are_asked_for_is_to_be_said() {
        let page = |annotations: &str| {
            let file = format!(
                "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
                 2 0 obj\n<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>\nendobj\n\
                 3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Annots 4 0 R >>\n\
                 endobj\n4 0 obj\n[{annotations}]\nendobj\n5 0 obj\n/Highlight\nendobj\n\
                 trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n"
            );
            let document = Document::open(file.into_bytes()).expect("the document opens");
            document.editor()
        };
        let link = "<< /Subtype /Link /T (Ad\\350le) /Rect [0 0 9 9] >>";
        let plain = page(link);
        let marked = page(&format!(
            "{link} << /Subtype 5 0 R /T (Ad\\350le) /Rect [0 0 9 9] >> \
             << /Subtype /Ink /T <FEFF0041006400E8006C0065> /Rect [0 0 9 9] >> \
             << /Subtype /Caret /T () /Rect [0 0 9 9] >>"
        ));
        let fdf = |annotations| SubmitFormat::Fdf {
            updates: true,
            annotations,
            file: SentFile::Named,
        };
        let method = SubmitMethod::Post;
        let (all, own) = (fdf(SentAnnotations::All), fdf(SentAnnotations::Own));
        for (editor, format, user, sent) in [
            (&marked, SubmitFormat::Pdf { method }, None, Ok(0)),
            (&marked, SubmitFormat::Xfdf, None, Ok(0)),
            (&marked, fdf(SentAnnotations::None), None, Ok(0)),
            (&marked, all, None, Ok(3)),
            (&marked, all, Some("Ad\u{e8}le"), Ok(3)),
            (&marked, own, Some("Ad\u{e8}le"), Ok(2)),
            (&marked, own, Some("ad\u{e8}le"), Ok(0)),
            (&marked, own, None, Err(SubmitError::Flag(11))),
            (&marked, own, Some(""), Err(SubmitError::Flag(11))),
            (&plain, all, None, Ok(0)),
            (&plain, own, None, Ok(0)),
        ] {
            let action = SubmitForm {
                url: Some("https://example.org/".to_owned()),
                format,
                ..SubmitForm::default()
            };
            let sender = Sender {
                user,
                ..Sender::default()
            };
            let said = submission(editor, &action, &sender);
            let count = |said: Submission| {
                let read = crate::form_data::read_fdf_annotations(&said.body);
                read.map_or(0, |annotations| annotations.len())
            };
            assert_eq!(said.map(count), sent, "{format:?} by {user:?}");
        }
        assert_eq!(
            SubmitError::Flag(11).to_string(),
            "flag 11 of the action asks for the annotations of the user, who is not known"
        );
    }
}
