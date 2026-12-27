//! A whole FDF file (ISO 32000-1 12.7.7): what it says of a form, and of the document that the
//! form is in, beside the names and the values of the fields.
//!
//! Feature documentation: `docs/features/forms.md`.

use std::fmt;
use std::sync::Arc;

use tinker_pdf_cos::appearance::IconFit;
use tinker_pdf_cos::dest::Resolver;
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{
    embedded_file_info, Action, CosDocument, CosError, FieldEvent, FileChecksum, FlagChange,
    ObjRef, Object,
};

use super::{AnnotationData, FdfNamedPage, FdfPage, FormData};
use crate::Document;

/// An FDF file, whole: the values of a form's fields and what else it says of them, and of the
/// document that the form is in (12.7.7.3, Tables 243 to 247).
///
/// [`FdfFile::read`] reads one and [`FdfFile::to_fdf`] writes it. [`FdfFile::apply`] puts what it
/// says into a document, all of the values or nothing, and
/// [`import_file`](crate::form_actions::import_file) as much of it as the form takes.
///
/// **Whoever wrote the file writes into the document.** The actions of its fields and of its
/// annotations, what the pages do that it has out of other files, and the scripts it has for the
/// document ([`FdfScripts::document`]), are the document's own once it is applied: any program
/// that opens the document then performs and runs them as it does those that the author of the
/// form put there, and nothing in the document says where they are from. A program that does not
/// know who wrote a file takes them out before, as [`FdfFile::remove_actions`] does. Nothing of a
/// file is performed or run here; the scripts that are for the time of the import are what they
/// say and no more.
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
/// use tinker_pdf::field_flags;
/// use tinker_pdf::form_data::FdfFile;
///
/// let bytes = b"%FDF-1.2
/// 1 0 obj
/// << /FDF << /Fields [<< /T (name) /V (Ada) /SetFf 1 >>] /Status (Thank you) >> >>
/// endobj
/// trailer
/// << /Root 1 0 R >>
/// %%EOF";
/// let mut file = FdfFile::read(bytes)?;
/// file.remove_actions();
/// let done = file.apply(&mut editor)?;
/// let field = &editor.fields()[0];
/// assert_eq!(done.filled, [field.reference]);
/// assert_eq!(field.flags, field_flags::READ_ONLY);
/// if let Some(status) = &file.status {
///     println!("{status}");
/// }
/// # assert_eq!(file.status.as_deref(), Some("Thank you"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FdfFile {
    /// The fields with their values, the name of the document that the file is for, and what of
    /// the file is not read.
    pub data: FormData,
    /// What the file says of a field beside its value, for each that it says such of. Where it
    /// names one several times the last of each entry counts, and the flags are changed by one
    /// after the other.
    pub fields: Vec<FdfField>,
    /// The document that the file is for, where the file says more of it than its name: that it
    /// is at a URL, or all of it (`/F`). It counts where it is called as [`FormData::source`]
    /// says.
    pub document: Option<FdfNamedFile>,
    /// The identifier of that document (`/ID`, 14.4): [`FdfFile::is_for`] compares it.
    pub id: Option<[Vec<u8>; 2]>,
    /// What there is to show to whoever has sent a form: what has come of it (`/Status`).
    pub status: Option<String>,
    /// The name of the frame of a browser that the document is to be opened in (`/Target`).
    pub target: Option<String>,
    /// All that had been written after the end of the document since it was opened, when the
    /// file was written (`/Differences`): the updates (7.5.6) that a signature made meanwhile
    /// is in. What is in it need not be what the fields say, and only of what is in it is such
    /// a signature.
    pub differences: Option<FdfData>,
    /// The other FDF files that are within this one (`/EmbeddedFDFs`), each for a document of
    /// its own.
    pub embedded: Vec<FdfNamedFile>,
    /// The scripts of the file (`/JavaScript`).
    pub scripts: FdfScripts,
    /// The pages that the document gets after its own (`/Pages`, 12.7.7.3.3).
    pub pages: Vec<FdfPage>,
    /// Whether the pages that come out of other files do nothing in the document: they are
    /// without their actions and those of their fields and annotations, whatever these do,
    /// without the scripts of their artworks and of their rich media, and without a link that
    /// goes nowhere but by its action. No file says this, whose own word would not count: it is
    /// for whoever applies the file.
    pub idle_pages: bool,
    /// The annotations that the pages of the document get (`/Annots`, 12.7.7.3.4), or `None`
    /// where the file has no list of them. Those that it lists and that are none for a page are
    /// among [`AnnotationData::refused`].
    pub annotations: Option<AnnotationData>,
}

/// Whether a document is the one that an FDF file is for ([`FdfFile::is_for`]).
///
/// ```
/// # use tinker_pdf::form_data::{FdfFile, FdfMatch};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let form = Document::open(builder.finish())?;
/// let mut file = FdfFile::default();
/// assert_eq!(file.is_for(&form), FdfMatch::Unsaid);
/// // A file that says which document it is for, and it is not this one.
/// file.id = Some([b"another".to_vec(), b"another".to_vec()]);
/// assert_eq!(file.is_for(&form), FdfMatch::Other);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FdfMatch {
    /// It is, as it was when the file was written.
    Same,
    /// It is, and has been saved since, or had been and is the one from before.
    Changed,
    /// It is another.
    Other,
    /// There is no telling: the file has no identifier, or the document has none.
    Unsaid,
}

impl FdfFile {
    /// Whether `document` is the one that this file is for, by the identifiers that both have
    /// (14.4): of the two strings of one the first stays as long as there is the document, and
    /// the second is another each time it is saved.
    ///
    /// A file can say what it likes, and a document that a program made may have the identifier
    /// of the one it was made from: this finds the wrong document, and proves nothing of the
    /// right one.
    ///
    /// Whether what was sent in is for the form that it is being put into, as that is now:
    ///
    /// ```
    /// # use tinker_pdf::form_data::{FdfFile, FdfMatch};
    /// # use tinker_pdf::{Document, DocumentBuilder, WriteMode, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let form = Document::open(builder.finish())?;
    /// # let id = |document: &Document| -> Option<[Vec<u8>; 2]> {
    /// #     let cos = document.cos();
    /// #     let id = cos.resolve_key(cos.trailer(), cos.intern(b"ID"));
    /// #     let part = |at: usize| Some(cos.resolve(id.as_array()?.get(at)?));
    /// #     let bytes = |at: usize| Some(part(at)?.as_string()?.bytes.clone());
    /// #     Some([bytes(0)?, bytes(1)?])
    /// # };
    /// # let mut editor = form.editor();
    /// # editor.rotate_page(0, 90);
    /// # let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// # let saved_since = Document::open(editor.save(&update))?;
    /// let mut file = FdfFile::default();
    /// file.id = id(&form); // the two strings of the form's `/ID`
    /// assert_eq!(file.is_for(&form), FdfMatch::Same);
    /// assert_eq!(file.is_for(&saved_since), FdfMatch::Changed);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn is_for(&self, document: &Document) -> FdfMatch {
        let doc = document.cos();
        let stated = doc.resolve_key(doc.trailer(), doc.intern(b"ID"));
        let part = |at: usize| {
            doc.resolve(stated.as_array()?.get(at)?)
                .as_string()
                .cloned()
        };
        let (Some([first, second]), Some(own), last) = (&self.id, part(0), part(1)) else {
            return FdfMatch::Unsaid;
        };
        match *first == own.bytes {
            true if last.is_some_and(|last| *second == last.bytes) => FdfMatch::Same,
            true => FdfMatch::Changed,
            false => FdfMatch::Other,
        }
    }

    /// Takes out what would have the document do something: the actions of the fields, those of
    /// its pages among them, the ones of the annotations as
    /// [`AnnotationData::remove_actions`] does, and every script.
    ///
    /// What the pages do that are in other files is in those, and no part of this one: it is left
    /// out as they are copied ([`FdfFile::idle_pages`]), and a file that is within this one is
    /// what it was, so that [`FdfFile::to_fdf`] writes all of it. The pages that are made of the
    /// document's own do what its author has them do.
    pub fn remove_actions(&mut self) {
        let templates = self.pages.iter_mut().flat_map(|page| &mut page.templates);
        let of_the_pages = templates.flat_map(|template| &mut template.fields);
        for field in self.fields.iter_mut().chain(of_the_pages) {
            (field.action, field.events) = (None, None);
        }
        if let Some(annotations) = &mut self.annotations {
            annotations.remove_actions();
        }
        self.scripts = FdfScripts::default();
        self.idle_pages = true;
    }
}

/// What an FDF file says of a field beside its value (12.7.7.3.2 Table 246). An entry that is
/// there takes the place of what the field has, and of what it has from the field that it is
/// beneath.
///
/// What a program says of a field beside its value: that it is to be filled in, and with what:
///
/// ```
/// # use tinker_pdf::form_data::{FdfField, FdfFile, FdfOption};
/// # use tinker_pdf::{
/// #     ChoiceOption, Document, DocumentBuilder, FlagChange, NewField, NewFieldKind, Rect,
/// #     field_flags,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 100.0, y1: 80.0 };
/// # let options = vec![ChoiceOption::new("Small")];
/// # let kind = NewFieldKind::ListBox { page: 0, rect, options, selected: vec![], top: 0 };
/// # editor.add_field(&NewField::new("size", kind))?;
/// let mut size = FdfField::new("size");
/// size.flags = Some(FlagChange::By { set: field_flags::REQUIRED, clear: 0 });
/// let option = |text: &str| FdfOption { text: text.to_string(), appearance: None };
/// size.options = Some(vec![option("Small"), option("Large")]);
/// let mut file = FdfFile::default();
/// file.fields.push(size);
/// assert_eq!(file.apply(&mut editor)?.changed.len(), 1);
/// let size = editor.fields().remove(0);
/// assert_eq!(size.options.len(), 2);
/// assert_eq!(size.flags & field_flags::REQUIRED, field_flags::REQUIRED);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FdfField {
    /// The fully qualified name (12.7.3.2), as [`FieldData`](super::FieldData) has it.
    pub name: String,
    /// What becomes of the field's flags ([`field_flags`](crate::field_flags)): `/Ff`, or
    /// `/SetFf` and `/ClrFf`.
    pub flags: Option<FlagChange>,
    /// What becomes of the flags of each of its widgets (12.5.3): `/F`, or `/SetF` and `/ClrF`.
    pub widget_flags: Option<FlagChange>,
    /// All that a choice field has to choose from (`/Opt`).
    pub options: Option<Vec<FdfOption>>,
    /// The value of a field of rich text with its styles (`/RV`, 12.7.3.4), which
    /// [`rich_text`](crate::rich_text) reads.
    pub rich_text: Option<String>,
    /// The file that the value is the name of, where the FDF file has it within (`/V`). It
    /// counts where it is called as the value says.
    pub file: Option<FdfNamedFile>,
    /// The looks of a push button (`/AP`), each a form XObject.
    pub looks: Option<ButtonLooks<FdfObject>>,
    /// The pages that a push button looks like (`/APRef`), each as it is shown. They count where
    /// there are no [`FdfField::looks`].
    pub page_looks: Option<ButtonLooks<FdfNamedPage>>,
    /// How a push button has its icon fitted into it (`/IF`, 12.7.7.3.2 Table 247).
    pub icon_fit: Option<IconFit>,
    /// What is done when one of the field's widgets is activated (`/A`).
    pub action: Option<FdfObject>,
    /// What is done on each of these events (`/AA`), and nothing on any other.
    pub events: Option<Vec<(FieldEvent, FdfObject)>>,
}

impl FdfField {
    /// The field `name`, of which nothing is said yet.
    #[must_use]
    pub fn new(name: impl Into<String>) -> FdfField {
        FdfField {
            name: name.into(),
            ..FdfField::default()
        }
    }
}

/// One of what a choice field has to choose from, in an FDF file.
///
/// ```
/// # use tinker_pdf::form_data::{FdfFile, FdfOption};
/// let file = b"%FDF-1.2
/// 1 0 obj
/// << /FDF << /Fields [<< /T (size) /Opt [(Small) (Large)] >>] >> >>
/// endobj
/// trailer
/// << /Root 1 0 R >>
/// %%EOF";
/// let mut file = FdfFile::read(file)?;
/// let options: Vec<FdfOption> = file.fields.remove(0).options.unwrap_or_default();
/// assert_eq!(options.iter().map(|one| one.text.as_str()).collect::<Vec<_>>(), ["Small", "Large"]);
/// # Ok::<(), tinker_pdf::form_data::FormDataError>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FdfOption {
    /// What it is shown as, and exported.
    pub text: String,
    /// The default appearance string (12.7.3.3) that the file has for it. No field has a place
    /// for one of an option of its own.
    pub appearance: Option<Vec<u8>>,
}

/// The looks that a push button has (12.5.5 Table 168).
///
/// A button that looks as one stamp of another document does, and as another while it is pressed:
///
/// ```
/// # use tinker_pdf::form_data::{ButtonLooks, FdfField, FdfFile, FdfObject};
/// # use tinker_pdf::{
/// #     Annotation, ButtonFace, Document, DocumentBuilder, NewField, NewFieldKind, Object, Rect,
/// #     annotate,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 100.0, y1: 44.0 };
/// # let face = ButtonFace::Caption("Send".to_string());
/// # editor.add_field(&NewField::new("send", NewFieldKind::PushButton { page: 0, rect, face }))?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut drawn = Document::open(builder.finish())?.editor();
/// # for name in ["Approved", "Draft"] {
/// #     annotate::add(&mut drawn, 0, &Annotation::stamp((20.0, 20.0, 100.0, 44.0), name))?;
/// # }
/// # let stamps = Document::open(drawn.save(&Default::default()))?;
/// let looks = stamps.page(0).ok_or("no page")?.annotations().into_iter().map(|stamp| {
///     FdfObject::new(&stamps, Object::Ref(stamp.appearances[0].form))
/// });
/// let [normal, pressed] = &looks.collect::<Vec<_>>()[..] else { return Err("not two".into()) };
/// let mut send = FdfField::new("send");
/// let (normal, down) = (normal.clone(), Some(pressed.clone()));
/// send.looks = Some(ButtonLooks { normal, rollover: None, down });
/// let mut file = FdfFile::default();
/// file.fields.push(send);
/// let done = file.apply(&mut editor)?;
/// assert!(done.unfit.is_empty() && done.changed.len() == 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonLooks<T> {
    /// The one it has when it is not used, and wherever it has none of the others.
    pub normal: T,
    /// The one while the cursor is in it.
    pub rollover: Option<T>,
    /// The one while the button of the mouse is held down in it.
    pub down: Option<T>,
}

/// The scripts of an FDF file (12.7.7.3.1 Table 245). None is run here.
///
/// A program that runs them runs those of [`FdfScripts::document`] once they are added to the
/// document, then `before`, and imports the file then; and `after` when that is done.
///
/// A script that a form is to have from now on, beside those that it has:
///
/// ```
/// # use tinker_pdf::form_data::{FdfFile, FdfScripts};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let mut scripts = FdfScripts::default();
/// scripts.document.push(("vat".to_string(), "var vat = 0.2;".to_string()));
/// let mut file = FdfFile::default();
/// file.scripts = scripts;
/// file.apply(&mut editor)?;
/// let document = Document::open(editor.save(&Default::default()))?;
/// assert_eq!(document.document_scripts()[0].name, "vat");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FdfScripts {
    /// The one that is for just before the file is imported.
    pub before: Option<String>,
    /// The one that is for just after it is.
    pub after: Option<String>,
    /// The one that is for after it is and the usage rights of the document are known
    /// (12.8.2.3), which it takes all of the document for.
    pub after_permissions: Option<String>,
    /// The scripts that the document is to have from then on, each with its name:
    /// [`Document::document_scripts`] has them then.
    pub document: Vec<(String, String)>,
}

/// A file that an FDF file names (7.11).
///
/// Two filled in forms in one file, each for a document of its own:
///
/// ```
/// # use tinker_pdf::form_data::{FdfFile, FdfNamedFile};
/// let mut both = FdfFile::default();
/// for name in ["order.fdf", "invoice.fdf"] {
///     let mut one = FdfFile::default();
///     one.status = Some(format!("from {name}"));
///     both.embedded.push(FdfNamedFile::new(name).with_data(one.to_fdf()));
/// }
/// let read = FdfFile::read(&both.to_fdf())?;
/// let FdfNamedFile { name, is_url, data, .. } = &read.embedded[1];
/// assert_eq!((name.as_str(), *is_url), ("invoice.fdf", false));
/// let inner = FdfFile::read(&data.as_ref().ok_or("it is elsewhere")?.read()?)?;
/// assert_eq!(inner.status.as_deref(), Some("from invoice.fdf"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FdfNamedFile {
    /// Its name: a path (7.11.2), or a URL.
    pub name: String,
    /// Whether that is a URL (7.11.5).
    pub is_url: bool,
    /// The file, where the FDF file has it within.
    pub data: Option<FdfData>,
}

impl FdfNamedFile {
    /// The file at the path `name`, which is not within.
    #[must_use]
    pub fn new(name: impl Into<String>) -> FdfNamedFile {
        FdfNamedFile {
            name: name.into(),
            ..FdfNamedFile::default()
        }
    }

    /// The same with the file itself, `data`.
    #[must_use]
    pub fn with_data(mut self, data: impl Into<Vec<u8>>) -> FdfNamedFile {
        self.data = Some(FdfData::new(data));
        self
    }
}

/// The bytes of something that an FDF file has within it: of another file, or of the updates to
/// a document.
///
/// What a file that was read has stays in it until it is asked for: it may be as large as any
/// file, and is not held to [`MAX_FORM_DATA_BYTES`](super::MAX_FORM_DATA_BYTES).
///
/// A file that a field for one has within it, and whether it came through whole:
///
/// ```
/// # use tinker_pdf::form_data::{FdfData, FdfFile};
/// # use tinker_pdf::FileChecksum;
/// # let file = b"%FDF-1.2
/// # 1 0 obj
/// # << /FDF << /Fields [
/// # << /T (cv) /V << /Type /Filespec /F (cv.txt) /EF << /F 2 0 R >> >> >>
/// # ] >> >>
/// # endobj
/// # 2 0 obj
/// # << /Type /EmbeddedFile /Length 6 /Params << /CheckSum <CD75550A12D89AD5FDD5DFD8FA7F0D5E> >> >>
/// # stream
/// # a life
/// # endstream
/// # endobj
/// # trailer
/// # << /Root 1 0 R >>
/// # %%EOF";
/// let file = FdfFile::read(file)?;
/// let cv = file.fields[0].file.as_ref().ok_or("no file")?;
/// let data: &FdfData = cv.data.as_ref().ok_or("it is elsewhere")?;
/// assert_eq!(data.read()?, b"a life");
/// assert_eq!(data.checksum(), FileChecksum::Matches);
/// // Bytes of a program's own say nothing of a checksum.
/// assert_eq!(FdfData::new(b"a life".to_vec()).checksum(), FileChecksum::Absent);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct FdfData(Contents);

/// [`FdfData::which`]: where the bytes are, or the document whose stream they are.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct WhichData(usize, Option<ObjRef>);

#[derive(Clone)]
enum Contents {
    Bytes(Arc<[u8]>),
    /// A stream of the file.
    Stream(Arc<CosDocument>, ObjRef),
}

impl FdfData {
    /// These bytes.
    #[must_use]
    pub fn new(data: impl Into<Vec<u8>>) -> FdfData {
        FdfData(Contents::Bytes(data.into().into()))
    }

    pub(super) fn of(document: &Arc<CosDocument>, stream: ObjRef) -> FdfData {
        FdfData(Contents::Stream(Arc::clone(document), stream))
    }

    /// The stream that it is, with the document that this is in.
    pub(super) fn stream(&self) -> Option<(&Arc<CosDocument>, ObjRef)> {
        match &self.0 {
            Contents::Bytes(_) => None,
            Contents::Stream(document, stream) => Some((document, *stream)),
        }
    }

    /// What tells it from every other that is there at the same time.
    pub(super) fn which(&self) -> WhichData {
        match &self.0 {
            Contents::Bytes(data) => WhichData(data.as_ptr().addr(), None),
            Contents::Stream(document, stream) => {
                WhichData(Arc::as_ptr(document).addr(), Some(*stream))
            }
        }
    }

    /// The bytes, as they are: of a file that [is encrypted](FdfData::is_encrypted), what
    /// [`FdfData::read_with_password`] decrypts.
    ///
    /// # Errors
    ///
    /// [`CosError`]: what the file has there is no stream, or one that this build cannot decode.
    pub fn read(&self) -> Result<Vec<u8>, CosError> {
        match &self.0 {
            Contents::Bytes(data) => Ok(data.to_vec()),
            Contents::Stream(document, stream) => document.stream_decoded(*stream),
        }
    }

    /// How the bytes stand to the checksum that the file states of them (7.11.4 Table 46), if it
    /// states one: whether they were damaged.
    ///
    /// Of a file that [is encrypted](FdfData::is_encrypted) it may be the checksum from before
    /// that, which only the password tells: one that is not that of the bytes as they are is as
    /// none.
    #[must_use]
    pub fn checksum(&self) -> FileChecksum {
        let Contents::Stream(document, stream) = &self.0 else {
            return FileChecksum::Absent;
        };
        let info = embedded_file_info(&**document, *stream).unwrap_or_default();
        match (&info.checksum, self.read()) {
            (Some(_), Ok(data)) => match info.check(&data) {
                FileChecksum::Differs if self.is_encrypted() => FileChecksum::Absent,
                sum => sum,
            },
            (Some(_), Err(_)) => FileChecksum::Differs,
            (None, _) => FileChecksum::Absent,
        }
    }

    /// The bytes as they are compared: those that cannot be decoded by what is stored of them.
    fn compared(&self) -> Result<Vec<u8>, Option<Vec<u8>>> {
        self.read().map_err(|_| {
            let (document, stream) = self.stream()?;
            document.stream_raw(stream).ok()
        })
    }
}

/// They are equal where the bytes are.
impl PartialEq for FdfData {
    fn eq(&self, other: &FdfData) -> bool {
        let (ours, theirs) = (&self.0, &other.0);
        let is_the_same = match (ours, theirs) {
            (Contents::Bytes(ours), Contents::Bytes(theirs)) => Arc::ptr_eq(ours, theirs),
            (Contents::Stream(ours, at), Contents::Stream(theirs, there)) => {
                Arc::ptr_eq(ours, theirs) && at == there
            }
            _ => false,
        };
        is_the_same || self.compared() == other.compared()
    }
}

impl fmt::Debug for FdfData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Contents::Bytes(data) => write!(f, "FdfData({} bytes)", data.len()),
            Contents::Stream(_, stream) => write!(f, "FdfData(stream {stream})"),
        }
    }
}

/// An action or a look that an FDF file has for a field: a value with the document that it is
/// in, where all that it names is.
///
/// Applying the file copies it into the document, with all that it reaches.
///
/// What a file has a button do, looked at before it is put into a form:
///
/// ```
/// # use tinker_pdf::form_data::{FdfFile, FdfObject};
/// # use tinker_pdf::Action;
/// let file = b"%FDF-1.2
/// 1 0 obj
/// << /FDF << /Fields [<< /T (help) /A << /S /URI /URI (https://example.com/) >> >>] >> >>
/// endobj
/// trailer
/// << /Root 1 0 R >>
/// %%EOF";
/// let file = FdfFile::read(file)?;
/// let action: &FdfObject = file.fields[0].action.as_ref().ok_or("it does nothing")?;
/// assert_eq!(action.actions().len(), 1);
/// // As the file has it, with the document that the names in it are of.
/// let entries = action.value().as_dict().ok_or("no action")?;
/// let uri = entries.get_string(action.document().intern(b"URI"));
/// assert_eq!(uri.map(|uri| uri.bytes.as_slice()), Some(&b"https://example.com/"[..]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct FdfObject {
    pub(super) document: Arc<CosDocument>,
    pub(super) value: Arc<Object>,
}

impl FdfObject {
    /// `value`, one of `document`: an action dictionary, or a reference to that or to a form
    /// XObject.
    ///
    /// A button is to turn to the next page from now on:
    ///
    /// ```
    /// # use tinker_pdf::form_data::{FdfField, FdfFile, FdfObject};
    /// # use tinker_pdf::{ButtonFace, Dict, Document, DocumentBuilder};
    /// # use tinker_pdf::{NewField, NewFieldKind, Object, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Document::open(builder.finish())?;
    /// # let mut editor = document.editor();
    /// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 100.0, y1: 44.0 };
    /// # let face = ButtonFace::Caption("Next".to_string());
    /// # let kind = NewFieldKind::PushButton { page: 0, rect, face };
    /// # editor.add_field(&NewField::new("next", kind))?;
    /// let name = |name: &[u8]| document.cos().intern(name);
    /// let entries = [(name(b"S"), name(b"Named")), (name(b"N"), name(b"NextPage"))];
    /// let turn = Dict::from_entries(entries.map(|(key, value)| (key, Object::Name(value))));
    /// let mut next = FdfField::new("next");
    /// next.action = Some(FdfObject::new(&document, Object::Dict(turn)));
    /// let mut file = FdfFile::default();
    /// file.fields.push(next);
    /// assert!(file.apply(&mut editor)?.unfit.is_empty());
    /// let turned = editor.object_at("/Root/AcroForm/Fields/0/A/N")?;
    /// assert_eq!(turned, Object::Name(editor.intern(b"NextPage")));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn new(document: &Document, value: Object) -> FdfObject {
        FdfObject::of(&document.inner, value)
    }

    pub(super) fn of(document: &Arc<CosDocument>, value: Object) -> FdfObject {
        FdfObject {
            document: Arc::clone(document),
            value: Arc::new(value),
        }
    }

    /// The document that it is in.
    #[must_use]
    pub fn document(&self) -> &CosDocument {
        &self.document
    }

    /// The same document, for a caller that keeps it.
    ///
    /// ```
    /// # use tinker_pdf::form_data::FdfFile;
    /// # let file = b"%FDF-1.2
    /// # 1 0 obj
    /// # << /FDF << /Fields [<< /T (help) /A << /S /Named /N /NextPage >> >>] >> >>
    /// # endobj
    /// # trailer
    /// # << /Root 1 0 R >>
    /// # %%EOF";
    /// // The file goes, and what is kept of it can still be read.
    /// let mut file = FdfFile::read(file)?;
    /// let action = file.fields.remove(0).action.ok_or("it does nothing")?;
    /// drop(file);
    /// let document = action.shared_document();
    /// let entries = action.value().as_dict().ok_or("no action")?;
    /// let kind = entries.get_name(document.intern(b"S"));
    /// assert_eq!(kind.and_then(|kind| document.name_bytes(kind)).as_deref(), Some(&b"Named"[..]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn shared_document(&self) -> Arc<CosDocument> {
        Arc::clone(&self.document)
    }

    /// The value.
    #[must_use]
    pub fn value(&self) -> &Object {
        &self.value
    }

    /// Where it is an action, that and what is done after it, in their order (12.6.2).
    #[must_use]
    pub fn actions(&self) -> Vec<Action> {
        Resolver::new(&self.document).chain(&self.value)
    }
}

/// They are equal where they say the same, with all that they reach
/// ([`CosDocument::difference`]).
impl PartialEq for FdfObject {
    fn eq(&self, other: &FdfObject) -> bool {
        let is_the_same = Arc::ptr_eq(&self.document, &other.document) && self.value == other.value;
        is_the_same || {
            let (ours, theirs) = (&self.value, &other.value);
            let parts = self.document.difference(ours, &other.document, theirs);
            parts.is_none()
        }
    }
}

impl fmt::Debug for FdfObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut said = Vec::new();
        write_object(&mut said, &self.value, self.document.names_table());
        write!(f, "FdfObject({})", String::from_utf8_lossy(&said))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form_data::FdfTemplate;

    fn document(id: &str) -> Document {
        let file = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n\
             3 0 obj\n<< /S /Named /N /NextPage /Next 4 0 R >>\nendobj\n\
             4 0 obj\n<< /S /URI /URI (https://example.org/) >>\nendobj\n\
             5 0 obj\n<< /S /Named /N /NextPage /Next << /S /URI /URI (https://example.org/) \
             >> >>\nendobj\n\
             6 0 obj\n(one)\nendobj\ntrailer\n<< /Root 1 0 R {id} >>\n%%EOF\n"
        );
        Document::open(file.into_bytes()).expect("it opens")
    }

    #[test]
    fn a_file_is_for_the_document_with_its_identifier() {
        let mut file = FdfFile::default();
        let one = document("/ID [(one) (two)]");
        assert_eq!(file.is_for(&one), FdfMatch::Unsaid);
        file.id = Some([b"one".to_vec(), b"two".to_vec()]);
        for (id, is) in [
            ("/ID [(one) (two)]", FdfMatch::Same),
            ("/ID [6 0 R <74776F>]", FdfMatch::Same),
            ("/ID [(one) (three)]", FdfMatch::Changed),
            ("/ID [(one)]", FdfMatch::Changed),
            ("/ID [(two) (two)]", FdfMatch::Other),
            ("/ID [1 2]", FdfMatch::Unsaid),
            ("", FdfMatch::Unsaid),
        ] {
            assert_eq!(file.is_for(&document(id)), is, "{id}");
        }
    }

    /// Two objects are equal by what they say with all that they reach, in whichever document
    /// and place that is, and an action is read with those that are done after it.
    #[test]
    fn an_object_is_what_it_says() {
        let (ours, theirs) = (document(""), document("/ID [(one) (two)]"));
        let named = |document: &Document, number| {
            FdfObject::new(document, Object::Ref(ObjRef::new(number, 0)))
        };
        let action = named(&ours, 3);
        assert_eq!(action, named(&theirs, 3));
        assert_ne!(action, named(&theirs, 4));
        let in_place = FdfObject::new(&ours, (*ours.cos().get(ObjRef::new(3, 0)).unwrap()).clone());
        assert_eq!(in_place, action);
        assert_eq!(action.actions().len(), 2);
        assert_eq!(action.actions(), named(&ours, 5).actions());
        assert_eq!(format!("{action:?}"), "FdfObject(3 0 R)");
        assert_eq!(
            format!("{in_place:?}"),
            "FdfObject(<</S /Named/N /NextPage/Next 4 0 R>>)"
        );
    }

    #[test]
    fn what_a_file_does_is_taken_out_of_it() {
        let document = document("");
        let action = FdfObject::new(&document, Object::Ref(ObjRef::new(4, 0)));
        let mut field = FdfField::new("name");
        field.flags = Some(FlagChange::To(1));
        let mut file = FdfFile::default();
        file.fields.push(field.clone());
        let mut template = FdfTemplate::new(FdfNamedPage::new("page"));
        template.fields.push(field);
        file.pages.push(FdfPage::new(vec![template]));
        let mut harmless = file.clone();
        harmless.idle_pages = true;
        file.scripts.before = Some("a".to_owned());
        file.scripts.document = vec![("b".to_owned(), "c".to_owned())];
        for of in [&mut file.fields, &mut file.pages[0].templates[0].fields] {
            of[0].action = Some(action.clone());
            of[0].events = Some(vec![(FieldEvent::Calculate, action.clone())]);
        }
        assert_ne!(file, harmless);
        file.remove_actions();
        assert_eq!(file, harmless);
    }

    /// The bytes are compared whether they are the caller's or a file's, and are not said where
    /// something is written of them.
    #[test]
    fn data_is_its_bytes() {
        let file = b"%FDF-1.2\n1 0 obj\n<< /FDF << /Differences 2 0 R /EmbeddedFDFs [\
            << /F (a) /EF << /F 3 0 R >> >> << /F (b) /EF << /F 4 0 R >> >>] >> >>\nendobj\n\
            2 0 obj\n<< /Length 3 >>\nstream\nabc\nendstream\nendobj\n\
            3 0 obj\n<< /Params << /CheckSum <900150983CD24FB0D6963F7D28E17F72> >> /Length 3 >>\n\
            stream\nabc\nendstream\nendobj\n\
            4 0 obj\n<< /Params << /CheckSum <900150983CD24FB0D6963F7D28E17F72> >> /Length 3 >>\n\
            stream\nabd\nendstream\nendobj\n\
            trailer\n<< /Root 1 0 R >>\n%%EOF";
        let file = FdfFile::read(file).expect("it is one");
        let read = file.differences.as_ref().expect("the updates");
        assert_eq!(read.read().expect("a stream"), b"abc");
        assert_eq!(*read, FdfData::new("abc"));
        assert_ne!(*read, FdfData::new("abd"));
        assert_eq!(read.checksum(), FileChecksum::Absent);
        assert_eq!(FdfData::new("abc").checksum(), FileChecksum::Absent);
        let within = file.embedded.iter().filter_map(|file| file.data.as_ref());
        let sums: Vec<FileChecksum> = within.map(FdfData::checksum).collect();
        assert_eq!(sums, [FileChecksum::Matches, FileChecksum::Differs]);
        assert_eq!(format!("{read:?}"), "FdfData(stream 2 0 R)");
        let ours = FdfNamedFile::new("a").with_data("abc");
        assert_eq!(ours, file.embedded[0]);
        assert_eq!(format!("{:?}", ours.data), "Some(FdfData(3 bytes))");
    }
}
