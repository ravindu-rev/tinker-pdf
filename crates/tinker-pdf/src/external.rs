//! Streams whose bytes are in other files (7.3.8.2), taken into the file a save
//! writes.
//!
//! A stream may name another file and leave its bytes there: an image a
//! publishing system swaps in, a producer's shared colour profile. The document
//! is then whole only where that file lies beside it, and this engine reads no
//! file, so what such a stream holds is nothing until a host hands it over.
//! [`crate::write::save`], asked by [`crate::write::SaveOptions::external`], asks
//! the host for each and writes the bytes in the stream's own place, and the
//! file it writes stands by itself.
//!
//! # What the host is asked for
//!
//! A stream's `/F` is a file specification (7.11): a URL, or a path from where
//! the document lies or from the root of its file system. Each is asked of the
//! same [`ResourceProvider`] the references of a loose file and of a book are,
//! by the same names and under the same bounds ([`crate::host_resources`]): once
//! for a name however many streams have it, never for one that climbs above the
//! root the host serves, and from the root only where the host said where the
//! document lies ([`ExternalFiles::at`]). A file system PDF does not define
//! names nothing here. A specification that embeds its file (7.11.4) is read from
//! the document, and nobody is asked.
//!
//! # What becomes of the stream
//!
//! The file's bytes stand as they came, under the filters `/FFilter` and
//! `/FDecodeParms` state for them, which become the stream's `/Filter` and
//! `/DecodeParms`. What stood between the stream's keywords, which 7.3.8.2 has a
//! reader pass over, goes with `/F` and with the filters that were its own.
//!
//! # What is left
//!
//! A stream whose file does not come stays as it is, in another file, and is in
//! [`ExternalReport::left`] with its [`ExternalRefusal`] (ruling 10). The rest
//! are written, so a report with nothing left says that the file needs no other
//! ([`ExternalReport::is_self_contained`]).

use std::sync::Arc;

use tinker_pdf_cos::embedded::{embedded_file_data, embedded_stream};
use tinker_pdf_cos::filespec::{named_file, NamedFile};
use tinker_pdf_cos::{DocumentEditor, InternaliseError, ObjRef, Object, Resolve};

use crate::host_resources::{HostRefusal, HostResources, ResourceName, ResourceProvider};
use crate::Document;

/// What a save does with the streams whose bytes are in other files.
///
/// A document whose pictures lie in files beside it, made into one that can be sent:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::{Document, ResourceName, ResourceProvider};
/// use tinker_pdf::write::{save, ExternalFiles, ExternalStreams, SaveOptions};
///
/// # struct Folder;
/// # impl ResourceProvider for Folder {
/// #     fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
/// #         (name.as_str() == "stamp.txt").then(|| b"20 20 60 60 re f".to_vec())
/// #     }
/// # }
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >> endobj
/// # 4 0 obj << /Length 0 /F (stamp.txt) >> stream
/// #
/// # endstream endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// let document = Document::open(&file[..])?;
/// let mut options = SaveOptions::default();
/// assert!(matches!(options.external, ExternalStreams::Keep), "it goes on naming them");
/// options.external = ExternalStreams::Internalise(ExternalFiles::new(Arc::new(Folder)));
/// let report = save(&mut document.editor(), &options).external.ok_or("nothing was asked")?;
/// assert!(report.is_self_contained());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default)]
pub enum ExternalStreams {
    /// Write each as the document has it, its bytes where they are. **The
    /// default**: a save that was given no host has none to ask.
    #[default]
    Keep,
    /// Write each with the bytes of its file, taken from these.
    Internalise(ExternalFiles),
}

/// The files a document's external streams name, as its host answers for them.
///
/// The files that a document names, from where the document itself was found:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::{Document, ResourceProvider};
/// use tinker_pdf::write::ExternalFiles;
/// use tinker_pdf::ResourceName;
///
/// /// What is served from this address, each file by its whole URL.
/// struct Library;
///
/// impl ResourceProvider for Library {
///     fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
///         let url = "https://example.com/harbour/stamp.txt";
///         (*name == ResourceName::Url(url.to_string())).then(|| b"0 0 9 9 re f".to_vec())
///     }
/// }
///
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >> endobj
/// # 4 0 obj << /Length 0 /F (stamp.txt) >> stream
/// #
/// # endstream endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// # let document = Document::open(&file[..])?;
/// # let mut options = tinker_pdf::write::SaveOptions::default();
/// let files = ExternalFiles::at(Arc::new(Library), "https://example.com/harbour/rules.pdf");
/// let files = files.ok_or("this is no address")?;
/// # options.external = tinker_pdf::write::ExternalStreams::Internalise(files);
/// # let saved = tinker_pdf::write::save(&mut document.editor(), &options);
/// # assert!(saved.external.ok_or("nothing was asked")?.is_self_contained());
/// assert!(ExternalFiles::at(Arc::new(Library), "../rules.pdf").is_none());
/// // For a document that lies at the root of what is served.
/// let _at_the_root = ExternalFiles::new(Arc::new(Library));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct ExternalFiles {
    provider: Arc<dyn ResourceProvider>,
    address: Option<String>,
}

impl ExternalFiles {
    /// What `provider` answers for a document that lies at the root it serves.
    #[must_use]
    pub fn new(provider: Arc<dyn ResourceProvider>) -> ExternalFiles {
        ExternalFiles {
            provider,
            address: None,
        }
    }

    /// What `provider` answers for a document that lies at `address`: a path
    /// below the root it serves, or a URL, as
    /// [`crate::OpenOptions::with_address`] takes one. `None` where it is
    /// neither.
    #[must_use]
    pub fn at(provider: Arc<dyn ResourceProvider>, address: &str) -> Option<ExternalFiles> {
        HostResources::at(Arc::clone(&provider), address)?;
        Some(ExternalFiles {
            provider,
            address: Some(address.to_owned()),
        })
    }

    fn host(&self) -> HostResources {
        let provider = Arc::clone(&self.provider);
        let at = |address: &String| HostResources::at(Arc::clone(&provider), address);
        let placed = self.address.as_ref().and_then(at);
        placed.unwrap_or_else(|| HostResources::new(provider))
    }
}

impl core::fmt::Debug for ExternalFiles {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // A provider is the host's and has no `Debug` of its own to ask.
        f.debug_struct("ExternalFiles")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

/// What became of the streams whose bytes were in other files, reported by
/// [`crate::write::save`] as [`crate::write::Saved::external`].
///
/// Which files a document still needs beside it, for whoever is to send it:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::write::{save, ExternalFiles, ExternalStreams, SaveOptions};
/// # use tinker_pdf::{Document, ResourceName, ResourceProvider};
/// use tinker_pdf::write::{ExternalRefusal, ExternalReport};
///
/// # struct Empty;
/// # impl ResourceProvider for Empty {
/// #     fn resource(&self, _: &ResourceName) -> Option<Vec<u8>> {
/// #         None
/// #     }
/// # }
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >> endobj
/// # 4 0 obj << /Length 0 /F (stamp.txt) >> stream
/// #
/// # endstream endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// # let document = Document::open(&file[..])?;
/// # let mut options = SaveOptions::default();
/// # options.external = ExternalStreams::Internalise(ExternalFiles::new(Arc::new(Empty)));
/// # let saved = save(&mut document.editor(), &options);
/// let report: ExternalReport = saved.external.ok_or("it was not asked to take any in")?;
/// let mut needed = Vec::new();
/// for left in &report.left {
///     if let ExternalRefusal::Missing { name } = &left.refusal {
///         needed.push(name.as_str());
///     }
/// }
/// assert_eq!((needed, report.is_self_contained()), (vec!["stamp.txt"], false));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalReport {
    /// Every one written with its bytes, in object order.
    pub internalised: Vec<InternalisedStream>,
    /// Every one that is still in another file, and why, in object order.
    pub left: Vec<LeftExternal>,
}

impl ExternalReport {
    /// Whether no stream was left in another file.
    #[must_use]
    pub fn is_self_contained(&self) -> bool {
        self.left.is_empty()
    }
}

/// A stream written with the bytes of the file it named.
///
/// How much each file added to the document that it was taken into:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::{Document, ResourceProvider};
/// use tinker_pdf::write::{ExternalFile, InternalisedStream};
/// use tinker_pdf::ResourceName;
///
/// # struct Folder;
/// # impl ResourceProvider for Folder {
/// #     fn resource(&self, _: &ResourceName) -> Option<Vec<u8>> {
/// #         Some(b"20 20 60 60 re f".to_vec())
/// #     }
/// # }
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >> endobj
/// # 4 0 obj << /Length 0 /F (stamp.txt) >> stream
/// #
/// # endstream endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// # let document = Document::open(&file[..])?;
/// # let mut options = tinker_pdf::write::SaveOptions::default();
/// # let files = tinker_pdf::write::ExternalFiles::new(Arc::new(Folder));
/// # options.external = tinker_pdf::write::ExternalStreams::Internalise(files);
/// # let saved = tinker_pdf::write::save(&mut document.editor(), &options);
/// let report = saved.external.ok_or("it was not asked to take any in")?;
/// let taken: &InternalisedStream = report.internalised.first().ok_or("none was")?;
/// assert_eq!(taken.bytes, 16);
/// assert_eq!(taken.file, ExternalFile::Host(ResourceName::Beside("stamp.txt".to_string())));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InternalisedStream {
    /// The stream.
    pub stream: ObjRef,
    /// The file.
    pub file: ExternalFile,
    /// How many bytes the file has.
    pub bytes: usize,
}

/// Where the bytes of an external stream came from.
///
/// Whether a file came with the document or from where the document lies:
///
/// ```
/// use tinker_pdf::write::ExternalFile;
/// use tinker_pdf::{ObjRef, ResourceName};
///
/// let told = |file: &ExternalFile| match file {
///     ExternalFile::Embedded(_) => "it was in the document already".to_string(),
///     ExternalFile::Host(name) => format!("it was {}", name.as_str()),
/// };
/// let beside = ExternalFile::Host(ResourceName::Beside("img/map.jpg".to_string()));
/// assert_eq!(told(&beside), "it was img/map.jpg");
/// assert_ne!(told(&ExternalFile::Embedded(ObjRef::new(9, 0))), told(&beside));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExternalFile {
    /// The document, whose specification of the file embeds it (7.11.4) in this
    /// stream.
    Embedded(ObjRef),
    /// The host, asked for this name.
    Host(ResourceName),
}

/// A stream left in another file.
///
/// The stream that is without its bytes, and why:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::write::{save, ExternalFiles, ExternalStreams, SaveOptions};
/// # use tinker_pdf::{Document, ResourceName, ResourceProvider};
/// use tinker_pdf::write::{ExternalRefusal, LeftExternal};
///
/// # struct Empty;
/// # impl ResourceProvider for Empty {
/// #     fn resource(&self, _: &ResourceName) -> Option<Vec<u8>> {
/// #         None
/// #     }
/// # }
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >> endobj
/// # 4 0 obj << /Length 0 /F (../../stamp.txt) >> stream
/// #
/// # endstream endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// # let document = Document::open(&file[..])?;
/// # let mut options = SaveOptions::default();
/// # options.external = ExternalStreams::Internalise(ExternalFiles::new(Arc::new(Empty)));
/// # let saved = save(&mut document.editor(), &options);
/// let report = saved.external.ok_or("it was not asked to take any in")?;
/// let left: &LeftExternal = report.left.first().ok_or("it has all of them")?;
/// // It names a file above the folder that is served.
/// assert_eq!((left.stream.num, &left.refusal), (4, &ExternalRefusal::Unnamed));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftExternal {
    /// The stream.
    pub stream: ObjRef,
    /// Why.
    pub refusal: ExternalRefusal,
}

/// Why a stream was left in another file.
///
/// What to do about a file that a document is still without:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::write::{save, ExternalFiles, ExternalStreams, SaveOptions};
/// # use tinker_pdf::{Document, ResourceName, ResourceProvider};
/// use tinker_pdf::write::ExternalRefusal;
///
/// let what_to_do = |refusal: &ExternalRefusal| match refusal {
///     ExternalRefusal::Missing { name } => format!("Put {name} beside the document."),
///     other => format!("It stays where it is: {other}."),
/// };
/// # struct Empty;
/// # impl ResourceProvider for Empty {
/// #     fn resource(&self, _: &ResourceName) -> Option<Vec<u8>> {
/// #         None
/// #     }
/// # }
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >> endobj
/// # 4 0 obj << /Length 0 /F (stamp.txt) >> stream
/// #
/// # endstream endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// # let document = Document::open(&file[..])?;
/// # let mut options = SaveOptions::default();
/// # options.external = ExternalStreams::Internalise(ExternalFiles::new(Arc::new(Empty)));
/// # let saved = save(&mut document.editor(), &options);
/// let report = saved.external.ok_or("it was not asked to take any in")?;
/// assert_eq!(what_to_do(&report.left[0].refusal), "Put stamp.txt beside the document.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExternalRefusal {
    /// Its `/F` names nothing a host can be asked for: it is no file
    /// specification, it is of a file system PDF does not define, or its path
    /// climbs above the root, starts from it while the host has not said where
    /// the document lies, or has a character no file's name does.
    ///
    /// Remedy: tell the host where the document lies with
    /// `OpenOptions::with_address`, or write the stream into the document with
    /// `DocumentEditor::internalise_stream`.
    Unnamed,
    /// The host has nothing by this name.
    ///
    /// Remedy: put the file where the document names it, or have the host
    /// answer for it.
    Missing {
        /// What it was asked for.
        name: ResourceName,
    },
    /// What the host has by this name is past a bound.
    Refused {
        /// What it was asked for.
        name: ResourceName,
        /// Which bound.
        refusal: HostRefusal,
    },
    /// The file is encrypted under one of the document's crypt filters (7.4.10),
    /// which the file a save writes need not have.
    ///
    /// Remedy: decrypt the file with what encrypted it, and write the stream
    /// with `DocumentEditor::put_stream`.
    Encrypted,
}

impl core::fmt::Display for ExternalRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ExternalRefusal::Unnamed => f.write_str("its file has no name to ask for"),
            ExternalRefusal::Missing { name } => write!(f, "{name} was not to be had"),
            ExternalRefusal::Refused { name, refusal } => write!(f, "{name}: {refusal}"),
            ExternalRefusal::Encrypted => f.write_str("its file is encrypted"),
        }
    }
}

/// Writes in `editor` every stream whose bytes are in another file with those
/// bytes: those a save that collects garbage keeps, where `reached`, and
/// otherwise every one there is.
pub(crate) fn apply(
    editor: &mut DocumentEditor,
    files: &ExternalFiles,
    reached: bool,
) -> ExternalReport {
    let mut host = files.host();
    let mut report = ExternalReport::default();
    for stream in editor.external_streams(reached) {
        let Some(specification) = editor.external_specification(stream) else {
            continue;
        };
        match take(editor, &mut host, stream, &specification) {
            Ok(taken) => report.internalised.push(taken),
            Err(refusal) => report.left.push(LeftExternal { stream, refusal }),
        }
    }
    report
}

/// What `stream` of `document` holds, whose bytes are in one of `files`: the file, with what
/// `/FFilter` says of it undone, and `None` for that where it does not decode. `None` for all of it
/// where the stream has its bytes in the document.
pub(crate) fn read(
    document: &Document,
    files: &ExternalFiles,
    stream: ObjRef,
) -> Option<Result<Option<Vec<u8>>, ExternalRefusal>> {
    let mut editor = DocumentEditor::new(document.shared_cos());
    let specification = editor.external_specification(stream)?;
    let taken = take(&mut editor, &mut files.host(), stream, &specification);
    Some(taken.map(|_| editor.stream_bytes(stream)))
}

/// Writes `stream` with the bytes of the file `specification` is of.
fn take(
    editor: &mut DocumentEditor,
    host: &mut HostResources,
    stream: ObjRef,
    specification: &Object,
) -> Result<InternalisedStream, ExternalRefusal> {
    // Asked before the host is. The other reason there is, that the stream is no
    // external one, its caller has asked.
    let encrypted = |_: InternaliseError| ExternalRefusal::Encrypted;
    editor.check_internalise(stream).map_err(encrypted)?;
    let (file, data) = file_of(editor, host, specification)?;
    let bytes = data.len();
    editor.internalise_stream(stream, data).map_err(encrypted)?;
    Ok(InternalisedStream {
        stream,
        file,
        bytes,
    })
}

/// The file `specification` is of, and its bytes.
fn file_of(
    editor: &DocumentEditor,
    host: &mut HostResources,
    specification: &Object,
) -> Result<(ExternalFile, Vec<u8>), ExternalRefusal> {
    // A copy the document holds is the file, unless that is in another file too
    // or does not decode: its name is still there to ask for.
    let object = editor.resolve(specification);
    let embedded = object
        .as_dict()
        .and_then(|dict| embedded_stream(editor, dict))
        .filter(|stream| editor.external_specification(*stream).is_none());
    if let Some(stream) = embedded {
        if let Ok(file) = embedded_file_data(editor, stream) {
            return Ok((ExternalFile::Embedded(stream), file.data));
        }
    }
    let most = crate::limits::of(editor.document())
        .formats
        .max_ocf_path_len;
    let name = match named_file(editor, specification) {
        Some(NamedFile::Url(url)) => host.name("", &url, most),
        Some(NamedFile::Path(path)) => host.file(&path, most),
        _ => None,
    };
    let name = name.ok_or(ExternalRefusal::Unnamed)?;
    match host.answer(&name) {
        Ok(data) => Ok((ExternalFile::Host(name), data.to_vec())),
        Err(None) => Err(ExternalRefusal::Missing { name }),
        Err(Some(refusal)) => Err(ExternalRefusal::Refused { name, refusal }),
    }
}
