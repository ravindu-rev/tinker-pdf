//! The files a document carries (7.11.4): which stream of a file specification is the
//! file, what that stream says of it, and its bytes held against what is said.
//!
//! Feature documentation: `docs/features/document-model.md`.

use crate::build::FileRelationship;
use crate::doc::CosError;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{behind, Resolve};
use crate::text_string::{decode_text_string, parse_date, Date};
use crate::warn::WarningKind;

/// The keys that a file specification has a file's name under, and its `/EF` the file's
/// stream (7.11.3, Table 43), the one to go by first: the name in Unicode, the one in
/// bytes, and those of one system each, which a file may have without the others.
pub const FILE_KEYS: [&[u8]; 5] = [b"UF", b"F", b"DOS", b"Mac", b"Unix"];

/// Whether `dict` is the dictionary of an embedded file stream: by its `/Type`, or where
/// that is left out, as Table 45 has it be, by the `/Params` that no other stream has.
pub(crate) fn is_file_stream(dict: &Dict, names: &NameTable) -> bool {
    match dict.get(Name::TYPE) {
        Some(kind) => kind
            .as_name()
            .is_some_and(|kind| Some(kind) == names.lookup(b"EmbeddedFile")),
        None => names
            .lookup(b"Params")
            .is_some_and(|key| dict.contains_key(key)),
    }
}

/// The stream of the file that `specification`, a file specification dictionary, embeds:
/// what the first of [`FILE_KEYS`] names in its `/EF` that is a stream.
///
/// Where none is, the first reference there is: reading it answers that it is no stream
/// ([`CosError::NotAStream`]), which `None`, for a file that is not in the document, is
/// not.
#[must_use]
pub fn embedded_stream<R: Resolve + ?Sized>(doc: &R, specification: &Dict) -> Option<ObjRef> {
    behind(doc, specification.get(doc.intern(b"EF"))?, |ef| {
        let ef = ef.as_dict()?;
        let named = || FILE_KEYS.iter().filter_map(|key| ef.get(doc.intern(key)));
        named()
            .find_map(|value| doc.stream_named(value))
            .or_else(|| named().find_map(Object::as_objref))
    })
}

/// The encrypted document that an unencrypted one carries
/// ([`encrypted_payload`]).
///
/// A cover that says to who opens it that the document proper is inside, and what it takes to
/// read that:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile, PayloadEncryption,
/// # };
/// use tinker_pdf_cos::{embedded_file_data, encrypted_payload, EncryptedPayload};
///
/// # let mut builder = DocumentBuilder::with_version(2, 0);
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let sealed = b"%PDF-2.0, encrypted".to_vec();
/// # let file = EmbeddedFile {
/// #     name: "report.pdf".into(),
/// #     filename: "report.pdf".into(),
/// #     description: None,
/// #     mime_type: Some("application/pdf".into()),
/// #     created: None,
/// #     modified: None,
/// #     data: sealed.clone(),
/// # };
/// # editor.attach_encrypted_payload(&file, &PayloadEncryption::new("Vault").version("2"))?;
/// let payload: EncryptedPayload = encrypted_payload(&editor).ok_or("it is no cover")?;
/// assert_eq!(payload.filename, "report.pdf");
/// assert_eq!(
///     (payload.subtype.as_deref(), payload.version.as_deref()),
///     (Some("Vault"), Some("2"))
/// );
///
/// let stream = payload.stream.ok_or("it is not in the file")?;
/// assert_eq!(embedded_file_data(&editor, stream)?.data, sealed);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EncryptedPayload {
    /// The name it is filed under in `/Names /EmbeddedFiles`.
    pub name: String,
    /// `/UF`, or `/F` where there is none (7.11.3): the name to offer when it is
    /// saved out.
    pub filename: String,
    /// `/Desc`.
    pub description: Option<String>,
    /// The document's own bytes, an embedded file stream
    /// ([`embedded_file_data`]); `None` for one that is not in the file.
    pub stream: Option<ObjRef>,
    /// `/EP /Subtype`, as it is written.
    pub subtype: Option<String>,
    /// `/EP /Version`, as it is written.
    pub version: Option<String>,
    /// Whether it is the file that the document's collection opens first (`/D`),
    /// as a wrapper has it be.
    pub is_initial: bool,
}

/// The encrypted document that `doc` is a wrapper of (ISO 32000-2 7.6.7): the
/// attached file whose specification says that it is one, by an
/// `/AFRelationship` of `/EncryptedPayload`. Of several, the one that the
/// document's collection opens first, or else the first there is.
#[must_use]
pub fn encrypted_payload<R: Resolve + ?Sized>(doc: &R) -> Option<EncryptedPayload> {
    let name_at = |dict: &Dict, key: &[u8]| -> Option<Vec<u8>> {
        let name = doc.resolve_key(dict, doc.intern(key)).as_name()?;
        Some(doc.name_bytes(name)?.to_vec())
    };
    let payloads: Vec<_> = crate::outline::attachments_specified(doc)
        .into_iter()
        .filter(|(_, spec)| {
            let relationship = spec
                .as_dict()
                .and_then(|dict| name_at(dict, b"AFRelationship"));
            relationship.as_deref() == Some(FileRelationship::EncryptedPayload.name())
        })
        .collect();
    let initial = match payloads.is_empty() {
        true => None,
        false => crate::collection::portfolio(doc).and_then(|portfolio| portfolio.initial),
    };
    let opened = payloads
        .iter()
        .position(|(file, _)| Some(&file.name) == initial.as_ref());
    let (file, spec) = payloads.into_iter().nth(opened.unwrap_or(0))?;
    let ep = doc.resolve_key(spec.as_dict()?, doc.intern(b"EP"));
    let said = |key: &[u8]| {
        let name = name_at(ep.as_dict()?, key)?;
        Some(String::from_utf8_lossy(&name).into_owned())
    };
    Some(EncryptedPayload {
        name: file.name,
        filename: file.filename,
        description: file.description,
        stream: file.stream,
        subtype: said(b"Subtype"),
        version: said(b"Version"),
        is_initial: opened.is_some(),
    })
}

/// The name of the file that `specification` is of: the first there is of
/// [`FILE_KEYS`].
#[must_use]
pub fn file_name<R: Resolve + ?Sized>(doc: &R, specification: &Dict) -> Option<String> {
    FILE_KEYS.iter().find_map(|key| {
        behind(doc, specification.get(doc.intern(key))?, |name| {
            Some(decode_text_string(&name.as_string()?.bytes))
        })
    })
}

/// Has the rest of `now`, a file specification dictionary, say what its `/F` and `/UF` do,
/// and the `/F` and `/UF` of its `/EF`, where that is not what `was` said, which it was
/// before: the names and the streams it has under the keys of one system each, and the
/// file itself where that is among those related to it (`/RF`, 7.11.4.3). What is of bytes
/// that the file no longer has, its identifier and its picture (`/ID`, `/Thumb`), goes.
pub fn follow<R: Resolve + ?Sized>(doc: &R, was: &Dict, now: &mut Dict) {
    let [f, ef, rf] = [&b"F"[..], b"EF", b"RF"].map(|key| doc.intern(key));
    let old = embedded_stream(doc, was);
    let stream = embedded_stream(doc, now).filter(|stream| Some(*stream) != old);
    let of_bytes = [&b"ID"[..], b"Thumb"].map(|key| doc.intern(key));
    if of_bytes.iter().any(|key| now.contains_key(*key)) {
        let read = |stream: Option<ObjRef>| doc.stream_decoded(stream?).ok();
        if stream.is_some() && read(stream).is_none_or(|data| read(old) != Some(data)) {
            let stay = now.iter().filter(|(key, _)| !of_bytes.contains(key));
            *now = stay.cloned().collect();
        }
    }
    let stream = stream.map(Object::Ref);
    let renamed = file_name(doc, was) != file_name(doc, now);
    let name = now.get(f).filter(|_| renamed).cloned();

    let say = |dict: &mut Dict, value: &Object| {
        for key in FILE_KEYS[2..].iter().map(|key| doc.intern(key)) {
            if dict.contains_key(key) {
                dict.insert(key, value.clone());
            }
        }
    };
    if let Some(name) = &name {
        say(now, name);
    }
    if let Some(stream) = &stream {
        let files = doc.resolve_key(now, ef);
        if let Some(mut files) = files.as_dict().cloned() {
            say(&mut files, stream);
            now.insert(ef, Object::Dict(files));
        }
    }

    let related = doc.resolve_key(now, rf);
    let Some(mut related) = related.as_dict().cloned() else {
        return;
    };
    let mut changed = false;
    for key in FILE_KEYS.map(|key| doc.intern(key)) {
        let list = doc.resolve_key(&related, key);
        let Some(list) = list.as_array() else {
            continue;
        };
        // Each related file is its name and then its stream.
        let own = |at: usize| old.is_some() && list.get(at).and_then(Object::as_objref) == old;
        let mut said = list.to_vec();
        for (at, place) in said.iter_mut().enumerate() {
            let value = if at % 2 == 0 { &name } else { &stream };
            if let Some(value) = value.as_ref().filter(|_| own(at | 1)) {
                *place = value.clone();
                changed = true;
            }
        }
        related.insert(key, Object::Array(said));
    }
    if changed {
        now.insert(rf, Object::Dict(related));
    }
}

/// What an embedded file stream says of its file (7.11.4, Tables 44 and 45). An entry
/// that the stream has not, or that is not what its table says, is `None`.
///
/// What there is to know of a file before it is read, and whether what was read is it:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     parse_date, CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile,
/// # };
/// use tinker_pdf_cos::{embedded_file_info, EmbeddedFileInfo, FileChecksum};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let stream = editor.attach_file(&EmbeddedFile {
/// #     name: "sums".into(),
/// #     filename: "sums.csv".into(),
/// #     description: None,
/// #     mime_type: Some("text/csv".into()),
/// #     created: None,
/// #     modified: parse_date("D:20260301090000Z"),
/// #     data: b"a,b\n1,2\n".to_vec(),
/// # })?;
/// let info: EmbeddedFileInfo = embedded_file_info(&editor, stream).ok_or("no file")?;
/// assert_eq!((info.mime_type.as_deref(), info.size), (Some("text/csv"), Some(8)));
/// assert_eq!(info.modified.map(|date| date.year), Some(2026));
///
/// assert_eq!(info.check(b"a,b\n1,2\n"), FileChecksum::Matches);
/// assert_eq!(info.check(b"a,b\n1,3\n"), FileChecksum::Differs);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct EmbeddedFileInfo {
    /// `/Subtype`: the file's media type, such as `text/csv`.
    pub mime_type: Option<String>,
    /// `/Params /Size`: how many bytes the file has. What [`embedded_file_data`] hands
    /// over says how many it does have.
    pub size: Option<i64>,
    /// `/Params /CreationDate`: when the file was made.
    pub created: Option<Date>,
    /// `/Params /ModDate`: when it was last changed.
    pub modified: Option<Date>,
    /// `/Params /CheckSum`: the MD5 of the file, as the stream states it, which is
    /// sixteen bytes where it is one.
    pub checksum: Option<Vec<u8>>,
}

impl EmbeddedFileInfo {
    /// How `data` stands to the checksum that is stated of the file.
    #[must_use]
    pub fn check(&self, data: &[u8]) -> FileChecksum {
        match &self.checksum {
            None => FileChecksum::Absent,
            Some(stated) if *stated == tinker_pdf_crypto::md5::md5(data) => FileChecksum::Matches,
            Some(_) => FileChecksum::Differs,
        }
    }
}

/// How an embedded file's bytes stand to its `/CheckSum` (7.11.4, Table 45). It is there to
/// find a file that was damaged, and proves nothing of who wrote it: whoever changes the
/// file can state another.
///
/// Whether a file that was read is given to who asked for it:
///
/// ```
/// use tinker_pdf_cos::{EmbeddedFileInfo, FileChecksum};
///
/// let is_sound = |found: FileChecksum| match found {
///     FileChecksum::Matches | FileChecksum::Absent => true,
///     FileChecksum::Differs => false,
/// };
/// let says_nothing = EmbeddedFileInfo::default();
/// assert_eq!(says_nothing.check(b"any"), FileChecksum::Absent);
/// assert!(is_sound(says_nothing.check(b"any")) && !is_sound(FileChecksum::Differs));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileChecksum {
    /// The stream states none, which it need not.
    Absent,
    /// It is the MD5 of the bytes.
    Matches,
    /// It is not: the bytes are not those that were embedded, or it never was theirs.
    Differs,
}

/// An embedded file's bytes, and what [`embedded_file_data`] found of them.
///
/// Every file of a document, saved where its checksum bears it out:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile};
/// use tinker_pdf_cos::{attachments, embedded_file_data, EmbeddedFileData, FileChecksum};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.attach_file(&EmbeddedFile {
/// #     name: "sums".into(),
/// #     filename: "sums.csv".into(),
/// #     description: None,
/// #     mime_type: None,
/// #     created: None,
/// #     modified: None,
/// #     data: b"a,b\n1,2\n".to_vec(),
/// # })?;
/// # let doc = editor.view()?;
/// let mut saved = Vec::new();
/// for file in attachments(&doc) {
///     let Some(stream) = file.stream else { continue };
///     let read: EmbeddedFileData = embedded_file_data(&*doc, stream)?;
///     if read.checksum != FileChecksum::Differs {
///         saved.push((file.filename, read.data));
///     }
/// }
/// assert_eq!(saved, [("sums.csv".to_string(), b"a,b\n1,2\n".to_vec())]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EmbeddedFileData {
    /// The file.
    pub data: Vec<u8>,
    /// How it stands to the checksum its stream states.
    pub checksum: FileChecksum,
}

/// What `stream`, an embedded file stream, says of its file. `None` where it is no stream.
#[must_use]
pub fn embedded_file_info<R: Resolve + ?Sized>(
    doc: &R,
    stream: ObjRef,
) -> Option<EmbeddedFileInfo> {
    if !doc.is_stream(stream) {
        return None;
    }
    let object = doc.get(stream).ok()?;
    Some(info_of(doc, object.as_dict()?))
}

/// [`embedded_file_info`] for the dictionary of the stream.
pub(crate) fn info_of<R: Resolve + ?Sized>(doc: &R, stream: &Dict) -> EmbeddedFileInfo {
    let params = doc.resolve_key(stream, doc.intern(b"Params"));
    let param = |key: &[u8]| Some(doc.resolve_key(params.as_dict()?, doc.intern(key)));
    let date = |key: &[u8]| {
        let date = param(key)?;
        parse_date(&decode_text_string(&date.as_string()?.bytes))
    };
    let mime_type = doc.resolve_key(stream, doc.intern(b"Subtype"));
    EmbeddedFileInfo {
        mime_type: mime_type
            .as_name()
            .and_then(|name| doc.name_bytes(name))
            .map(|name| String::from_utf8_lossy(&name).into_owned()),
        size: param(b"Size").and_then(|size| size.as_int()),
        created: date(b"CreationDate"),
        modified: date(b"ModDate"),
        checksum: param(b"CheckSum").and_then(|sum| Some(sum.as_string()?.bytes.clone())),
    }
}

/// The bytes of the file that `stream`, an embedded file stream, is, with how they stand to
/// the checksum it states.
///
/// Bytes that are not those the checksum is of, or not as many as `/Size` says, are the
/// file all the same: they are what there is of it. The document says so in its warnings,
/// once, by the stream ([`WarningKind::EmbeddedFileChecksum`],
/// [`WarningKind::EmbeddedFileSize`]).
///
/// # Errors
///
/// [`CosError`], as [`crate::CosDocument::stream_decoded`] answers it: `stream` is no
/// stream, or one that this build cannot decode.
pub fn embedded_file_data<R: Resolve + ?Sized>(
    doc: &R,
    stream: ObjRef,
) -> Result<EmbeddedFileData, CosError> {
    let read = doc.document().misses().from_now();
    let data = doc.stream_decoded(stream)?;
    let info = embedded_file_info(doc, stream).unwrap_or_default();
    let checksum = info.check(&data);
    let warn = |kind| {
        // Bytes that have not arrived are no other than those the checksum is of.
        if read.is_whole() {
            doc.document().warn_once(Some(stream), kind);
        }
    };
    if checksum == FileChecksum::Differs {
        warn(WarningKind::EmbeddedFileChecksum);
    }
    if info
        .size
        .is_some_and(|size| u64::try_from(size) != Ok(data.len() as u64))
    {
        warn(WarningKind::EmbeddedFileSize);
    }
    Ok(EmbeddedFileData { data, checksum })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;

    /// A document whose object 1 is a file specification that has its name and its stream,
    /// object 2, under more than one key, and is related to a file of the stream 3.
    fn specification() -> (CosDocument, Dict) {
        let file = "%PDF-1.7\n\
            1 0 obj\n<< /Type /Filespec /F (a) /UF (a) /Mac (A) /RF 5 0 R /ID [(1) (2)] \
            /EF << /F 2 0 R /Unix 2 0 R >> >>\nendobj\n\
            2 0 obj\n<< /Length 1 >>\nstream\na\nendstream\nendobj\n\
            3 0 obj\n<< /Length 1 >>\nstream\nb\nendstream\nendobj\n\
            4 0 obj\n<< /Length 1 >>\nstream\nc\nendstream\nendobj\n\
            5 0 obj\n<< /F 6 0 R /UF 7 >>\nendobj\n\
            6 0 obj\n[(a) 2 0 R (b) 3 0 R (c)]\nendobj\n\
            7 0 obj\n<< /Length 1 >>\nstream\na\nendstream\nendobj\n\
            trailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(file.as_bytes()).expect("it opens");
        let specification = doc.get(ObjRef::new(1, 0)).expect("read");
        let specification = specification.as_dict().expect("a dictionary").clone();
        (doc, specification)
    }

    /// A file that is given another name, or another stream, has it under every key of its
    /// specification that has one, and among the files that are related to it; and its
    /// identifier goes with its bytes.
    #[test]
    fn a_specification_says_one_thing_of_its_file() {
        let (doc, was) = specification();
        let key = |name: &[u8]| doc.intern(name);
        let text = |name: &str| Object::String(crate::PdfString::literal(name.into()));
        let stream = |num: u32| Object::Ref(ObjRef::new(num, 0));

        let mut now = was.clone();
        follow(&doc, &was, &mut now);
        assert_eq!(now, was);

        let related = |now: &Dict| {
            let related = now.get_dict(key(b"RF")).expect("in place");
            related.get_array(key(b"F")).expect("in place").to_vec()
        };
        for own in [b"F".as_slice(), b"UF"] {
            now.insert(key(own), text("new"));
        }
        follow(&doc, &was, &mut now);
        assert_eq!(now.get(key(b"Mac")), Some(&text("new")));
        assert_eq!(now.get(key(b"DOS")), None);
        assert_eq!(now.get(key(b"EF")), was.get(key(b"EF")));
        let [b, c] = [text("b"), text("c")];
        let others = [b, stream(3), c];
        assert_eq!(
            related(&now),
            [&[text("new"), stream(2)], &others[..]].concat()
        );

        // The stream 7 has the bytes the stream 2 has, and the stream 4 has others.
        for (num, same) in [(7, true), (4, false)] {
            let named = now.clone();
            let files = [(key(b"F"), stream(num)), (key(b"Unix"), stream(2))];
            now.insert(key(b"EF"), Object::Dict(Dict::from_iter(files)));
            follow(&doc, &named, &mut now);
            let files = now.get_dict(key(b"EF")).expect("in place");
            let named: Vec<&Object> = files.iter().map(|(_, value)| value).collect();
            assert_eq!(named, [&stream(num), &stream(num)]);
            let own = [text("new"), stream(num)];
            assert_eq!(related(&now), [&own, &others[..]].concat());
            assert_eq!(now.contains_key(key(b"ID")), same);
        }
    }
}
